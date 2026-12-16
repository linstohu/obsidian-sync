//! Vaults and their storage accounts.

use super::{AuditRecord, Store, StoreError, audit, conflict_or};
use crate::domain::{time::now_ms, vault::VaultState};

#[derive(Debug, Clone)]
pub struct NewVault<'a> {
    pub id: &'a str,
    pub user_id: &'a str,
    pub name: &'a str,
    pub couch_db: &'a str,
}

#[derive(Debug, Clone)]
pub struct NewStorageAccount<'a> {
    pub id: &'a str,
    pub username: &'a str,
    /// Password sealed with the master key, bound to `storage_account:<id>`.
    pub password_enc: &'a [u8],
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct VaultRow {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub couch_db: String,
    pub state: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, utoipa::ToSchema)]
pub struct VaultSummary {
    pub id: String,
    pub user_id: String,
    pub user_name: String,
    pub name: String,
    pub couch_db: String,
    pub state: String,
    pub last_error: Option<String>,
    pub last_reconciled_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub devices: i64,
}

/// `SELECT … FROM vaults v JOIN users u` for [`VaultSummary`], followed by
/// `$tail`.
macro_rules! vault_summary {
    ($tail:literal) => {
        concat!(
            "SELECT v.id, v.user_id, u.name AS user_name, v.name, v.couch_db, v.state, \
             v.last_error, v.last_reconciled_at, v.created_at, v.updated_at, \
             (SELECT COUNT(*) FROM devices d WHERE d.vault_id = v.id) AS devices \
             FROM vaults v JOIN users u ON u.id = v.user_id ",
            $tail
        )
    };
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StorageAccountRow {
    pub id: String,
    pub vault_id: String,
    pub username: String,
    pub password_enc: Vec<u8>,
}

/// A storage account as the admin plane shows it; never the password.
#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, utoipa::ToSchema)]
pub struct StorageAccountView {
    pub id: String,
    pub username: String,
    /// `active`, `pending` (rotation underway) or `retiring` (replaced;
    /// removed after `retire_after`).
    pub state: String,
    pub created_at: i64,
    /// When this account took over from the one it replaced.
    pub rotated_at: Option<i64>,
    pub replaces: Option<String>,
    pub retire_after: Option<i64>,
    pub devices: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotationRequest {
    Requested,
    NotFound,
    /// The account is not active, or a replacement is already pending.
    InProgress,
}

impl Store {
    /// Inserts a vault in the `provisioning` state together with its first
    /// storage account; the reconciler creates the CouchDB side.
    pub async fn insert_vault(
        &self,
        vault: &NewVault<'_>,
        account: &NewStorageAccount<'_>,
        audit_record: &AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let now = now_ms();
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "INSERT INTO vaults (id, user_id, name, couch_db, state, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(vault.id)
        .bind(vault.user_id)
        .bind(vault.name)
        .bind(vault.couch_db)
        .bind(VaultState::Provisioning.as_str())
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| conflict_or(error, || format!("vault `{}`", vault.name)))?;
        sqlx::query(
            "INSERT INTO storage_accounts (id, vault_id, username, password_enc, created_at) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(account.id)
        .bind(vault.id)
        .bind(account.username)
        .bind(account.password_enc)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            conflict_or(error, || format!("storage account `{}`", account.username))
        })?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn find_vault(
        &self,
        user_id: &str,
        name: &str,
    ) -> Result<Option<VaultRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, user_id, name, couch_db, state, created_at \
             FROM vaults WHERE user_id = ? AND name = ?",
        )
        .bind(user_id)
        .bind(name)
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn list_vaults(&self) -> Result<Vec<VaultSummary>, StoreError> {
        Ok(sqlx::query_as(vault_summary!("ORDER BY u.name, v.name"))
            .fetch_all(self.pool())
            .await?)
    }

    /// Vaults in creation order after `after`, optionally of one user.
    pub async fn vaults_page(
        &self,
        user_id: Option<&str>,
        after: Option<&str>,
        limit: i64,
    ) -> Result<Vec<VaultSummary>, StoreError> {
        Ok(sqlx::query_as(vault_summary!(
            "WHERE (? IS NULL OR v.user_id = ?) AND (? IS NULL OR v.id > ?) \
             ORDER BY v.id LIMIT ?"
        ))
        .bind(user_id)
        .bind(user_id)
        .bind(after)
        .bind(after)
        .bind(limit)
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn vault(&self, id: &str) -> Result<Option<VaultSummary>, StoreError> {
        Ok(sqlx::query_as(vault_summary!("WHERE v.id = ?"))
            .bind(id)
            .fetch_optional(self.pool())
            .await?)
    }

    pub async fn find_vault_by_id(&self, id: &str) -> Result<Option<VaultRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, user_id, name, couch_db, state, created_at FROM vaults WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await?)
    }

    /// Renames a vault; returns `false` when it does not exist.
    pub async fn rename_vault(
        &self,
        id: &str,
        name: &str,
        audit_record: &AuditRecord<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        let updated = sqlx::query("UPDATE vaults SET name = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(now_ms())
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|error| conflict_or(error, || format!("vault `{name}`")))?
            .rows_affected()
            == 1;
        if updated {
            audit::append(&mut tx, audit_record).await?;
            tx.commit().await?;
        }
        Ok(updated)
    }

    /// Moves a vault from one of `from` to `to`, with an audit event.
    /// Returns `false`, without writing the event, when the vault is in
    /// none of the `from` states.
    pub async fn transition_vault(
        &self,
        id: &str,
        from: &[VaultState],
        to: VaultState,
        audit_record: &AuditRecord<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        let state: Option<String> = sqlx::query_scalar("SELECT state FROM vaults WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        let allowed = state
            .as_deref()
            .and_then(VaultState::parse)
            .is_some_and(|state| from.contains(&state));
        if !allowed {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE vaults SET state = ?, updated_at = ?, retry_count = 0, last_error = NULL \
             WHERE id = ?",
        )
        .bind(to.as_str())
        .bind(now_ms())
        .bind(id)
        .execute(&mut *tx)
        .await?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// A vault's storage accounts for the admin plane, oldest first.
    pub async fn storage_account_views(
        &self,
        vault_id: &str,
    ) -> Result<Vec<StorageAccountView>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT s.id, s.username, s.state, s.created_at, s.rotated_at, s.replaces, \
             s.retire_after, \
             (SELECT COUNT(*) FROM devices d WHERE d.storage_account_id = s.id) AS devices \
             FROM storage_accounts s WHERE s.vault_id = ? ORDER BY s.created_at, s.id",
        )
        .bind(vault_id)
        .fetch_all(self.pool())
        .await?)
    }

    /// Records the replacement of `old_id` by `account` (`pending`); the
    /// reconciler finishes it (docs/05 §7.2).
    pub async fn request_rotation(
        &self,
        vault_id: &str,
        old_id: &str,
        account: &NewStorageAccount<'_>,
        audit_record: &AuditRecord<'_>,
    ) -> Result<RotationRequest, StoreError> {
        let mut tx = self.pool().begin().await?;
        let state: Option<String> =
            sqlx::query_scalar("SELECT state FROM storage_accounts WHERE id = ? AND vault_id = ?")
                .bind(old_id)
                .bind(vault_id)
                .fetch_optional(&mut *tx)
                .await?;
        match state.as_deref() {
            None => return Ok(RotationRequest::NotFound),
            Some("active") => {}
            Some(_) => return Ok(RotationRequest::InProgress),
        }
        let underway: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM storage_accounts WHERE replaces = ? AND state = 'pending'",
        )
        .bind(old_id)
        .fetch_one(&mut *tx)
        .await?;
        if underway > 0 {
            return Ok(RotationRequest::InProgress);
        }
        sqlx::query(
            "INSERT INTO storage_accounts \
             (id, vault_id, username, password_enc, created_at, state, replaces) \
             VALUES (?, ?, ?, ?, ?, 'pending', ?)",
        )
        .bind(account.id)
        .bind(vault_id)
        .bind(account.username)
        .bind(account.password_enc)
        .bind(now_ms())
        .bind(old_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            conflict_or(error, || format!("storage account `{}`", account.username))
        })?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(RotationRequest::Requested)
    }

    /// The vault's oldest storage account, used by default for new devices.
    pub async fn default_storage_account(
        &self,
        vault_id: &str,
    ) -> Result<Option<StorageAccountRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, vault_id, username, password_enc FROM storage_accounts \
             WHERE vault_id = ? AND state = 'active' ORDER BY created_at, id LIMIT 1",
        )
        .bind(vault_id)
        .fetch_optional(self.pool())
        .await?)
    }

    /// Moves a `ready` vault to `resetting`; the reconciler then deletes and
    /// recreates its database. Returns `false`, without writing `audit`,
    /// when the vault is not `ready`.
    pub async fn request_vault_reset(
        &self,
        vault_id: &str,
        audit: &AuditRecord<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        let moved = sqlx::query(
            "UPDATE vaults SET state = ?, updated_at = ?, retry_count = 0, last_error = NULL \
             WHERE id = ? AND state = ?",
        )
        .bind(VaultState::Resetting.as_str())
        .bind(now_ms())
        .bind(vault_id)
        .bind(VaultState::Ready.as_str())
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if moved {
            audit::append(&mut tx, audit).await?;
            tx.commit().await?;
        }
        Ok(moved)
    }
}
