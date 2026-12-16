//! The sync plane's circuit breaker around CouchDB, with its alert. See
//! `docs/04-sync-plane.md` §8 and [`crate::policy::breaker`].

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{
    config::BreakerConfig,
    domain::time::now_ms,
    policy::breaker::{Admission, Breaker, Outcome, State, Transition},
    store::{NewAlert, Severity, Store},
};

const ALERT: &str = "breaker_open";

/// The breaker as the admin plane shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct BreakerView {
    /// `closed`, `open` or `half_open`.
    pub state: &'static str,
    /// While open: when the next probe is allowed, in ms since the epoch.
    pub until: Option<i64>,
    /// Openings in a row without a successful probe.
    pub level: u32,
}

#[derive(Debug)]
pub struct SyncBreaker {
    store: Store,
    breaker: Mutex<Breaker>,
}

/// Permission for one request to reach CouchDB. Report its outcome with
/// [`Ticket::record`]; a ticket dropped without one says nothing about
/// CouchDB.
#[derive(Debug)]
pub struct Ticket {
    owner: Arc<SyncBreaker>,
    probe: bool,
    recorded: bool,
}

impl SyncBreaker {
    pub fn new(store: Store, config: &BreakerConfig) -> Arc<Self> {
        Arc::new(Self {
            store,
            breaker: Mutex::new(Breaker::new(config)),
        })
    }

    fn breaker(&self) -> MutexGuard<'_, Breaker> {
        // Counters only; a panic cannot leave them meaningfully broken.
        self.breaker.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A ticket, or how long to wait while the breaker is open.
    pub fn admit(self: &Arc<Self>) -> Result<Ticket, Duration> {
        let probe = match self.breaker().admit(Instant::now()) {
            Admission::Allow => false,
            Admission::Probe => true,
            Admission::Refuse { retry_after } => return Err(retry_after),
        };
        Ok(Ticket {
            owner: Arc::clone(self),
            probe,
            recorded: false,
        })
    }

    pub fn view(&self) -> BreakerView {
        let now = Instant::now();
        let wall = now_ms();
        let breaker = self.breaker();
        let (state, until) = match breaker.state() {
            State::Closed => ("closed", None),
            State::Open { until } => (
                "open",
                Some(
                    wall + i64::try_from(until.saturating_duration_since(now).as_millis())
                        .unwrap_or(i64::MAX),
                ),
            ),
            State::HalfOpen { .. } => ("half_open", None),
        };
        BreakerView {
            state,
            until,
            level: breaker.level(),
        }
    }

    async fn transitioned(&self, transition: Transition) {
        let result = match transition {
            Transition::Opened { until, level } => {
                let seconds = until.saturating_duration_since(Instant::now()).as_secs();
                tracing::warn!(
                    seconds,
                    level,
                    "CouchDB keeps failing; sync requests are paused"
                );
                self.store
                    .raise_alert(&NewAlert {
                        kind: ALERT,
                        severity: Severity::Warning,
                        target: None,
                        dedupe_key: ALERT,
                        message: "CouchDB keeps failing; sync requests are paused and retried \
                                  automatically.",
                    })
                    .await
                    .map(drop)
            }
            Transition::Closed => {
                tracing::info!("CouchDB answers again; sync requests resume");
                self.store.resolve_alert(ALERT).await.map(drop)
            }
        };
        if let Err(error) = result {
            tracing::error!(%error, "failed to record a breaker change");
        }
    }
}

impl Ticket {
    pub async fn record(mut self, outcome: Outcome) {
        self.recorded = true;
        let transition = self
            .owner
            .breaker()
            .record(Instant::now(), outcome, self.probe);
        if let Some(transition) = transition {
            self.owner.transitioned(transition).await;
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if self.probe && !self.recorded {
            self.owner.breaker().probe_inconclusive();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn setup() -> (tempfile::TempDir, Store, Arc<SyncBreaker>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let breaker = SyncBreaker::new(
            store.clone(),
            &BreakerConfig {
                window: Duration::from_secs(30),
                min_requests: 20,
                failure_ratio: 0.5,
                consecutive_connect_failures: 2,
                open_initial: Duration::from_millis(50),
                open_max: Duration::from_secs(1),
            },
        );
        (dir, store, breaker)
    }

    async fn open_alerts(store: &Store) -> usize {
        store.open_alert_keys().await.unwrap().len()
    }

    #[tokio::test]
    async fn opening_alerts_and_a_successful_probe_resolves() {
        let (_dir, store, breaker) = setup().await;
        for _ in 0..2 {
            breaker
                .admit()
                .unwrap()
                .record(Outcome::ConnectFailure)
                .await;
        }
        assert_eq!(breaker.view().state, "open");
        assert!(breaker.view().until.is_some());
        assert!(breaker.admit().is_err());
        assert_eq!(open_alerts(&store).await, 1);

        tokio::time::sleep(Duration::from_millis(60)).await;
        let probe = breaker.admit().unwrap();
        assert_eq!(breaker.view().state, "half_open");
        probe.record(Outcome::Success).await;
        assert_eq!(breaker.view().state, "closed");
        assert_eq!(open_alerts(&store).await, 0);
    }

    #[tokio::test]
    async fn a_dropped_probe_lets_the_next_request_probe() {
        let (_dir, _store, breaker) = setup().await;
        for _ in 0..2 {
            breaker
                .admit()
                .unwrap()
                .record(Outcome::ConnectFailure)
                .await;
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
        drop(breaker.admit().unwrap());
        assert!(breaker.admit().is_ok());
    }
}
