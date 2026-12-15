//! API errors: `{"error": {"code", "message", "details"}}`.
//! `code` is stable and localised by the console; `message` is English and
//! meant for troubleshooting. See `docs/05-admin-plane.md` §3.

use std::{borrow::Cow, time::Duration};

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use crate::{
    domain::admin::{AdminRuleError, MIN_PASSWORD_CHARS},
    service::{ServiceError, admin_auth::AuthError},
    store::StoreError,
};

/// The error envelope, as documented in the OpenAPI specification.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ErrorDetail {
    /// Stable code the console localises, e.g. `invalid_credentials`.
    pub code: String,
    /// English, for troubleshooting only.
    pub message: String,
    pub details: Value,
}

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: Cow<'static, str>,
    pub details: Value,
    pub retry_after: Option<Duration>,
}

impl ApiError {
    pub fn new(
        status: StatusCode,
        code: &'static str,
        message: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            details: json!({}),
            retry_after: None,
        }
    }

    #[must_use]
    pub fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "Not found.")
    }

    pub fn origin_mismatch() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "origin_mismatch",
            "The request origin does not match the admin console.",
        )
    }

    pub fn unsupported_media_type() -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Request bodies must be application/json.",
        )
    }

    pub fn https_required() -> Self {
        Self::new(
            StatusCode::MISDIRECTED_REQUEST,
            "https_required",
            "The admin plane is public and must be reached over HTTPS through a trusted proxy.",
        )
    }

    pub fn unauthenticated() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            "Log in to continue.",
        )
    }

    pub fn password_change_required() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            "password_change_required",
            "Change the initial password before doing anything else.",
        )
    }

    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error.",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (
            self.status,
            Json(json!({
                "error": {
                    "code": self.code,
                    "message": self.message,
                    "details": self.details,
                }
            })),
        )
            .into_response();
        if let Some(retry_after) = self.retry_after {
            let seconds = retry_after.as_secs().max(1);
            if let Ok(value) = HeaderValue::from_str(&seconds.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
        }
        response
    }
}

impl From<ServiceError> for ApiError {
    fn from(error: ServiceError) -> Self {
        let bad = |code, message: String| Self::new(StatusCode::BAD_REQUEST, code, message);
        match error {
            ServiceError::Rule(rule) => {
                bad("invalid_field", rule.to_string()).with_details(json!({ "field": rule.field }))
            }
            ServiceError::AdminRule(rule) => {
                let message = rule.to_string();
                match rule {
                    AdminRuleError::InvalidUsername => bad("invalid_username", message),
                    AdminRuleError::PasswordTooShort => bad("password_too_short", message)
                        .with_details(json!({ "min_length": MIN_PASSWORD_CHARS })),
                    AdminRuleError::PasswordTooWeak(hint) => {
                        bad("password_too_weak", message).with_details(json!({ "hint": hint }))
                    }
                }
            }
            ServiceError::NotFound(what) => Self::new(
                StatusCode::NOT_FOUND,
                "not_found",
                format!("{what} not found"),
            ),
            ServiceError::Ambiguous(message) => {
                Self::new(StatusCode::CONFLICT, "ambiguous", message)
            }
            ServiceError::Conflict(message) => Self::new(StatusCode::CONFLICT, "conflict", message),
            ServiceError::Refused { code, message } => {
                Self::new(StatusCode::CONFLICT, code, message)
            }
            ServiceError::Store(StoreError::Conflict(what)) => Self::new(
                StatusCode::CONFLICT,
                "already_exists",
                format!("{what} already exists"),
            ),
            ServiceError::Unavailable(what) => {
                tracing::error!(what, "admin request failed: resource unavailable");
                Self::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "Temporarily unavailable; try again.",
                )
            }
            other => {
                tracing::error!(error = %other, "admin request failed");
                Self::internal()
            }
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        ServiceError::from(error).into()
    }
}

impl From<AuthError> for ApiError {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::InvalidCredentials => Self::new(
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                "Invalid username or password.",
            ),
            AuthError::Locked { retry_after } => {
                let mut error = Self::new(
                    StatusCode::TOO_MANY_REQUESTS,
                    "login_locked",
                    "Too many failed attempts from this address; try again later.",
                )
                .with_details(json!({ "retry_after_seconds": retry_after.as_secs().max(1) }));
                error.retry_after = Some(retry_after);
                error
            }
            AuthError::PasswordUnchanged => Self::new(
                StatusCode::BAD_REQUEST,
                "password_unchanged",
                "The new password must differ from the current one.",
            ),
            AuthError::Service(error) => error.into(),
        }
    }
}
