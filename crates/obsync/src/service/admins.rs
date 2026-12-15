//! Administrator accounts.

use zeroize::Zeroizing;

use super::{Actor, ServiceError, new_id};
use crate::{
    crypto::{PasswordHasher, random},
    domain::admin,
    store::{AdminDeletion, AdminRow, NewAdmin, Store},
};

/// A password chosen by a person, or `None` to generate one.
pub type PasswordChoice<'a> = Option<&'a str>;

/// Result of an operation that set a password.
#[derive(Debug)]
pub struct PasswordSet {
    pub admin_id: String,
    /// Present when the password was generated; show it once. The
    /// administrator must change it at first login.
    pub generated_password: Option<Zeroizing<String>>,
}

/// Resolves the password to store, enforcing the policy on chosen ones.
fn choose_password(
    username: &str,
    choice: PasswordChoice<'_>,
) -> Result<(Zeroizing<String>, bool), ServiceError> {
    match choice {
        Some(password) => {
            admin::check_password_strength(password, username)?;
            Ok((Zeroizing::new(password.to_owned()), false))
        }
        None => Ok((random::human_password()?, true)),
    }
}

pub async fn create(
    store: &Store,
    hasher: &PasswordHasher,
    actor: Actor<'_>,
    username: &str,
    password: PasswordChoice<'_>,
) -> Result<PasswordSet, ServiceError> {
    admin::validate_username(username)?;
    let (password, generated) = choose_password(username, password)?;
    let id = new_id();
    let password_hash = hasher.hash(&password)?;
    store
        .insert_admin(
            &NewAdmin {
                id: &id,
                username,
                password_hash: &password_hash,
                must_change_password: generated,
            },
            &actor
                .audit("admin.created")
                .target("admin", &id)
                .detail(serde_json::json!({
                    "username": username,
                    "password": if generated { "generated" } else { "provided" },
                })),
        )
        .await?;
    Ok(PasswordSet {
        admin_id: id,
        generated_password: generated.then_some(password),
    })
}

/// Sets a new password and ends every session of the administrator.
pub async fn reset_password(
    store: &Store,
    hasher: &PasswordHasher,
    actor: Actor<'_>,
    username: &str,
    password: PasswordChoice<'_>,
) -> Result<PasswordSet, ServiceError> {
    let admin = store
        .find_admin_by_username(username)
        .await?
        .ok_or_else(|| ServiceError::NotFound(format!("administrator `{username}`")))?;
    let (password, generated) = choose_password(username, password)?;
    let password_hash = hasher.hash(&password)?;
    store
        .set_admin_password(
            &admin.id,
            &password_hash,
            generated,
            &actor
                .audit("auth.admin.password_reset")
                .target("admin", &admin.id)
                .detail(serde_json::json!({
                    "password": if generated { "generated" } else { "provided" },
                })),
        )
        .await?;
    Ok(PasswordSet {
        admin_id: admin.id,
        generated_password: generated.then_some(password),
    })
}

pub async fn list(store: &Store) -> Result<Vec<AdminRow>, ServiceError> {
    Ok(store.list_admins().await?)
}

pub async fn get(store: &Store, id: &str) -> Result<AdminRow, ServiceError> {
    store
        .admin(id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("administrator".to_owned()))
}

/// Deletes another administrator; never the last one, never oneself.
pub async fn delete(
    store: &Store,
    actor: Actor<'_>,
    id: &str,
    requested_by: Option<&str>,
) -> Result<(), ServiceError> {
    if requested_by == Some(id) {
        return Err(ServiceError::Refused {
            code: "cannot_delete_self",
            message: "administrators cannot delete themselves".to_owned(),
        });
    }
    let admin = get(store, id).await?;
    let audit = actor
        .audit("admin.deleted")
        .target("admin", id)
        .detail(serde_json::json!({ "username": admin.username }));
    match store.delete_admin(id, &audit).await? {
        AdminDeletion::Deleted => Ok(()),
        AdminDeletion::NotFound => Err(ServiceError::NotFound("administrator".to_owned())),
        AdminDeletion::LastAdmin => Err(ServiceError::Refused {
            code: "last_admin",
            message: "the last administrator cannot be deleted".to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::StoreError;

    async fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        (dir, store)
    }

    #[tokio::test]
    async fn create_rejects_duplicates_and_bad_input() {
        let (_dir, store) = store().await;
        let hasher = PasswordHasher::insecure_fast();
        create(&store, &hasher, Actor::Cli, "ops", None)
            .await
            .unwrap();
        assert!(matches!(
            create(&store, &hasher, Actor::Cli, "ops", None).await,
            Err(ServiceError::Store(StoreError::Conflict(_)))
        ));
        assert!(matches!(
            create(&store, &hasher, Actor::Cli, "Bad Name", None).await,
            Err(ServiceError::AdminRule(_))
        ));
        assert!(matches!(
            create(
                &store,
                &hasher,
                Actor::Cli,
                "weak",
                Some("passwordpassword")
            )
            .await,
            Err(ServiceError::AdminRule(_))
        ));
    }

    #[tokio::test]
    async fn delete_keeps_the_last_admin_and_refuses_self() {
        let (_dir, store) = store().await;
        let hasher = PasswordHasher::insecure_fast();
        let a = create(&store, &hasher, Actor::Cli, "a1", None)
            .await
            .unwrap();
        let b = create(&store, &hasher, Actor::Cli, "b1", None)
            .await
            .unwrap();
        assert!(matches!(
            delete(&store, Actor::Cli, &a.admin_id, Some(&a.admin_id)).await,
            Err(ServiceError::Refused {
                code: "cannot_delete_self",
                ..
            })
        ));
        delete(&store, Actor::Cli, &b.admin_id, Some(&a.admin_id))
            .await
            .unwrap();
        assert!(matches!(
            delete(&store, Actor::Cli, &a.admin_id, None).await,
            Err(ServiceError::Refused {
                code: "last_admin",
                ..
            })
        ));
        assert!(matches!(
            delete(&store, Actor::Cli, "missing", None).await,
            Err(ServiceError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn reset_replaces_password_and_ends_sessions() {
        let (_dir, store) = store().await;
        let hasher = PasswordHasher::insecure_fast();
        let created = create(
            &store,
            &hasher,
            Actor::Cli,
            "ops",
            Some("violet-harbor-quantum-7x"),
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO admin_sessions (id_sha256, admin_id, created_at, last_seen_at, ip) \
             VALUES (zeroblob(32), ?, 0, 0, '127.0.0.1')",
        )
        .bind(&created.admin_id)
        .execute(store.pool())
        .await
        .unwrap();

        let reset = reset_password(&store, &hasher, Actor::Cli, "ops", None)
            .await
            .unwrap();
        let new_password = reset.generated_password.unwrap();

        let (hash, must_change): (String, bool) = sqlx::query_as(
            "SELECT password_hash, must_change_password FROM admins WHERE username = 'ops'",
        )
        .fetch_one(store.pool())
        .await
        .unwrap();
        assert!(must_change);
        assert!(hasher.verify(&new_password, &hash).unwrap());
        assert!(!hasher.verify("violet-harbor-quantum-7x", &hash).unwrap());
        let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_sessions")
            .fetch_one(store.pool())
            .await
            .unwrap();
        assert_eq!(sessions, 0);

        assert!(matches!(
            reset_password(&store, &hasher, Actor::Cli, "nobody", None).await,
            Err(ServiceError::NotFound(_))
        ));
    }
}
