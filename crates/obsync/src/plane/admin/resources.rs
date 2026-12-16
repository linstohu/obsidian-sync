//! Management API for administrators, users, vaults and devices.
//! See `docs/05-admin-plane.md` §4.1, §4.3–4.5.
//!
//! Writes change only the desired state in the control store; the
//! reconciler is asked to act on vault changes right away.

use std::{sync::Arc, time::Duration};

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    AdminState,
    error::{ApiError, ErrorBody},
    extract::{ApiJson, ApiQuery, Context, nullable},
};
use crate::{
    domain::{
        Status,
        device::{Access, Platform},
        time::now_ms,
        vault::VaultState,
    },
    service::{
        Actor, Page, ServiceError,
        admin_auth::Session,
        admins,
        devices::{self, DeviceSpec, DeviceUpdate, IssuedDevice},
        users::{self, UserUpdate},
        vaults,
    },
    store::{AdminRow, DeviceFilter, DeviceSummary, StorageAccountView, UserSummary, VaultSummary},
};

/// A device counts as online when seen within this window. Activity is
/// written every 30 s and `_changes` long-polls last up to 60 s.
pub(super) const ONLINE_WINDOW_MS: i64 = 3 * 60 * 1000;

type ApiResult<T> = Result<T, ApiError>;

/// Sensitive operations need a password entered within the reauth window.
fn require_reauth(state: &AdminState, session: &Session) -> ApiResult<()> {
    if state.auth.reauthenticated(session) {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "reauth_required",
            "Enter your password again to continue.",
        ))
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    cursor: Option<String>,
    limit: Option<i64>,
}

#[derive(Debug, Clone, Copy, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusField {
    Active,
    Disabled,
}

impl From<StatusField> for Status {
    fn from(value: StatusField) -> Self {
        match value {
            StatusField::Active => Self::Active,
            StatusField::Disabled => Self::Disabled,
        }
    }
}

// ---------------------------------------------------------------- admins

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateAdminBody {
    username: String,
    /// Omit to generate one; the new administrator must change it.
    password: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedAdmin {
    admin: AdminRow,
    /// Present only when generated; shown once.
    generated_password: Option<String>,
}

#[utoipa::path(get, path = "/api/admins", tag = "admins", responses((status = 200, body = Page<AdminRow>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn list_admins(State(state): State<Arc<AdminState>>) -> ApiResult<Json<Page<AdminRow>>> {
    Ok(Json(Page {
        items: admins::list(&state.store).await?,
        next_cursor: None,
    }))
}

