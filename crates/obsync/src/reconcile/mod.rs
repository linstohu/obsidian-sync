//! The reconciler: converges CouchDB (actual state) towards the control
//! store (desired state). See `docs/02-architecture.md` §3.
//!
//! Every step is idempotent, so a failure simply leaves the vault where it
//! is and the next attempt starts again from a fresh comparison.

#[cfg(test)]
mod live_tests;
mod node;
mod runner;
mod vault;

pub use node::{MIN_COUCHDB_VERSION, NODE_CONFIG, version_supported};
pub use runner::{Handle, Runner};
pub use vault::{Outcome, Repair};

use std::sync::Arc;

use crate::{
    couch::{CouchAdmin, CouchError, Probe},
    crypto::{MasterKey, MasterKeyError},
    store::{Store, StoreError},
};

#[derive(Debug, thiserror::Error)]
pub enum ReconcileError {
    #[error(transparent)]
    Couch(#[from] CouchError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("storage account password cannot be decrypted: {0}")]
    MasterKey(#[from] MasterKeyError),
    #[error("vault has no storage account")]
    NoStorageAccount,
    #[error("vault state `{0}` is unknown")]
    UnknownState(String),
    #[error("storage account {account} still cannot access the database after repair ({probe:?})")]
    AccessNotRestored { account: String, probe: Probe },
}

impl ReconcileError {
    /// Whether CouchDB could not be reached at all.
    pub fn is_unreachable(&self) -> bool {
        matches!(self, Self::Couch(CouchError::Unreachable { .. }))
    }
}

/// Performs reconciliation steps. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Reconciler {
    store: Store,
    couch: CouchAdmin,
    master_key: Arc<MasterKey>,
}

impl Reconciler {
    pub fn new(store: Store, couch: CouchAdmin, master_key: Arc<MasterKey>) -> Self {
        Self {
            store,
            couch,
            master_key,
        }
    }
}
