//! When reconciliation runs. See `docs/02-architecture.md` §3.6.
//!
//! - On demand: [`Handle::trigger`] after a write or an upstream 401/403.
//! - Pending scan every few seconds: picks up vaults waiting for work,
//!   including those created by `obsync` commands in another process.
//! - Full pass every five minutes: node configuration and every vault, to
//!   repair drift.
//!
//! Vaults are reconciled one at a time, so a vault is never reconciled
//! concurrently with itself. Failures back off exponentially per vault.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::{mpsc, watch};

use super::{Outcome, ReconcileError, Reconciler};
use crate::{
    observe::metrics::Metrics,
    store::{NewAlert, Severity},
};

const PENDING_SCAN: Duration = Duration::from_secs(2);
const FULL_PASS: Duration = Duration::from_secs(5 * 60);
const BACKOFF_BASE: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(5 * 60);
/// Consecutive failures before a `reconcile_failed` alert.
const ALERT_AFTER_FAILURES: i64 = 3;
/// Consecutive unreachable results before a `couchdb_unavailable` alert.
const UNAVAILABLE_AFTER: u32 = 3;
const COUCHDB_UNAVAILABLE: &str = "couchdb_unavailable";

#[derive(Debug)]
enum Request {
    Vault(String),
    Full,
}

/// Requests reconciliation from anywhere in the process.
#[derive(Debug, Clone)]
pub struct Handle {
    tx: mpsc::UnboundedSender<Request>,
}

impl Handle {
    /// Reconciles one vault now, ignoring its backoff.
    pub fn trigger(&self, vault_id: &str) {
        // Only fails after shutdown, when there is nothing left to do.
        let _ = self.tx.send(Request::Vault(vault_id.to_owned()));
    }

    /// Runs a full pass now: node configuration and every vault, ignoring
    /// backoff.
    pub fn full_pass(&self) {
        let _ = self.tx.send(Request::Full);
    }
}

pub struct Runner {
    reconciler: Reconciler,
    rx: mpsc::UnboundedReceiver<Request>,
    backoff: HashMap<String, Instant>,
    unreachable_streak: u32,
    metrics: Option<Arc<Metrics>>,
}

impl Runner {
    pub fn new(reconciler: Reconciler) -> (Self, Handle) {
        let (tx, rx) = mpsc::unbounded_channel();
        let runner = Self {
            reconciler,
            rx,
            backoff: HashMap::new(),
            unreachable_streak: 0,
            metrics: None,
        };
        (runner, Handle { tx })
    }

    /// Counts each vault reconciliation in `metrics`.
    #[must_use]
    pub fn with_metrics(mut self, metrics: Arc<Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }

    /// Node configuration and every vault, ignoring backoff. Run once at
    /// startup before the listeners open.
    pub async fn full_pass(&mut self) {
        self.reconcile_node().await;
        let vaults = match self.reconciler.store.all_vaults().await {
            Ok(vaults) => vaults,
            Err(error) => {
                tracing::error!(%error, "failed to list vaults for reconciliation");
                return;
            }
        };
        for vault in vaults {
            self.reconcile(&vault.id).await;
        }
    }

