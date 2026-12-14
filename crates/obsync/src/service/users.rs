//! Users.

use super::{Actor, ServiceError, new_id};
use crate::{
    domain::{self, user},
    store::{NewUser, Store, UserRow, UserSummary},
};

pub async fn create(
    store: &Store,
    actor: Actor<'_>,
    name: &str,
    display_name: Option<&str>,
) -> Result<UserRow, ServiceError> {
    user::validate_name(name)?;
    let display_name = domain::display_text("display name", display_name.unwrap_or(name))?;
    let id = new_id();
    store
        .insert_user(
            &NewUser {
                id: &id,
                name,
                display_name: &display_name,
            },
            &actor
                .audit("user.created")
                .target("user", &id)
                .detail(serde_json::json!({ "name": name })),
        )
        .await?;
    store
        .find_user_by_name(name)
        .await?
        .ok_or_else(|| ServiceError::NotFound(format!("user `{name}`")))
}

/// Finds a user by name. When `name` is `None` and exactly one user exists,
/// that user is returned, so single-user deployments never need to name it.
pub async fn resolve(store: &Store, name: Option<&str>) -> Result<UserRow, ServiceError> {
    if let Some(name) = name {
        return store
            .find_user_by_name(name)
            .await?
            .ok_or_else(|| ServiceError::NotFound(format!("user `{name}`")));
    }
    let mut users = store.list_user_rows().await?;
    match users.len() {
        0 => Err(ServiceError::NotFound(
            "user (none exist yet; create one first)".to_owned(),
        )),
        1 => Ok(users.remove(0)),
        _ => Err(ServiceError::Ambiguous(
            "several users exist; specify which one".to_owned(),
        )),
    }
}

pub async fn list(store: &Store) -> Result<Vec<UserSummary>, ServiceError> {
    Ok(store.list_users().await?)
}
