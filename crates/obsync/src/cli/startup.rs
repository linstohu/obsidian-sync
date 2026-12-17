//! The part of startup that runs after the listeners are open: waiting for
//! CouchDB, then the first full reconciliation. See
//! `docs/02-architecture.md` §4.5.

use std::time::Duration;

use tokio::sync::watch;
use url::Url;

use super::doctor::{EXPOSURE_TIMEOUT, diagnose_couchdb, exposure_target};
use crate::{
    couch::{self, CouchAdmin, CouchError, Unreachable},
    reconcile,
    service::{
        Actor,
        readiness::{NotReady, Readiness},
    },
    store::Store,
};

/// Per attempt while waiting.
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(5);
const FIRST_DELAY: Duration = Duration::from_millis(250);
const MAX_DELAY: Duration = Duration::from_secs(5);
/// An unchanged reason is logged again after this long.
const REPEAT_LOG: Duration = Duration::from_secs(60);
/// Reasons are logged at info level for this long after startup.
const QUIET_START: Duration = Duration::from_secs(30);

/// The reason code and words for a failed attempt.
pub(super) fn not_ready(error: &CouchError, url: &Url) -> NotReady {
    let code = match error {
        CouchError::Unreachable { kind, .. } => match kind {
            Unreachable::NameResolution => "couchdb_name_resolution",
            Unreachable::Refused => "couchdb_refused",
            Unreachable::Timeout => "couchdb_timeout",
            Unreachable::Other => "couchdb_unreachable",
        },
        CouchError::AdminRejected => "couchdb_admin_rejected",
        _ => "couchdb_unreachable",
    };
    match diagnose_couchdb(error, url) {
        Some((message, hint)) => NotReady {
            code,
            message,
            hint: Some(hint),
        },
        None => NotReady {
            code,
            message: error.to_string(),
            hint: None,
        },
    }
}

fn unsupported(version: &str) -> NotReady {
    let (major, minor) = reconcile::MIN_COUCHDB_VERSION;
    NotReady {
        code: "couchdb_unsupported_version",
        message: format!(
            "CouchDB {version} is not supported; {major}.{minor} or newer is required"
        ),
        hint: Some("run CouchDB 3.3 or newer (the reference compose.yaml uses 3.5)".to_owned()),
    }
}

/// Logs each reason at most once every [`REPEAT_LOG`], so causes that
/// alternate (a stopped container's name times out, then fails to resolve)
/// do not flood the log: at info level during the first [`QUIET_START`]
/// (CouchDB needs a moment on every normal start), as a warning after that.
#[derive(Debug)]
struct ReasonLog {
    started: tokio::time::Instant,
    logged: std::collections::HashMap<&'static str, tokio::time::Instant>,
    warned: bool,
}

impl ReasonLog {
    fn new() -> Self {
        Self {
            started: tokio::time::Instant::now(),
            logged: std::collections::HashMap::new(),
            warned: false,
        }
    }

    /// Logs `reason` if due; returns whether it was logged as a warning.
    fn record(&mut self, reason: &NotReady) -> Option<bool> {
        let now = tokio::time::Instant::now();
        let warn = now.duration_since(self.started) >= QUIET_START;
        let due = (warn && !self.warned)
            || self
                .logged
                .get(reason.code)
                .is_none_or(|at| now.duration_since(*at) >= REPEAT_LOG);
        if !due {
            return None;
        }
        let hint = reason.hint.as_deref().unwrap_or("");
        if warn {
            tracing::warn!(
                reason = reason.code,
                hint,
                "CouchDB is not ready: {}",
                reason.message
            );
            self.warned = true;
        } else {
            tracing::info!(
                reason = reason.code,
                hint,
                "CouchDB is not ready yet: {}",
                reason.message
            );
        }
        self.logged.insert(reason.code, now);
        Some(warn)
    }
}

/// Retries until CouchDB accepts the admin credentials with a supported
/// version, recording each failure in `readiness`. Returns the version, or
/// `None` when `shutdown` comes first.
pub(super) async fn wait_for_couchdb(
    couch: &CouchAdmin,
    url: &Url,
    readiness: &Readiness,
    shutdown: &mut watch::Receiver<bool>,
) -> Option<String> {
    let couch = couch.clone().with_timeout(ATTEMPT_TIMEOUT);
    let mut log = ReasonLog::new();
    let mut delay = FIRST_DELAY;
    loop {
        let reason = match couch.version().await {
            Ok(version) if reconcile::version_supported(&version) => return Some(version),
            Ok(version) => unsupported(&version),
            Err(error) => not_ready(&error, url),
        };
        log.record(&reason);
        readiness.set_not_ready(reason);
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return None;
                }
            }
            () = tokio::time::sleep(delay) => {}
        }
        delay = (delay * 2).min(MAX_DELAY);
    }
}

/// Waits for CouchDB, runs the first full reconciliation, marks obsync
/// ready, then runs the reconciler until `shutdown`.
pub(super) async fn run(
    couch: CouchAdmin,
    url: Url,
    readiness: std::sync::Arc<Readiness>,
    mut runner: reconcile::Runner,
    mut shutdown: watch::Receiver<bool>,
    store: Store,
    public_url: Url,
) {
    tracing::info!(url = %url, "waiting for CouchDB");
    let Some(version) = wait_for_couchdb(&couch, &url, &readiness, &mut shutdown).await else {
        return;
    };
    tracing::info!(version, "CouchDB is ready");
    readiness.set_not_ready(NotReady {
        code: "reconciling",
        message: "the first full reconciliation is running".to_owned(),
        hint: None,
    });
    runner.full_pass().await;
    readiness.set_ready();
    tracing::info!("obsync ready");
    // In the background: the probe may take its whole timeout.
    tokio::spawn(warn_if_exposed(store, public_url));
    runner.run(shutdown).await;
}

