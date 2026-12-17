//! Sync plane: serves Self-hosted LiveSync. See `docs/04-sync-plane.md`.
//!
//! Pipeline: CORS → client IP → device authentication → authorisation →
//! database binding and request-scope policy → body limits → streaming
//! forward with the vault's storage account.

mod cors;
mod reset;
mod respond;

pub use respond::{REALM, unauthorized};

use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::Response,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http_body_util::{BodyExt as _, Full, LengthLimitError, Limited};
use ipnet::IpNet;
use zeroize::Zeroizing;

use crate::{
    config::Config,
    couch::forward::{self, BoxError, Forward, ForwardError, IdleTimeout, Upstream},
    observe::{
        self,
        http::{RequestId, RouteSlot},
        metrics::Metrics,
    },
    plane::{Plane, net},
    policy::{
        breaker::Outcome,
        bulk_docs::{self, BulkDocsDenial},
        route::{self, Denial, Feed, Route},
    },
    reconcile,
    service::{
        device_auth::{AuthFailure, AuthenticatedDevice, DeviceAuthenticator},
        forwarding_check::ForwardingCheck,
        readiness::Readiness,
        sync_activity::SyncActivity,
        sync_auth_budget::SyncAuthGuard,
        sync_breaker::SyncBreaker,
        sync_limits::{DeviceLimits, Permit},
    },
    store::{NewAlert, Severity, Store},
};

/// Waiting for response headers or the next body chunk of ordinary requests.
const DEFAULT_WAIT: Duration = Duration::from_secs(60);
/// Slack added to a `_changes` feed's own timeout or heartbeat.
const CHANGES_SLACK: Duration = Duration::from_secs(10);
/// `Retry-After` when CouchDB or the control store is unavailable.
const RETRY_AFTER_SECS: u64 = 5;

/// Everything the sync plane needs at runtime.
#[derive(Debug)]
pub struct SyncState {
    pub store: Store,
    pub auth: DeviceAuthenticator,
    pub upstream: Upstream,
    pub activity: Arc<SyncActivity>,
    /// Authentication failure budget, shared with the admin plane.
    pub auth_guard: Arc<SyncAuthGuard>,
    /// Per-device rate and concurrency limits.
    pub limits: Arc<DeviceLimits>,
    /// Pauses forwarding while CouchDB keeps failing.
    pub breaker: Arc<SyncBreaker>,
    pub reconcile: Option<reconcile::Handle>,
    pub trusted_proxies: Vec<IpNet>,
    /// Warns once when an untrusted proxy forwards requests (docs/08 §3.2).
    pub forwarding: Arc<ForwardingCheck>,
    pub max_request_body: u64,
    /// Request, duration and byte metrics; `None` in tests that do not
    /// look at them.
    pub metrics: Option<Arc<Metrics>>,
    /// Until ready, nothing is forwarded (docs/02 §4.5).
    pub readiness: Arc<Readiness>,
    /// Answered as `uuid` on `GET /`; see [`server_uuid`].
    pub server_uuid: String,
}

