//! Alerts: deduplicated, automatically resolved conditions.
//! See `docs/07-data-model.md` §3.

use super::{Store, StoreError};
use crate::domain::time::now_ms;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl Severity {
    fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }
}

/// An alert to raise. `dedupe_key` identifies the condition: raising it
/// again while open only bumps `count` and `last_at`.
#[derive(Debug, Clone)]
pub struct NewAlert<'a> {
    pub kind: &'a str,
    pub severity: Severity,
    pub target: Option<(&'a str, &'a str)>,
    pub dedupe_key: &'a str,
    /// English, no secrets.
    pub message: &'a str,
}

impl Store {
    /// Raises an alert; returns `true` when it was newly opened.
    pub async fn raise_alert(&self, alert: &NewAlert<'_>) -> Result<bool, StoreError> {
        let now = now_ms();
        let updated = sqlx::query(
            "UPDATE alerts SET last_at = ?, count = count + 1, message = ? \
             WHERE dedupe_key = ? AND resolved_at IS NULL",
        )
        .bind(now)
        .bind(alert.message)
        .bind(alert.dedupe_key)
        .execute(self.pool())
        .await?
        .rows_affected();
        if updated > 0 {
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO alerts (id, kind, severity, target_kind, target_id, dedupe_key, message, \
             first_at, last_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(uuid::Uuid::now_v7().to_string())
        .bind(alert.kind)
        .bind(alert.severity.as_str())
        .bind(alert.target.map(|(kind, _)| kind))
        .bind(alert.target.map(|(_, id)| id))
        .bind(alert.dedupe_key)
        .bind(alert.message)
        .bind(now)
        .bind(now)
        .execute(self.pool())
        .await?;
        Ok(true)
    }

    /// Resolves the open alert with `dedupe_key`; returns whether one was open.
    pub async fn resolve_alert(&self, dedupe_key: &str) -> Result<bool, StoreError> {
        Ok(sqlx::query(
            "UPDATE alerts SET resolved_at = ? WHERE dedupe_key = ? AND resolved_at IS NULL",
        )
        .bind(now_ms())
        .bind(dedupe_key)
        .execute(self.pool())
        .await?
        .rows_affected()
            > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn alerts_deduplicate_and_resolve() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let alert = NewAlert {
            kind: "reconcile_failed",
            severity: Severity::Warning,
            target: Some(("vault", "v1")),
            dedupe_key: "reconcile_failed:v1",
            message: "boom",
        };
        assert!(store.raise_alert(&alert).await.unwrap());
        assert!(!store.raise_alert(&alert).await.unwrap());
        let count: i64 = sqlx::query_scalar("SELECT count FROM alerts")
            .fetch_one(store.pool())
            .await
            .unwrap();
        assert_eq!(count, 2);
        assert!(store.resolve_alert("reconcile_failed:v1").await.unwrap());
        assert!(!store.resolve_alert("reconcile_failed:v1").await.unwrap());
        assert!(store.raise_alert(&alert).await.unwrap());
    }
}
