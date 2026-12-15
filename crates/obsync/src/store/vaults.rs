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

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct VaultSummary {
    pub id: String,
    pub user_name: String,
    pub name: String,
    pub couch_db: String,
    pub state: String,
    pub last_error: Option<String>,
    pub devices: i64,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StorageAccountRow {
    pub id: String,
    pub vault_id: String,
    pub username: String,
    pub password_enc: Vec<u8>,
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
        Ok(sqlx::query_as(
            "SELECT v.id, u.name AS user_name, v.name, v.couch_db, v.state, v.last_error, \
                    (SELECT COUNT(*) FROM devices d WHERE d.vault_id = v.id) AS devices \
             FROM vaults v JOIN users u ON u.id = v.user_id \
             ORDER BY u.name, v.name",
        )
        .fetch_all(self.pool())
        .await?)
    }

    /// The vault's oldest storage account, used by default for new devices.
    pub async fn default_storage_account(
        &self,
        vault_id: &str,
    ) -> Result<Option<StorageAccountRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, vault_id, username, password_enc FROM storage_accounts \
             WHERE vault_id = ? ORDER BY created_at, id LIMIT 1",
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
