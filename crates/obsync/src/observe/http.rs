//! Per-request middleware shared by both planes: assigns a fresh request ID,
//! opens a tracing span and writes one access-log line per request.
//!
//! Request paths are deliberately not logged here: sync-plane paths contain
//! document IDs. Planes add their own sanitised route category instead.
//!
//! Install with `axum::middleware::from_fn_with_state(plane, observe::http::track)`.

use std::time::Instant;

use axum::{
    extract::{Request, State},
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use tracing::Instrument as _;
use uuid::Uuid;

use crate::plane::Plane;

/// Response header carrying the request ID.
pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Request ID assigned by obsync; available as a request extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestId(pub Uuid);

/// Assigns a request ID, instruments the request and logs its outcome.
pub async fn track(State(plane): State<Plane>, mut request: Request, next: Next) -> Response {
    // Never trust a client-supplied request ID.
    request.headers_mut().remove(&REQUEST_ID_HEADER);
    let id = Uuid::now_v7();
    request.extensions_mut().insert(RequestId(id));

    let span = tracing::info_span!(
        "request",
        plane = %plane,
        request_id = %id,
        method = %request.method(),
        route = tracing::field::Empty,
        device_id = tracing::field::Empty,
    );
    let started = Instant::now();
    let mut response = next.run(request).instrument(span.clone()).await;

    if let Ok(value) = HeaderValue::from_str(&id.to_string()) {
        response.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    span.in_scope(|| {
        tracing::info!(
            status = response.status().as_u16(),
            latency_ms = started.elapsed().as_secs_f64() * 1000.0,
            "request completed",
        );
    });
    response
}
