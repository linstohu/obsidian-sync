//! Serves the admin console (`web/dist`, embedded at build time).
//!
//! Hashed build assets under `assets/` are cached for a year; everything
//! else is revalidated. Paths that are not files fall back to
//! `index.html` so that the console's own routes survive a reload. When
//! the console was not built (`web/dist` missing at compile time), pages
//! answer with a short notice and the API keeps working.

use std::borrow::Cow;

use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

use super::error::ApiError;

#[derive(RustEmbed)]
// Relative to this crate's Cargo.toml.
#[folder = "../../web/dist"]
#[allow_missing = true]
struct Dist;

const INDEX: &str = "index.html";
const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const REVALIDATE: &str = "no-cache";
const NOT_BUILT: &str = "The admin console was not built into this binary.\n\
                         Build it with `pnpm install && pnpm build` in web/, then rebuild obsync.\n";

#[derive(Debug, Clone)]
pub struct Asset {
    pub data: Cow<'static, [u8]>,
    pub mime: String,
    pub sha256: [u8; 32],
}

fn embedded(path: &str) -> Option<Asset> {
    Dist::get(path).map(|file| Asset {
        mime: file.metadata.mimetype().to_owned(),
        sha256: file.metadata.sha256_hash(),
        data: file.data,
    })
}

/// Router fallback: API paths get a JSON 404, everything else the console.
pub async fn fallback(method: Method, uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path();
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::not_found().into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return ApiError::not_found().into_response();
    }
    respond(path, &headers, method == Method::HEAD, embedded)
}

/// Whether the last path segment looks like a file name, so that a
/// missing asset is a 404 rather than the console's index page.
fn looks_like_file(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .is_some_and(|name| name.contains('.'))
}

fn respond(
    path: &str,
    headers: &HeaderMap,
    head: bool,
    lookup: impl Fn(&str) -> Option<Asset>,
) -> Response {
    let relative = path.trim_start_matches('/');
    let (asset, cache) = match lookup(relative).filter(|_| !relative.is_empty()) {
        Some(asset) if relative.starts_with("assets/") => (asset, IMMUTABLE),
        Some(asset) => (asset, REVALIDATE),
        None if looks_like_file(relative) => return plain(StatusCode::NOT_FOUND, "Not found.\n"),
        None => match lookup(INDEX) {
            Some(index) => (index, REVALIDATE),
            None => return plain(StatusCode::NOT_FOUND, NOT_BUILT),
        },
    };
    let hash: String = asset.sha256[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let etag = format!("\"{hash}\"");
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|tag| tag.trim() == etag));
    let mut response = if matches {
        StatusCode::NOT_MODIFIED.into_response()
    } else if head {
        Response::new(Body::empty())
    } else {
        Response::new(Body::from(asset.data))
    };
    let out = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&etag) {
        out.insert(header::ETAG, value);
    }
    out.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if !matches && let Ok(value) = HeaderValue::from_str(&asset.mime) {
        out.insert(header::CONTENT_TYPE, value);
    }
    response
}

fn plain(status: StatusCode, text: &'static str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        text,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;

    use super::*;

    fn fake(path: &str) -> Option<Asset> {
        let (data, mime): (&'static [u8], &str) = match path {
            "index.html" => (b"<html>console</html>", "text/html"),
            "assets/index-abc.js" => (b"console.log(1)", "text/javascript"),
            "favicon.svg" => (b"<svg/>", "image/svg+xml"),
            _ => return None,
        };
        Some(Asset {
            data: Cow::Borrowed(data),
            mime: mime.to_owned(),
            sha256: [path.len() as u8; 32],
        })
    }

    async fn get(path: &str, headers: &HeaderMap) -> (StatusCode, HeaderMap, String) {
        let response = respond(path, headers, false, fake);
        let status = response.status();
        let headers = response.headers().clone();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, headers, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn serves_assets_with_long_caching() {
        let (status, headers, body) = get("/assets/index-abc.js", &HeaderMap::new()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "console.log(1)");
        assert_eq!(headers[header::CONTENT_TYPE], "text/javascript");
        assert_eq!(headers[header::CACHE_CONTROL], IMMUTABLE);

        let (_, headers, _) = get("/favicon.svg", &HeaderMap::new()).await;
        assert_eq!(headers[header::CACHE_CONTROL], REVALIDATE);
    }

    #[tokio::test]
    async fn console_routes_fall_back_to_the_index() {
        for path in ["/", "/vaults", "/vaults/0193-abc/devices"] {
            let (status, headers, body) = get(path, &HeaderMap::new()).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(body, "<html>console</html>", "{path}");
            assert_eq!(headers[header::CACHE_CONTROL], REVALIDATE, "{path}");
        }
    }

    #[tokio::test]
    async fn missing_files_are_not_found() {
        let (status, _, body) = get("/assets/gone-123.js", &HeaderMap::new()).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(!body.contains("console"));
    }

    #[tokio::test]
    async fn matching_etags_are_not_modified() {
        let (_, headers, _) = get("/assets/index-abc.js", &HeaderMap::new()).await;
        let mut conditional = HeaderMap::new();
        conditional.insert(header::IF_NONE_MATCH, headers[header::ETAG].clone());
        let (status, headers, body) = get("/assets/index-abc.js", &conditional).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert!(body.is_empty());
        assert!(!headers.contains_key(header::CONTENT_TYPE));
    }

    /// `allow_missing` would hide a wrong folder path, so check that a
    /// console built on disk is what gets embedded.
    #[test]
    fn embeds_the_built_console() {
        let built =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist/index.html");
        if built.exists() {
            let index = embedded(INDEX).expect("web/dist/index.html is embedded");
            assert_eq!(index.mime, "text/html");
        }
    }

    #[tokio::test]
    async fn an_unbuilt_console_says_so() {
        let response = respond("/", &HeaderMap::new(), false, |_| None);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("pnpm build"));
    }
}
