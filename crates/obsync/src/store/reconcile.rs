//! Queries and transitions used by the reconciler.

use super::{AuditRecord, StorageAccountRow, Store, StoreError, audit};
use crate::domain::{time::now_ms, vault::VaultState};

/// What the reconciler needs to know about a vault.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct VaultTarget {
    pub id: String,
    pub couch_db: String,
    pub state: String,
    pub retry_count: i64,
}

impl Store {
    /// Vaults whose state asks for work: provisioning, resetting, deleting.
    pub async fn pending_vaults(&self) -> Result<Vec<VaultTarget>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, couch_db, state, retry_count FROM vaults \
             WHERE state IN ('provisioning', 'resetting', 'deleting') ORDER BY created_at",
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn all_vaults(&self) -> Result<Vec<VaultTarget>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, couch_db, state, retry_count FROM vaults ORDER BY created_at",
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn vault_target(&self, id: &str) -> Result<Option<VaultTarget>, StoreError> {
        Ok(
            sqlx::query_as("SELECT id, couch_db, state, retry_count FROM vaults WHERE id = ?")
                .bind(id)
                .fetch_optional(self.pool())
                .await?,
        )
    }

    pub async fn storage_accounts(
        &self,
        vault_id: &str,
    ) -> Result<Vec<StorageAccountRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, vault_id, username, password_enc FROM storage_accounts \
             WHERE vault_id = ? ORDER BY created_at, id",
        )
        .bind(vault_id)
        .fetch_all(self.pool())
        .await?)
    }

    /// Records a successful reconciliation. When `transition` is set, the
    /// state moves `from → to` only if it is still `from`, so a concurrent
    /// admin change (e.g. a delete) is never overwritten. Returns whether the
    /// transition happened.
    pub async fn reconcile_succeeded(
        &self,
        vault_id: &str,
        transition: Option<(VaultState, VaultState)>,
    ) -> Result<bool, StoreError> {
        let now = now_ms();
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "UPDATE vaults SET last_reconciled_at = ?, last_error = NULL, retry_count = 0 \
             WHERE id = ?",
        )
        .bind(now)
        .bind(vault_id)
        .execute(&mut *tx)
        .await?;
        let mut moved = false;
        if let Some((from, to)) = transition {
            moved = sqlx::query(
                "UPDATE vaults SET state = ?, updated_at = ? WHERE id = ? AND state = ?",
            )
            .bind(to.as_str())
            .bind(now)
            .bind(vault_id)
            .bind(from.as_str())
            .execute(&mut *tx)
            .await?
            .rows_affected()
                == 1;
            if moved {
                audit::append(
                    &mut tx,
                    &AuditRecord::new(super::ActorKind::System, "vault.state_changed")
                        .target("vault", vault_id)
                        .detail(serde_json::json!({ "from": from.as_str(), "to": to.as_str() })),
                )
                .await?;
            }
        }
        tx.commit().await?;
        Ok(moved)
    }

    /// Records a failed attempt; returns the number of consecutive failures.
    pub async fn reconcile_failed(&self, vault_id: &str, error: &str) -> Result<i64, StoreError> {
        Ok(sqlx::query_scalar(
            "UPDATE vaults SET last_error = ?, retry_count = retry_count + 1, \
             last_reconciled_at = ? WHERE id = ? RETURNING retry_count",
        )
        .bind(error)
        .bind(now_ms())
        .bind(vault_id)
        .fetch_optional(self.pool())
        .await?
        .unwrap_or(0))
    }

    /// Removes a vault (with its storage accounts and devices) once CouchDB
    /// no longer holds it. Only acts on vaults still in `deleting`.
    pub async fn remove_deleted_vault(&self, vault_id: &str) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "DELETE FROM devices WHERE vault_id = ? \
             AND EXISTS (SELECT 1 FROM vaults WHERE id = ? AND state = 'deleting')",
        )
        .bind(vault_id)
        .bind(vault_id)
        .execute(&mut *tx)
        .await?;
        let removed = sqlx::query("DELETE FROM vaults WHERE id = ? AND state = 'deleting'")
            .bind(vault_id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
        if removed {
            audit::append(
                &mut tx,
                &AuditRecord::new(super::ActorKind::System, "vault.deleted")
                    .target("vault", vault_id),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(removed)
    }
}
