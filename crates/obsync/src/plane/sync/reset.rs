//! `DELETE /{db}`: LiveSync's "overwrite the server with this device"
//! deletes the remote database first. See `docs/04-sync-plane.md` §4.6.
//!
//! The request is never forwarded (the storage account may not delete
//! databases, and the CouchDB administrator never acts on the sync path).
//! When the vault holds no data, obsync asks the reconciler to reset it and
//! answers once the empty database is back; otherwise the device is refused
//! and only an administrator can reset the vault.

use std::{net::IpAddr, time::Duration};

use axum::{
    http::{HeaderMap, Method, StatusCode},
    response::Response,
};
use bytes::Bytes;
use http_body_util::{BodyExt as _, Full, Limited};

use super::{DEFAULT_WAIT, RETRY_AFTER_SECS, SyncState, respond, upstream_rejected};
use crate::{
    couch::forward::{Forward, ForwardError},
    domain::vault::VaultState,
    policy::reset as policy,
    service::{device_auth::AuthenticatedDevice, vaults},
};

/// How long the device waits for the reconciler to recreate the database.
const RESET_WAIT: Duration = Duration::from_secs(30);
const RESET_POLL: Duration = Duration::from_millis(200);
/// Upper bound for the `_all_docs` probe body (a handful of rows).
const PROBE_BODY_LIMIT: usize = 64 * 1024;

pub(super) async fn reset(
    state: &SyncState,
    device: &AuthenticatedDevice,
    ip: IpAddr,
    request_id: &str,
) -> Response {
    match holds_no_data(state, device, request_id).await {
        Ok(true) => {}
        Ok(false) => return refuse(state, device, ip, request_id).await,
        Err(response) => return response,
    }

    let ip_text = ip.to_string();
    let request = vaults::DeviceRequest {
        device_id: &device.device_id,
        vault_id: &device.vault_id,
        ip: Some(&ip_text),
        request_id: Some(request_id),
    };
    match vaults::reset_empty_by_device(&state.store, request).await {
        // `false`: another reset is already running; wait for it as well.
        Ok(requested) => {
            if requested {
                tracing::info!(vault_id = device.vault_id, "device reset an empty vault");
            }
        }
        Err(error) => {
            tracing::error!(%error, "failed to request a vault reset");
            return respond::unavailable(RETRY_AFTER_SECS);
        }
    }
    if let Some(handle) = &state.reconcile {
        handle.trigger(&device.vault_id);
    }
    wait_until_ready(state, &device.vault_id).await
}

/// Asks CouchDB, as the storage account, whether the vault holds anything
/// beyond LiveSync's system documents.
async fn holds_no_data(
    state: &SyncState,
    device: &AuthenticatedDevice,
    request_id: &str,
) -> Result<bool, Response> {
    let path = format!(
        "/{}/_all_docs?limit={}",
        device.couch_db,
        policy::PROBE_LIMIT
    );
    let result = state
        .upstream
        .send(Forward {
            method: Method::GET,
            path_and_query: &path,
            headers: HeaderMap::new(),
            body: Full::new(Bytes::new())
                .map_err(|never| match never {})
                .boxed_unsync(),
            username: &device.storage_username,
            password: &device.storage_password,
            request_id,
            header_timeout: DEFAULT_WAIT,
        })
        .await;
    let response = match result {
        Ok(response) => response,
        Err(ForwardError::Connect(error)) => {
            tracing::error!(%error, "CouchDB is unreachable");
            return Err(respond::unavailable(RETRY_AFTER_SECS));
        }
        Err(ForwardError::HeaderTimeout) => return Err(respond::gateway_timeout()),
        Err(error) => {
            tracing::warn!(%error, "vault probe failed");
            return Err(respond::bad_gateway());
        }
    };
    let status = response.status();
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        upstream_rejected(state, device, status).await;
        return Err(respond::bad_gateway());
    }
    if !status.is_success() {
        tracing::warn!(status = status.as_u16(), "unexpected vault probe status");
        return Err(respond::bad_gateway());
    }
    let body = match Limited::new(response.into_body(), PROBE_BODY_LIMIT)
        .collect()
        .await
    {
        Ok(collected) => collected.to_bytes(),
        Err(error) => {
            tracing::warn!(%error, "failed to read the vault probe");
            return Err(respond::bad_gateway());
        }
    };
    policy::holds_no_data(&body).map_err(|error| {
        tracing::warn!(%error, "vault probe");
        respond::bad_gateway()
    })
}

async fn refuse(
    state: &SyncState,
    device: &AuthenticatedDevice,
    ip: IpAddr,
    request_id: &str,
) -> Response {
    tracing::warn!(
        vault_id = device.vault_id,
        "refused a device reset: the vault holds data"
    );
    let ip_text = ip.to_string();
    let request = vaults::DeviceRequest {
        device_id: &device.device_id,
        vault_id: &device.vault_id,
        ip: Some(&ip_text),
        request_id: Some(request_id),
    };
    if let Err(error) = vaults::reset_refused(&state.store, request).await {
        tracing::error!(%error, "failed to audit a refused reset");
    }
    respond::reset_refused()
}

/// Polls the control store until the reconciler has brought the vault back
/// to `ready`. The store is the source of truth, so this also works when the
/// reset was requested by another process.
async fn wait_until_ready(state: &SyncState, vault_id: &str) -> Response {
    let deadline = tokio::time::Instant::now() + RESET_WAIT;
    loop {
        match state.store.vault_target(vault_id).await {
            Ok(Some(target)) => match VaultState::parse(&target.state) {
                Some(VaultState::Ready) => return respond::ok(),
                Some(VaultState::Resetting) => {}
                // Disabled or deleted meanwhile: the device loses access.
                _ => return respond::unavailable(RETRY_AFTER_SECS),
            },
            Ok(None) => return respond::unavailable(RETRY_AFTER_SECS),
            Err(error) => {
                tracing::error!(%error, "failed to read the vault state");
                return respond::unavailable(RETRY_AFTER_SECS);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            tracing::warn!(
                vault_id,
                "vault reset still running; asking the device to retry"
            );
            return respond::unavailable(RETRY_AFTER_SECS);
        }
        tokio::time::sleep(RESET_POLL).await;
    }
}
