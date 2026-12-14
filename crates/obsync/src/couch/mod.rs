//! CouchDB clients: the streaming forward client (storage-account identity)
//! and the operations client (CouchDB admin identity, reconciler and admin
//! plane only). See `docs/02-architecture.md` §2.
//!
//! CouchDB is only reachable on the internal network, so plain HTTP is used.

mod admin;
pub mod forward;
mod transport;

pub use admin::{CouchAdmin, Probe, Security, SecurityGroup, UserDoc};
pub use transport::basic_auth;

/// Errors talking to CouchDB. Messages never contain credentials.
#[derive(Debug, thiserror::Error)]
pub enum CouchError {
    #[error("CouchDB is unreachable: {0}")]
    Unreachable(String),
    #[error("CouchDB rejected the obsync admin credentials")]
    AdminRejected,
    #[error("{method} {path}: document update conflict")]
    Conflict { method: String, path: String },
    #[error("{method} {path}: unexpected status {status}: {reason}")]
    Status {
        method: String,
        path: String,
        status: u16,
        reason: String,
    },
    #[error("{method} {path}: invalid response: {reason}")]
    InvalidResponse {
        method: String,
        path: String,
        reason: String,
    },
    #[error("invalid CouchDB URL: {0}")]
    InvalidUrl(String),
}

impl CouchError {
    /// Whether retrying later may succeed without anyone changing anything.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Unreachable(_) | Self::Conflict { .. } => true,
            Self::Status { status, .. } => *status >= 500,
            Self::AdminRejected | Self::InvalidResponse { .. } | Self::InvalidUrl(_) => false,
        }
    }
}