#[utoipa::path(post, path = "/api/admins", tag = "admins", request_body = CreateAdminBody, responses((status = 201, body = CreatedAdmin), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn create_admin(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    ApiJson(body): ApiJson<CreateAdminBody>,
) -> ApiResult<Response> {
    require_reauth(&state, &session)?;
    let set = admins::create(
        &state.store,
        state.auth.hasher(),
        context.actor(&session.admin_id),
        &body.username,
        body.password.as_deref(),
    )
    .await?;
    let admin = admins::get(&state.store, &set.admin_id).await?;
    let created = CreatedAdmin {
        admin,
        generated_password: set.generated_password.map(|p| p.to_string()),
    };
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

#[utoipa::path(delete, path = "/api/admins/{id}", tag = "admins", params(("id" = String, Path, description = "Administrator ID")), responses((status = 204, description = "Deleted"), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn delete_admin(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    require_reauth(&state, &session)?;
    admins::delete(
        &state.store,
        context.actor(&session.admin_id),
        &id,
        Some(&session.admin_id),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----------------------------------------------------------------- users

#[utoipa::path(get, path = "/api/users", tag = "users", params(PageQuery), responses((status = 200, body = Page<UserSummary>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn list_users(
    State(state): State<Arc<AdminState>>,
    ApiQuery(query): ApiQuery<PageQuery>,
) -> ApiResult<Json<Page<UserSummary>>> {
    Ok(Json(
        users::page(&state.store, query.cursor.as_deref(), query.limit).await?,
    ))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateUserBody {
    name: String,
    display_name: Option<String>,
    note: Option<String>,
}

#[utoipa::path(post, path = "/api/users", tag = "users", request_body = CreateUserBody, responses((status = 201, body = UserSummary), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn create_user(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    ApiJson(body): ApiJson<CreateUserBody>,
) -> ApiResult<Response> {
    let actor = context.actor(&session.admin_id);
    let user = users::create(
        &state.store,
        actor,
        &body.name,
        body.display_name.as_deref(),
    )
    .await?;
    let user = match body.note.as_deref() {
        Some(note) => {
            let update = UserUpdate {
                note: Some(Some(note)),
                ..UserUpdate::default()
            };
            users::update(&state.store, actor, &user.id, &update).await?
        }
        None => users::get(&state.store, &user.id).await?,
    };
    Ok((StatusCode::CREATED, Json(user)).into_response())
}

#[utoipa::path(get, path = "/api/users/{id}", tag = "users", params(("id" = String, Path, description = "User ID")), responses((status = 200, body = UserSummary), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn get_user(
    State(state): State<Arc<AdminState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<UserSummary>> {
    Ok(Json(users::get(&state.store, &id).await?))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateUserBody {
    display_name: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    note: Option<Option<String>>,
    status: Option<StatusField>,
}

#[utoipa::path(patch, path = "/api/users/{id}", tag = "users", request_body = UpdateUserBody, params(("id" = String, Path, description = "User ID")), responses((status = 200, body = UserSummary), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn update_user(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateUserBody>,
) -> ApiResult<Json<UserSummary>> {
    let update = UserUpdate {
        display_name: body.display_name.as_deref(),
        note: body.note.as_ref().map(Option::as_deref),
        status: body.status.map(Status::from),
    };
    Ok(Json(
        users::update(&state.store, context.actor(&session.admin_id), &id, &update).await?,
    ))
}

#[utoipa::path(delete, path = "/api/users/{id}", tag = "users", params(("id" = String, Path, description = "User ID")), responses((status = 204, description = "Deleted"), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn delete_user(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    require_reauth(&state, &session)?;
    users::delete(&state.store, context.actor(&session.admin_id), &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- vaults

/// CouchDB figures for a vault; absent while it has no database or when
/// CouchDB cannot be reached.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VaultStats {
    doc_count: Option<u64>,
    doc_del_count: Option<u64>,
    /// Bytes on disk, including old revisions until compaction.
    file_size: Option<u64>,
    /// Bytes of live data.
    active_size: Option<u64>,
    /// Compaction is in progress.
    compact_running: Option<bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VaultView {
    #[serde(flatten)]
    vault: VaultSummary,
    stats: Option<VaultStats>,
}

async fn with_stats(state: &AdminState, vault: VaultSummary) -> VaultView {
    let has_database = matches!(
        VaultState::parse(&vault.state),
        Some(VaultState::Ready | VaultState::Disabled)
    );
    let stats = match (&state.runtime.couch, has_database) {
        (Some(couch), true) => match couch.db_info(&vault.couch_db).await {
            Ok(Some(info)) => Some(stats_from(&info)),
            Ok(None) => None,
            Err(error) => {
                tracing::debug!(%error, vault = vault.id, "vault statistics unavailable");
                None
            }
        },
        _ => None,
    };
    VaultView { vault, stats }
}

fn stats_from(info: &Value) -> VaultStats {
    let number = |pointer: &str| info.pointer(pointer).and_then(Value::as_u64);
    VaultStats {
        doc_count: number("/doc_count"),
        doc_del_count: number("/doc_del_count"),
        file_size: number("/sizes/file"),
        active_size: number("/sizes/active"),
        compact_running: info.pointer("/compact_running").and_then(Value::as_bool),
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct VaultQuery {
    user_id: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
}

#[utoipa::path(get, path = "/api/vaults", tag = "vaults", params(VaultQuery), responses((status = 200, body = Page<VaultView>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn list_vaults(
    State(state): State<Arc<AdminState>>,
    ApiQuery(query): ApiQuery<VaultQuery>,
) -> ApiResult<Json<Page<VaultView>>> {
    let page = vaults::page(
        &state.store,
        query.user_id.as_deref(),
        query.cursor.as_deref(),
        query.limit,
    )
    .await?;
    let mut items = Vec::with_capacity(page.items.len());
    for vault in page.items {
        items.push(with_stats(&state, vault).await);
    }
    Ok(Json(Page {
        items,
        next_cursor: page.next_cursor,
    }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateVaultBody {
    user_id: String,
    name: String,
}

#[utoipa::path(post, path = "/api/vaults", tag = "vaults", request_body = CreateVaultBody, responses((status = 202, description = "Created; provisioning", body = VaultView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn create_vault(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    ApiJson(body): ApiJson<CreateVaultBody>,
) -> ApiResult<Response> {
    let (_, vault) = vaults::create_for_user_id(
        &state.store,
        &state.runtime.master_key,
        context.actor(&session.admin_id),
        &body.user_id,
        &body.name,
    )
    .await?;
    state.reconcile(&vault.id);
    let vault = vaults::get(&state.store, &vault.id).await?;
    Ok((StatusCode::ACCEPTED, Json(with_stats(&state, vault).await)).into_response())
}

#[utoipa::path(get, path = "/api/vaults/{id}", tag = "vaults", params(("id" = String, Path, description = "Vault ID")), responses((status = 200, body = VaultView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn get_vault(
    State(state): State<Arc<AdminState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<VaultView>> {
    let vault = vaults::get(&state.store, &id).await?;
    Ok(Json(with_stats(&state, vault).await))
}

#[derive(Debug, Clone, Copy, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VaultStateField {
    Ready,
    Disabled,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateVaultBody {
    name: Option<String>,
    /// `disabled` disables a ready vault; `ready` enables a disabled one.
    state: Option<VaultStateField>,
}

#[utoipa::path(patch, path = "/api/vaults/{id}", tag = "vaults", request_body = UpdateVaultBody, params(("id" = String, Path, description = "Vault ID")), responses((status = 200, body = VaultView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn update_vault(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateVaultBody>,
) -> ApiResult<Json<VaultView>> {
    let actor = context.actor(&session.admin_id);
    let mut vault = vaults::get(&state.store, &id).await?;
    if let Some(name) = body.name.as_deref() {
        vault = vaults::rename(&state.store, actor, &id, name).await?;
    }
    if let Some(target) = body.state {
        let enabled = matches!(target, VaultStateField::Ready);
        vault = vaults::set_enabled(&state.store, actor, &id, enabled).await?;
        state.reconcile(&id);
    }
    Ok(Json(with_stats(&state, vault).await))
}

#[utoipa::path(post, path = "/api/vaults/{id}/reset", tag = "vaults", params(("id" = String, Path, description = "Vault ID")), responses((status = 202, description = "Resetting", body = VaultView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn reset_vault(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    require_reauth(&state, &session)?;
    let vault = vaults::reset_by_id(&state.store, context.actor(&session.admin_id), &id).await?;
    state.reconcile(&id);
    Ok((StatusCode::ACCEPTED, Json(VaultView { vault, stats: None })).into_response())
}

#[utoipa::path(post, path = "/api/vaults/{id}/reconcile", tag = "vaults", params(("id" = String, Path, description = "Vault ID")), responses((status = 202, body = VaultView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn reconcile_vault(
    State(state): State<Arc<AdminState>>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let vault = vaults::get(&state.store, &id).await?;
    state.reconcile(&id);
    Ok((StatusCode::ACCEPTED, Json(VaultView { vault, stats: None })).into_response())
}

/// Longest wait for a compaction to finish before giving up on recording it.
const COMPACTION_WATCH: Duration = Duration::from_secs(30 * 60);
const COMPACTION_POLL: Duration = Duration::from_secs(2);

#[utoipa::path(post, path = "/api/vaults/{id}/compact", tag = "vaults", params(("id" = String, Path, description = "Vault ID")), responses((status = 202, description = "Compacting", body = VaultView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn compact_vault(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let vault = vaults::get(&state.store, &id).await?;
    if !matches!(
        VaultState::parse(&vault.state),
        Some(VaultState::Ready | VaultState::Disabled)
    ) {
        return Err(ApiError::from(ServiceError::Refused {
            code: "vault_state",
            message: format!(
                "vault `{}` is {}; cannot compact it",
                vault.name, vault.state
            ),
        }));
    }
    let couch = state
        .runtime
        .couch
        .clone()
        .ok_or_else(|| ApiError::from(ServiceError::Unavailable("CouchDB")))?;
    let couch_error = |error: crate::couch::CouchError| {
        tracing::warn!(%error, vault = id, "compaction could not start");
        ApiError::from(ServiceError::Unavailable("CouchDB"))
    };
    let info = couch
        .db_info(&vault.couch_db)
        .await
        .map_err(couch_error)?
        .ok_or_else(|| ApiError::from(ServiceError::Unavailable("CouchDB")))?;
    let before = stats_from(&info);
    if before.compact_running == Some(true) {
        return Err(ApiError::from(ServiceError::Conflict(
            "compaction is already running".to_owned(),
        )));
    }
    couch.compact(&vault.couch_db).await.map_err(couch_error)?;

    // Record the result once CouchDB is done, without holding the request.
    let store = state.store.clone();
    let db = vault.couch_db.clone();
    let vault_id = vault.id.clone();
    let admin_id = session.admin_id.clone();
    let ip = context.ip.clone();
    let request_id = context.request_id.clone();
    tokio::spawn(async move {
        let started = tokio::time::Instant::now();
        let after = loop {
            tokio::time::sleep(COMPACTION_POLL).await;
            match couch.db_info(&db).await {
                Ok(Some(info)) if info.pointer("/compact_running") != Some(&Value::Bool(true)) => {
                    break Some(stats_from(&info));
                }
                Ok(None) => break None,
                _ if started.elapsed() > COMPACTION_WATCH => break None,
                _ => {}
            }
        };
        let Some(after) = after else {
            tracing::warn!(vault = vault_id, "compaction result not recorded");
            return;
        };
        let actor = Actor::Admin {
            id: &admin_id,
            ip: Some(&ip),
            request_id: request_id.as_deref(),
        };
        let audit = actor
            .audit("vault.compacted")
            .target("vault", &vault_id)
            .detail(serde_json::json!({
                "file_size_before": before.file_size,
                "file_size_after": after.file_size,
            }));
        if let Err(error) = store.append_audit(&audit).await {
            tracing::error!(%error, "failed to record a compaction");
        }
    });

    let mut view = with_stats(&state, vault).await;
    if let Some(stats) = view.stats.as_mut() {
        stats.compact_running = Some(true);
    }
    Ok((StatusCode::ACCEPTED, Json(view)).into_response())
}

#[utoipa::path(get, path = "/api/vaults/{id}/storage-accounts", tag = "vaults", params(("id" = String, Path, description = "Vault ID")), responses((status = 200, body = Vec<StorageAccountView>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn storage_accounts(
    State(state): State<Arc<AdminState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<StorageAccountView>>> {
    Ok(Json(vaults::storage_accounts(&state.store, &id).await?))
}

#[utoipa::path(post, path = "/api/vaults/{id}/storage-accounts/{account_id}/rotate", tag = "vaults", params(("id" = String, Path, description = "Vault ID"), ("account_id" = String, Path, description = "Storage account ID")), responses((status = 202, description = "Rotation underway", body = Vec<StorageAccountView>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn rotate_storage_account(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path((id, account_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let accounts = vaults::rotate_storage_account(
        &state.store,
        &state.runtime.master_key,
        context.actor(&session.admin_id),
        &id,
        &account_id,
    )
    .await?;
    state.reconcile(&id);
    Ok((StatusCode::ACCEPTED, Json(accounts)).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteVaultBody {
    /// Must repeat the vault's name.
    confirm_name: String,
}

#[utoipa::path(delete, path = "/api/vaults/{id}", tag = "vaults", request_body = DeleteVaultBody, params(("id" = String, Path, description = "Vault ID")), responses((status = 202, description = "Deleting", body = VaultView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn delete_vault(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<DeleteVaultBody>,
) -> ApiResult<Response> {
    require_reauth(&state, &session)?;
    let vault = vaults::delete(
        &state.store,
        context.actor(&session.admin_id),
        &id,
        &body.confirm_name,
    )
    .await?;
    state.reconcile(&id);
    Ok((StatusCode::ACCEPTED, Json(VaultView { vault, stats: None })).into_response())
}

