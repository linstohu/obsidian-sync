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

use std::{sync::Arc, time::Duration};

use axum::{
    Extension, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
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
    domain::time::now_ms,
    observe::{
        self,
        metrics::{Metrics, Snapshot},
    },
    plane::{Plane, net},
    reconcile,
    service::{
        admin_auth::AdminAuth, backup_reminder::BackupReminder, events::EventBus,
        forwarding_check::ForwardingCheck, readiness::Readiness, sync_activity::SyncActivity,
        sync_auth_budget::SyncAuthGuard, sync_breaker::SyncBreaker, sync_limits::DeviceLimits,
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
    /// The sync plane's state sampled into `/metrics`.
    pub sync_activity: Arc<SyncActivity>,
    pub sync_limits: Arc<DeviceLimits>,
    pub metrics: Arc<Metrics>,
    /// Whether CouchDB is ready and the first reconciliation done.
    pub readiness: Arc<Readiness>,
}

/// Everything the admin plane needs at runtime.
#[derive(Debug)]
pub struct AdminState {
    pub store: Store,
    pub auth: AdminAuth,
    pub runtime: AdminRuntime,
    pub guard: Guard,
    pub events: EventBus,
    backup_reminder: BackupReminder,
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
        let forwarding = Arc::new(ForwardingCheck::new(store.clone(), "admin"));
        let backup_reminder = BackupReminder::new(store.clone(), config.storage.backup_reminder);
        Self {
            store,
            auth,
            runtime,
            guard: Guard::new(&config.admin).with_forwarding_check(forwarding),
            events: EventBus::new(),
            backup_reminder,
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
        .route(
            "/api/backup/reminder/dismiss",
            post(ops::dismiss_backup_reminder),
        )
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
        .route("/metrics", get(metrics))
        .route("/api/auth/login", post(auth::login))
        .merge(authenticated)
        .fallback(console::fallback)
        .with_state(Arc::clone(&state))
        .layer(middleware::from_fn_with_state(
            state.origins.clone(),
            browser::protect,
        ))
        .layer(middleware::from_fn_with_state(
            observe::http::Tracking {
                plane: Plane::Admin,
                metrics: None,
            },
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
    require_monitoring_access(&state, client, &headers).await?;
    let store_ok = state.store.ping().await.is_ok();
    let couch_ok = match &state.runtime.couch {
        Some(couch) => couch.version().await.is_ok(),
        None => true,
    };
    let not_ready = state.runtime.readiness.reason();
    let status = if store_ok && couch_ok && not_ready.is_none() {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let check = |ok: bool| if ok { "ok" } else { "unavailable" };
    let mut body = json!({
        "status": if status == StatusCode::OK { "ready" } else { "not_ready" },
        "checks": { "control_store": check(store_ok), "couchdb": check(couch_ok) },
    });
    if let Some(reason) = not_ready {
        body["reason"] = json!(reason.code);
        body["message"] = json!(reason.message);
    }
    Ok((status, Json(body)).into_response())
}

/// `/readyz` and `/metrics`: a session, or a client in
/// `admin.metrics_cidrs`.
async fn require_monitoring_access(
    state: &AdminState,
    client: Client,
    headers: &HeaderMap,
) -> Result<(), ApiError> {
    if !net::is_trusted(client.ip, &state.metrics_cidrs) {
        let token = auth::session_token(headers, client).ok_or_else(ApiError::unauthenticated)?;
        state
            .auth
            .session(&token)
            .await?
            .ok_or_else(ApiError::unauthenticated)?;
    }
    Ok(())
}

/// How long `/metrics` waits for CouchDB for `obsync_couchdb_up`.
const METRICS_COUCHDB_TIMEOUT: Duration = Duration::from_secs(2);

/// Prometheus metrics (docs/08 §8).
async fn metrics(
    State(state): State<Arc<AdminState>>,
    Extension(client): Extension<Client>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    require_monitoring_access(&state, client, &headers).await?;
    let runtime = &state.runtime;
    let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    let devices_online = state
        .store
        .device_counts(now_ms() - resources::ONLINE_WINDOW_MS)
        .await?
        .online;
    let couchdb_up = match &runtime.couch {
        Some(couch) => couch
            .clone()
            .with_timeout(METRICS_COUCHDB_TIMEOUT)
            .version()
            .await
            .is_ok(),
        None => false,
    };
    let snapshot = Snapshot {
        active_longpolls: runtime.sync_limits.active_longpolls(),
        sync_auth_failures: runtime.sync_activity.auth_failures(),
        admin_auth_failures: state.auth.failures(),
        sync_lockouts: count(runtime.sync_auth.lockouts().len()),
        admin_lockouts: count(state.auth.lockouts().len()),
        breaker_state: match runtime.breaker.view().state {
            "open" => 2,
            "half_open" => 1,
            _ => 0,
        },
        devices_online: u64::try_from(devices_online).unwrap_or(0),
        couchdb_up,
    };
    Ok((
        [(header::CONTENT_TYPE, observe::metrics::CONTENT_TYPE)],
        runtime.metrics.render(snapshot),
    )
        .into_response())
}
