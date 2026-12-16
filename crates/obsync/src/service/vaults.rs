//! Vaults. Creating a vault records the desired state; the reconciler
//! creates the CouchDB database, storage account and `_security`.

use super::{Actor, Page, ServiceError, fetch_size, new_id, users};
use crate::{
    crypto::{MasterKey, random},
    domain::{
        self, RuleError,
        vault::{self, VaultState},
    },
    store::{
        ActorKind, AuditRecord, NewStorageAccount, NewVault, RotationRequest, StorageAccountView,
        Store, UserRow, VaultRow, VaultSummary,
    },
};

pub async fn create(
    store: &Store,
    master_key: &MasterKey,
    actor: Actor<'_>,
    user_name: Option<&str>,
    name: &str,
) -> Result<(UserRow, VaultRow), ServiceError> {
    let user = users::resolve(store, user_name).await?;
    create_for(store, master_key, actor, user, name).await
}

/// Creates a vault for the user with ID `user_id`.
pub async fn create_for_user_id(
    store: &Store,
    master_key: &MasterKey,
    actor: Actor<'_>,
    user_id: &str,
    name: &str,
) -> Result<(UserRow, VaultRow), ServiceError> {
    let user = store
        .find_user_by_id(user_id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("user".to_owned()))?;
    create_for(store, master_key, actor, user, name).await
}

