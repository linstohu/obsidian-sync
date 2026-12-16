//! The console's event stream (`GET /api/events`, SSE) and the watcher
//! that feeds it. See `docs/05-admin-plane.md` §5.
//!
//! The watcher compares compact snapshots of the control store every few
//! seconds instead of hooking every writer, so changes made by `obsync`
//! commands in another process and by the reconciler are seen as well.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    convert::Infallible,
    sync::Arc,
    time::Duration,
};

use axum::{
    Extension,
    extract::State,
    http::HeaderMap,
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::stream;
use serde_json::json;
use tokio::sync::{broadcast, watch};

use super::{
    AdminState, auth,
    error::{ApiError, ErrorBody},
    guard::Client,
    resources::ONLINE_WINDOW_MS,
};
use crate::{
    domain::time::now_ms,
    service::events::{AdminEvent, EventBus},
    store::{DeviceSnapshot, VaultSnapshot},
};

const WATCH_INTERVAL: Duration = Duration::from_secs(2);
/// CouchDB health is probed every this many watcher ticks.
const HEALTH_EVERY: u32 = 5;
/// How often an open stream re-checks its session.
const SESSION_CHECK: Duration = Duration::from_secs(60);
const KEEP_ALIVE: Duration = Duration::from_secs(15);

#[derive(Debug, Default)]
struct Snapshot {
    vaults: HashMap<String, (String, Option<String>)>,
    /// Device ID → (connected at least once, online).
    devices: HashMap<String, (bool, bool)>,
    /// Open alert ID → (kind, severity).
    alerts: HashMap<String, (String, String)>,
    lockouts: HashSet<String>,
    couch_ok: Option<bool>,
    /// `closed`, `open` or `half_open`.
    breaker: &'static str,
}

fn vault_map(rows: Vec<VaultSnapshot>) -> HashMap<String, (String, Option<String>)> {
    rows.into_iter()
        .map(|(id, state, error)| (id, (state, error)))
        .collect()
}

fn device_map(rows: Vec<DeviceSnapshot>, online_since: i64) -> HashMap<String, (bool, bool)> {
    rows.into_iter()
        .map(|(id, first, last)| {
            let online = last.is_some_and(|at| at >= online_since);
            (id, (first.is_some(), online))
        })
        .collect()
}

async fn take(state: &AdminState, probe_couch: bool, previous: Option<bool>) -> Option<Snapshot> {
    let store = &state.store;
    let vaults = store.vault_snapshot().await.ok()?;
    let devices = store.device_snapshot().await.ok()?;
    let alerts = store.open_alert_keys().await.ok()?;
    let couch_ok = match (&state.runtime.couch, probe_couch) {
        (Some(couch), true) => Some(couch.version().await.is_ok()),
        _ => previous,
    };
    Some(Snapshot {
        vaults: vault_map(vaults),
        devices: device_map(devices, now_ms() - ONLINE_WINDOW_MS),
        alerts: alerts
            .into_iter()
            .map(|(id, kind, severity)| (id, (kind, severity)))
            .collect(),
        lockouts: state.lockouts().into_iter().map(|l| l.key).collect(),
        couch_ok,
        breaker: state.runtime.breaker.view().state,
    })
}

/// Publishes the differences between two snapshots.
fn publish_changes(bus: &EventBus, old: &Snapshot, new: &Snapshot) {
    for (id, (state, error)) in &new.vaults {
        if old.vaults.get(id) != Some(&(state.clone(), error.clone())) {
            bus.publish(
                "vault.updated",
                json!({ "vault_id": id, "state": state, "last_error": error }),
            );
        }
    }
    for id in old.vaults.keys().filter(|id| !new.vaults.contains_key(*id)) {
        bus.publish(
            "vault.updated",
            json!({ "vault_id": id, "state": "deleted", "last_error": null }),
        );
    }
    for (id, (connected, online)) in &new.devices {
        let (was_connected, was_online) = old.devices.get(id).copied().unwrap_or((false, false));
        if *connected && !was_connected {
            bus.publish("device.connected", json!({ "device_id": id }));
        }
        if *online != was_online {
            bus.publish(
                "device.presence",
                json!({ "device_id": id, "online": online }),
            );
        }
    }
    for (id, (kind, severity)) in &new.alerts {
        if !old.alerts.contains_key(id) {
            bus.publish(
                "alert.raised",
                json!({ "alert_id": id, "kind": kind, "severity": severity }),
            );
        }
    }
    for (id, (kind, _)) in &old.alerts {
        if !new.alerts.contains_key(id) {
            bus.publish("alert.resolved", json!({ "alert_id": id, "kind": kind }));
        }
    }
    for key in new.lockouts.symmetric_difference(&old.lockouts) {
        bus.publish(
            "lockout.changed",
            json!({ "key": key, "locked": new.lockouts.contains(key) }),
        );
    }
    if old.breaker != new.breaker && !old.breaker.is_empty() {
        bus.publish("breaker.changed", json!({ "state": new.breaker }));
    }
    if let (Some(was), Some(now)) = (old.couch_ok, new.couch_ok)
        && was != now
    {
        let couchdb = if now { "ok" } else { "unavailable" };
        bus.publish("health.changed", json!({ "couchdb": couchdb }));
    }
}

/// Runs until `stopped` turns `true` or its sender is dropped.
pub async fn watch(state: Arc<AdminState>, mut stopped: watch::Receiver<bool>) {
    let mut current = take(&state, true, None).await.unwrap_or_default();
    let mut ticks: u32 = 0;
    let mut interval = tokio::time::interval(WATCH_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    interval.tick().await;
    loop {
        tokio::select! {
            changed = stopped.changed() => {
                if changed.is_err() || *stopped.borrow() {
                    break;
                }
            }
            _ = interval.tick() => {
                ticks = ticks.wrapping_add(1);
                let probe = ticks.is_multiple_of(HEALTH_EVERY);
                match take(&state, probe, current.couch_ok).await {
                    Some(next) => {
                        publish_changes(&state.events, &current, &next);
                        current = next;
                    }
                    None => tracing::debug!("event watcher could not read the control store"),
                }
            }
        }
    }
    tracing::debug!("event watcher stopped");
}

fn sse_event(event: &AdminEvent) -> Event {
    Event::default()
        .id(event.id.clone())
        .event(event.kind)
        .data(event.data.clone())
}

fn resync_event() -> Event {
    Event::default().event("resync").data("{}")
}

struct StreamState {
    app: Arc<AdminState>,
    token: String,
    resync: bool,
    replay: VecDeque<Arc<AdminEvent>>,
    live: broadcast::Receiver<Arc<AdminEvent>>,
    check: tokio::time::Interval,
}

async fn next_event(mut st: StreamState) -> Option<(Result<Event, Infallible>, StreamState)> {
    if st.resync {
        st.resync = false;
        return Some((Ok(resync_event()), st));
    }
    if let Some(event) = st.replay.pop_front() {
        return Some((Ok(sse_event(&event)), st));
    }
    loop {
        tokio::select! {
            received = st.live.recv() => {
                return match received {
                    Ok(event) => Some((Ok(sse_event(&event)), st)),
                    Err(broadcast::error::RecvError::Lagged(_)) => Some((Ok(resync_event()), st)),
                    Err(broadcast::error::RecvError::Closed) => None,
                };
            }
            _ = st.check.tick() => {
                if !st.app.auth.session_alive(&st.token).await.unwrap_or(false) {
                    return None;
                }
            }
        }
    }
}

/// `GET /api/events`. Sends `resync` when the position in `Last-Event-ID`
/// cannot be replayed (restart, or too far behind).
#[utoipa::path(get, path = "/api/events", tag = "events",
    params(("Last-Event-ID" = Option<String>, Header, description = "Resume after this event")),
    responses((status = 200, description = "Server-sent events; see docs/05-admin-plane.md §5", content_type = "text/event-stream", body = String),
        (status = "default", description = "Error", body = ErrorBody)))]
