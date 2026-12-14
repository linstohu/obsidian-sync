//! Devices.

use super::{AuditRecord, Store, StoreError, audit, conflict_or};
use crate::{crypto::token::TokenDigest, domain::time::now_ms};

#[derive(Debug, Clone)]
pub struct NewDevice<'a> {
    pub id: &'a str,
    pub vault_id: &'a str,
    pub storage_account_id: &'a str,
    pub name: &'a str,
    pub platform: Option<&'a str>,
    pub login: &'a str,
    pub token_sha256: &'a TokenDigest,
    pub access: &'a str,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DeviceSummary {
    pub id: String,
    pub user_name: String,
    pub vault_name: String,
    pub name: String,
    pub platform: Option<String>,
    pub login: String,
    pub access: String,
    pub status: String,
    pub last_seen_at: Option<i64>,
    pub last_ip: Option<String>,
}

/// A device together with what its connection info needs.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DeviceConnectionRow {
    pub id: String,
    pub login: String,
    pub user_name: String,
    pub vault_name: String,
    pub couch_db: String,
    pub vault_state: String,
}

impl Store {
    pub async fn find_device_connection(
        &self,
        login: &str,
    ) -> Result<Option<DeviceConnectionRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT d.id, d.login, u.name AS user_name, v.name AS vault_name, v.couch_db, \
                    v.state AS vault_state \
             FROM devices d \
             JOIN vaults v ON v.id = d.vault_id \
             JOIN users u ON u.id = v.user_id \
             WHERE d.login = ?",
        )
        .bind(login)
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn login_exists(&self, login: &str) -> Result<bool, StoreError> {
        Ok(
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM devices WHERE login = ?")
                .bind(login)
                .fetch_one(self.pool())
                .await?
                > 0,
        )
    }

    pub async fn insert_device(
        &self,
        device: &NewDevice<'_>,
        audit_record: &AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let now = now_ms();
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "INSERT INTO devices \
             (id, vault_id, storage_account_id, name, platform, login, token_sha256, access, \
              status, created_at, token_rotated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'active', ?, ?)",
        )
        .bind(device.id)
        .bind(device.vault_id)
        .bind(device.storage_account_id)
        .bind(device.name)
        .bind(device.platform)
        .bind(device.login)
        .bind(device.token_sha256.as_slice())
        .bind(device.access)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| conflict_or(error, || format!("device login `{}`", device.login)))?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Replaces a device's token digest; the old token stops working at once.
    pub async fn update_device_token(
        &self,
        device_id: &str,
        token_sha256: &TokenDigest,
        audit_record: &AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("UPDATE devices SET token_sha256 = ?, token_rotated_at = ? WHERE id = ?")
            .bind(token_sha256.as_slice())
            .bind(now_ms())
            .bind(device_id)
            .execute(&mut *tx)
            .await?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn list_devices(&self) -> Result<Vec<DeviceSummary>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT d.id, u.name AS user_name, v.name AS vault_name, d.name, d.platform, \
                    d.login, d.access, d.status, d.last_seen_at, d.last_ip \
             FROM devices d \
             JOIN vaults v ON v.id = d.vault_id \
             JOIN users u ON u.id = v.user_id \
             ORDER BY u.name, v.name, d.login",
        )
        .fetch_all(self.pool())
        .await?)
    }
}
