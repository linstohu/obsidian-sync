//! Streaming forward client: sends device requests to CouchDB with the
//! vault's storage account. Never holds CouchDB admin credentials.
//! See `docs/04-sync-plane.md` §5.

use std::{
    fmt,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request, Response, Uri, header};
use http_body_util::{LengthLimitError, combinators::UnsyncBoxBody};
use hyper::body::{Body, Frame, Incoming, SizeHint};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use tokio::time::Sleep;
use url::Url;

use super::transport::basic_auth;

pub type BoxError = Box<dyn std::error::Error + Send + Sync>;
/// Request body type accepted by [`Upstream`].
pub type ForwardBody = UnsyncBoxBody<Bytes, BoxError>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Hop-by-hop headers (RFC 9110 §7.6.1) plus legacy variants.
const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Request headers that carry client identity or proxy metadata.
const STRIPPED_REQUEST: &[&str] = &[
    "authorization",
    "proxy-authorization",
    "cookie",
    "forwarded",
    "host",
    "x-real-ip",
    "x-request-id",
];

/// Removes identity, proxy and hop-by-hop headers from a device request.
pub fn sanitize_request_headers(headers: &mut HeaderMap) {
    remove_connection_listed(headers);
    for name in HOP_BY_HOP.iter().chain(STRIPPED_REQUEST) {
        headers.remove(*name);
    }
    let prefixed: Vec<HeaderName> = headers
        .keys()
        .filter(|name| {
            let name = name.as_str();
            name.starts_with("x-auth-couchdb-") || name.starts_with("x-forwarded-")
        })
        .cloned()
        .collect();
    for name in prefixed {
        headers.remove(name);
    }
}

/// Removes cookies and hop-by-hop headers from a CouchDB response.
pub fn sanitize_response_headers(headers: &mut HeaderMap) {
    remove_connection_listed(headers);
    for name in HOP_BY_HOP {
        headers.remove(*name);
    }
    headers.remove(header::SET_COOKIE);
}

/// Headers named in `Connection` are hop-by-hop too.
fn remove_connection_listed(headers: &mut HeaderMap) {
    let listed: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| HeaderName::from_bytes(name.trim().as_bytes()).ok())
        .collect();
    for name in listed {
        headers.remove(name);
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ForwardError {
    #[error("cannot connect to CouchDB: {0}")]
    Connect(String),
    #[error("CouchDB did not respond in time")]
    HeaderTimeout,
    #[error("request body exceeds the limit")]
    BodyTooLarge,
    #[error("forwarding failed: {0}")]
    Other(String),
}

/// A request to forward. `path_and_query` is the raw, still-encoded
/// request target as received from the device.
pub struct Forward<'a> {
    pub method: Method,
    pub path_and_query: &'a str,
    pub headers: HeaderMap,
    pub body: ForwardBody,
    pub username: &'a str,
    pub password: &'a str,
    pub request_id: &'a str,
    pub header_timeout: Duration,
}

#[derive(Clone)]
pub struct Upstream {
    client: Client<HttpConnector, ForwardBody>,
    /// Base URL without a trailing slash.
    base: String,
}

impl fmt::Debug for Upstream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Upstream")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl Upstream {
    pub fn new(base: &Url) -> Self {
        let mut connector = HttpConnector::new();
        connector.set_connect_timeout(Some(CONNECT_TIMEOUT));
        connector.set_nodelay(true);
        let client = Client::builder(TokioExecutor::new())
            .pool_idle_timeout(Duration::from_secs(90))
            .build(connector);
        Self {
            client,
            base: base.as_str().trim_end_matches('/').to_owned(),
        }
    }

    pub async fn send(&self, forward: Forward<'_>) -> Result<Response<Incoming>, ForwardError> {
        let uri: Uri = format!("{}{}", self.base, forward.path_and_query)
            .parse()
            .map_err(|e: http::uri::InvalidUri| ForwardError::Other(e.to_string()))?;
        let mut headers = forward.headers;
        sanitize_request_headers(&mut headers);
        headers.insert(
            header::AUTHORIZATION,
            basic_auth(forward.username, forward.password),
        );
        if let Ok(value) = HeaderValue::from_str(forward.request_id) {
            headers.insert(HeaderName::from_static("x-request-id"), value);
        }

        let mut request = Request::builder()
            .method(forward.method)
            .uri(uri)
            .body(forward.body)
            .map_err(|e| ForwardError::Other(e.to_string()))?;
        *request.headers_mut() = headers;

        match tokio::time::timeout(forward.header_timeout, self.client.request(request)).await {
            Err(_) => Err(ForwardError::HeaderTimeout),
            Ok(Ok(response)) => Ok(response),
            Ok(Err(error)) => Err(classify(&error)),
        }
    }
}

