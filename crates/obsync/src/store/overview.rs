//! Aggregates for the overview page and compact snapshots that the admin
//! event stream compares to detect changes.

use super::{Store, StoreError};

#[derive(Debug, Clone, Default, serde::Serialize, utoipa::ToSchema)]
pub struct VaultCounts {
    pub total: i64,
    pub provisioning: i64,
    pub ready: i64,
    pub disabled: i64,
    pub resetting: i64,
    pub deleting: i64,
    /// Vaults whose last reconciliation failed.
    pub failing: i64,
}

#[derive(Debug, Clone, Default, serde::Serialize, utoipa::ToSchema)]
pub struct DeviceCounts {
    pub total: i64,
    pub active: i64,
    pub disabled: i64,
    pub online: i64,
    /// Devices that never connected.
    pub never_seen: i64,
}

/// `(vault ID, state, last error)`.
pub type VaultSnapshot = (String, String, Option<String>);
/// `(device ID, first seen, last seen)`.
pub type DeviceSnapshot = (String, Option<i64>, Option<i64>);

impl Store {
    pub async fn vault_counts(&self) -> Result<VaultCounts, StoreError> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT state, COUNT(*), SUM(last_error IS NOT NULL) FROM vaults GROUP BY state",
        )
        .fetch_all(self.pool())
        .await?;
        let mut counts = VaultCounts::default();
        for (state, count, failing) in rows {
            counts.total += count;
            counts.failing += failing;
            match state.as_str() {
                "provisioning" => counts.provisioning = count,
                "ready" => counts.ready = count,
                "disabled" => counts.disabled = count,
                "resetting" => counts.resetting = count,
                "deleting" => counts.deleting = count,
                _ => {}
            }
        }
        Ok(counts)
    }

    /// Device counts; "online" means seen at or after `online_since`.
    pub async fn device_counts(&self, online_since: i64) -> Result<DeviceCounts, StoreError> {
        let (total, active, online, never_seen): (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), COALESCE(SUM(status = 'active'), 0), \
             COALESCE(SUM(COALESCE(last_seen_at, 0) >= ?), 0), \
             COALESCE(SUM(first_seen_at IS NULL), 0) FROM devices",
        )
        .bind(online_since)
        .fetch_one(self.pool())
        .await?;
        Ok(DeviceCounts {
            total,
            active,
            disabled: total - active,
            online,
            never_seen,
        })
    }

    pub async fn vault_snapshot(&self) -> Result<Vec<VaultSnapshot>, StoreError> {
        Ok(sqlx::query_as("SELECT id, state, last_error FROM vaults")
            .fetch_all(self.pool())
            .await?)
    }

    pub async fn device_snapshot(&self) -> Result<Vec<DeviceSnapshot>, StoreError> {
        Ok(
            sqlx::query_as("SELECT id, first_seen_at, last_seen_at FROM devices")
                .fetch_all(self.pool())
                .await?,
        )
    }
}
