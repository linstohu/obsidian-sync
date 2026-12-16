//! Minimal HTTP/1.1 plumbing shared by the CouchDB clients.

use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::{HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt as _, Full, Limited};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use url::Url;
use zeroize::Zeroizing;

use super::{CouchError, Unreachable};

/// Largest operations response read into memory.
const MAX_RESPONSE: usize = 4 * 1024 * 1024;

pub(super) type HttpClient = Client<HttpConnector, Full<Bytes>>;

pub(super) fn client() -> HttpClient {
    let mut connector = HttpConnector::new();
    connector.set_connect_timeout(Some(Duration::from_secs(5)));
    connector.set_nodelay(true);
    Client::builder(TokioExecutor::new())
        .pool_idle_timeout(Duration::from_secs(60))
        .build(connector)
}

/// A `Basic` authorization header, marked sensitive so that it is never
/// printed by `Debug` or captured by HTTP tracing.
pub fn basic_auth(username: &str, password: &str) -> HeaderValue {
    let credentials = Zeroizing::new(format!("{username}:{password}"));
    let encoded = Zeroizing::new(format!("Basic {}", STANDARD.encode(credentials.as_bytes())));
    // Base64 output is always a valid header value.
    let mut value =
        HeaderValue::from_str(&encoded).unwrap_or_else(|_| HeaderValue::from_static(""));
    value.set_sensitive(true);
    value
}

/// Builds `<base>/<segments...>`, percent-encoding each segment.
pub(super) fn url(base: &Url, segments: &[&str]) -> Result<Url, CouchError> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|()| CouchError::InvalidUrl("URL cannot be a base".to_owned()))?
        .pop_if_empty()
        .extend(segments);
    Ok(url)
}

pub(super) struct Response {
    pub status: StatusCode,
    pub body: Bytes,
}

pub(super) async fn send(
    client: &HttpClient,
    method: Method,
    url: &Url,
    auth: &HeaderValue,
    body: Option<&serde_json::Value>,
    timeout: Duration,
) -> Result<Response, CouchError> {
    let path = url.path().to_owned();
    let failed = |kind: Unreachable, reason: String| CouchError::Unreachable {
        kind,
        detail: format!("{method} {path}: {reason}"),
    };
    let unreachable = |reason: String| failed(Unreachable::Other, reason);

    let mut request = Request::builder()
        .method(method.clone())
        .uri(url.as_str())
        .header(header::AUTHORIZATION, auth.clone())
        .header(header::ACCEPT, "application/json");
    let payload = match body {
        Some(json) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Bytes::from(serde_json::to_vec(json).map_err(|e| unreachable(e.to_string()))?)
        }
        None => Bytes::new(),
    };
    let request = request
        .body(Full::new(payload))
        .map_err(|e| CouchError::InvalidUrl(e.to_string()))?;

    let exchange = async {
        let response = client
            .request(request)
            .await
            .map_err(|e| failed(classify(&e), error_chain(&e)))?;
        let status = response.status();
        let body = Limited::new(response.into_body(), MAX_RESPONSE)
            .collect()
            .await
            .map_err(|e| unreachable(format!("reading body: {e}")))?
            .to_bytes();
        Ok(Response { status, body })
    };
    tokio::time::timeout(timeout, exchange).await.map_err(|_| {
        failed(
            Unreachable::Timeout,
            format!("no response within {}s", timeout.as_secs()),
        )
    })?
}