fn classify(error: &hyper_util::client::legacy::Error) -> ForwardError {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(cause) = source {
        if cause.is::<LengthLimitError>() {
            return ForwardError::BodyTooLarge;
        }
        source = cause.source();
    }
    if error.is_connect() {
        ForwardError::Connect(chain(error))
    } else {
        ForwardError::Other(chain(error))
    }
}

fn chain(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

/// Ends the body with an error when no frame arrives for `timeout`.
pub struct IdleTimeout<B> {
    inner: B,
    timeout: Duration,
    sleep: Pin<Box<Sleep>>,
}

impl<B> IdleTimeout<B> {
    pub fn new(inner: B, timeout: Duration) -> Self {
        Self {
            inner,
            timeout,
            sleep: Box::pin(tokio::time::sleep(timeout)),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("upstream body idle for longer than {0:?}")]
pub struct IdleTimeoutError(Duration);

impl<B> Body for IdleTimeout<B>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<BoxError>,
{
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                let deadline = tokio::time::Instant::now() + this.timeout;
                this.sleep.as_mut().reset(deadline);
                Poll::Ready(Some(Ok(frame)))
            }
            Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(error.into()))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => match this.sleep.as_mut().poll(cx) {
                Poll::Ready(()) => Poll::Ready(Some(Err(Box::new(IdleTimeoutError(this.timeout))))),
                Poll::Pending => Poll::Pending,
            },
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::BodyExt as _;

    use super::*;

    #[test]
    fn identity_and_hop_by_hop_headers_are_stripped() {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("authorization", "Basic abc"),
            ("proxy-authorization", "Basic abc"),
            ("cookie", "AuthSession=x"),
            ("x-auth-couchdb-username", "admin"),
            ("x-auth-couchdb-roles", "_admin"),
            ("x-forwarded-for", "1.2.3.4"),
            ("x-forwarded-proto", "https"),
            ("forwarded", "for=1.2.3.4"),
            ("x-real-ip", "1.2.3.4"),
            ("host", "sync.example.com"),
            ("connection", "keep-alive, x-custom"),
            ("x-custom", "1"),
            ("te", "trailers"),
            ("x-request-id", "client-chosen"),
            ("content-type", "application/json"),
            ("accept", "application/json"),
            ("user-agent", "Obsidian"),
        ] {
            headers.append(
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
        }
        sanitize_request_headers(&mut headers);
        let mut left: Vec<&str> = headers.keys().map(HeaderName::as_str).collect();
        left.sort_unstable();
        assert_eq!(left, ["accept", "content-type", "user-agent"]);
    }

    #[test]
    fn cookies_are_stripped_from_responses() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::SET_COOKIE,
            HeaderValue::from_static("AuthSession=x"),
        );
        headers.insert(
            header::TRANSFER_ENCODING,
            HeaderValue::from_static("chunked"),
        );
        headers.insert(header::ETAG, HeaderValue::from_static("\"1-a\""));
        sanitize_response_headers(&mut headers);
        assert_eq!(headers.len(), 1);
        assert!(headers.contains_key(header::ETAG));
    }

    /// A body fed from a channel, to control when frames arrive.
    struct ChannelBody(tokio::sync::mpsc::Receiver<Bytes>);

    impl Body for ChannelBody {
        type Data = Bytes;
        type Error = BoxError;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
            self.0
                .poll_recv(cx)
                .map(|item| item.map(|bytes| Ok(Frame::data(bytes))))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn idle_bodies_time_out() {
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let mut body = IdleTimeout::new(ChannelBody(rx), Duration::from_secs(10));
        tx.send(Bytes::from_static(b"a")).await.unwrap();
        assert!(body.frame().await.unwrap().is_ok());
        // Nothing more arrives: the timer fires.
        let error = body.frame().await.unwrap().unwrap_err();
        assert!(error.is::<IdleTimeoutError>());
    }

    #[tokio::test(start_paused = true)]
    async fn active_bodies_do_not_time_out() {
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        let mut body = IdleTimeout::new(ChannelBody(rx), Duration::from_secs(10));
        for _ in 0..5 {
            tokio::time::advance(Duration::from_secs(8)).await;
            tx.send(Bytes::from_static(b"\n")).await.unwrap();
            assert!(body.frame().await.unwrap().is_ok());
        }
        drop(tx);
        assert!(body.frame().await.is_none());
    }
}
