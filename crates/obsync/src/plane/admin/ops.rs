//! Overview, system information, alerts and the audit log.
//! See `docs/05-admin-plane.md` §4.2, §4.6 and §4.7.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    AdminState,
    error::{ApiError, ErrorBody},
    extract::{ApiQuery, Context},
    resources::{DeviceView, ONLINE_WINDOW_MS},
};
use crate::service::sync_breaker::BreakerView;
use crate::{
    config::Config,
    domain::time::now_ms,
    reconcile::{MIN_COUCHDB_VERSION, NODE_CONFIG, version_supported},
    service::{
        Page,
        admin_auth::Session,
        backup_reminder::{BackupStatus, DismissError},
        fetch_size,
        readiness::NotReady,
    },
    store::{
        AlertFilter, AlertRow, AuditFilter, AuditRow, DeviceCounts, DeviceFilter, VaultCounts,
    },
};

type ApiResult<T> = Result<T, ApiError>;

/// Online devices listed on the overview.
const OVERVIEW_ONLINE_DEVICES: i64 = 20;

/// The configuration summary shown in the console. Secrets are never part
/// of the configuration (only `*_file` paths are), and those paths are
/// left out as well.
pub fn config_summary(config: &Config) -> Value {
    let mut couch_url = config.couchdb.url.clone();
    let _ = couch_url.set_username("");
    let _ = couch_url.set_password(None);
    let admin = &config.admin;
    json!({
        "sync": {
            "listen": config.sync.listen.to_string(),
            "public_url": config.sync.public_url,
            "trusted_proxies": config.sync.trusted_proxies,
            "max_request_body": config.sync.max_request_body.as_u64(),
        },
        "admin": {
            "listen": admin.listen.to_string(),
            "access": admin.access.to_string(),
            "public_url": admin.public_url,
            "allowed_cidrs": admin.allowed_cidrs,
            "trusted_proxies": admin.trusted_proxies,
            "metrics_cidrs": admin.metrics_cidrs,
            "session_idle_seconds": admin.session_idle.as_secs(),
            "session_max_seconds": admin.session_max.as_secs(),
            "reauth_window_seconds": admin.reauth_window.as_secs(),
        },
        "couchdb": {
            "url": couch_url,
            "admin_user": config.couchdb.admin_user,
        },
        "storage": {
            "path": config.storage.path,
            "audit_retention_days": config.storage.audit_retention.as_secs() / 86_400,
            "backup_reminder_days": config.storage.backup_reminder.as_secs() / 86_400,
        },
    })
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Health {
    control_store: &'static str,
    couchdb: &'static str,
    /// Why obsync is not ready yet (docs/02 §4.5); absent once ready.
    not_ready: Option<NotReady>,
}

async fn health(state: &AdminState) -> Health {
    let ok = |ok: bool| if ok { "ok" } else { "unavailable" };
    let couch = match &state.runtime.couch {
        Some(couch) => couch.version().await.is_ok(),
        None => true,
    };
    Health {
        control_store: ok(state.store.ping().await.is_ok()),
        couchdb: ok(couch),
        not_ready: state.runtime.readiness.reason(),
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Overview {
    health: Health,
    /// The backup reminder (docs/06 §3.1).
    backup: BackupStatus,
    /// The sync plane's circuit breaker.
    breaker: BreakerView,
    unacknowledged_alerts: i64,
    vaults: VaultCounts,
    devices: DeviceCounts,
    online_devices: Vec<DeviceView>,
}

#[utoipa::path(get, path = "/api/overview", tag = "system", responses((status = 200, body = Overview), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn overview(State(state): State<Arc<AdminState>>) -> ApiResult<Json<Overview>> {
    let online_since = now_ms() - ONLINE_WINDOW_MS;
    let online = DeviceFilter {
        online: Some(true),
        online_since,
        ..DeviceFilter::default()
    };
    let online_devices = state
        .store
        .devices_page(&online, None, OVERVIEW_ONLINE_DEVICES)
        .await?;
    Ok(Json(Overview {
        health: health(&state).await,
        backup: state.backup_reminder.status().await?,
        breaker: state.runtime.breaker.view(),
        unacknowledged_alerts: state.store.unacked_open_alerts().await?,
        vaults: state.store.vault_counts().await?,
        devices: state.store.device_counts(online_since).await?,
        online_devices: online_devices.into_iter().map(DeviceView::from).collect(),
    }))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NodeCheck {
    section: &'static str,
    key: &'static str,
    expected: &'static str,
    actual: Option<String>,
    ok: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CouchStatus {
    reachable: bool,
    version: Option<String>,
    version_supported: Option<bool>,
    minimum_version: String,
    /// Node settings the reconciler maintains; `null` when unreachable.
    node_config: Option<Vec<NodeCheck>>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SystemView {
    version: &'static str,
    config: Value,
    couchdb: CouchStatus,
    /// Why obsync is not ready yet (docs/02 §4.5); absent once ready.
    not_ready: Option<NotReady>,
    /// The backup reminder; absent when the control store cannot be read.
    backup: Option<BackupStatus>,
}

async fn system_view(state: &AdminState) -> SystemView {
    let minimum_version = format!("{}.{}", MIN_COUCHDB_VERSION.0, MIN_COUCHDB_VERSION.1);
    let couchdb = match &state.runtime.couch {
        None => CouchStatus {
            reachable: false,
            version: None,
            version_supported: None,
            minimum_version,
            node_config: None,
        },
        Some(couch) => {
            let version = couch.version().await.ok();
            let node_config = if version.is_some() {
                let mut checks = Vec::with_capacity(NODE_CONFIG.len());
                for (section, key, expected) in NODE_CONFIG {
                    let actual = couch.config(section, key).await.ok().flatten();
                    checks.push(NodeCheck {
                        section,
                        key,
                        expected,
                        ok: actual.as_deref() == Some(*expected),
                        actual,
                    });
                }
                Some(checks)
            } else {
                None
            };
            CouchStatus {
                reachable: version.is_some(),
                version_supported: version.as_deref().map(version_supported),
                version,
                minimum_version,
                node_config,
            }
        }
    };
    SystemView {
        version: env!("CARGO_PKG_VERSION"),
        config: state.config_summary.clone(),
        couchdb,
        not_ready: state.runtime.readiness.reason(),
        backup: state.backup_reminder.status().await.ok(),
    }
}

#[utoipa::path(get, path = "/api/system", tag = "system", responses((status = 200, body = SystemView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn system(State(state): State<Arc<AdminState>>) -> Json<SystemView> {
    Json(system_view(&state).await)
}

/// Starts a full reconciliation pass and reports the current state; the
/// pass itself runs in the background.
#[utoipa::path(post, path = "/api/system/check", tag = "system", responses((status = 200, description = "Full reconciliation started", body = SystemView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn system_check(State(state): State<Arc<AdminState>>) -> Json<SystemView> {
    if let Some(handle) = &state.runtime.reconcile {
        handle.full_pass();
    }
    Json(system_view(&state).await)
}

/// Dismisses a due backup reminder for one interval (docs/06 §3.1).
#[utoipa::path(post, path = "/api/backup/reminder/dismiss", tag = "system", responses((status = 200, description = "Dismissed until one interval from now", body = BackupStatus), (status = 409, description = "`not_due`: the reminder is not due or is off", body = ErrorBody), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn dismiss_backup_reminder(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
) -> ApiResult<Json<BackupStatus>> {
    match state
        .backup_reminder
        .dismiss(context.actor(&session.admin_id))
        .await
    {
        Ok(status) => Ok(Json(status)),
        Err(DismissError::NotDue) => Err(ApiError::new(
            StatusCode::CONFLICT,
            "not_due",
            "the backup reminder is not due",
        )),
        Err(DismissError::Store(error)) => Err(error.into()),
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct AlertQuery {
    open: Option<bool>,
    acked: Option<bool>,
    cursor: Option<String>,
    limit: Option<i64>,
}

#[utoipa::path(get, path = "/api/alerts", tag = "alerts", params(AlertQuery), responses((status = 200, body = Page<AlertRow>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn list_alerts(
    State(state): State<Arc<AdminState>>,
    ApiQuery(query): ApiQuery<AlertQuery>,
) -> ApiResult<Json<Page<AlertRow>>> {
    let fetched = fetch_size(query.limit);
    let rows = state
        .store
        .alerts_page(
            AlertFilter {
                open: query.open,
                acked: query.acked,
            },
            query.cursor.as_deref(),
            fetched,
        )
        .await?;
    Ok(Json(Page::from_rows(rows, fetched, |a| &a.id)))
}

#[utoipa::path(post, path = "/api/alerts/{id}/ack", tag = "alerts", params(("id" = String, Path, description = "Alert ID")), responses((status = 200, body = AlertRow), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn ack_alert(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> ApiResult<Json<AlertRow>> {
    let audit = context
        .actor(&session.admin_id)
        .audit("alert.acked")
        .target("alert", &id);
    let found = state
        .store
        .ack_alert(&id, &session.admin_id, &audit)
        .await?;
    if !found {
        return Err(ApiError::not_found());
    }
    let alert = state
        .store
        .alert(&id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(alert))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    /// Inclusive, ms since the epoch.
    from: Option<i64>,
    /// Exclusive, ms since the epoch.
    to: Option<i64>,
    actor_kind: Option<String>,
    actor_id: Option<String>,
    target_kind: Option<String>,
    target_id: Option<String>,
    /// Exact action, or a prefix ending in `.` such as `vault.`.
    action: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
}

#[utoipa::path(get, path = "/api/audit", tag = "audit", params(AuditQuery), responses((status = 200, body = Page<AuditRow>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn audit(
    State(state): State<Arc<AdminState>>,
    ApiQuery(query): ApiQuery<AuditQuery>,
) -> ApiResult<Json<Page<AuditRow>>> {
    let fetched = fetch_size(query.limit);
    let filter = AuditFilter {
        from: query.from,
        to: query.to,
        actor_kind: query.actor_kind.as_deref(),
        actor_id: query.actor_id.as_deref(),
        target_kind: query.target_kind.as_deref(),
        target_id: query.target_id.as_deref(),
        action: query.action.as_deref(),
    };
    let rows = state
        .store
        .audit_page(&filter, query.cursor.as_deref(), fetched)
        .await?;
    Ok(Json(Page::from_rows(rows, fetched, |a| &a.id)))
}