// --------------------------------------------------------------- devices

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DeviceView {
    #[serde(flatten)]
    device: DeviceSummary,
    online: bool,
}

impl From<DeviceSummary> for DeviceView {
    fn from(device: DeviceSummary) -> Self {
        let online = device
            .last_seen_at
            .is_some_and(|at| now_ms().saturating_sub(at) < ONLINE_WINDOW_MS);
        Self { device, online }
    }
}

/// What a person enters in Self-hosted LiveSync. Returned once only.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Connection {
    server_url: String,
    database: String,
    username: String,
    password: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DeviceWithConnection {
    device: DeviceView,
    connection: Connection,
}

async fn with_connection(
    state: &AdminState,
    issued: IssuedDevice,
) -> ApiResult<DeviceWithConnection> {
    let device = devices::get(&state.store, &issued.device_id).await?;
    let connection = issued.connection;
    Ok(DeviceWithConnection {
        device: device.into(),
        connection: Connection {
            server_url: connection.server_url,
            database: connection.database,
            username: connection.username,
            password: connection.password.to_string(),
        },
    })
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct DeviceQuery {
    user_id: Option<String>,
    vault_id: Option<String>,
    status: Option<StatusField>,
    online: Option<bool>,
    cursor: Option<String>,
    limit: Option<i64>,
}

#[utoipa::path(get, path = "/api/devices", tag = "devices", params(DeviceQuery), responses((status = 200, body = Page<DeviceView>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn list_devices(
    State(state): State<Arc<AdminState>>,
    ApiQuery(query): ApiQuery<DeviceQuery>,
) -> ApiResult<Json<Page<DeviceView>>> {
    let filter = DeviceFilter {
        user_id: query.user_id.as_deref(),
        vault_id: query.vault_id.as_deref(),
        status: query.status.map(|s| Status::from(s).as_str()),
        online: query.online,
        online_since: now_ms() - ONLINE_WINDOW_MS,
    };
    let page = devices::page(&state.store, &filter, query.cursor.as_deref(), query.limit).await?;
    Ok(Json(page.map(DeviceView::from)))
}

