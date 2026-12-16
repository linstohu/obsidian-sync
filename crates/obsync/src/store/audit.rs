//! Append-only audit log. See `docs/07-data-model.md` §4.

use sqlx::SqliteConnection;

use super::StoreError;
use crate::domain::time::now_ms;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorKind {
    Admin,
    Device,
    System,
    Cli,
    Anonymous,
}

impl ActorKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Device => "device",
            Self::System => "system",
            Self::Cli => "cli",
            Self::Anonymous => "anonymous",
        }
    }
}

/// One audit event. `detail` must never contain secrets.
#[derive(Debug, Clone)]
pub struct AuditRecord<'a> {
    pub actor_kind: ActorKind,
    pub actor_id: Option<&'a str>,
    pub action: &'a str,
    pub target_kind: Option<&'a str>,
    pub target_id: Option<&'a str>,
    pub ip: Option<&'a str>,
    pub request_id: Option<&'a str>,
    pub detail: Option<serde_json::Value>,
}

impl<'a> AuditRecord<'a> {
    /// A record with only the actor and action set.
    pub fn new(actor_kind: ActorKind, action: &'a str) -> Self {
        Self {
            actor_kind,
            actor_id: None,
            action,
            target_kind: None,
            target_id: None,
            ip: None,
            request_id: None,
            detail: None,
        }
    }

    pub fn target(mut self, kind: &'a str, id: &'a str) -> Self {
        self.target_kind = Some(kind);
        self.target_id = Some(id);
        self
    }

    pub fn detail(mut self, detail: serde_json::Value) -> Self {
        self.detail = Some(detail);
        self
    }
}

impl super::Store {
    /// Appends a standalone audit event (not tied to another change).
    pub async fn append_audit(&self, record: &AuditRecord<'_>) -> Result<(), StoreError> {
        let mut conn = self.pool().acquire().await?;
        append(&mut conn, record).await
    }

    /// Deletes up to `limit` of the oldest audit events recorded before
    /// `before` (ms since the epoch); returns how many were deleted.
    pub async fn purge_audit_batch(&self, before: i64, limit: i64) -> Result<u64, StoreError> {
        let deleted = sqlx::query(
            "DELETE FROM audit_events WHERE id IN \
             (SELECT id FROM audit_events WHERE ts < ? ORDER BY ts LIMIT ?)",
        )
        .bind(before)
        .bind(limit)
        .execute(self.pool())
        .await?
        .rows_affected();
        Ok(deleted)
    }
}

/// Appends `record` using `conn`, so callers can include it in the same
/// transaction as the change it describes.
pub(super) async fn append(
    conn: &mut SqliteConnection,
    record: &AuditRecord<'_>,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO audit_events \
         (id, ts, actor_kind, actor_id, action, target_kind, target_id, ip, request_id, detail) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(uuid::Uuid::now_v7().to_string())
    .bind(now_ms())
    .bind(record.actor_kind.as_str())
    .bind(record.actor_id)
    .bind(record.action)
    .bind(record.target_kind)
    .bind(record.target_id)
    .bind(record.ip)
    .bind(record.request_id)
    .bind(record.detail.as_ref().map(ToString::to_string))
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, utoipa::ToSchema)]
pub struct AuditRow {
    pub id: String,
    pub ts: i64,
    pub actor_kind: String,
    pub actor_id: Option<String>,
    pub action: String,
    pub target_kind: Option<String>,
    pub target_id: Option<String>,
    pub ip: Option<String>,
    pub request_id: Option<String>,
    /// JSON text.
    pub detail: Option<String>,
}

/// Filters for [`super::Store::audit_page`]; `None` matches everything.
#[derive(Debug, Clone, Default)]
pub struct AuditFilter<'a> {
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub actor_kind: Option<&'a str>,
    pub actor_id: Option<&'a str>,
    pub target_kind: Option<&'a str>,
    pub target_id: Option<&'a str>,
    /// Exact action, or a prefix ending in `.` (e.g. `vault.`).
    pub action: Option<&'a str>,
}

impl super::Store {
    /// Audit events, newest first, before `before` (an event ID).
    pub async fn audit_page(
        &self,
        filter: &AuditFilter<'_>,
        before: Option<&str>,
        limit: i64,
    ) -> Result<Vec<AuditRow>, StoreError> {
        let action_prefix = filter
            .action
            .filter(|action| action.ends_with('.'))
            .map(|prefix| format!("{}%", prefix.replace('%', "").replace('_', "\\_")));
        let action_exact = filter.action.filter(|action| !action.ends_with('.'));
        Ok(sqlx::query_as(
            "SELECT id, ts, actor_kind, actor_id, action, target_kind, target_id, ip, \
             request_id, detail FROM audit_events \
             WHERE (? IS NULL OR ts >= ?) AND (? IS NULL OR ts < ?) \
               AND (? IS NULL OR actor_kind = ?) AND (? IS NULL OR actor_id = ?) \
               AND (? IS NULL OR target_kind = ?) AND (? IS NULL OR target_id = ?) \
               AND (? IS NULL OR action = ?) \
               AND (? IS NULL OR action LIKE ? ESCAPE '\\') \
               AND (? IS NULL OR id < ?) \
             ORDER BY id DESC LIMIT ?",
        )
        .bind(filter.from)
        .bind(filter.from)
        .bind(filter.to)
        .bind(filter.to)
        .bind(filter.actor_kind)
        .bind(filter.actor_kind)
        .bind(filter.actor_id)
        .bind(filter.actor_id)
        .bind(filter.target_kind)
        .bind(filter.target_kind)
        .bind(filter.target_id)
        .bind(filter.target_id)
        .bind(action_exact)
        .bind(action_exact)
        .bind(action_prefix.as_deref())
        .bind(action_prefix.as_deref())
        .bind(before)
        .bind(before)
        .bind(limit)
        .fetch_all(self.pool())
        .await?)
    }
}
