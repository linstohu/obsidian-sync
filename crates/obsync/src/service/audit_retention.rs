//! Deletes audit events older than `storage.audit_retention`. See
//! `docs/07-data-model.md` §5.

use std::time::Duration;

use tokio::sync::watch;

use super::{Actor, ServiceError};
use crate::{domain::time::now_ms, store::Store};

/// Delay before the first purge after start.
const FIRST_PURGE: Duration = Duration::from_secs(60);
/// Interval between purges.
const PURGE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Events deleted per statement; the write lock is released in between.
const BATCH: i64 = 1000;

#[derive(Debug)]
pub struct AuditRetention {
    store: Store,
    retention_ms: i64,
}

impl AuditRetention {
    pub fn new(store: Store, retention: Duration) -> Self {
        Self {
            store,
            retention_ms: i64::try_from(retention.as_millis()).unwrap_or(i64::MAX),
        }
    }

    /// Deletes the events recorded before `now_ms - retention` and, if any
    /// were deleted, records `system.audit_purged`. Returns the count.
    pub async fn purge(&self, now_ms: i64) -> Result<u64, ServiceError> {
        let before = now_ms.saturating_sub(self.retention_ms);
        let mut deleted = 0;
        loop {
            let batch = self.store.purge_audit_batch(before, BATCH).await?;
            deleted += batch;
            if batch < u64::try_from(BATCH).unwrap_or(u64::MAX) {
                break;
            }
            // Let other writers in between batches.
            tokio::task::yield_now().await;
        }
        if deleted > 0 {
            tracing::info!(deleted, before, "purged audit events past retention");
            self.store
                .append_audit(
                    &Actor::System
                        .audit("system.audit_purged")
                        .detail(serde_json::json!({ "deleted": deleted, "before": before })),
                )
                .await?;
        }
        Ok(deleted)
    }

    /// Purges after [`FIRST_PURGE`], then every [`PURGE_INTERVAL`], until
    /// `shutdown` turns `true` or its sender is dropped.
    pub async fn run(self, mut shutdown: watch::Receiver<bool>) {
        let start = tokio::time::Instant::now() + FIRST_PURGE;
        let mut interval = tokio::time::interval_at(start, PURGE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                _ = interval.tick() => {
                    if let Err(error) = self.purge(now_ms()).await {
                        tracing::error!(%error, "failed to purge audit events");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_MS: i64 = 24 * 60 * 60 * 1000;

    async fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        (dir, store)
    }

    async fn insert(store: &Store, count: usize, ts: i64) {
        for _ in 0..count {
            sqlx::query(
                "INSERT INTO audit_events (id, ts, actor_kind, action) \
                 VALUES (?, ?, 'system', 'test.event')",
            )
            .bind(uuid::Uuid::now_v7().to_string())
            .bind(ts)
            .execute(store.pool())
            .await
            .unwrap();
        }
    }

    async fn count(store: &Store, action: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM audit_events WHERE action = ?")
            .bind(action)
            .fetch_one(store.pool())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn deletes_only_events_past_retention_in_batches() {
        let (_dir, store) = store().await;
        let now = 1_000 * DAY_MS;
        let retention = AuditRetention::new(store.clone(), Duration::from_secs(180 * 86_400));
        // More than two batches past retention, a few within it, and one
        // exactly at the cutoff (kept).
        insert(&store, 2_345, now - 200 * DAY_MS).await;
        insert(&store, 3, now - 10 * DAY_MS).await;
        insert(&store, 1, now - 180 * DAY_MS).await;

        assert_eq!(retention.purge(now).await.unwrap(), 2_345);
        assert_eq!(count(&store, "test.event").await, 4);
        assert_eq!(count(&store, "system.audit_purged").await, 1);
        let detail: String = sqlx::query_scalar(
            "SELECT detail FROM audit_events WHERE action = 'system.audit_purged'",
        )
        .fetch_one(store.pool())
        .await
        .unwrap();
        let detail: serde_json::Value = serde_json::from_str(&detail).unwrap();
        assert_eq!(detail["deleted"], 2_345);
        assert_eq!(detail["before"], now - 180 * DAY_MS);

        // Nothing left to delete: nothing is recorded.
        assert_eq!(retention.purge(now).await.unwrap(), 0);
        assert_eq!(count(&store, "system.audit_purged").await, 1);
    }
}
