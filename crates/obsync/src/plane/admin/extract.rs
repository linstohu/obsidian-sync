//! Request extractors for admin handlers.

use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Query, Request},
    http::{header, request::Parts},
};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};

use super::{error::ApiError, guard::Client};
use crate::{
    observe::http::RequestId,
    service::{Actor, admin_auth::Caller},
};

/// A JSON body; malformed bodies become an [`ApiError`] (`invalid_body`).
#[derive(Debug)]
pub struct ApiJson<T>(pub T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(ApiError::new(
                rejection.status(),
                "invalid_body",
                rejection.body_text(),
            )),
        }
    }
}

/// Query parameters; malformed ones become an [`ApiError`]
/// (`invalid_query`).
#[derive(Debug)]
pub struct ApiQuery<T>(pub T);

impl<S, T> FromRequestParts<S> for ApiQuery<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(Self(value)),
            Err(rejection) => Err(ApiError::new(
                rejection.status(),
                "invalid_query",
                rejection.body_text(),
            )),
        }
    }
}

/// For `PATCH` fields that can be cleared: absent → `None`, `null` →
/// `Some(None)`, a value → `Some(Some(value))`. Use with
/// `#[serde(default, deserialize_with = "nullable")]`.
pub fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Who sent the request: the client admitted by the entry guard, plus the
/// request ID and user agent.
#[derive(Debug, Clone)]
pub struct Context {
    pub client: Client,
    pub ip: String,
    pub request_id: Option<String>,
    pub user_agent: Option<String>,
}

/// Longest user agent kept; the rest is cut off.
const MAX_USER_AGENT: usize = 256;

impl Context {
    pub fn caller(&self) -> Caller<'_> {
        Caller {
            ip: self.client.ip,
            user_agent: self.user_agent.as_deref(),
            request_id: self.request_id.as_deref(),
        }
    }

    pub fn actor<'a>(&'a self, admin_id: &'a str) -> Actor<'a> {
        Actor::Admin {
            id: admin_id,
            ip: Some(&self.ip),
            request_id: self.request_id.as_deref(),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Context {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let client = parts
            .extensions
            .get::<Client>()
            .copied()
            .ok_or_else(ApiError::internal)?;
        let user_agent = parts
            .headers
            .get(header::USER_AGENT)
            .and_then(|value| value.to_str().ok())
            .map(|ua| ua.chars().take(MAX_USER_AGENT).collect());
        Ok(Self {
            client,
            ip: client.ip.to_string(),
            request_id: parts
                .extensions
                .get::<RequestId>()
                .map(|id| id.0.to_string()),
            user_agent,
        })
    }
}
