//! The admin API's OpenAPI document, generated from the handlers. The
//! console's TypeScript types are generated from it (`obsync openapi`).

use utoipa::{
    Modify, OpenApi,
    openapi::security::{ApiKey, ApiKeyValue, SecurityScheme},
};

use super::{auth, events, ops, resources};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "obsync admin API",
        description = "Admin plane API. Errors use the `ErrorBody` envelope with a stable `code`. \
                       Writes require a same-origin `Origin` header; see docs/05-admin-plane.md."
    ),
    paths(
        auth::login,
        auth::logout,
        auth::current,
        auth::reauth,
        auth::change_password,
        auth::sessions,
        auth::revoke_session,
        auth::lockouts,
        auth::clear_lockout,
        resources::list_admins,
        resources::create_admin,
        resources::delete_admin,
        resources::list_users,
        resources::create_user,
        resources::get_user,
        resources::update_user,
        resources::delete_user,
        resources::list_vaults,
        resources::create_vault,
        resources::get_vault,
        resources::update_vault,
        resources::reset_vault,
        resources::compact_vault,
        resources::storage_accounts,
        resources::rotate_storage_account,
        resources::reconcile_vault,
        resources::delete_vault,
        resources::list_devices,
        resources::create_device,
        resources::get_device,
        resources::update_device,
        resources::rotate_device_token,
        resources::delete_device,
        ops::overview,
        ops::system,
        ops::system_check,
        ops::dismiss_backup_reminder,
        ops::list_alerts,
        ops::ack_alert,
        ops::audit,
        events::stream,
    ),
    modifiers(&SessionCookie),
    security(("session" = []))
)]
pub struct AdminApi;

struct SessionCookie;

impl Modify for SessionCookie {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::with_description(
                "obsync_session",
                "Session cookie; named `__Host-obsync_session` over HTTPS.",
            ))),
        );
    }
}

/// The document as pretty JSON with a trailing newline, as committed in
/// `web/openapi.json`.
pub fn document() -> Result<String, serde_json::Error> {
    let mut json = AdminApi::openapi().to_pretty_json()?;
    json.push('\n');
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `/api` route is documented, and nothing else is.
    #[test]
    fn covers_every_api_route() {
        let source = include_str!("mod.rs");
        let mut routed: Vec<&str> = source
            .split(".route(")
            .skip(1)
            .filter_map(|rest| rest.trim_start().strip_prefix('"')?.split('"').next())
            .filter(|path| path.starts_with("/api/"))
            .collect();
        routed.sort_unstable();
        routed.dedup();
        let api = AdminApi::openapi();
        let mut documented: Vec<&str> = api.paths.paths.keys().map(String::as_str).collect();
        documented.sort_unstable();
        assert_eq!(routed, documented);
    }

    #[test]
    fn committed_document_is_current() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/openapi.json");
        let committed = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            committed == document().unwrap(),
            "web/openapi.json is stale; run `cargo run -p obsync -- openapi > web/openapi.json`"
        );
    }
}
