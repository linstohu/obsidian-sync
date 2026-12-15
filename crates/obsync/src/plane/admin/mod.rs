//! Admin plane: console, management API and health endpoints.
//! See `docs/05-admin-plane.md`.
//!
//! Pipeline: entry guard (on accept and per request, in [`serve`]) →
//! request tracking → browser protections → session (API routes other
//! than login) → routes.

mod auth;
mod browser;
pub mod error;
mod extract;
pub mod guard;
mod serve;

pub use serve::serve;

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use ipnet::IpNet;
use serde_json::json;

pub use self::guard::Guard;
use self::{browser::Origins, error::ApiError, guard::Client};
use crate::{
    config::Config,
    couch::CouchAdmin,
    observe,
    plane::{Plane, net},
    service::admin_auth::AdminAuth,
    store::Store,
};

/// Everything the admin plane needs at runtime.
#[derive(Debug)]
pub struct AdminState {
    pub store: Store,
    pub auth: AdminAuth,
    /// Checked by `/readyz`; `None` in tests without CouchDB.
    pub couch: Option<CouchAdmin>,
    pub guard: Guard,
    origins: Origins,
    metrics_cidrs: Vec<IpNet>,
    reauth_window_ms: i64,
}

impl AdminState {
    pub fn new(config: &Config, store: Store, auth: AdminAuth, couch: Option<CouchAdmin>) -> Self {
        Self {
            store,
            auth,
            couch,
            guard: Guard::new(&config.admin),
            origins: Origins::new(config.admin.public_url.as_ref()),
            metrics_cidrs: config.admin.metrics_cidrs.clone(),
            reauth_window_ms: i64::try_from(config.admin.reauth_window.as_millis())
                .unwrap_or(i64::MAX),
        }
    }
}

/// Builds the admin-plane router. Requests must pass the entry guard first
/// (see [`serve`]), which attaches a [`guard::Client`].
pub fn router(state: Arc<AdminState>) -> Router {
    let authenticated = Router::new()
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/reauth", post(auth::reauth))
        .route("/api/auth/me", get(auth::current))
        .route("/api/auth/password", post(auth::change_password))
        .route("/api/auth/sessions", get(auth::sessions))
        .route("/api/auth/sessions/{id}", delete(auth::revoke_session))
        .route("/api/security/lockouts", get(auth::lockouts))
        .route("/api/security/lockouts/{key}", delete(auth::clear_lockout))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            auth::require_session,
        ));
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/api/auth/login", post(auth::login))
        .merge(authenticated)
        .fallback(not_found)
        .with_state(Arc::clone(&state))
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

/// Readiness: the control store and CouchDB answer. The first full
/// reconciliation runs before the listeners open, so it has completed by
/// the time this can be reached. Needs a session unless the client is in
/// `admin.metrics_cidrs`.
async fn readyz(
    State(state): State<Arc<AdminState>>,
    Extension(client): Extension<Client>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if !net::is_trusted(client.ip, &state.metrics_cidrs) {
        let token = auth::session_token(&headers, client).ok_or_else(ApiError::unauthenticated)?;
        state
            .auth
            .session(&token)
            .await?
            .ok_or_else(ApiError::unauthenticated)?;
    }
    let store_ok = state.store.ping().await.is_ok();
    let couch_ok = match &state.couch {
        Some(couch) => couch.version().await.is_ok(),
        None => true,
    };
    let status = if store_ok && couch_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let check = |ok: bool| if ok { "ok" } else { "unavailable" };
    Ok((
        status,
        Json(json!({
            "status": if status == StatusCode::OK { "ready" } else { "not_ready" },
            "checks": { "control_store": check(store_ok), "couchdb": check(couch_ok) },
        })),
    )
        .into_response())
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}
