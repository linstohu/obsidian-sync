//! Browser protections for every admin-plane response.
//! See `docs/03-security.md` §5.5.
//!
//! - CSRF: every unsafe method needs an `Origin` equal to the admin
//!   console's origin; API request bodies must be `application/json`.
//! - Security headers: strict CSP, no framing, no sniffing, no referrer,
//!   HSTS over HTTPS; API responses are never cached.

use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, header},
    middleware::Next,
    response::{IntoResponse as _, Response},
};
use url::Url;

use super::{error::ApiError, guard::Client};

/// Scripts only from obsync itself. Inline styles are allowed because the
/// console's component library inserts `<style>` elements at run time;
/// see `docs/03-security.md`.
const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; base-uri 'none'; \
                   form-action 'self'; frame-ancestors 'none'; object-src 'none'";
const HSTS: &str = "max-age=31536000";

/// The admin console's origin: `admin.public_url` if configured, else the
/// scheme the browser used plus its `Host` header.
#[derive(Debug, Clone)]
pub struct Origins {
    configured: Option<String>,
}

impl Origins {
    pub fn new(public_url: Option<&Url>) -> Self {
        Self {
            configured: public_url.map(|url| url.origin().ascii_serialization()),
        }
    }

    fn expected(&self, client: Client, headers: &HeaderMap) -> Option<String> {
        if let Some(origin) = &self.configured {
            return Some(origin.clone());
        }
        let host = headers.get(header::HOST)?.to_str().ok()?;
        let scheme = if client.https { "https" } else { "http" };
        Some(format!("{scheme}://{host}"))
    }
}

/// Middleware; the request must carry the [`Client`] set by the guard.
pub async fn protect(State(origins): State<Origins>, request: Request, next: Next) -> Response {
    let Some(client) = request.extensions().get::<Client>().copied() else {
        tracing::error!("admin request reached the router without passing the entry guard");
        return ApiError::internal().into_response();
    };
    let is_api = request.uri().path().starts_with("/api/");

    if let Err(error) = check(&origins, client, &request, is_api) {
        return secure(error.into_response(), client, true);
    }
    secure(next.run(request).await, client, is_api)
}

fn check(
    origins: &Origins,
    client: Client,
    request: &Request,
    is_api: bool,
) -> Result<(), ApiError> {
    if is_safe(request.method()) {
        return Ok(());
    }
    let headers = request.headers();
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let expected = origins.expected(client, headers);
    if origin.is_none() || origin != expected.as_deref() {
        return Err(ApiError::origin_mismatch());
    }
    if is_api && has_body(headers) && !is_json(headers) {
        return Err(ApiError::unsupported_media_type());
    }
    Ok(())
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

fn has_body(headers: &HeaderMap) -> bool {
    headers.contains_key(header::TRANSFER_ENCODING)
        || headers
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|len| len.trim() != "0")
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
}

fn secure(mut response: Response, client: Client, no_store: bool) -> Response {
    let headers = response.headers_mut();
    let set = |headers: &mut HeaderMap, name, value: &'static str| {
        headers.insert(name, HeaderValue::from_static(value));
    };
    set(headers, header::CONTENT_SECURITY_POLICY, CSP);
    set(headers, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(headers, header::REFERRER_POLICY, "no-referrer");
    set(headers, header::X_FRAME_OPTIONS, "DENY");
    if client.https {
        set(headers, header::STRICT_TRANSPORT_SECURITY, HSTS);
    }
    if no_store {
        set(headers, header::CACHE_CONTROL, "no-store");
    }
    response
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use axum::{
        Router,
        body::Body,
        http::StatusCode,
        middleware,
        routing::{get, post},
    };
    use tower::ServiceExt as _;

    use super::*;

    fn client(https: bool) -> Client {
        Client {
            ip: IpAddr::from([127, 0, 0, 1]),
            https,
        }
    }

    fn app(origins: Origins) -> Router {
        Router::new()
            .route("/api/thing", post(|| async { "ok" }).get(|| async { "ok" }))
            .route("/", get(|| async { "page" }))
            .layer(middleware::from_fn_with_state(origins, protect))
    }

    async fn send(app: Router, request: Request) -> Response {
        app.oneshot(request).await.unwrap()
    }

    fn post_json(origin: Option<&str>, https: bool) -> Request {
        let mut builder = Request::post("/api/thing")
            .header(header::HOST, "127.0.0.1:8081")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, "2");
        if let Some(origin) = origin {
            builder = builder.header(header::ORIGIN, origin);
        }
        let mut request = builder.body(Body::from("{}")).unwrap();
        request.extensions_mut().insert(client(https));
        request
    }

    #[tokio::test]
    async fn same_origin_posts_pass() {
        let response = send(
            app(Origins::new(None)),
            post_json(Some("http://127.0.0.1:8081"), false),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(
            !response
                .headers()
                .contains_key(header::STRICT_TRANSPORT_SECURITY)
        );
    }

    #[tokio::test]
    async fn cross_or_missing_origin_is_refused() {
        for origin in [
            None,
            Some("http://evil.example"),
            Some("https://127.0.0.1:8081"),
        ] {
            let response = send(app(Origins::new(None)), post_json(origin, false)).await;
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{origin:?}");
        }
    }

    #[tokio::test]
    async fn configured_public_url_is_the_origin() {
        let url: Url = "https://admin.example.com/".parse().unwrap();
        let ok = send(
            app(Origins::new(Some(&url))),
            post_json(Some("https://admin.example.com"), true),
        )
        .await;
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(ok.headers()[header::STRICT_TRANSPORT_SECURITY], HSTS);
        // The Host header no longer decides.
        let refused = send(
            app(Origins::new(Some(&url))),
            post_json(Some("http://127.0.0.1:8081"), true),
        )
        .await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn api_bodies_must_be_json() {
        let mut request = post_json(Some("http://127.0.0.1:8081"), false);
        request.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        let response = send(app(Origins::new(None)), request).await;
        assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn every_response_carries_security_headers() {
        let mut request = Request::get("/").body(Body::empty()).unwrap();
        request.extensions_mut().insert(client(false));
        let response = send(app(Origins::new(None)), request).await;
        assert_eq!(response.status(), StatusCode::OK);
        let headers = response.headers();
        assert_eq!(headers[header::CONTENT_SECURITY_POLICY], CSP);
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
        assert!(!headers.contains_key(header::CACHE_CONTROL));
    }

    #[tokio::test]
    async fn requests_without_the_guard_are_refused() {
        let request = Request::get("/").body(Body::empty()).unwrap();
        let response = send(app(Origins::new(None)), request).await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }
}
