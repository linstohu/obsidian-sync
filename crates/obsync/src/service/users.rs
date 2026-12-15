//! Users.

use super::{Actor, Page, ServiceError, fetch_size, new_id};
use crate::{
    domain::{self, Status, user},
    store::{NewUser, Store, UserChanges, UserDeletion, UserRow, UserSummary},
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

pub async fn page(
    store: &Store,
    cursor: Option<&str>,
    limit: Option<i64>,
) -> Result<Page<UserSummary>, ServiceError> {
    let fetched = fetch_size(limit);
    let rows = store.users_page(cursor, fetched).await?;
    Ok(Page::from_rows(rows, fetched, |u| &u.id))
}

pub async fn get(store: &Store, id: &str) -> Result<UserSummary, ServiceError> {
    store
        .user(id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("user".to_owned()))
}

/// Requested changes to a user; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct UserUpdate<'a> {
    pub display_name: Option<&'a str>,
    /// `Some(None)` or an empty note clears it.
    pub note: Option<Option<&'a str>>,
    pub status: Option<Status>,
}

/// Renames, annotates, disables or enables a user. Disabling takes effect
/// on the next request of each of the user's devices.
pub async fn update(
    store: &Store,
    actor: Actor<'_>,
    id: &str,
    update: &UserUpdate<'_>,
) -> Result<UserSummary, ServiceError> {
    let display_name = update
        .display_name
        .map(|name| domain::display_text("display_name", name))
        .transpose()?;
    let note = match update.note {
        Some(Some(note)) => Some(domain::note_text(note)?),
        Some(None) => Some(None),
        None => None,
    };
    let changes = UserChanges {
        display_name: display_name.as_deref(),
        note: note.as_ref().map(Option::as_deref),
        status: update.status.map(Status::as_str),
    };
    let audit = actor
        .audit("user.updated")
        .target("user", id)
        .detail(serde_json::json!({
            "display_name": changes.display_name,
            "note_changed": changes.note.is_some(),
            "status": changes.status,
        }));
    if !store.update_user(id, &changes, &audit).await? {
        return Err(ServiceError::NotFound("user".to_owned()));
    }
    get(store, id).await
}

/// Deletes a user who owns no vaults.
pub async fn delete(store: &Store, actor: Actor<'_>, id: &str) -> Result<(), ServiceError> {
    let user = get(store, id).await?;
    let audit = actor
        .audit("user.deleted")
        .target("user", id)
        .detail(serde_json::json!({ "name": user.name }));
    match store.delete_user(id, &audit).await? {
        UserDeletion::Deleted => Ok(()),
        UserDeletion::NotFound => Err(ServiceError::NotFound("user".to_owned())),
        UserDeletion::HasVaults => Err(ServiceError::Refused {
            code: "user_has_vaults",
            message: "delete the user's vaults first".to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn update_page_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let mut ids = Vec::new();
        for name in ["alice", "bob", "carol"] {
            ids.push(create(&store, Actor::Cli, name, None).await.unwrap().id);
        }

        let first = page(&store, None, Some(2)).await.unwrap();
        assert_eq!(first.items.len(), 2);
        let second = page(&store, first.next_cursor.as_deref(), Some(2))
            .await
            .unwrap();
        assert_eq!(second.items.len(), 1);
        assert!(second.next_cursor.is_none());

        let updated = update(
            &store,
            Actor::Cli,
            &ids[0],
            &UserUpdate {
                display_name: Some(" Alice A. "),
                note: Some(Some("laptop + phone")),
                status: Some(Status::Disabled),
            },
        )
        .await
        .unwrap();
        assert_eq!(updated.display_name, "Alice A.");
        assert_eq!(updated.note.as_deref(), Some("laptop + phone"));
        assert_eq!(updated.status, "disabled");
        let cleared = update(
            &store,
            Actor::Cli,
            &ids[0],
            &UserUpdate {
                note: Some(None),
                ..UserUpdate::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(cleared.note, None);
        assert_eq!(cleared.display_name, "Alice A.");

        delete(&store, Actor::Cli, &ids[1]).await.unwrap();
        assert!(matches!(
            get(&store, &ids[1]).await,
            Err(ServiceError::NotFound(_))
        ));
    }
}
