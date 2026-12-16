//! Prometheus metrics served at the admin plane's `/metrics`. See
//! `docs/08-deployment-operations.md` §8.
//!
//! Events (requests, bytes, reconcile runs) are counted as they happen.
//! Current state (lockouts, the breaker, online devices, CouchDB) is
//! sampled by the scrape handler into a [`Snapshot`] just before encoding,
//! so the services do not depend on this module.

use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

use prometheus_client::{
    collector::Collector,
    encoding::{DescriptorEncoder, EncodeLabelSet, EncodeMetric as _},
    metrics::{
        MetricType,
        counter::{ConstCounter, Counter},
        family::Family,
        gauge::ConstGauge,
        histogram::Histogram,
    },
    registry::Registry,
};

/// `Content-Type` of [`Metrics::render`]'s output.
pub const CONTENT_TYPE: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";

/// Upper bounds of the request duration buckets, in seconds.
const DURATION_BUCKETS: [f64; 13] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0,
];

/// The `route` label of requests rejected before routing (e.g. failed
/// authentication).
pub const NO_ROUTE: &str = "none";

#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
struct RequestLabels {
    route: &'static str,
    status: u16,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
struct RouteLabels {
    route: &'static str,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
struct DirectionLabels {
    direction: &'static str,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq, EncodeLabelSet)]
struct ResultLabels {
    result: &'static str,
}

/// Direction of counted body bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Request bodies from devices.
    Up,
    /// Response bodies to devices.
    Down,
}

/// State sampled at scrape time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub active_longpolls: u64,
    pub sync_auth_failures: u64,
    pub admin_auth_failures: u64,
    pub sync_lockouts: u64,
    pub admin_lockouts: u64,
    /// 0 closed, 1 half-open, 2 open.
    pub breaker_state: u8,
    pub devices_online: u64,
    pub couchdb_up: bool,
}

/// Encodes the last [`Snapshot`] on each scrape.
#[derive(Debug, Default)]
struct Sampled(Mutex<Snapshot>);

impl Collector for Sampled {
    fn encode(&self, mut encoder: DescriptorEncoder) -> Result<(), std::fmt::Error> {
        let s = *self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let gauge = |encoder: &mut DescriptorEncoder, name, help, value: u64| {
            let value = i64::try_from(value).unwrap_or(i64::MAX);
            ConstGauge::new(value).encode(encoder.encode_descriptor(
                name,
                help,
                None,
                MetricType::Gauge,
            )?)
        };
        gauge(
            &mut encoder,
            "obsync_sync_active_longpolls",
            "Open _changes longpoll and continuous feeds",
            s.active_longpolls,
        )?;
        {
            let mut family = encoder.encode_descriptor(
                "obsync_auth_failures",
                "Failed authentication attempts, including those refused during a lockout",
                None,
                MetricType::Counter,
            )?;
            for (plane, value) in [
                ("sync", s.sync_auth_failures),
                ("admin", s.admin_auth_failures),
            ] {
                ConstCounter::new(value).encode(family.encode_family(&[("plane", plane)])?)?;
            }
        }
        {
            let mut family = encoder.encode_descriptor(
                "obsync_lockouts_active",
                "Lockouts in effect",
                None,
                MetricType::Gauge,
            )?;
            for (plane, value) in [("sync", s.sync_lockouts), ("admin", s.admin_lockouts)] {
                let value = i64::try_from(value).unwrap_or(i64::MAX);
                ConstGauge::new(value).encode(family.encode_family(&[("plane", plane)])?)?;
            }
        }
        gauge(
            &mut encoder,
            "obsync_breaker_state",
            "Sync plane circuit breaker: 0 closed, 1 half-open, 2 open",
            u64::from(s.breaker_state),
        )?;
        gauge(
            &mut encoder,
            "obsync_devices_online",
            "Devices with a request in the last 3 minutes",
            s.devices_online,
        )?;
        gauge(
            &mut encoder,
            "obsync_couchdb_up",
            "1 when CouchDB answered the admin credentials at scrape time",
            u64::from(s.couchdb_up),
        )?;
        Ok(())
    }
}

#[derive(Debug)]
pub struct Metrics {
    registry: Registry,
    sync_requests: Family<RequestLabels, Counter>,
    sync_duration: Family<RouteLabels, Histogram, fn() -> Histogram>,
    sync_bytes: Family<DirectionLabels, Counter>,
    reconcile_runs: Family<ResultLabels, Counter>,
    sampled: std::sync::Arc<Sampled>,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        let mut registry = Registry::default();
        let build_info = Family::<
            [(&'static str, &'static str); 1],
            prometheus_client::metrics::gauge::Gauge,
        >::default();
        build_info
            .get_or_create(&[("version", env!("CARGO_PKG_VERSION"))])
            .set(1);
        registry.register("obsync_build_info", "obsync version", build_info);

