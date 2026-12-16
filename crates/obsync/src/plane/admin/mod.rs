//! Admin plane: console, management API and health endpoints.
//! See `docs/05-admin-plane.md`.
//!
//! Pipeline: entry guard (on accept and per request, in [`serve`]) →
//! request tracking → browser protections → session (API routes other
//! than login) → routes.

mod auth;
mod browser;
mod console;
pub mod error;
pub mod events;
mod extract;
pub mod guard;
pub mod openapi;
mod ops;
mod resources;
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
use url::Url;

use crate::{
    config::Config,
    couch::CouchAdmin,
    crypto::MasterKey,
    observe,
    plane::{Plane, net},
    reconcile,
    service::{
        admin_auth::AdminAuth, events::EventBus, sync_auth_budget::SyncAuthGuard,
        sync_breaker::SyncBreaker,
    },
    store::Store,
};

/// Process-wide services the admin plane uses.
#[derive(Debug)]
pub struct AdminRuntime {
    /// Vault statistics and `/readyz`; `None` in tests without CouchDB.
    pub couch: Option<CouchAdmin>,
    /// Seals the storage-account passwords of new vaults.
    pub master_key: Arc<MasterKey>,
    /// Starts reconciliation after a change; `None` in tests.
    pub reconcile: Option<reconcile::Handle>,
    /// The sync plane's authentication failure budget, for its lockouts.
    pub sync_auth: Arc<SyncAuthGuard>,
    /// The sync plane's circuit breaker, for the overview.
    pub breaker: Arc<SyncBreaker>,
}

/// Everything the admin plane needs at runtime.
#[derive(Debug)]
pub struct AdminState {
    pub store: Store,
    pub auth: AdminAuth,
    pub runtime: AdminRuntime,
    pub guard: Guard,
    pub events: EventBus,
    config_summary: serde_json::Value,
    /// `sync.public_url`, written into device connection info.
    sync_url: Url,
    origins: Origins,
    metrics_cidrs: Vec<IpNet>,
    reauth_window_ms: i64,
}

impl AdminState {
    /// Current lockouts of both planes, sorted by key.
    pub fn lockouts(&self) -> Vec<crate::service::admin_auth::LockoutView> {
        let mut all = self.auth.lockouts();
        all.extend(self.runtime.sync_auth.lockouts());
        all.sort_by(|a, b| a.key.cmp(&b.key));
        all
    }

    pub fn new(config: &Config, store: Store, auth: AdminAuth, runtime: AdminRuntime) -> Self {
        Self {
            store,
            auth,
            runtime,
            guard: Guard::new(&config.admin),
            events: EventBus::new(),
            config_summary: ops::config_summary(config),
            sync_url: config.sync.public_url.clone(),
            origins: Origins::new(config.admin.public_url.as_ref()),
            metrics_cidrs: config.admin.metrics_cidrs.clone(),
            reauth_window_ms: i64::try_from(config.admin.reauth_window.as_millis())
                .unwrap_or(i64::MAX),
        }
    }

    /// Asks the reconciler to look at a vault now.
    fn reconcile(&self, vault_id: &str) {
        if let Some(handle) = &self.runtime.reconcile {
            handle.trigger(vault_id);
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
        .route(
            "/api/admins",
            get(resources::list_admins).post(resources::create_admin),
        )
        .route("/api/admins/{id}", delete(resources::delete_admin))
        .route(
            "/api/users",
            get(resources::list_users).post(resources::create_user),
        )
        .route(
            "/api/users/{id}",
            get(resources::get_user)
                .patch(resources::update_user)
                .delete(resources::delete_user),
        )
        .route(
            "/api/vaults",
            get(resources::list_vaults).post(resources::create_vault),
        )
        .route(
            "/api/vaults/{id}",
            get(resources::get_vault)
                .patch(resources::update_vault)
                .delete(resources::delete_vault),
        )
        .route("/api/vaults/{id}/reset", post(resources::reset_vault))
        .route("/api/vaults/{id}/compact", post(resources::compact_vault))
        .route(
            "/api/vaults/{id}/storage-accounts",
            get(resources::storage_accounts),
        )
        .route(
            "/api/vaults/{id}/storage-accounts/{account_id}/rotate",
            post(resources::rotate_storage_account),
        )
        .route(
            "/api/vaults/{id}/reconcile",
            post(resources::reconcile_vault),
        )
        .route(
            "/api/devices",
            get(resources::list_devices).post(resources::create_device),
        )
        .route(
            "/api/devices/{id}",
            get(resources::get_device)
                .patch(resources::update_device)
                .delete(resources::delete_device),
        )
        .route(
            "/api/devices/{id}/rotate-token",
            post(resources::rotate_device_token),
        )
        .route("/api/overview", get(ops::overview))
        .route("/api/events", get(events::stream))
        .route("/api/system", get(ops::system))
        .route("/api/system/check", post(ops::system_check))
        .route("/api/alerts", get(ops::list_alerts))
        .route("/api/alerts/{id}/ack", post(ops::ack_alert))
        .route("/api/audit", get(ops::audit))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            auth::require_session,
        ));
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/api/auth/login", post(auth::login))
        .merge(authenticated)
        .fallback(console::fallback)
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
    let couch_ok = match &state.runtime.couch {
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
