//! Admin plane: console, management API and health endpoints.
//! See `docs/05-admin-plane.md`.

use axum::{
    Json, Router,
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::json;

use crate::{config::Config, observe, plane::Plane};

/// Builds the admin-plane router.
pub fn router(_config: &Config) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(
            Plane::Admin,
            observe::http::track,
        ))
}

/// Liveness: the process is up and serving.
async fn healthz() -> Response {
    Json(json!({ "status": "ok" })).into_response()
}

async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": { "code": "not_found", "message": "Not found." }
        })),
    )
        .into_response()
}