async fn create_for(
    store: &Store,
    master_key: &MasterKey,
    actor: Actor<'_>,
    user: UserRow,
    name: &str,
) -> Result<(UserRow, VaultRow), ServiceError> {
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

pub async fn page(
    store: &Store,
    user_id: Option<&str>,
    cursor: Option<&str>,
    limit: Option<i64>,
) -> Result<Page<VaultSummary>, ServiceError> {
    let fetched = fetch_size(limit);
    let rows = store.vaults_page(user_id, cursor, fetched).await?;
    Ok(Page::from_rows(rows, fetched, |v| &v.id))
}

pub async fn get(store: &Store, id: &str) -> Result<VaultSummary, ServiceError> {
    store
        .vault(id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("vault".to_owned()))
}

pub async fn rename(
    store: &Store,
    actor: Actor<'_>,
    id: &str,
    name: &str,
) -> Result<VaultSummary, ServiceError> {
    let name = domain::display_text("name", name)?;
    let audit = actor
        .audit("vault.updated")
        .target("vault", id)
        .detail(serde_json::json!({ "name": name }));
    if !store.rename_vault(id, &name, &audit).await? {
        return Err(ServiceError::NotFound("vault".to_owned()));
    }
    get(store, id).await
}

/// A vault's storage accounts (docs/05 §7.2).
pub async fn storage_accounts(
    store: &Store,
    id: &str,
) -> Result<Vec<StorageAccountView>, ServiceError> {
    get(store, id).await?;
    Ok(store.storage_account_views(id).await?)
}

/// Asks for the storage account `account_id` to be replaced by a new one;
/// the reconciler creates it, moves the devices over and retires the old
/// one, without interrupting sync (docs/05 §7.2).
pub async fn rotate_storage_account(
    store: &Store,
    master_key: &MasterKey,
    actor: Actor<'_>,
    id: &str,
    account_id: &str,
) -> Result<Vec<StorageAccountView>, ServiceError> {
    let vault = get(store, id).await?;
    if !matches!(
        VaultState::parse(&vault.state),
        Some(VaultState::Ready | VaultState::Disabled)
    ) {
        return Err(wrong_state(&vault, "rotate a storage account of"));
    }
    let new_account_id = new_id();
    let username = vault::storage_account_username(*random::bytes::<8>()?);
    let password = random::machine_secret()?;
    let password_enc = master_key.seal(
        password.as_bytes(),
        &vault::storage_account_aad(&new_account_id),
    )?;
    let audit = actor
        .audit("storage_account.rotation_requested")
        .target("vault", id)
        .detail(serde_json::json!({ "account": username }));
    match store
        .request_rotation(
            id,
            account_id,
            &NewStorageAccount {
                id: &new_account_id,
                username: &username,
                password_enc: &password_enc,
            },
            &audit,
        )
        .await?
    {
        RotationRequest::Requested => Ok(store.storage_account_views(id).await?),
        RotationRequest::NotFound => Err(ServiceError::NotFound("storage account".to_owned())),
        RotationRequest::InProgress => Err(ServiceError::Conflict(
            "a rotation of this storage account is already underway".to_owned(),
        )),
    }
}

fn wrong_state(vault: &VaultSummary, action: &str) -> ServiceError {
    ServiceError::Refused {
        code: "vault_state",
        message: format!(
            "vault `{}` is {}; cannot {action} it",
            vault.name, vault.state
        ),
    }
}

/// Disables (`ready` → `disabled`) or enables (`disabled` → `ready`) a
/// vault. Devices of a disabled vault are refused; its data stays.
pub async fn set_enabled(
    store: &Store,
    actor: Actor<'_>,
    id: &str,
    enabled: bool,
) -> Result<VaultSummary, ServiceError> {
    let vault = get(store, id).await?;
    let (from, to) = if enabled {
        (VaultState::Disabled, VaultState::Ready)
    } else {
        (VaultState::Ready, VaultState::Disabled)
    };
    if VaultState::parse(&vault.state) == Some(to) {
        return Ok(vault);
    }
    let audit = actor
        .audit("vault.state_changed")
        .target("vault", id)
        .detail(serde_json::json!({ "from": from.as_str(), "to": to.as_str() }));
    if !store.transition_vault(id, &[from], to, &audit).await? {
        return Err(wrong_state(
            &vault,
            if enabled { "enable" } else { "disable" },
        ));
    }
    get(store, id).await
}

/// Resets a `ready` vault's data (see [`reset`]), by ID.
pub async fn reset_by_id(
    store: &Store,
    actor: Actor<'_>,
    id: &str,
) -> Result<VaultSummary, ServiceError> {
    let vault = get(store, id).await?;
    let audit = actor
        .audit("vault.reset")
        .target("vault", id)
        .detail(serde_json::json!({ "user": vault.user_name, "name": vault.name }));
    if !store.request_vault_reset(id, &audit).await? {
        return Err(wrong_state(&vault, "reset"));
    }
    get(store, id).await
}

/// Requests deletion: the reconciler deletes the database and storage
/// accounts, then the vault and its devices. `confirm_name` must repeat the
/// vault's name.
pub async fn delete(
    store: &Store,
    actor: Actor<'_>,
    id: &str,
    confirm_name: &str,
) -> Result<VaultSummary, ServiceError> {
    let vault = get(store, id).await?;
    if confirm_name.trim() != vault.name {
        return Err(RuleError::new("confirm_name", "does not match the vault name").into());
    }
    let audit = actor
        .audit("vault.delete_requested")
        .target("vault", id)
        .detail(serde_json::json!({ "user": vault.user_name, "name": vault.name }));
    let from = [
        VaultState::Provisioning,
        VaultState::Ready,
        VaultState::Disabled,
    ];
    if !store
        .transition_vault(id, &from, VaultState::Deleting, &audit)
        .await?
    {
        return Err(wrong_state(&vault, "delete"));
    }
    get(store, id).await
}

/// Resets a vault's data on an administrator's request: the reconciler
/// deletes and recreates the database; storage accounts and devices stay.
/// Afterwards one device overwrites the server and the others fetch.
pub async fn reset(
    store: &Store,
    actor: Actor<'_>,
    user_name: Option<&str>,
    name: &str,
) -> Result<VaultRow, ServiceError> {
    let (user, vault) = resolve(store, user_name, name).await?;
    let audit = actor
        .audit("vault.reset")
        .target("vault", &vault.id)
        .detail(serde_json::json!({ "user": user.name, "name": vault.name }));
    if !store.request_vault_reset(&vault.id, &audit).await? {
        return Err(ServiceError::Conflict(format!(
            "vault `{}` is {}; only ready vaults can be reset",
            vault.name, vault.state
        )));
    }
    Ok(vault)
}

/// Who asked a device-initiated reset, for the audit log.
#[derive(Debug, Clone, Copy)]
pub struct DeviceRequest<'a> {
    pub device_id: &'a str,
    pub vault_id: &'a str,
    pub ip: Option<&'a str>,
    pub request_id: Option<&'a str>,
}

