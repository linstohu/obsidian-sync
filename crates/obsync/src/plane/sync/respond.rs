//! Gateway-generated responses, in CouchDB's `{"error", "reason"}` format so
//! that the plugin handles them as it would CouchDB's own.

use axum::{
    Json,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::json;

/// Realm advertised in `WWW-Authenticate`.
pub const REALM: &str = "obsync";

fn couch_error(status: StatusCode, error: &str, reason: &str) -> Response {
    (status, Json(json!({ "error": error, "reason": reason }))).into_response()
}

/// The single response for every authentication or authorisation failure.
pub fn unauthorized() -> Response {
    let mut response = couch_error(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "Name or password is incorrect.",
    );
    if let Ok(value) = format!("Basic realm=\"{REALM}\"").parse() {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

pub fn forbidden() -> Response {
    couch_error(
        StatusCode::FORBIDDEN,
        "forbidden",
        "This operation is not permitted.",
    )
}

/// A refused vault reset. The reason is shown by LiveSync, so it says what
/// to do instead.
pub fn reset_refused() -> Response {
    couch_error(
        StatusCode::FORBIDDEN,
        "forbidden",
        "This vault already holds data, so a device cannot reset it. \
         Ask the administrator to reset the vault, then overwrite the server again.",
    )
}

/// `GET /` for an authenticated device. Never forwarded: CouchDB's own
/// welcome document would reveal its version and UUID. PouchDB only uses
/// `uuid`, to name replication checkpoints, so it must be stable.
pub fn welcome(server_uuid: &str) -> Response {
    (
        StatusCode::OK,
        Json(json!({
            "couchdb": "Welcome",
            "version": COUCHDB_API_VERSION,
            "uuid": server_uuid,
            "vendor": { "name": "obsync", "version": env!("CARGO_PKG_VERSION") },
        })),
    )
        .into_response()
}

/// The CouchDB API level obsync presents to devices.
const COUCHDB_API_VERSION: &str = "3.5.0";

/// `PUT /{db}`: the database always exists; CouchDB's own answer.
pub fn file_exists() -> Response {
    couch_error(
        StatusCode::PRECONDITION_FAILED,
        "file_exists",
        "The database could not be created, the file already exists.",
    )
}

/// `DELETE /{db}` completed: CouchDB's own answer.
pub fn ok() -> Response {
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}

pub fn bad_request(reason: &str) -> Response {
    couch_error(StatusCode::BAD_REQUEST, "bad_request", reason)
}

pub fn too_large() -> Response {
    couch_error(
        StatusCode::PAYLOAD_TOO_LARGE,
        "too_large",
        "The request entity is too large.",
    )
}

/// CouchDB rejected the storage account: the gateway, not the device, is at
/// fault.
pub fn bad_gateway() -> Response {
    couch_error(
        StatusCode::BAD_GATEWAY,
        "bad_gateway",
        "The storage backend rejected the request; the server is repairing it.",
    )
}

/// The backend or the control store is unavailable; retry shortly.
pub fn unavailable(retry_after_secs: u64) -> Response {
    let mut response = couch_error(
        StatusCode::SERVICE_UNAVAILABLE,
        "unavailable",
        "The service is temporarily unavailable.",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, retry_after_secs.into());
    response
}

/// Per-device rate or concurrency limit (docs/04 §7).
pub fn too_many_requests(retry_after_secs: u64) -> Response {
    let mut response = couch_error(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_requests",
        "Too many requests from this device; try again shortly.",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, retry_after_secs.into());
    response
}

pub fn gateway_timeout() -> Response {
    couch_error(
        StatusCode::GATEWAY_TIMEOUT,
        "timeout",
        "The storage backend did not respond in time.",
    )
}