/// Server UUID presented to devices, derived from the installation ID so
/// it is stable across restarts (PouchDB names checkpoints after it) and
/// unrelated to CouchDB's own UUID.
pub fn server_uuid(installation_id: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let digest = Sha256::digest(format!("obsync server uuid:{installation_id}").as_bytes());
    digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Builds the sync-plane router.
pub fn router(config: &Config, state: Arc<SyncState>) -> Router {
    let cors = Arc::new(cors::Cors::new(
        &config.sync.cors_origins,
        &config.sync.cors_extra_headers,
    ));
    let state_metrics = state.metrics.clone();
    Router::new()
        .fallback(handle)
        .with_state(state)
        .layer(middleware::from_fn_with_state(cors, cors::layer))
        .layer(middleware::from_fn_with_state(
            observe::http::Tracking {
                plane: Plane::Sync,
                metrics: state_metrics,
            },
            observe::http::track,
        ))
}

async fn handle(
    State(state): State<Arc<SyncState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    if net::untrusted_forwarder(peer.ip(), request.headers(), &state.trusted_proxies) {
        state
            .forwarding
            .untrusted_forwarder(peer.ip().to_canonical());
    }
    let ip = net::client_ip(peer.ip(), request.headers(), &state.trusted_proxies);
    let span = tracing::Span::current();
    span.record("client_ip", tracing::field::display(ip));
    let slot = request.extensions().get::<RouteSlot>().cloned();
    let record_route = |route: &'static str| {
        span.record("route", route);
        if let Some(slot) = &slot {
            slot.set(route);
        }
    };

    // Authentication and authorisation: one indistinguishable 401.
    // A locked-out caller gets the same 401 without its credentials being
    // checked (docs/04 §6).
    let credentials = basic_credentials(request.headers());
    let presented = credentials.as_ref().ok().map(|(login, _)| login.as_str());
    if state.auth_guard.locked(presented, ip) {
        state
            .activity
            .auth_failed(presented, ip, AuthFailure::LockedOut);
        return respond::unauthorized();
    }
    let (login, token) = match credentials {
        Ok(credentials) => credentials,
        Err(failure) => {
            state.activity.auth_failed(None, ip, failure);
            count_failure(&state, None, ip, failure).await;
            return respond::unauthorized();
        }
    };
    let device = match state.auth.authenticate(&login, &token).await {
        Ok(Ok(device)) => device,
        Ok(Err(failure)) => {
            tracing::debug!(
                login,
                reason = failure.as_str(),
                "device authentication failed"
            );
            state.activity.auth_failed(Some(&login), ip, failure);
            count_failure(&state, Some(&login), ip, failure).await;
            return respond::unauthorized();
        }
        Err(error) => {
            tracing::error!(%error, "device authentication unavailable");
            return respond::unavailable(RETRY_AFTER_SECS);
        }
    };
    drop(token);
    state.auth_guard.succeeded(&login, ip);
    span.record("device_id", device.device_id.as_str());
    span.record("vault_id", device.vault_id.as_str());
    let user_agent = request
        .headers()
        .get(header::USER_AGENT)
        .and_then(|ua| ua.to_str().ok());
    state
        .activity
        .seen(&device.device_id, device.first_seen, ip, user_agent);

    // Database binding and request scope.
    let allowed = match route::check(
        request.method().as_str(),
        request.uri().path(),
        request.uri().query(),
        &device.couch_db,
        device.access,
    ) {
        Ok(allowed) => allowed,
        Err(denial) => {
            record_route(denial.category());
            return match denial {
                Denial::Forbidden(category) => {
                    state.activity.forbidden(&device.device_id, category);
                    respond::forbidden()
                }
                Denial::BadRequest(reason) => {
                    tracing::info!(reason, "request rejected");
                    respond::bad_request(reason)
                }
                Denial::UnsupportedParameter { route, parameter } => {
                    tracing::info!(attempted = route, parameter, "unsupported query parameter");
                    respond::bad_request("Unsupported query parameter.")
                }
            };
        }
    };
    record_route(allowed.route.category());

    // Per-device rate and concurrency (docs/04 §7); the permit is held
    // until the response body has been sent.
    let longpoll = matches!(allowed.route, Route::Changes(feed) if feed.feed != Feed::Normal);
    let permit = match state.limits.admit(&device.device_id, longpoll) {
        Ok(permit) => permit,
        Err(refusal) => {
            tracing::debug!(reason = refusal.as_str(), "device request limited");
            return respond::too_many_requests(refusal.retry_after_secs());
        }
    };
    let response = dispatch(&state, &device, allowed, ip, request).await;
    response.map(|body| {
        Body::new(Holding {
            inner: body,
            _permit: permit,
        })
    })
}

async fn dispatch(
    state: &SyncState,
    device: &AuthenticatedDevice,
    allowed: route::Allowed,
    ip: IpAddr,
    request: Request,
) -> Response {
    match allowed.route {
        Route::ServerInfo => return respond::welcome(&state.server_uuid),
        Route::DbCreate => return respond::file_exists(),
        // Before obsync is ready, CouchDB may be unreachable and the vault
        // not yet reconciled: forward nothing, and leave the breaker alone.
        _ if !state.readiness.is_ready() => return respond::unavailable(RETRY_AFTER_SECS),
        Route::DbReset => {
            let request_id = request
                .extensions()
                .get::<RequestId>()
                .map(|id| id.0.to_string())
                .unwrap_or_default();
            return reset::reset(state, device, ip, &request_id).await;
        }
        _ => {}
    }

    forward(
        state,
        device,
        allowed.route,
        allowed.inspect_bulk_docs,
        request,
    )
    .await
}

/// A response body that keeps the request's [`Permit`] until it ends.
struct Holding {
    inner: Body,
    _permit: Permit,
}

