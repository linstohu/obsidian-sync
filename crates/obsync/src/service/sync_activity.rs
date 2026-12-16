//! Sync-plane activity: device presence and aggregated audit events.
//! See `docs/04-sync-plane.md` §10 and `docs/07-data-model.md` §4.
//!
//! Requests only touch memory; a background task writes batches. The first
//! successful authentication of a device is written immediately.

use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::sync::watch;

use super::device_auth::AuthFailure;
use crate::{
    domain::{device, time::now_ms},
    store::{ActorKind, AuditRecord, DeviceSeen, Store},
};

/// How often presence and aggregated audit events are written.
pub const FLUSH_INTERVAL: Duration = Duration::from_secs(30);
const MAX_USER_AGENT: usize = 200;

#[derive(Default)]
struct Pending {
    /// `(login if well-formed, ip, reason) → count`
    auth_failures: HashMap<(Option<String>, IpAddr, AuthFailure), u64>,
    /// `(device id, route category) → count`
    forbidden: HashMap<(String, &'static str), u64>,
    seen: HashMap<String, DeviceSeen>,
    first_seen_recorded: HashSet<String>,
}

pub struct SyncActivity {
    store: Store,
    pending: Mutex<Pending>,
    /// Failed authentications since start, for the metrics.
    auth_failures: std::sync::atomic::AtomicU64,
}

impl std::fmt::Debug for SyncActivity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncActivity").finish_non_exhaustive()
    }
}

impl SyncActivity {
    pub fn new(store: Store) -> Arc<Self> {
        Arc::new(Self {
            store,
            pending: Mutex::new(Pending::default()),
            auth_failures: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// Failed authentications since start, including attempts refused
    /// during a lockout.
    pub fn auth_failures(&self) -> u64 {
        self.auth_failures
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts a failed authentication. `login` is kept only if it is a
    /// syntactically valid login, so arbitrary input never reaches the log.
    pub fn auth_failed(&self, login: Option<&str>, ip: IpAddr, failure: AuthFailure) {
        self.auth_failures
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let login = login
            .filter(|login| device::validate_login(login).is_ok())
            .map(str::to_owned);
        *self
            .pending()
            .auth_failures
            .entry((login, ip, failure))
            .or_default() += 1;
    }

    /// Counts a request refused by the request-scope policy.
    pub fn forbidden(&self, device_id: &str, category: &'static str) {
        *self
            .pending()
            .forbidden
            .entry((device_id.to_owned(), category))
            .or_default() += 1;
    }

    /// Records activity of an authenticated device.
    pub fn seen(
        self: &Arc<Self>,
        device_id: &str,
        first_seen: bool,
        ip: IpAddr,
        user_agent: Option<&str>,
    ) {
        let seen = DeviceSeen {
            device_id: device_id.to_owned(),
            at: now_ms(),
            ip: ip.to_string(),
            user_agent: user_agent.map(|ua| ua.chars().take(MAX_USER_AGENT).collect()),
        };
        let record_first = {
            let mut pending = self.pending();
            let record_first =
                first_seen && pending.first_seen_recorded.insert(device_id.to_owned());
            pending.seen.insert(device_id.to_owned(), seen.clone());
            record_first
        };
        if record_first {
            let this = Arc::clone(self);
            tokio::spawn(async move {
                let audit = AuditRecord {
                    actor_id: Some(&seen.device_id),
                    ip: Some(&seen.ip),
                    ..AuditRecord::new(ActorKind::Device, "device.first_seen")
                }
                .target("device", &seen.device_id);
                match this.store.mark_device_first_seen(&seen, &audit).await {
                    Ok(true) => tracing::info!(
                        device_id = seen.device_id,
                        "device connected for the first time"
                    ),
                    Ok(false) => {}
                    Err(error) => tracing::error!(%error, "failed to record first device activity"),
                }
            });
        }
    }

    /// Writes everything pending.
    pub async fn flush(&self) {
        let (auth_failures, forbidden, seen) = {
            let mut pending = self.pending();
            (
                std::mem::take(&mut pending.auth_failures),
                std::mem::take(&mut pending.forbidden),
                std::mem::take(&mut pending.seen),
            )
        };

        for ((login, ip, failure), count) in auth_failures {
            let ip = ip.to_string();
            let record = AuditRecord {
                ip: Some(&ip),
                detail: Some(serde_json::json!({
                    "login": login,
                    "reason": failure.as_str(),
                    "count": count,
                })),
                ..AuditRecord::new(ActorKind::Anonymous, "auth.device.failed")
            };
            if let Err(error) = self.store.append_audit(&record).await {
                tracing::error!(%error, "failed to write audit event");
            }
        }
        for ((device_id, category), count) in forbidden {
            let record = AuditRecord {
                actor_id: Some(&device_id),
                detail: Some(serde_json::json!({ "category": category, "count": count })),
                ..AuditRecord::new(ActorKind::Device, "sync.forbidden")
            };
            if let Err(error) = self.store.append_audit(&record).await {
                tracing::error!(%error, "failed to write audit event");
            }
        }
        if !seen.is_empty() {
            let batch: Vec<DeviceSeen> = seen.into_values().collect();
            if let Err(error) = self.store.record_devices_seen(&batch).await {
                tracing::error!(%error, "failed to record device activity");
            }
        }
    }

    /// Flushes periodically until `shutdown`, then once more.
    pub async fn run(self: Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let mut interval =
            tokio::time::interval_at(tokio::time::Instant::now() + FLUSH_INTERVAL, FLUSH_INTERVAL);
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                _ = interval.tick() => self.flush().await,
            }
        }
        self.flush().await;
    }
}