#[derive(Debug, Clone, Copy, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccessField {
    ReadWrite,
    ReadOnly,
}

impl From<AccessField> for Access {
    fn from(value: AccessField) -> Self {
        match value {
            AccessField::ReadWrite => Self::ReadWrite,
            AccessField::ReadOnly => Self::ReadOnly,
        }
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateDeviceBody {
    vault_id: String,
    name: String,
    /// `iphone`, `ipad`, `android`, `mac`, `windows`, `linux` or `other`.
    platform: Option<String>,
    access: Option<AccessField>,
    /// Omit to derive one from the user and device names.
    login: Option<String>,
}

#[utoipa::path(post, path = "/api/devices", tag = "devices", request_body = CreateDeviceBody, responses((status = 201, description = "Created; the connection info is shown only now", body = DeviceWithConnection), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn create_device(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    ApiJson(body): ApiJson<CreateDeviceBody>,
) -> ApiResult<Response> {
    let platform = body
        .platform
        .as_deref()
        .map(|value| {
            Platform::parse(value).ok_or_else(|| {
                ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_field",
                    "platform: unknown platform",
                )
                .with_details(serde_json::json!({ "field": "platform" }))
            })
        })
        .transpose()?;
    let spec = DeviceSpec {
        name: &body.name,
        platform,
        access: body.access.map_or(Access::ReadWrite, Access::from),
        login: body.login.as_deref(),
    };
    let issued = devices::create_in_vault(
        &state.store,
        context.actor(&session.admin_id),
        &state.sync_url,
        &body.vault_id,
        &spec,
    )
    .await?;
    let created = with_connection(&state, issued).await?;
    Ok((StatusCode::CREATED, Json(created)).into_response())
}