impl hyper::body::Body for Holding {
    type Data = axum::body::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        std::pin::Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

async fn count_failure(state: &SyncState, login: Option<&str>, ip: IpAddr, failure: AuthFailure) {
    if let Err(error) = state.auth_guard.failed(login, ip, failure).await {
        tracing::error!(%error, "failed to record an authentication failure");
    }
}

/// Extracts `login:token` from `Authorization: Basic ...`.
fn basic_credentials(headers: &HeaderMap) -> Result<(String, Zeroizing<String>), AuthFailure> {
    let value = headers
        .get(header::AUTHORIZATION)
        .ok_or(AuthFailure::MissingCredentials)?;
    let value = value
        .to_str()
        .map_err(|_| AuthFailure::MalformedCredentials)?;
    let (scheme, encoded) = value
        .split_once(' ')
        .ok_or(AuthFailure::MalformedCredentials)?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return Err(AuthFailure::MalformedCredentials);
    }
    let decoded = Zeroizing::new(
        STANDARD
            .decode(encoded.trim())
            .map_err(|_| AuthFailure::MalformedCredentials)?,
    );
    let text = std::str::from_utf8(&decoded).map_err(|_| AuthFailure::MalformedCredentials)?;
    let (login, token) = text
        .split_once(':')
        .ok_or(AuthFailure::MalformedCredentials)?;
    Ok((login.to_owned(), Zeroizing::new(token.to_owned())))
}

/// Header and idle timeouts for a route.
fn waits(route: Route) -> Duration {
    match route {
        Route::Changes(feed) if feed.feed != Feed::Normal => {
            let own = feed
                .timeout_ms
                .into_iter()
                .chain(feed.heartbeat_ms)
                .max()
                .map_or(DEFAULT_WAIT, Duration::from_millis);
            own.max(DEFAULT_WAIT) + CHANGES_SLACK
        }
        _ => DEFAULT_WAIT,
    }
}

async fn forward(
    state: &SyncState,
    device: &AuthenticatedDevice,
    route: Route,
    inspect_bulk_docs: bool,
    request: Request,
) -> Response {
    let limit = state.max_request_body;
    let declared = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|length| length > limit) {
        return respond::too_large();
    }

    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map(|id| id.0.to_string())
        .unwrap_or_default();
    let (parts, body) = request.into_parts();
    let path_and_query = parts
        .uri
        .path_and_query()
        .map_or("/", |pq| pq.as_str())
        .to_owned();
    let limit_usize = usize::try_from(limit).unwrap_or(usize::MAX);

    let body: forward::ForwardBody = if inspect_bulk_docs {
        let bytes = match Limited::new(body, limit_usize).collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(error) if error.is::<LengthLimitError>() => return respond::too_large(),
            Err(_) => return respond::bad_request("Failed to read the request body."),
        };
        match bulk_docs::check(&bytes) {
            Ok(()) => {}
            Err(BulkDocsDenial::DesignDocument) => {
                state.activity.forbidden(&device.device_id, "design");
                return respond::forbidden();
            }
            Err(BulkDocsDenial::Malformed) => {
                return respond::bad_request(
                    "Request body must be a JSON object with a docs array.",
                );
            }
        }
        Full::new(bytes)
            .map_err(|never| match never {})
            .boxed_unsync()
    } else {
        Limited::new(body, limit_usize).boxed_unsync()
    };

    // While CouchDB keeps failing, answer at once instead of piling up
    // requests (docs/04 §8).
    let ticket = match state.breaker.admit() {
        Ok(ticket) => ticket,
        Err(retry_after) => {
            let seconds = retry_after.as_secs_f64().ceil().max(1.0) as u64;
            return respond::unavailable(seconds);
        }
    };
    let wait = waits(route);
    let result = state
        .upstream
        .send(Forward {
            method: parts.method,
            path_and_query: &path_and_query,
            headers: parts.headers,
            body,
            username: &device.storage_username,
            password: &device.storage_password,
            request_id: &request_id,
            header_timeout: wait,
        })
        .await;

    // `4xx` proves CouchDB answers; client-side errors say nothing about it.
    let upstream = match result {
        Ok(response) => {
            let outcome = if response.status().is_server_error() {
                Outcome::Failure
            } else {
                Outcome::Success
            };
            ticket.record(outcome).await;
            response
        }
        Err(ForwardError::BodyTooLarge) => return respond::too_large(),
        Err(ForwardError::HeaderTimeout) => {
            tracing::warn!(route = route.category(), "CouchDB response timed out");
            ticket.record(Outcome::Failure).await;
            return respond::gateway_timeout();
        }
        Err(ForwardError::Connect(error)) => {
            tracing::error!(%error, "CouchDB is unreachable");
            ticket.record(Outcome::ConnectFailure).await;
            return respond::unavailable(RETRY_AFTER_SECS);
        }
        Err(ForwardError::Other(error)) => {
            tracing::warn!(%error, "forwarding failed");
            return respond::bad_gateway();
        }
    };

    if matches!(
        upstream.status(),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    ) {
        upstream_rejected(state, device, upstream.status()).await;
        return respond::bad_gateway();
    }

    let (mut parts, body) = upstream.into_parts();
    forward::sanitize_response_headers(&mut parts.headers);
    let body = IdleTimeout::new(body, wait).map_err(|error: BoxError| error);
    Response::from_parts(parts, Body::new(body))
}

