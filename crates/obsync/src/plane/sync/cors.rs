//! CORS for Obsidian clients. See `docs/04-sync-plane.md` §9.
//!
//! Preflight requests are answered before authentication. Origins are
//! matched exactly and echoed back; other origins get no CORS headers.

use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

const ALLOW_METHODS: &str = "GET, HEAD, POST, PUT, DELETE, OPTIONS";
const BASE_ALLOW_HEADERS: &[&str] = &["Authorization", "Content-Type", "Accept"];
const EXPOSE_HEADERS: &str = "ETag, Content-Type, Retry-After, X-Request-Id, X-Couch-Request-ID";
const MAX_AGE_SECS: &str = "600";

#[derive(Debug)]
pub struct Cors {
    origins: Vec<String>,
    allow_headers: HeaderValue,
}

impl Cors {
    pub fn new(origins: &[String], extra_headers: &[String]) -> Self {
        let allow_headers = BASE_ALLOW_HEADERS
            .iter()
            .copied()
            .chain(extra_headers.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(", ");
        Self {
            origins: origins.to_vec(),
            allow_headers: HeaderValue::from_str(&allow_headers).unwrap_or_else(|_| {
                HeaderValue::from_static("Authorization, Content-Type, Accept")
            }),
        }
    }

    fn allowed_origin(&self, headers: &HeaderMap) -> Option<HeaderValue> {
        let origin = headers.get(header::ORIGIN)?;
        let text = origin.to_str().ok()?;
        self.origins
            .iter()
            .any(|o| o == text)
            .then(|| origin.clone())
    }
}

pub async fn layer(State(cors): State<Arc<Cors>>, request: Request, next: Next) -> Response {
    let origin = cors.allowed_origin(request.headers());
    let preflight = request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);

    if preflight {
        let mut response = StatusCode::NO_CONTENT.into_response();
        let headers = response.headers_mut();
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
        if let Some(origin) = origin {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
                HeaderValue::from_static("true"),
            );
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static(ALLOW_METHODS),
            );
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                cors.allow_headers.clone(),
            );
            headers.insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static(MAX_AGE_SECS),
            );
        }
        return response;
    }

    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.append(header::VARY, HeaderValue::from_static("Origin"));
    if let Some(origin) = origin {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
        headers.insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static(EXPOSE_HEADERS),
        );
    }
    response
}
