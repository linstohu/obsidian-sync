//! Per-request middleware shared by both planes: assigns a fresh request ID,
//! opens a tracing span and writes one access-log line per request when its
//! response body has been sent (docs/08 §8).
//!
//! Request paths are deliberately not logged here: sync-plane paths contain
//! document IDs. The sync plane records its route category; the admin
//! plane's route template is taken from the router.
//!
//! Install with `axum::middleware::from_fn_with_state(tracking, observe::http::track)`
//! as a `Router::layer`, so that the matched route is known. With metrics,
//! it also counts the request, its duration and its body bytes; the plane
//! names the route through [`RouteSlot`].

use std::{
    net::IpAddr,
    pin::Pin,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::Instant,
};

use axum::{
    body::{Body, Bytes},
    extract::{MatchedPath, Request, State},
    http::{HeaderName, HeaderValue},
    middleware::Next,
    response::Response,
};
use hyper::body::Frame;
use tracing::{Instrument as _, Span};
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

/// The client address as the plane determined it (after trusted proxies);
/// a request extension set before this middleware runs, if known then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientIp(pub IpAddr);

/// Body bytes of one exchange.
#[derive(Debug, Default)]
struct ExchangeBytes {
    up: AtomicU64,
    down: AtomicU64,
}

/// A body that counts the bytes of its data frames.
struct Counted {
    inner: Body,
    direction: Direction,
    bytes: Arc<ExchangeBytes>,
    metrics: Option<Arc<Metrics>>,
    /// For response bodies: logs the request when dropped.
    completion: Option<Completion>,
}

