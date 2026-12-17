//! Warns once per plane when requests look like they come through a reverse
//! proxy that is not in that plane's `trusted_proxies`: every client then
//! appears as the proxy, which defeats `allowed_cidrs`, the per-address
//! failure budgets and the audit trail. See
//! `docs/08-deployment-operations.md` §3.2.

use std::{
    net::IpAddr,
    sync::atomic::{AtomicBool, Ordering},
};

use crate::{service::Actor, store::Store};

#[derive(Debug)]
pub struct ForwardingCheck {
    /// `sync` or `admin`, as in the configuration section name.
    plane: &'static str,
    store: Store,
    warned: AtomicBool,
}

impl ForwardingCheck {
    pub fn new(store: Store, plane: &'static str) -> Self {
        Self {
            plane,
            store,
            warned: AtomicBool::new(false),
        }
    }

    /// Records that `peer`, which is not a trusted proxy, forwarded a
    /// request: the first time only, as a warning and an audit event.
    pub fn untrusted_forwarder(&self, peer: IpAddr) {
        if self.warned.swap(true, Ordering::AcqRel) {
            return;
        }
        let message = warning(self.plane, peer);
        tracing::warn!("{message}");
        let store = self.store.clone();
        let plane = self.plane;
        tokio::spawn(async move {
            let record = Actor::System
                .audit("system.config_warning")
                .detail(serde_json::json!({
                    "message": message,
                    "plane": plane,
                    "peer": peer.to_string(),
                }));
            if let Err(error) = store.append_audit(&record).await {
                tracing::error!(%error, action = record.action, "failed to record audit event");
            }
        });
    }
}

fn warning(plane: &str, peer: IpAddr) -> String {
    format!(
        "requests from {peer} to the {plane} plane carry X-Forwarded-For, but {peer} is not in \
         {plane}.trusted_proxies, so client addresses are taken as {peer}; if it is your \
         reverse proxy, add it to {plane}.trusted_proxies (docs/08 §3.2)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn warns_and_audits_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let check = ForwardingCheck::new(store.clone(), "admin");
        let peer: IpAddr = "10.0.0.5".parse().unwrap();
        check.untrusted_forwarder(peer);
        check.untrusted_forwarder(peer);
        check.untrusted_forwarder("10.0.0.6".parse().unwrap());
        // The audit is written in the background; give extra calls time
        // to (wrongly) write too.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let rows = store
            .audit_page(&crate::store::AuditFilter::default(), None, 10)
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        let detail = rows[0].detail.as_deref().unwrap();
        assert!(detail.contains(r#""plane":"admin""#), "{detail}");
        assert!(detail.contains(r#""peer":"10.0.0.5""#), "{detail}");
        assert!(detail.contains("not in admin.trusted_proxies"), "{detail}");
    }
}
