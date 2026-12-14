//! Vaults. Creating a vault records the desired state; the reconciler
//! creates the CouchDB database, storage account and `_security`.

use super::{Actor, ServiceError, new_id, users};
use crate::{
    crypto::{MasterKey, random},
    domain::{self, vault},
    store::{NewStorageAccount, NewVault, Store, UserRow, VaultRow, VaultSummary},
};

pub async fn create(
    store: &Store,
    master_key: &MasterKey,
    actor: Actor<'_>,
    user_name: Option<&str>,
    name: &str,
) -> Result<(UserRow, VaultRow), ServiceError> {
    let user = users::resolve(store, user_name).await?;
    let name = domain::display_text("vault name", name)?;

    let vault_uuid = uuid::Uuid::now_v7();
    let vault_id = vault_uuid.to_string();
    let couch_db = vault::couch_db_name(vault_uuid);

    let account_id = new_id();
    let account_username = vault::storage_account_username(*random::bytes::<8>()?);
    let account_password = random::machine_secret()?;
    let password_enc = master_key.seal(
        account_password.as_bytes(),
        &vault::storage_account_aad(&account_id),
    )?;

    store
        .insert_vault(
            &NewVault {
                id: &vault_id,
                user_id: &user.id,
                name: &name,
                couch_db: &couch_db,
            },
            &NewStorageAccount {
                id: &account_id,
                username: &account_username,
                password_enc: &password_enc,
            },
            &actor
                .audit("vault.created")
                .target("vault", &vault_id)
                .detail(serde_json::json!({
                    "user": user.name,
                    "name": name,
                    "couch_db": couch_db,
                    "storage_account": account_username,
                })),
        )
        .await?;

    let vault = store
        .find_vault(&user.id, &name)
        .await?
        .ok_or_else(|| ServiceError::NotFound(format!("vault `{name}`")))?;
    Ok((user, vault))
}

/// Finds a vault by owner (see [`users::resolve`]) and name.
pub async fn resolve(
    store: &Store,
    user_name: Option<&str>,
    name: &str,
) -> Result<(UserRow, VaultRow), ServiceError> {
    let user = users::resolve(store, user_name).await?;
    let vault = store
        .find_vault(&user.id, name.trim())
        .await?
        .ok_or_else(|| {
            ServiceError::NotFound(format!("vault `{}` of user `{}`", name.trim(), user.name))
        })?;
    Ok((user, vault))
}

pub async fn list(store: &Store) -> Result<Vec<VaultSummary>, ServiceError> {
    Ok(store.list_vaults().await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{service::users, store::StoreError};

    #[tokio::test]
    async fn create_vault_seals_a_storage_account() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let (key, _) = MasterKey::generate();

        assert!(matches!(
            create(&store, &key, Actor::Cli, None, "Notes").await,
            Err(ServiceError::NotFound(_))
        ));
        users::create(&store, Actor::Cli, "alice", None)
            .await
            .unwrap();

        let (user, vault) = create(&store, &key, Actor::Cli, None, "  Notes ")
            .await
            .unwrap();
        assert_eq!(user.name, "alice");
        assert_eq!(vault.name, "Notes");
        assert_eq!(vault.state, "provisioning");
        assert!(vault.couch_db.starts_with("v_") && vault.couch_db.len() == 34);

        let account = store
            .default_storage_account(&vault.id)
            .await
            .unwrap()
            .unwrap();
        assert!(account.username.starts_with("sa_"));
        let password = key
            .open(
                &account.password_enc,
                &vault::storage_account_aad(&account.id),
            )
            .unwrap();
        assert_eq!(password.len(), 43);

        assert!(matches!(
            create(&store, &key, Actor::Cli, Some("alice"), "Notes").await,
            Err(ServiceError::Store(StoreError::Conflict(_)))
        ));
        users::create(&store, Actor::Cli, "bob", None)
            .await
            .unwrap();
        assert!(matches!(
            create(&store, &key, Actor::Cli, None, "Work").await,
            Err(ServiceError::Ambiguous(_))
        ));
        assert!(
            create(&store, &key, Actor::Cli, Some("bob"), "Notes")
                .await
                .is_ok()
        );
    }
}
