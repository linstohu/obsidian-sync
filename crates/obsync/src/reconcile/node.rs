//! Node-level state: system databases and configuration.
//! See `docs/08-deployment-operations.md` §5.

use super::{ReconcileError, Reconciler};

/// Oldest supported CouchDB version (major, minor).
pub const MIN_COUCHDB_VERSION: (u64, u64) = (3, 3);

/// `(section, key, value)` kept on the node.
pub const NODE_CONFIG: &[(&str, &str, &str)] = &[
    // Refuse anonymous access.
    ("chttpd", "require_valid_user", "true"),
    ("chttpd_auth", "require_valid_user", "true"),
    // ...except the unauthenticated liveness endpoint used by health checks.
    ("chttpd", "require_valid_user_except_for_up", "true"),
    // CORS is handled by the gateway.
    ("chttpd", "enable_cors", "false"),
    // Values recommended by Self-hosted LiveSync.
    ("chttpd", "max_http_request_size", "4294967296"),
    ("couchdb", "max_document_size", "50000000"),
];

const SYSTEM_DATABASES: &[&str] = &["_users", "_replicator"];

/// Whether `version` (e.g. `3.5.3`) is at least [`MIN_COUCHDB_VERSION`].
pub fn version_supported(version: &str) -> bool {
    let mut parts = version.split('.').map(|part| part.parse::<u64>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= MIN_COUCHDB_VERSION,
        _ => false,
    }
}

impl Reconciler {
    /// Ensures system databases exist and node configuration holds the
    /// required values. Returns a description of each change made.
    pub async fn reconcile_node(&self) -> Result<Vec<String>, ReconcileError> {
        let mut changes = Vec::new();
        for db in SYSTEM_DATABASES {
            if self.couch.ensure_db(db).await? {
                changes.push(format!("created system database {db}"));
            }
        }
        for (section, key, value) in NODE_CONFIG {
            let current = self.couch.config(section, key).await?;
            if current.as_deref() != Some(value) {
                self.couch.set_config(section, key, value).await?;
                changes.push(format!("set {section}/{key} = {value}"));
            }
        }
        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(version_supported("3.5.3"));
        assert!(version_supported("3.3.0"));
        assert!(version_supported("4.0.0"));
        assert!(!version_supported("3.2.2"));
        assert!(!version_supported("2.3.1"));
        assert!(!version_supported("garbage"));
    }
}
