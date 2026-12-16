//! Per-request middleware shared by both planes: assigns a fresh request ID,
//! opens a tracing span and writes one access-log line per request.
//!
//! Request paths are deliberately not logged here: sync-plane paths contain
//! document IDs. Planes add their own sanitised route category instead.
//!
//! Install with `axum::middleware::from_fn_with_state(tracking, observe::http::track)`.
//! With metrics, it also counts the request, its duration and its body
//! bytes (docs/08 §8); the plane names the route through [`RouteSlot`].

use std::{
    pin::Pin,
    sync::{Arc, OnceLock},
    task::{Context, Poll},
    time::Instant,
};

use axum::{
    body::{Body, Bytes},
    extract::{Request, State},
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use hyper::body::Frame;
use tracing::Instrument as _;
use uuid::Uuid;

use super::metrics::{Direction, Metrics, NO_ROUTE};
use crate::plane::Plane;

/// The middleware's state: the plane, and metrics if they are recorded
/// for it.
#[derive(Debug, Clone)]
pub struct Tracking {
    pub plane: Plane,
    pub metrics: Option<Arc<Metrics>>,
}

/// Where a plane puts the request's route category for the metrics;
/// available as a request extension while metrics are recorded.
#[derive(Debug, Clone, Default)]
pub struct RouteSlot(Arc<OnceLock<&'static str>>);

impl RouteSlot {
    /// Sets the route category; only the first call counts.
    pub fn set(&self, route: &'static str) {
        let _ = self.0.set(route);
    }

    fn get(&self) -> &'static str {
        self.0.get().copied().unwrap_or(NO_ROUTE)
    }
}

/// A body that adds the size of each data frame to the metrics.
struct Counted {
    inner: Body,
    metrics: Arc<Metrics>,
    direction: Direction,
}

impl Counted {
    fn wrap(inner: Body, metrics: &Arc<Metrics>, direction: Direction) -> Body {
        Body::new(Self {
            inner,
            metrics: Arc::clone(metrics),
            direction,
        })
    }
}

impl hyper::body::Body for Counted {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        if let Poll::Ready(Some(Ok(frame))) = &polled
            && let Some(data) = frame.data_ref()
        {
            self.metrics.sync_bytes(
                self.direction,
                u64::try_from(data.len()).unwrap_or(u64::MAX),
            );
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.inner.size_hint()
    }
}

/// Response header carrying the request ID.
pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Request ID assigned by obsync; available as a request extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestId(pub Uuid);

/// Assigns a request ID, instruments the request and logs its outcome.
pub async fn track(
    State(Tracking { plane, metrics }): State<Tracking>,
    mut request: Request,
    next: Next,
) -> Response {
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
    let slot = RouteSlot::default();
    if let Some(metrics) = &metrics {
        request.extensions_mut().insert(slot.clone());
        request = request.map(|body| Counted::wrap(body, metrics, Direction::Up));
    }
    let started = Instant::now();
    let mut response = next.run(request).instrument(span.clone()).await;
    if let Some(metrics) = &metrics {
        metrics.sync_request(slot.get(), response.status().as_u16(), started.elapsed());
        response = response.map(|body| Counted::wrap(body, metrics, Direction::Down));
    }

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