impl Counted {
    fn wrap(
        inner: Body,
        direction: Direction,
        bytes: &Arc<ExchangeBytes>,
        metrics: Option<&Arc<Metrics>>,
        mut completion: Option<Completion>,
    ) -> Body {
        if let Some(completion) = &mut completion {
            // hyper may never poll a body that is already complete.
            completion.ended = hyper::body::Body::is_end_stream(&inner);
        }
        Body::new(Self {
            inner,
            direction,
            bytes: Arc::clone(bytes),
            metrics: metrics.cloned(),
            completion,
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
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    let n = u64::try_from(data.len()).unwrap_or(u64::MAX);
                    let counter = match self.direction {
                        Direction::Up => &self.bytes.up,
                        Direction::Down => &self.bytes.down,
                    };
                    counter.fetch_add(n, Ordering::Relaxed);
                    if let Some(metrics) = &self.metrics {
                        metrics.sync_bytes(self.direction, n);
                    }
                }
                let ended = self.inner.is_end_stream();
                if let Some(completion) = &mut self.completion {
                    completion.ended = ended;
                }
            }
            Poll::Ready(None) => {
                if let Some(completion) = &mut self.completion {
                    completion.ended = true;
                }
            }
            Poll::Ready(Some(Err(_))) | Poll::Pending => {}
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

/// Writes the request's log line when the response body is dropped: after
/// it was sent, or when the connection ended early.
struct Completion {
    span: Span,
    status: u16,
    started: Instant,
    latency_ms: f64,
    bytes: Arc<ExchangeBytes>,
    ended: bool,
}

impl Drop for Completion {
    fn drop(&mut self) {
        let status = self.status;
        let latency_ms = self.latency_ms;
        let duration_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        let bytes_up = self.bytes.up.load(Ordering::Relaxed);
        let bytes_down = self.bytes.down.load(Ordering::Relaxed);
        self.span.in_scope(|| {
            if self.ended {
                tracing::info!(
                    status,
                    latency_ms,
                    duration_ms,
                    bytes_up,
                    bytes_down,
                    "request completed"
                );
            } else {
                tracing::info!(
                    status,
                    latency_ms,
                    duration_ms,
                    bytes_up,
                    bytes_down,
                    aborted = true,
                    "request completed"
                );
            }
        });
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
        client_ip = tracing::field::Empty,
        device_id = tracing::field::Empty,
        vault_id = tracing::field::Empty,
        admin_id = tracing::field::Empty,
    );
    if let Some(ClientIp(ip)) = request.extensions().get::<ClientIp>() {
        span.record("client_ip", tracing::field::display(ip));
    }
    if plane == Plane::Admin {
        match request.extensions().get::<MatchedPath>() {
            Some(path) => span.record("route", path.as_str()),
            None => span.record("route", "console"),
        };
    }
    let slot = RouteSlot::default();
    if metrics.is_some() {
        request.extensions_mut().insert(slot.clone());
    }
    let bytes = Arc::new(ExchangeBytes::default());
    request =
        request.map(|body| Counted::wrap(body, Direction::Up, &bytes, metrics.as_ref(), None));
    let started = Instant::now();
    let mut response = next.run(request).instrument(span.clone()).await;
    let latency = started.elapsed();
    let status = response.status().as_u16();
    if let Some(metrics) = &metrics {
        metrics.sync_request(slot.get(), status, latency);
    }
    if let Ok(value) = HeaderValue::from_str(&id.to_string()) {
        response.headers_mut().insert(REQUEST_ID_HEADER, value);
    }
    let completion = Completion {
        span,
        status,
        started,
        latency_ms: latency.as_secs_f64() * 1000.0,
        bytes: Arc::clone(&bytes),
        ended: false,
    };
    response.map(|body| {
        Counted::wrap(
            body,
            Direction::Down,
            &bytes,
            metrics.as_ref(),
            Some(completion),
        )
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::{Router, middleware, routing::get};
    use futures_util::StreamExt as _;
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;

    use super::*;

    /// Captures formatted log output.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Captured {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    fn capture() -> (Captured, tracing::subscriber::DefaultGuard) {
        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        (captured, tracing::subscriber::set_default(subscriber))
    }

    fn app(plane: Plane) -> Router {
        Router::new()
            .route("/api/vaults/{id}", get(|| async { "x".repeat(100) }))
            .fallback(|| async { "console" })
            .layer(middleware::from_fn_with_state(
                Tracking {
                    plane,
                    metrics: None,
                },
                track,
            ))
    }

    fn request(path: &str, body: &'static str) -> Request {
        let mut request = Request::builder().uri(path).body(Body::from(body)).unwrap();
        request
            .extensions_mut()
            .insert(ClientIp("192.0.2.7".parse().unwrap()));
        request
    }

    #[tokio::test]
    async fn logs_once_the_body_is_sent_with_route_client_and_bytes() {
        let (logs, _guard) = capture();
        let response = app(Plane::Admin)
            .oneshot(request("/api/vaults/v1", ""))
            .await
            .unwrap();
        assert!(response.headers().contains_key(REQUEST_ID_HEADER));
        assert!(
            !logs.text().contains("request completed"),
            "logged too early"
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body.len(), 100);
        let text = logs.text();
        assert!(text.contains("request completed"), "{text}");
        assert!(text.contains(r#"route="/api/vaults/{id}""#), "{text}");
        assert!(text.contains("client_ip=192.0.2.7"), "{text}");
        assert!(text.contains("status=200"), "{text}");
        assert!(text.contains("bytes_down=100"), "{text}");
        assert!(text.contains("bytes_up=0"), "{text}");
        assert!(!text.contains("aborted"), "{text}");
        assert!(!text.contains("v1"), "the path must not be logged: {text}");
    }

    #[tokio::test]
    async fn admin_requests_without_a_route_are_the_console() {
        let (logs, _guard) = capture();
        let response = app(Plane::Admin)
            .oneshot(request("/vaults", ""))
            .await
            .unwrap();
        let _ = response.into_body().collect().await.unwrap();
        assert!(
            logs.text().contains(r#"route="console""#),
            "{}",
            logs.text()
        );
    }

    #[tokio::test]
    async fn sync_routes_are_left_to_the_plane() {
        let (logs, _guard) = capture();
        let response = app(Plane::Sync)
            .oneshot(request("/api/vaults/v1", ""))
            .await
            .unwrap();
        let _ = response.into_body().collect().await.unwrap();
        assert!(!logs.text().contains("route="), "{}", logs.text());
    }

    #[tokio::test]
    async fn a_body_dropped_early_is_logged_as_aborted() {
        let (logs, _guard) = capture();
        let streaming = Router::new()
            .route(
                "/",
                get(|| async {
                    let chunks = futures_util::stream::iter([Ok::<_, std::convert::Infallible>(
                        Bytes::from_static(b"first"),
                    )])
                    .chain(futures_util::stream::pending());
                    Body::from_stream(chunks)
                }),
            )
            .layer(middleware::from_fn_with_state(
                Tracking {
                    plane: Plane::Sync,
                    metrics: None,
                },
                track,
            ));
        let response = streaming.oneshot(request("/", "")).await.unwrap();
        let mut body = response.into_body();
        let first = body.frame().await.unwrap().unwrap();
        assert_eq!(first.data_ref().unwrap().as_ref(), b"first");
        drop(body);
        let text = logs.text();
        assert!(text.contains("aborted=true"), "{text}");
        assert!(text.contains("bytes_down=5"), "{text}");
    }
}