pub async fn stream(
    State(state): State<Arc<AdminState>>,
    Extension(client): Extension<Client>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let token = auth::session_token(&headers, client).ok_or_else(ApiError::unauthenticated)?;
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok());
    let subscription = state.events.subscribe(last_event_id);
    let mut check = tokio::time::interval(SESSION_CHECK);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick completes at once; the session was just checked.
    check.reset();
    let st = StreamState {
        app: Arc::clone(&state),
        token,
        resync: subscription.resync,
        replay: subscription.replay.into(),
        live: subscription.live,
        check,
    };
    let events = stream::unfold(st, next_event);
    Ok(Sse::new(events)
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE))
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_become_events() {
        let bus = EventBus::new();
        let mut live = bus.subscribe(None).live;
        let old = Snapshot {
            vaults: HashMap::from([
                ("v1".into(), ("provisioning".into(), None)),
                ("v2".into(), ("ready".into(), None)),
            ]),
            devices: HashMap::from([("d1".into(), (false, false))]),
            alerts: HashMap::from([("a1".into(), ("reconcile_failed".into(), "warning".into()))]),
            lockouts: HashSet::from(["admin_login:10.0.0.1".into()]),
            couch_ok: Some(true),
            breaker: "closed",
        };
        let new = Snapshot {
            vaults: HashMap::from([("v1".into(), ("ready".into(), None))]),
            devices: HashMap::from([("d1".into(), (true, true))]),
            alerts: HashMap::from([("a2".into(), ("admin_login_surge".into(), "warning".into()))]),
            lockouts: HashSet::new(),
            couch_ok: Some(false),
            breaker: "open",
        };
        publish_changes(&bus, &old, &new);
        let mut seen = Vec::new();
        while let Ok(event) = live.try_recv() {
            seen.push(event.kind);
        }
        seen.sort_unstable();
        assert_eq!(
            seen,
            [
                "alert.raised",
                "alert.resolved",
                "breaker.changed",
                "device.connected",
                "device.presence",
                "health.changed",
                "lockout.changed",
                "vault.updated",
                "vault.updated",
            ]
        );
    }

    #[test]
    fn identical_snapshots_publish_nothing() {
        let bus = EventBus::new();
        let mut live = bus.subscribe(None).live;
        let snapshot = Snapshot {
            vaults: HashMap::from([("v1".into(), ("ready".into(), None))]),
            ..Snapshot::default()
        };
        publish_changes(&bus, &snapshot, &snapshot);
        assert!(live.try_recv().is_err());
    }
}
