//! Admin plane: console, management API and health endpoints.
//! See `docs/05-admin-plane.md`.
//!
//! Pipeline: entry guard (on accept and per request, in [`serve`]) →
//! request tracking → browser protections → routes.

mod browser;
pub mod error;
pub mod guard;
mod serve;

pub use serve::serve;

use axum::{
    Json, Router, middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::json;

use self::{browser::Origins, error::ApiError, guard::Guard};
use crate::{config::Config, observe, plane::Plane, store::Store};

/// Everything the admin plane needs at runtime.
#[derive(Debug, Clone)]
pub struct AdminState {
    pub store: Store,
    pub guard: Guard,
    origins: Origins,
}

impl AdminState {
    pub fn new(config: &Config, store: Store) -> Self {
        Self {
            store,
            guard: Guard::new(&config.admin),
            origins: Origins::new(config.admin.public_url.as_ref()),
        }
    }
}

/// Builds the admin-plane router. Requests must pass the entry guard first
/// (see [`serve`]), which attaches a [`guard::Client`].
pub fn router(state: &AdminState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(
            state.origins.clone(),
            browser::protect,
        ))
        .layer(middleware::from_fn_with_state(
            Plane::Admin,
            observe::http::track,
        ))
}

/// Liveness: the process is up and serving.
async fn healthz() -> Response {
    Json(json!({ "status": "ok" })).into_response()
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}