/// `GET <url>` without credentials: the status, the `Server` header and
/// the body (at most [`MAX_RESPONSE`]).
pub(super) async fn get_anonymous(
    client: &HttpClient,
    url: &Url,
    timeout: Duration,
) -> Result<(StatusCode, Option<String>, Bytes), CouchError> {
    let path = url.path().to_owned();
    let failed = |kind: Unreachable, reason: String| CouchError::Unreachable {
        kind,
        detail: format!("GET {path}: {reason}"),
    };
    let request = Request::get(url.as_str())
        .body(Full::new(Bytes::new()))
        .map_err(|e| CouchError::InvalidUrl(e.to_string()))?;
    let exchange = async {
        let response = client
            .request(request)
            .await
            .map_err(|e| failed(classify(&e), error_chain(&e)))?;
        let status = response.status();
        let server = response
            .headers()
            .get(header::SERVER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = Limited::new(response.into_body(), MAX_RESPONSE)
            .collect()
            .await
            .map_err(|e| failed(Unreachable::Other, format!("reading body: {e}")))?
            .to_bytes();
        Ok((status, server, body))
    };
    tokio::time::timeout(timeout, exchange).await.map_err(|_| {
        failed(
            Unreachable::Timeout,
            format!("no response within {}s", timeout.as_secs()),
        )
    })?
}

/// Sorts a failed request by cause. hyper-util does not expose its connect
/// error type, so name resolution is recognised by its message ("dns
/// error") or by the resolver's own message; refusals and timeouts by the
/// kind of the underlying I/O error.
pub(super) fn classify(error: &(dyn std::error::Error + 'static)) -> Unreachable {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(cause) = current {
        let message = cause.to_string();
        if message.starts_with("dns error")
            || message.starts_with("failed to lookup address information")
        {
            return Unreachable::NameResolution;
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            match io.kind() {
                std::io::ErrorKind::ConnectionRefused => return Unreachable::Refused,
                std::io::ErrorKind::TimedOut => return Unreachable::Timeout,
                _ => {}
            }
        }
        current = cause.source();
    }
    Unreachable::Other
}

fn error_chain(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

/// CouchDB's `{"error": "...", "reason": "..."}`, best effort.
pub(super) fn reason(body: &[u8]) -> String {
    #[derive(serde::Deserialize)]
    struct ErrorBody {
        error: Option<String>,
        reason: Option<String>,
    }
    match serde_json::from_slice::<ErrorBody>(body) {
        Ok(ErrorBody { error, reason }) => [error, reason]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(": "),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(base: &str, timeout: Duration) -> CouchError {
        let base = Url::parse(base).unwrap();
        send(
            &client(),
            Method::GET,
            &url(&base, &[]).unwrap(),
            &basic_auth("admin", "secret"),
            None,
            timeout,
        )
        .await
        .err()
        .expect("request must fail")
    }

    fn kind(error: &CouchError) -> Unreachable {
        match error {
            CouchError::Unreachable { kind, .. } => *kind,
            other => panic!("expected Unreachable, got {other}"),
        }
    }

    #[tokio::test]
    async fn refused_connection_is_classified() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let error = get(&format!("http://127.0.0.1:{port}/"), Duration::from_secs(5)).await;
        assert_eq!(kind(&error), Unreachable::Refused, "{error}");
        assert!(
            error.to_string().contains("(connection refused)"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn unresolvable_host_is_classified() {
        // `.invalid` never resolves (RFC 2606).
        let error = get("http://couchdb.invalid:5984/", Duration::from_secs(10)).await;
        assert_eq!(kind(&error), Unreachable::NameResolution, "{error}");
    }

    #[tokio::test]
    async fn silent_server_times_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            // Accept and hold the connection without answering.
            let (_socket, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let error = get(
            &format!("http://127.0.0.1:{port}/"),
            Duration::from_millis(300),
        )
        .await;
        assert_eq!(kind(&error), Unreachable::Timeout, "{error}");
        server.abort();
    }

    #[test]
    fn io_kinds_in_the_source_chain_are_classified() {
        #[derive(Debug, thiserror::Error)]
        #[error("tcp connect error")]
        struct Wrapper(#[source] std::io::Error);

        let timed_out = Wrapper(std::io::Error::from(std::io::ErrorKind::TimedOut));
        assert_eq!(classify(&timed_out), Unreachable::Timeout);
        let reset = Wrapper(std::io::Error::from(std::io::ErrorKind::ConnectionReset));
        assert_eq!(classify(&reset), Unreachable::Other);
        let resolver = std::io::Error::other(
            "failed to lookup address information: Temporary failure in name resolution",
        );
        assert_eq!(classify(&resolver), Unreachable::NameResolution);
    }

    #[test]
    fn urls_are_encoded_per_segment() {
        let base = Url::parse("http://couchdb:5984/").unwrap();
        assert_eq!(
            url(&base, &["_users", "org.couchdb.user:sa_1"])
                .unwrap()
                .as_str(),
            "http://couchdb:5984/_users/org.couchdb.user:sa_1"
        );
        let prefixed = Url::parse("http://couchdb:5984/couch").unwrap();
        assert_eq!(
            url(&prefixed, &["a/b"]).unwrap().as_str(),
            "http://couchdb:5984/couch/a%2Fb"
        );
    }

    #[test]
    fn basic_auth_is_sensitive() {
        let value = basic_auth("sa_1", "secret");
        assert!(value.is_sensitive());
        assert_eq!(value.to_str().unwrap(), "Basic c2FfMTpzZWNyZXQ=");
        assert!(!format!("{value:?}").contains("c2Ff"));
    }

    #[test]
    fn reasons() {
        assert_eq!(
            reason(br#"{"error":"not_found","reason":"missing"}"#),
            "not_found: missing"
        );
        assert_eq!(reason(b"<html>"), "");
    }
}
