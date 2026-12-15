//! Application services: the use cases shared by the CLI and the admin API.
//! They combine domain rules, crypto and the store, and write audit events.
//! See `docs/02-architecture.md` §5.

pub mod admin_auth;
pub mod admins;
pub mod device_auth;
pub mod devices;
pub mod sync_activity;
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

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
