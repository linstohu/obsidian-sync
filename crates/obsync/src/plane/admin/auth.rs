//! Login, sessions and re-authentication over HTTP: the session cookie,
//! the middleware that requires a session, and the `/api/auth/*` and
//! `/api/security/lockouts` handlers. See `docs/05-admin-plane.md` §4.1 and
//! `docs/03-security.md` §5.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use super::{
    AdminState,
    error::{ApiError, ErrorBody},
    extract::{ApiJson, Context},
    guard::Client,
};
use crate::service::admin_auth::{LockoutView, Session, SessionView};

/// Cookie name over HTTPS: `__Host-` binds it to this exact origin.
const SECURE_COOKIE: &str = "__Host-obsync_session";
/// Cookie name over plain HTTP (private mode only).
const PLAIN_COOKIE: &str = "obsync_session";

fn cookie_name(client: Client) -> &'static str {
    if client.https {
        SECURE_COOKIE
    } else {
        PLAIN_COOKIE
    }
}

fn cookie_attributes(client: Client) -> &'static str {
    if client.https {
        "Path=/; HttpOnly; SameSite=Strict; Secure"
    } else {
        "Path=/; HttpOnly; SameSite=Strict"
    }
}

/// The session token from the `Cookie` header, under the name that matches
/// how the request arrived.
pub fn session_token(headers: &HeaderMap, client: Client) -> Option<String> {
    let name = cookie_name(client);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, value)| *key == name && !value.is_empty())
        .map(|(_, value)| value.to_owned())
}

fn set_cookie(response: &mut Response, client: Client, value: &str, clear: bool) {
    let max_age = if clear { "; Max-Age=0" } else { "" };
    let cookie = format!(
        "{}={value}; {}{max_age}",
        cookie_name(client),
        cookie_attributes(client)
    );
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
}

/// Paths an administrator who must change their password may still use.
const ALLOWED_BEFORE_PASSWORD_CHANGE: &[&str] =
    &["/api/auth/me", "/api/auth/password", "/api/auth/logout"];