/// Probes once whether CouchDB answers at port 5984 of the public host, as
/// `doctor` does, and warns when it does (docs/08 §3.1). Not finding it
/// proves nothing: the probe only sees what obsync's network sees.
async fn warn_if_exposed(store: Store, public_url: Url) {
    let Some(target) = exposure_target(&public_url) else {
        return;
    };
    let Some(message) = exposure_warning(&target).await else {
        return;
    };
    tracing::warn!("{message}");
    let record = Actor::System
        .audit("system.config_warning")
        .detail(serde_json::json!({ "message": message }));
    if let Err(error) = store.append_audit(&record).await {
        tracing::error!(%error, action = record.action, "failed to record audit event");
    }
}

/// The warning when CouchDB answers at `target`.
async fn exposure_warning(target: &Url) -> Option<String> {
    match couch::answers_as_couchdb(target, EXPOSURE_TIMEOUT).await {
        Ok(true) => Some(format!(
            "CouchDB answers at {target}: it must never be published; remove its port \
             mapping and restart (docs/08 §1)"
        )),
        Ok(false) | Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url() -> Url {
        Url::parse("http://couchdb:5984").unwrap()
    }

    /// Answers one HTTP request with `body` and returns its address.
    async fn serve_once(body: &'static str) -> Url {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 1024];
            let _ = socket.read(&mut request).await;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        url
    }

    #[tokio::test]
    async fn exposure_warns_only_when_couchdb_answers() {
        let couchdb = serve_once(r#"{"couchdb":"Welcome","version":"3.5.3"}"#).await;
        let warning = exposure_warning(&couchdb).await.expect("CouchDB answered");
        assert!(
            warning.starts_with("CouchDB answers at http://127.0.0.1:"),
            "{warning}"
        );
        let other = serve_once(r#"{"hello":"world"}"#).await;
        assert_eq!(exposure_warning(&other).await, None);
        let nothing = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap()
        };
        assert_eq!(exposure_warning(&nothing).await, None);
    }

    #[test]
    fn reasons_have_stable_codes_and_hints() {
        let unreachable = |kind| CouchError::Unreachable {
            kind,
            detail: "GET /: test".to_owned(),
        };
        for (error, code, has_hint) in [
            (
                unreachable(Unreachable::NameResolution),
                "couchdb_name_resolution",
                true,
            ),
            (unreachable(Unreachable::Refused), "couchdb_refused", true),
            (unreachable(Unreachable::Timeout), "couchdb_timeout", true),
            (
                unreachable(Unreachable::Other),
                "couchdb_unreachable",
                false,
            ),
            (CouchError::AdminRejected, "couchdb_admin_rejected", true),
        ] {
            let reason = not_ready(&error, &url());
            assert_eq!(reason.code, code, "{error}");
            assert_eq!(reason.hint.is_some(), has_hint, "{error}");
        }
        let reason = not_ready(&unreachable(Unreachable::NameResolution), &url());
        assert_eq!(reason.message, "the host name `couchdb` cannot be resolved");
        assert_eq!(unsupported("3.2.2").code, "couchdb_unsupported_version");
    }

    #[tokio::test]
    async fn waiting_records_the_reason_and_stops_on_shutdown() {
        // Nothing listens on this port.
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let url = Url::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        let couch = CouchAdmin::new(url.clone(), "admin", "secret").unwrap();
        let readiness = Readiness::new();
        let (stop, mut stopped) = watch::channel(false);
        let waiting = wait_for_couchdb(&couch, &url, &readiness, &mut stopped);
        let stopper = async {
            while readiness.reason().is_some_and(|r| r.code == "starting") {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            stop.send(true).unwrap();
        };
        let (version, ()) = tokio::join!(waiting, stopper);
        assert_eq!(version, None);
        assert_eq!(readiness.reason().unwrap().code, "couchdb_refused");
        assert!(!readiness.is_ready());
    }

    #[tokio::test(start_paused = true)]
    async fn reasons_are_logged_once_a_minute_quietly_at_first_then_as_warnings() {
        let refused = NotReady {
            code: "couchdb_refused",
            message: "nothing is listening at couchdb:5984".to_owned(),
            hint: None,
        };
        let timeout = NotReady {
            code: "couchdb_timeout",
            ..refused.clone()
        };
        let second = Duration::from_secs(1);
        let mut log = ReasonLog::new();
        assert_eq!(log.record(&refused), Some(false), "first: info");
        tokio::time::advance(2 * second).await;
        assert_eq!(log.record(&refused), None, "unchanged");
        assert_eq!(log.record(&timeout), Some(false), "changed: info");
        tokio::time::advance(30 * second).await;
        assert_eq!(log.record(&timeout), Some(true), "still failing: warn");
        tokio::time::advance(30 * second).await;
        assert_eq!(log.record(&timeout), None, "unchanged");
        tokio::time::advance(31 * second).await;
        assert_eq!(log.record(&timeout), Some(true), "repeated after a minute");
        assert_eq!(log.record(&refused), Some(true), "changed: warn");
        // Alternating causes: each at most once a minute.
        tokio::time::advance(5 * second).await;
        assert_eq!(log.record(&timeout), None, "seen within the minute");
        assert_eq!(log.record(&refused), None, "seen within the minute");
    }
}