    /// Runs until `shutdown` turns `true` or its sender is dropped.
    pub async fn run(mut self, mut shutdown: watch::Receiver<bool>) {
        let start = tokio::time::Instant::now();
        let mut pending = tokio::time::interval_at(start + PENDING_SCAN, PENDING_SCAN);
        let mut full = tokio::time::interval_at(start + FULL_PASS, FULL_PASS);
        for timer in [&mut pending, &mut full] {
            timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        }
        loop {
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                Some(request) = self.rx.recv() => match request {
                    Request::Vault(vault_id) => {
                        self.backoff.remove(&vault_id);
                        self.reconcile(&vault_id).await;
                    }
                    Request::Full => {
                        self.backoff.clear();
                        self.full_pass().await;
                    }
                },
                _ = pending.tick() => self.pending_pass().await,
                _ = full.tick() => self.periodic_full_pass().await,
            }
        }
        tracing::debug!("reconciler stopped");
    }

    fn due(&self, vault_id: &str) -> bool {
        self.backoff
            .get(vault_id)
            .is_none_or(|next| Instant::now() >= *next)
    }

    async fn pending_pass(&mut self) {
        let mut ids: Vec<String> = match self.reconciler.store.pending_vaults().await {
            Ok(vaults) => vaults.into_iter().map(|v| v.id).collect(),
            Err(error) => {
                tracing::error!(%error, "failed to list pending vaults");
                return;
            }
        };
        // Failed vaults in any state are retried once their backoff expires.
        ids.extend(
            self.backoff
                .keys()
                .filter(|id| !ids.contains(id))
                .cloned()
                .collect::<Vec<_>>(),
        );
        for id in ids {
            if self.due(&id) {
                self.reconcile(&id).await;
            }
        }
    }

    async fn periodic_full_pass(&mut self) {
        self.reconcile_node().await;
        let vaults = match self.reconciler.store.all_vaults().await {
            Ok(vaults) => vaults,
            Err(error) => {
                tracing::error!(%error, "failed to list vaults for reconciliation");
                return;
            }
        };
        for vault in vaults {
            if self.due(&vault.id) {
                self.reconcile(&vault.id).await;
            }
        }
    }

    async fn reconcile_node(&mut self) {
        match self.reconciler.reconcile_node().await {
            Ok(changes) => {
                self.couch_reachable().await;
                for change in changes {
                    tracing::info!(change, "CouchDB node configuration repaired");
                }
            }
            Err(error) => {
                if error.is_unreachable() {
                    self.couch_unreachable(&error).await;
                }
                tracing::error!(%error, "failed to reconcile CouchDB node configuration");
            }
        }
    }

    async fn reconcile(&mut self, vault_id: &str) {
        let result = self.reconciler.reconcile_vault(vault_id).await;
        if let Some(metrics) = &self.metrics {
            metrics.reconcile_run(result.is_ok());
        }
        match result {
            Ok(outcome) => {
                self.couch_reachable().await;
                self.succeeded(vault_id, outcome).await;
            }
            Err(error) => {
                if error.is_unreachable() {
                    self.couch_unreachable(&error).await;
                }
                self.failed(vault_id, &error).await;
            }
        }
    }

    async fn succeeded(&mut self, vault_id: &str, outcome: Outcome) {
        self.backoff.remove(vault_id);
        let store = &self.reconciler.store;
        for key in [
            failure_alert_key(vault_id),
            format!("upstream_auth_rejected:{vault_id}"),
        ] {
            if let Err(error) = store.resolve_alert(&key).await {
                tracing::error!(%error, "failed to resolve alert");
            }
        }
        match outcome {
            Outcome::Gone => {}
            Outcome::Removed => tracing::info!(vault_id, "vault deleted"),
            Outcome::Converged {
                transition,
                repairs,
            } => {
                let repairs: Vec<String> = repairs.iter().map(ToString::to_string).collect();
                match transition {
                    Some((from, to)) => tracing::info!(
                        vault_id,
                        from = from.as_str(),
                        to = to.as_str(),
                        ?repairs,
                        "vault reconciled",
                    ),
                    // Repairs on a settled vault mean something drifted.
                    None if !repairs.is_empty() => {
                        tracing::warn!(vault_id, ?repairs, "vault drift repaired");
                    }
                    None => tracing::debug!(vault_id, "vault in sync"),
                }
            }
        }
    }

    async fn failed(&mut self, vault_id: &str, error: &ReconcileError) {
        let store = &self.reconciler.store;
        let message = error.to_string();
        let failures = match store.reconcile_failed(vault_id, &message).await {
            Ok(failures) => failures,
            Err(store_error) => {
                tracing::error!(error = %store_error, "failed to record reconciliation failure");
                1
            }
        };
        let delay = backoff_delay(failures);
        self.backoff
            .insert(vault_id.to_owned(), Instant::now() + delay);
        tracing::warn!(
            vault_id,
            failures,
            retry_in_secs = delay.as_secs(),
            error = %message,
            "vault reconciliation failed",
        );
        if failures >= ALERT_AFTER_FAILURES {
            let key = failure_alert_key(vault_id);
            let alert = NewAlert {
                kind: "reconcile_failed",
                severity: Severity::Warning,
                target: Some(("vault", vault_id)),
                dedupe_key: &key,
                message: &message,
            };
            if let Err(error) = store.raise_alert(&alert).await {
                tracing::error!(%error, "failed to raise alert");
            }
        }
    }

    async fn couch_unreachable(&mut self, error: &ReconcileError) {
        self.unreachable_streak = self.unreachable_streak.saturating_add(1);
        if self.unreachable_streak == UNAVAILABLE_AFTER {
            let message = error.to_string();
            let alert = NewAlert {
                kind: COUCHDB_UNAVAILABLE,
                severity: Severity::Critical,
                target: None,
                dedupe_key: COUCHDB_UNAVAILABLE,
                message: &message,
            };
            if let Err(error) = self.reconciler.store.raise_alert(&alert).await {
                tracing::error!(%error, "failed to raise alert");
            }
        }
    }

    async fn couch_reachable(&mut self) {
        if self.unreachable_streak >= UNAVAILABLE_AFTER {
            tracing::info!("CouchDB reachable again");
            if let Err(error) = self
                .reconciler
                .store
                .resolve_alert(COUCHDB_UNAVAILABLE)
                .await
            {
                tracing::error!(%error, "failed to resolve alert");
            }
        }
        self.unreachable_streak = 0;
    }
}

fn failure_alert_key(vault_id: &str) -> String {
    format!("reconcile_failed:{vault_id}")
}

/// 5 s, 10 s, 20 s, … capped at 5 minutes.
fn backoff_delay(failures: i64) -> Duration {
    let exponent = u32::try_from(failures.saturating_sub(1).clamp(0, 16)).unwrap_or(16);
    BACKOFF_BASE
        .saturating_mul(2u32.saturating_pow(exponent))
        .min(BACKOFF_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff_delay(1), Duration::from_secs(5));
        assert_eq!(backoff_delay(2), Duration::from_secs(10));
        assert_eq!(backoff_delay(4), Duration::from_secs(40));
        assert_eq!(backoff_delay(7), Duration::from_secs(300));
        assert_eq!(backoff_delay(1000), Duration::from_secs(300));
        assert_eq!(backoff_delay(0), Duration::from_secs(5));
    }
}