/// Middleware: requires a valid session and attaches it as an extension.
pub async fn require_session(
    State(state): State<Arc<AdminState>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(client) = request.extensions().get::<Client>().copied() else {
        return ApiError::internal().into_response();
    };
    let Some(token) = session_token(request.headers(), client) else {
        return ApiError::unauthenticated().into_response();
    };
    let session = match state.auth.session(&token).await {
        Ok(Some(session)) => session,
        Ok(None) => {
            let mut response = ApiError::unauthenticated().into_response();
            set_cookie(&mut response, client, "", true);
            return response;
        }
        Err(error) => return ApiError::from(error).into_response(),
    };
    if session.must_change_password
        && !ALLOWED_BEFORE_PASSWORD_CHANGE.contains(&request.uri().path())
    {
        return ApiError::password_change_required().into_response();
    }
    tracing::Span::current().record("admin_id", session.admin_id.as_str());
    let mut request = request;
    request.extensions_mut().insert(session);
    next.run(request).await
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Me {
    pub id: String,
    pub username: String,
    pub must_change_password: bool,
    pub session: CurrentSession,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CurrentSession {
    pub id: String,
    pub created_at: i64,
    /// Until when sensitive operations need no password; `null` if expired.
    pub reauth_until: Option<i64>,
}

fn me(state: &AdminState, session: &Session) -> Me {
    let reauth_until = state
        .auth
        .reauthenticated(session)
        .then(|| {
            session
                .reauth_at
                .map(|at| at.saturating_add(state.reauth_window_ms))
        })
        .flatten();
    Me {
        id: session.admin_id.clone(),
        username: session.username.clone(),
        must_change_password: session.must_change_password,
        session: CurrentSession {
            id: session.public_id(),
            created_at: session.created_at,
            reauth_until,
        },
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LoginBody {
    username: String,
    password: String,
}

#[utoipa::path(post, path = "/api/auth/login", tag = "auth", request_body = LoginBody,
    responses((status = 200, description = "Logged in; sets the session cookie", body = Me), (status = "default", description = "Error", body = ErrorBody)), security(()))]
pub async fn login(
    State(state): State<Arc<AdminState>>,
    context: Context,
    ApiJson(body): ApiJson<LoginBody>,
) -> Result<Response, ApiError> {
    let logged_in = state
        .auth
        .login(&body.username, &body.password, context.caller())
        .await?;
    tracing::Span::current().record("admin_id", logged_in.session.admin_id.as_str());
    let mut response = Json(me(&state, &logged_in.session)).into_response();
    set_cookie(&mut response, context.client, &logged_in.token, false);
    Ok(response)
}

#[utoipa::path(post, path = "/api/auth/logout", tag = "auth",
    responses((status = 204, description = "Logged out; clears the session cookie"), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn logout(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
) -> Result<Response, ApiError> {
    state.auth.logout(&session, context.caller()).await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    set_cookie(&mut response, context.client, "", true);
    Ok(response)
}

#[utoipa::path(get, path = "/api/auth/me", tag = "auth",
    responses((status = 200, body = Me), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn current(
    State(state): State<Arc<AdminState>>,
    Extension(session): Extension<Session>,
) -> Json<Me> {
    Json(me(&state, &session))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReauthBody {
    password: String,
}

#[utoipa::path(post, path = "/api/auth/reauth", tag = "auth", request_body = ReauthBody,
    responses((status = 200, body = Me), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn reauth(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    ApiJson(body): ApiJson<ReauthBody>,
) -> Result<Json<Me>, ApiError> {
    state
        .auth
        .reauth(&session, &body.password, context.caller())
        .await?;
    let session = Session {
        reauth_at: Some(crate::domain::time::now_ms()),
        ..session
    };
    Ok(Json(me(&state, &session)))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PasswordBody {
    current_password: String,
    new_password: String,
}

#[utoipa::path(post, path = "/api/auth/password", tag = "auth", request_body = PasswordBody,
    responses((status = 204, description = "Changed; other sessions ended"), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn change_password(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    ApiJson(body): ApiJson<PasswordBody>,
) -> Result<StatusCode, ApiError> {
    state
        .auth
        .change_password(
            &session,
            &body.current_password,
            &body.new_password,
            context.caller(),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/api/auth/sessions", tag = "auth",
    responses((status = 200, body = Vec<SessionView>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn sessions(
    State(state): State<Arc<AdminState>>,
    Extension(session): Extension<Session>,
) -> Result<Json<Vec<SessionView>>, ApiError> {
    Ok(Json(state.auth.sessions(&session).await?))
}

#[utoipa::path(delete, path = "/api/auth/sessions/{id}", tag = "auth",
    params(("id" = String, Path, description = "Public session ID")),
    responses((status = 204, description = "Ended"), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn revoke_session(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if state.auth.revoke(&session, &id, context.caller()).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

#[utoipa::path(get, path = "/api/security/lockouts", tag = "security",
    responses((status = 200, body = Vec<LockoutView>), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn lockouts(State(state): State<Arc<AdminState>>) -> Json<Vec<LockoutView>> {
    Json(state.lockouts())
}

#[utoipa::path(delete, path = "/api/security/lockouts/{key}", tag = "security",
    params(("key" = String, Path, description = "Lockout key: `admin_login:<ip>`, `sync_ip:<ip>` or `sync_login:<login>@<ip>`")),
    responses((status = 204, description = "Lifted"), (status = "default", description = "Error", body = ErrorBody)))]
pub async fn clear_lockout(
    State(state): State<Arc<AdminState>>,
    context: Context,
    Extension(session): Extension<Session>,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    let actor = context.actor(&session.admin_id);
    if state.auth.clear_lockout(&key, actor).await?
        || state.runtime.sync_auth.clear_lockout(&key, actor).await?
    {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;

    fn client(https: bool) -> Client {
        Client {
            ip: IpAddr::from([127, 0, 0, 1]),
            https,
        }
    }

    fn cookies(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(header::COOKIE, HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn the_cookie_name_follows_the_scheme() {
        let headers = cookies(&["a=1; obsync_session=plain", "__Host-obsync_session=secure"]);
        assert_eq!(
            session_token(&headers, client(false)).as_deref(),
            Some("plain")
        );
        assert_eq!(
            session_token(&headers, client(true)).as_deref(),
            Some("secure")
        );
        assert_eq!(
            session_token(&cookies(&["obsync_session="]), client(false)),
            None
        );
        assert_eq!(session_token(&HeaderMap::new(), client(false)), None);
    }

    #[test]
    fn set_cookie_attributes() {
        let mut response = StatusCode::OK.into_response();
        set_cookie(&mut response, client(true), "tok", false);
        set_cookie(&mut response, client(false), "", true);
        let values: Vec<_> = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|v| v.to_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            values,
            [
                "__Host-obsync_session=tok; Path=/; HttpOnly; SameSite=Strict; Secure",
                "obsync_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0",
            ]
        );
    }
}