#[utoipa::path(get, path = "/api/devices/{id}", tag = "devices", params(("id" = String, Path, description = "Device ID")), responses((status = 200, body = DeviceView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn get_device(
    State(state): State<Arc<AdminState>>,
    Path(id): Path<String>,
) -> ApiResult<Json<DeviceView>> {
    Ok(Json(devices::get(&state.store, &id).await?.into()))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateDeviceBody {
    name: Option<String>,
    access: Option<AccessField>,
    status: Option<StatusField>,
}

#[utoipa::path(patch, path = "/api/devices/{id}", tag = "devices", request_body = UpdateDeviceBody, params(("id" = String, Path, description = "Device ID")), responses((status = 200, body = DeviceView), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn update_device(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
    ApiJson(body): ApiJson<UpdateDeviceBody>,
) -> ApiResult<Json<DeviceView>> {
    let update = DeviceUpdate {
        name: body.name.as_deref(),
        access: body.access.map(Access::from),
        status: body.status.map(Status::from),
    };
    let device =
        devices::update(&state.store, context.actor(&session.admin_id), &id, &update).await?;
    Ok(Json(device.into()))
}

#[utoipa::path(post, path = "/api/devices/{id}/rotate-token", tag = "devices", params(("id" = String, Path, description = "Device ID")), responses((status = 200, description = "New token; the old one stops working", body = DeviceWithConnection), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn rotate_device_token(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> ApiResult<Json<DeviceWithConnection>> {
    let issued = devices::rotate_token_by_id(
        &state.store,
        context.actor(&session.admin_id),
        &state.sync_url,
        &id,
    )
    .await?;
    Ok(Json(with_connection(&state, issued).await?))
}

#[utoipa::path(delete, path = "/api/devices/{id}", tag = "devices", params(("id" = String, Path, description = "Device ID")), responses((status = 204, description = "Deleted"), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn delete_device(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    devices::delete(&state.store, context.actor(&session.admin_id), &id).await?;
    Ok(StatusCode::NO_CONTENT)
}
