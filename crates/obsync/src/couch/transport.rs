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

use super::CouchError;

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
    let unreachable =
        |reason: String| CouchError::Unreachable(format!("{method} {path}: {reason}"));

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
            .map_err(|e| unreachable(error_chain(&e)))?;
        let status = response.status();
        let body = Limited::new(response.into_body(), MAX_RESPONSE)
            .collect()
            .await
            .map_err(|e| unreachable(format!("reading body: {e}")))?
            .to_bytes();
        Ok(Response { status, body })
    };
    tokio::time::timeout(timeout, exchange)
        .await
        .map_err(|_| unreachable(format!("timed out after {}s", timeout.as_secs())))?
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
