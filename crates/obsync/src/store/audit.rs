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
