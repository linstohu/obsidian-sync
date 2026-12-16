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

/// Why a request did not get a response from CouchDB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreachable {
    /// The host name in `couchdb.url` could not be resolved.
    NameResolution,
    /// The host answered, but nothing listens on the port.
    Refused,
    /// Connecting or waiting for the response took too long.
    Timeout,
    /// Anything else, e.g. a reset connection.
    Other,
}

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NameResolution => "name resolution failed",
            Self::Refused => "connection refused",
            Self::Timeout => "timed out",
            Self::Other => "connection failed",
        })
    }
}

/// Errors talking to CouchDB. Messages never contain credentials.
#[derive(Debug, thiserror::Error)]
pub enum CouchError {
    #[error("CouchDB is unreachable ({kind}): {detail}")]
    Unreachable { kind: Unreachable, detail: String },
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
            Self::Unreachable { .. } | Self::Conflict { .. } => true,
            Self::Status { status, .. } => *status >= 500,
            Self::AdminRejected | Self::InvalidResponse { .. } | Self::InvalidUrl(_) => false,
        }
    }
}