        let sync_requests = Family::default();
        registry.register(
            "obsync_sync_requests",
            "Sync plane requests by route category and status code",
            sync_requests.clone(),
        );
        let sync_duration: Family<RouteLabels, Histogram, fn() -> Histogram> =
            Family::new_with_constructor(|| Histogram::new(DURATION_BUCKETS));
        registry.register(
            "obsync_sync_request_duration_seconds",
            "Time from receiving a sync request to sending the response headers",
            sync_duration.clone(),
        );
        let sync_bytes = Family::default();
        registry.register(
            "obsync_sync_bytes",
            "Sync plane body bytes: up from devices, down to devices",
            sync_bytes.clone(),
        );
        let reconcile_runs = Family::default();
        registry.register(
            "obsync_reconcile_runs",
            "Reconciliations of a single vault by result",
            reconcile_runs.clone(),
        );
        let sampled = std::sync::Arc::new(Sampled::default());
        registry.register_collector(Box::new(std::sync::Arc::clone(&sampled)));
        Self {
            registry,
            sync_requests,
            sync_duration,
            sync_bytes,
            reconcile_runs,
            sampled,
        }
    }

    /// Counts a sync request once its response headers are ready.
    pub fn sync_request(&self, route: &'static str, status: u16, elapsed: Duration) {
        self.sync_requests
            .get_or_create(&RequestLabels { route, status })
            .inc();
        self.sync_duration
            .get_or_create(&RouteLabels { route })
            .observe(elapsed.as_secs_f64());
    }

    pub fn sync_bytes(&self, direction: Direction, bytes: u64) {
        let direction = match direction {
            Direction::Up => "up",
            Direction::Down => "down",
        };
        self.sync_bytes
            .get_or_create(&DirectionLabels { direction })
            .inc_by(bytes);
    }

    pub fn reconcile_run(&self, ok: bool) {
        let result = if ok { "ok" } else { "error" };
        self.reconcile_runs
            .get_or_create(&ResultLabels { result })
            .inc();
    }

    /// The exposition with `snapshot` as the sampled state.
    pub fn render(&self, snapshot: Snapshot) -> String {
        *self
            .sampled
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = snapshot;
        let mut out = String::new();
        // Writing into a String cannot fail.
        let _ = prometheus_client::encoding::text::encode(&mut out, &self.registry);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_every_designed_metric() {
        let metrics = Metrics::new();
        metrics.sync_request("changes", 200, Duration::from_millis(30));
        metrics.sync_request(NO_ROUTE, 401, Duration::from_millis(1));
        metrics.sync_bytes(Direction::Up, 10);
        metrics.sync_bytes(Direction::Down, 25);
        metrics.sync_bytes(Direction::Down, 5);
        metrics.reconcile_run(true);
        metrics.reconcile_run(false);
        let out = metrics.render(Snapshot {
            active_longpolls: 2,
            sync_auth_failures: 7,
            admin_auth_failures: 1,
            sync_lockouts: 1,
            admin_lockouts: 0,
            breaker_state: 2,
            devices_online: 3,
            couchdb_up: true,
        });
        for line in [
            format!(
                "obsync_build_info{{version=\"{}\"}} 1",
                env!("CARGO_PKG_VERSION")
            ),
            "obsync_sync_requests_total{route=\"changes\",status=\"200\"} 1".to_owned(),
            "obsync_sync_requests_total{route=\"none\",status=\"401\"} 1".to_owned(),
            "obsync_sync_request_duration_seconds_bucket{le=\"0.05\",route=\"changes\"} 1"
                .to_owned(),
            "obsync_sync_request_duration_seconds_count{route=\"changes\"} 1".to_owned(),
            "obsync_sync_bytes_total{direction=\"up\"} 10".to_owned(),
            "obsync_sync_bytes_total{direction=\"down\"} 30".to_owned(),
            "obsync_sync_active_longpolls 2".to_owned(),
            "obsync_auth_failures_total{plane=\"sync\"} 7".to_owned(),
            "obsync_auth_failures_total{plane=\"admin\"} 1".to_owned(),
            "obsync_lockouts_active{plane=\"sync\"} 1".to_owned(),
            "obsync_lockouts_active{plane=\"admin\"} 0".to_owned(),
            "obsync_breaker_state 2".to_owned(),
            "obsync_reconcile_runs_total{result=\"ok\"} 1".to_owned(),
            "obsync_reconcile_runs_total{result=\"error\"} 1".to_owned(),
            "obsync_devices_online 3".to_owned(),
            "obsync_couchdb_up 1".to_owned(),
        ] {
            assert!(
                out.lines().any(|l| l == line),
                "missing {line:?} in:\n{out}"
            );
        }
        assert!(out.ends_with("# EOF\n"), "{out}");
    }

    #[test]
    fn a_later_snapshot_replaces_the_earlier_one() {
        let metrics = Metrics::new();
        metrics.render(Snapshot {
            couchdb_up: true,
            ..Snapshot::default()
        });
        let out = metrics.render(Snapshot::default());
        assert!(out.lines().any(|l| l == "obsync_couchdb_up 0"), "{out}");
    }
}
