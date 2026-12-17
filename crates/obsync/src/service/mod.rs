//! Application services: the use cases shared by the CLI and the admin API.
//! They combine domain rules, crypto and the store, and write audit events.
//! See `docs/02-architecture.md` §5.

pub mod admin_auth;
pub mod admins;
pub mod audit_retention;
pub mod backup;
pub mod backup_reminder;
pub mod device_auth;
pub mod devices;
pub mod events;
pub mod forwarding_check;
pub mod readiness;
pub mod sync_activity;
pub mod sync_auth_budget;
pub mod sync_breaker;
pub mod sync_limits;
pub mod users;
pub mod vaults;

use crate::{
    crypto::{MasterKeyError, PasswordError, random::RandomError},
    domain::{RuleError, admin::AdminRuleError},
    store::{ActorKind, AuditRecord, StoreError},
};

/// Who performs an operation, for the audit log.
#[derive(Debug, Clone, Copy)]
pub enum Actor<'a> {
    /// obsync itself (first-start provisioning, reconciler).
    System,
    /// A deployer using the command line on the host.
    Cli,
    /// An administrator using the admin plane.
    Admin {
        id: &'a str,
        ip: Option<&'a str>,
        request_id: Option<&'a str>,
    },
}

impl<'a> Actor<'a> {
    pub(crate) fn audit(self, action: &'a str) -> AuditRecord<'a> {
        match self {
            Self::System => AuditRecord::new(ActorKind::System, action),
            Self::Cli => AuditRecord::new(ActorKind::Cli, action),
            Self::Admin { id, ip, request_id } => {
                let mut record = AuditRecord::new(ActorKind::Admin, action);
                record.actor_id = Some(id);
                record.ip = ip;
                record.request_id = request_id;
                record
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Rule(#[from] RuleError),
    #[error(transparent)]
    AdminRule(#[from] AdminRuleError),
    #[error("{0} not found")]
    NotFound(String),
    #[error("{0}")]
    Ambiguous(String),
    /// The target exists but its current state does not allow the change.
    #[error("{0}")]
    Conflict(String),
    /// A rule refuses the change; `code` is stable for the console.
    #[error("{message}")]
    Refused { code: &'static str, message: String },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Password(#[from] PasswordError),
    #[error(transparent)]
    MasterKey(#[from] MasterKeyError),
    #[error(transparent)]
    Random(#[from] RandomError),
    /// A process-internal resource failed (e.g. a blocking task panicked).
    #[error("{0} is unavailable")]
    Unavailable(&'static str),
}

/// Default and largest page size of list endpoints.
pub const DEFAULT_PAGE_SIZE: i64 = 50;
pub const MAX_PAGE_SIZE: i64 = 200;

/// One page of a list in creation order; `next_cursor` continues it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

/// Page size to request from the store: one more than shown, to learn
/// whether another page exists.
pub fn fetch_size(limit: Option<i64>) -> i64 {
    limit.unwrap_or(DEFAULT_PAGE_SIZE).clamp(1, MAX_PAGE_SIZE) + 1
}

impl<T> Page<T> {
    /// Builds a page from rows fetched with [`fetch_size`].
    pub fn from_rows(mut rows: Vec<T>, fetched: i64, id: impl Fn(&T) -> &str) -> Self {
        let shown = usize::try_from(fetched - 1).unwrap_or(0);
        let next_cursor = (rows.len() > shown).then(|| {
            rows.truncate(shown);
            rows.last().map(|row| id(row).to_owned())
        });
        Self {
            items: rows,
            next_cursor: next_cursor.flatten(),
        }
    }

    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            next_cursor: self.next_cursor,
        }
    }
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