/// The storage account was rejected although the device is valid: CouchDB
/// drifted from the desired state. Repair now and alert.
async fn upstream_rejected(state: &SyncState, device: &AuthenticatedDevice, status: StatusCode) {
    tracing::error!(
        vault_id = device.vault_id,
        status = status.as_u16(),
        "CouchDB rejected the storage account; triggering reconciliation",
    );
    if let Some(handle) = &state.reconcile {
        handle.trigger(&device.vault_id);
    }
    let key = format!("upstream_auth_rejected:{}", device.vault_id);
    let message = format!(
        "CouchDB answered {} to a storage account request",
        status.as_u16()
    );
    let alert = NewAlert {
        kind: "upstream_auth_rejected",
        severity: Severity::Critical,
        target: Some(("vault", &device.vault_id)),
        dedupe_key: &key,
        message: &message,
    };
    if let Err(error) = state.store.raise_alert(&alert).await {
        tracing::error!(%error, "failed to raise alert");
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;
    use crate::policy::route::ChangesFeed;

    fn headers(authorization: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(authorization).unwrap(),
        );
        headers
    }

    #[test]
    fn basic_credentials_are_parsed() {
        // alice-mac:obs_token
        let (login, token) =
            basic_credentials(&headers("Basic YWxpY2UtbWFjOm9ic190b2tlbg==")).unwrap();
        assert_eq!(login, "alice-mac");
        assert_eq!(token.as_str(), "obs_token");
        let (_, token) = basic_credentials(&headers("basic YWxpY2UtbWFjOm9ic190b2tlbg==")).unwrap();
        assert_eq!(token.as_str(), "obs_token");
    }

    #[test]
    fn bad_credentials_are_classified() {
        assert_eq!(
            basic_credentials(&HeaderMap::new()).unwrap_err(),
            AuthFailure::MissingCredentials
        );
        for value in ["Bearer abc", "Basic !!!", "Basic YWxpY2U=", "Basic"] {
            assert_eq!(
                basic_credentials(&headers(value)).unwrap_err(),
                AuthFailure::MalformedCredentials,
                "{value}"
            );
        }
    }

    #[test]
    fn server_uuid_is_stable_and_opaque() {
        let id = "01a277e1-648c-72d8-9984-e25d81f4f7a1";
        assert_eq!(server_uuid(id), server_uuid(id));
        assert_ne!(server_uuid(id), server_uuid("another"));
        assert_eq!(server_uuid(id).len(), 32);
        assert!(!server_uuid(id).contains("01a277e1"));
    }

    #[test]
    fn changes_feeds_get_longer_waits() {
        let feed = |feed, timeout_ms, heartbeat_ms| {
            Route::Changes(ChangesFeed {
                feed,
                timeout_ms,
                heartbeat_ms,
            })
        };
        assert_eq!(waits(Route::Doc), DEFAULT_WAIT);
        assert_eq!(waits(feed(Feed::Normal, Some(60_000), None)), DEFAULT_WAIT);
        assert_eq!(
            waits(feed(Feed::Longpoll, None, None)),
            Duration::from_secs(70)
        );
        assert_eq!(
            waits(feed(Feed::Longpoll, Some(30_000), Some(10_000))),
            Duration::from_secs(70)
        );
        assert_eq!(
            waits(feed(Feed::Continuous, None, Some(60_000))),
            Duration::from_secs(70)
        );
    }
}