impl<'a> DeviceRequest<'a> {
    fn audit(self, action: &'a str) -> AuditRecord<'a> {
        let mut record = AuditRecord::new(ActorKind::Device, action).target("vault", self.vault_id);
        record.actor_id = Some(self.device_id);
        record.ip = self.ip;
        record.request_id = self.request_id;
        record
    }
}

/// Resets a vault that holds no data on a device's request (LiveSync's
/// "overwrite the server"). The caller has established that the vault holds
/// no data (see [`crate::policy::reset`]). Returns `false` when the vault is
/// not `ready`, e.g. because a reset is already running.
pub async fn reset_empty_by_device(
    store: &Store,
    request: DeviceRequest<'_>,
) -> Result<bool, ServiceError> {
    let audit = request
        .audit("vault.reset")
        .detail(serde_json::json!({ "initiated_by": "device", "vault_held_data": false }));
    Ok(store.request_vault_reset(request.vault_id, &audit).await?)
}

/// Records a refused device reset: the vault holds data.
pub async fn reset_refused(store: &Store, request: DeviceRequest<'_>) -> Result<(), ServiceError> {
    let audit = request
        .audit("vault.reset_refused")
        .detail(serde_json::json!({ "reason": "vault_holds_data" }));
    Ok(store.append_audit(&audit).await?)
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

    async fn audit_actions(store: &Store, vault_id: &str) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT action, actor_kind FROM audit_events WHERE target_id = ? ORDER BY id",
        )
        .bind(vault_id)
        .fetch_all(store.pool())
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn only_ready_vaults_can_be_reset() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let (key, _) = MasterKey::generate();
        users::create(&store, Actor::Cli, "alice", None)
            .await
            .unwrap();
        let (_, vault) = create(&store, &key, Actor::Cli, None, "Notes")
            .await
            .unwrap();

        // Still provisioning.
        assert!(matches!(
            reset(&store, Actor::Cli, None, "Notes").await,
            Err(ServiceError::Conflict(_))
        ));
        store
            .reconcile_succeeded(
                &vault.id,
                Some((vault::VaultState::Provisioning, vault::VaultState::Ready)),
            )
            .await
            .unwrap();

        reset(&store, Actor::Cli, None, "Notes").await.unwrap();
        let target = store.vault_target(&vault.id).await.unwrap().unwrap();
        assert_eq!(target.state, "resetting");
        // A second request while the first is running changes nothing.
        let request = DeviceRequest {
            device_id: "device-1",
            vault_id: &vault.id,
            ip: Some("192.0.2.1"),
            request_id: None,
        };
        assert!(!reset_empty_by_device(&store, request).await.unwrap());

        store
            .reconcile_succeeded(
                &vault.id,
                Some((vault::VaultState::Resetting, vault::VaultState::Ready)),
            )
            .await
            .unwrap();
        assert!(reset_empty_by_device(&store, request).await.unwrap());
        reset_refused(&store, request).await.unwrap();

        let actions = audit_actions(&store, &vault.id).await;
        let as_ref: Vec<(&str, &str)> = actions
            .iter()
            .map(|(a, k)| (a.as_str(), k.as_str()))
            .collect();
        assert_eq!(
            as_ref,
            [
                ("vault.created", "cli"),
                ("vault.state_changed", "system"),
                ("vault.reset", "cli"),
                ("vault.state_changed", "system"),
                ("vault.reset", "device"),
                ("vault.reset_refused", "device"),
            ]
        );
    }

    #[tokio::test]
    async fn enable_disable_and_delete_follow_the_lifecycle() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let (key, _) = MasterKey::generate();
        let user = users::create(&store, Actor::Cli, "alice", None)
            .await
            .unwrap();
        let (_, vault) = create_for_user_id(&store, &key, Actor::Cli, &user.id, "Notes")
            .await
            .unwrap();

        // Provisioning vaults cannot be disabled.
        assert!(matches!(
            set_enabled(&store, Actor::Cli, &vault.id, false).await,
            Err(ServiceError::Refused {
                code: "vault_state",
                ..
            })
        ));
        store
            .reconcile_succeeded(
                &vault.id,
                Some((VaultState::Provisioning, VaultState::Ready)),
            )
            .await
            .unwrap();
        let disabled = set_enabled(&store, Actor::Cli, &vault.id, false)
            .await
            .unwrap();
        assert_eq!(disabled.state, "disabled");
        // Idempotent.
        set_enabled(&store, Actor::Cli, &vault.id, false)
            .await
            .unwrap();
        assert!(matches!(
            reset_by_id(&store, Actor::Cli, &vault.id).await,
            Err(ServiceError::Refused { .. })
        ));
        let renamed = rename(&store, Actor::Cli, &vault.id, " Work ")
            .await
            .unwrap();
        assert_eq!(renamed.name, "Work");

        assert!(matches!(
            delete(&store, Actor::Cli, &vault.id, "Notes").await,
            Err(ServiceError::Rule(_))
        ));
        let deleting = delete(&store, Actor::Cli, &vault.id, "Work").await.unwrap();
        assert_eq!(deleting.state, "deleting");
        assert!(matches!(
            set_enabled(&store, Actor::Cli, &vault.id, true).await,
            Err(ServiceError::Refused { .. })
        ));
    }
}
