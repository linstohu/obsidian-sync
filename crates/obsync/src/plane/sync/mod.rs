//! Sync plane: serves Self-hosted LiveSync. See `docs/04-sync-plane.md`.
//!
//! Device authentication is not implemented yet, so every request is
//! rejected with the uniform 401 response — default deny from day one.

use axum::{
    Json, Router,
    http::{StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
};
use serde_json::json;

use crate::{config::Config, observe, plane::Plane};

/// Realm advertised in `WWW-Authenticate`.
pub const REALM: &str = "obsync";

/// Builds the sync-plane router.
pub fn router(_config: &Config) -> Router {
    Router::new()
        .fallback(unauthorized)
        .layer(middleware::from_fn_with_state(
            Plane::Sync,
            observe::http::track,
        ))
}

/// The single response used for every authentication or authorisation
/// failure, in CouchDB's error format.
pub async fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, format!("Basic realm=\"{REALM}\""))],
        Json(json!({
            "error": "unauthorized",
            "reason": "Name or password is incorrect.",
        })),
    )
        .into_response()
}
