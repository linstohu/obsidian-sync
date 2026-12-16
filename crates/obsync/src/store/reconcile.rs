//! Queries and transitions used by the reconciler.

use super::{AuditRecord, Store, StoreError, audit};
use crate::domain::{time::now_ms, vault::VaultState};

/// A storage account as the reconciler sees it (docs/05 §7.2).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AccountTarget {
    pub id: String,
    pub username: String,
    pub password_enc: Vec<u8>,
    /// `active`, `pending` or `retiring`.
    pub state: String,
    pub replaces: Option<String>,
    pub retire_after: Option<i64>,
}

/// What the reconciler needs to know about a vault.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct VaultTarget {
    pub id: String,
    pub couch_db: String,
    pub state: String,
    pub retry_count: i64,
}

impl Store {
    /// Vaults that ask for work: provisioning, resetting or deleting, or
    /// with a storage account rotation to finish or an old account to
    /// remove.
    pub async fn pending_vaults(&self) -> Result<Vec<VaultTarget>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, couch_db, state, retry_count FROM vaults v \
             WHERE state IN ('provisioning', 'resetting', 'deleting') \
                OR (state IN ('ready', 'disabled') AND EXISTS ( \
                     SELECT 1 FROM storage_accounts s WHERE s.vault_id = v.id \
                       AND (s.state = 'pending' \
                            OR (s.state = 'retiring' AND s.retire_after <= ?)))) \
             ORDER BY created_at",
        )
        .bind(now_ms())
        .fetch_all(self.pool())
        .await?)
    }

    /// Hands the devices of `old_id` to the verified `new_id`, which becomes
    /// active; `old_id` retires at `retire_after`.
    pub async fn complete_rotation(
        &self,
        new_id: &str,
        old_id: &str,
        retire_after: i64,
        audit_record: &AuditRecord<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        let promoted = sqlx::query(
            "UPDATE storage_accounts SET state = 'active', replaces = NULL, rotated_at = ? \
             WHERE id = ? AND state = 'pending'",
        )
        .bind(now_ms())
        .bind(new_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if promoted == 0 {
            return Ok(false);
        }
        sqlx::query("UPDATE devices SET storage_account_id = ? WHERE storage_account_id = ?")
            .bind(new_id)
            .bind(old_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE storage_accounts SET state = 'retiring', retire_after = ? WHERE id = ?",
        )
        .bind(retire_after)
        .bind(old_id)
        .execute(&mut *tx)
        .await?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Removes a retired account that no device uses any more.
    pub async fn remove_retired_account(&self, id: &str) -> Result<bool, StoreError> {
        Ok(sqlx::query(
            "DELETE FROM storage_accounts WHERE id = ? AND state = 'retiring' \
             AND NOT EXISTS (SELECT 1 FROM devices WHERE storage_account_id = ?)",
        )
        .bind(id)
        .bind(id)
        .execute(self.pool())
        .await?
        .rows_affected()
            > 0)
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

    pub async fn storage_accounts(&self, vault_id: &str) -> Result<Vec<AccountTarget>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, username, password_enc, state, replaces, retire_after \
             FROM storage_accounts \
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
