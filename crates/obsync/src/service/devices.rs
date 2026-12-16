//! Devices: issuing, rotating and listing device credentials.

use url::Url;
use zeroize::Zeroizing;

use super::{Actor, Page, ServiceError, fetch_size, new_id, vaults};
use crate::{
    crypto::token,
    domain::{
        self, Status,
        device::{self, Access, Platform},
        vault::VaultState,
    },
    store::{
        DeviceChanges, DeviceConnectionRow, DeviceFilter, DeviceSummary, NewDevice, Store, UserRow,
        VaultRow,
    },
};

/// What a person enters in Self-hosted LiveSync. Shown exactly once.
#[derive(Debug)]
pub struct ConnectionInfo {
    pub server_url: String,
    pub database: String,
    pub username: String,
    pub password: Zeroizing<String>,
}

#[derive(Debug)]
pub struct IssuedDevice {
    pub device_id: String,
    pub user_name: String,
    pub vault_name: String,
    pub vault_state: String,
    pub connection: ConnectionInfo,
}

#[derive(Debug, Clone)]
pub struct NewDeviceRequest<'a> {
    pub user_name: Option<&'a str>,
    pub vault_name: &'a str,
    pub name: &'a str,
    pub platform: Option<Platform>,
    pub access: Access,
    /// `None` derives a login from the user and device names.
    pub login: Option<&'a str>,
}

/// Number of suffixed alternatives tried for a derived login.
const LOGIN_ATTEMPTS: u32 = 100;

fn server_url(public_url: &Url) -> String {
    public_url.as_str().trim_end_matches('/').to_owned()
}

pub async fn create(
    store: &Store,
    actor: Actor<'_>,
    public_url: &Url,
    request: &NewDeviceRequest<'_>,
) -> Result<IssuedDevice, ServiceError> {
    let (user, vault) = vaults::resolve(store, request.user_name, request.vault_name).await?;
    let spec = DeviceSpec {
        name: request.name,
        platform: request.platform,
        access: request.access,
        login: request.login,
    };
    issue(store, actor, public_url, user, vault, &spec).await
}

/// What a new device should look like.
#[derive(Debug, Clone)]
pub struct DeviceSpec<'a> {
    pub name: &'a str,
    pub platform: Option<Platform>,
    pub access: Access,
    /// `None` derives a login from the user and device names.
    pub login: Option<&'a str>,
}

/// Adds a device to the vault with ID `vault_id`.
pub async fn create_in_vault(
    store: &Store,
    actor: Actor<'_>,
    public_url: &Url,
    vault_id: &str,
    spec: &DeviceSpec<'_>,
) -> Result<IssuedDevice, ServiceError> {
    let vault = store
        .find_vault_by_id(vault_id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("vault".to_owned()))?;
    if VaultState::parse(&vault.state) == Some(VaultState::Deleting) {
        return Err(ServiceError::Refused {
            code: "vault_state",
            message: format!("vault `{}` is being deleted", vault.name),
        });
    }
    let user = store
        .find_user_by_id(&vault.user_id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("user".to_owned()))?;
    issue(store, actor, public_url, user, vault, spec).await
}

async fn issue(
    store: &Store,
    actor: Actor<'_>,
    public_url: &Url,
    user: UserRow,
    vault: VaultRow,
    request: &DeviceSpec<'_>,
) -> Result<IssuedDevice, ServiceError> {
    let name = domain::display_text("device name", request.name)?;
    let login = match request.login {
        Some(login) => {
            device::validate_login(login)?;
            login.to_owned()
        }
        None => free_login(store, &device::suggest_login(&user.name, &name)).await?,
    };
    let account = store
        .default_storage_account(&vault.id)
        .await?
        .ok_or_else(|| {
            ServiceError::NotFound(format!("storage account of vault `{}`", vault.name))
        })?;

    let token = token::generate_token()?;
    let digest = token::digest(&token);
    let id = new_id();
    store
        .insert_device(
            &NewDevice {
                id: &id,
                vault_id: &vault.id,
                storage_account_id: &account.id,
                name: &name,
                platform: request.platform.map(Platform::as_str),
                login: &login,
                token_sha256: &digest,
                access: request.access.as_str(),
            },
            &actor
                .audit("device.created")
                .target("device", &id)
                .detail(serde_json::json!({
                    "user": user.name,
                    "vault": vault.name,
                    "name": name,
                    "login": login,
                    "access": request.access.as_str(),
                })),
        )
        .await?;

    Ok(IssuedDevice {
        device_id: id,
        user_name: user.name,
        vault_name: vault.name,
        vault_state: vault.state,
        connection: ConnectionInfo {
            server_url: server_url(public_url),
            database: vault.couch_db,
            username: login,
            password: token,
        },
    })
}

async fn free_login(store: &Store, base: &str) -> Result<String, ServiceError> {
    for n in 1..=LOGIN_ATTEMPTS {
        let candidate = device::login_candidate(base, n);
        if !store.login_exists(&candidate).await? {
            return Ok(candidate);
        }
    }
    Err(ServiceError::Ambiguous(format!(
        "could not derive a free login from `{base}`; choose one explicitly"
    )))
}

/// Issues a new token for the device; the old one stops working at once.
/// Deduplication key of a device's "token may have leaked" alert.
pub fn leak_alert_key(device_id: &str) -> String {
    format!("token_suspected_leak:{device_id}")
}

pub async fn rotate_token(
    store: &Store,
    actor: Actor<'_>,
    public_url: &Url,
    login: &str,
) -> Result<IssuedDevice, ServiceError> {
    let device = store
        .find_device_connection(login)
        .await?
        .ok_or_else(|| ServiceError::NotFound(format!("device `{login}`")))?;
    rotate(store, actor, public_url, device).await
}

/// [`rotate_token`] by device ID.
pub async fn rotate_token_by_id(
    store: &Store,
    actor: Actor<'_>,
    public_url: &Url,
    id: &str,
) -> Result<IssuedDevice, ServiceError> {
    let device = store
        .find_device_connection_by_id(id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("device".to_owned()))?;
    rotate(store, actor, public_url, device).await
}

async fn rotate(
    store: &Store,
    actor: Actor<'_>,
    public_url: &Url,
    device: DeviceConnectionRow,
) -> Result<IssuedDevice, ServiceError> {
    let token = token::generate_token()?;
    store
        .update_device_token(
            &device.id,
            &token::digest(&token),
            &actor
                .audit("device.token_rotated")
                .target("device", &device.id),
        )
        .await?;
    // The suspected token no longer works.
    store.resolve_alert(&leak_alert_key(&device.id)).await?;

    Ok(IssuedDevice {
        device_id: device.id,
        user_name: device.user_name,
        vault_name: device.vault_name,
        vault_state: device.vault_state,
        connection: ConnectionInfo {
            server_url: server_url(public_url),
            database: device.couch_db,
            username: device.login,
            password: token,
        },
    })
}

pub async fn list(store: &Store) -> Result<Vec<DeviceSummary>, ServiceError> {
    Ok(store.list_devices().await?)
}

pub async fn page(
    store: &Store,
    filter: &DeviceFilter<'_>,
    cursor: Option<&str>,
    limit: Option<i64>,
) -> Result<Page<DeviceSummary>, ServiceError> {
    let fetched = fetch_size(limit);
    let rows = store.devices_page(filter, cursor, fetched).await?;
    Ok(Page::from_rows(rows, fetched, |d| &d.id))
}

pub async fn get(store: &Store, id: &str) -> Result<DeviceSummary, ServiceError> {
    store
        .device(id)
        .await?
        .ok_or_else(|| ServiceError::NotFound("device".to_owned()))
}

/// Requested changes to a device; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct DeviceUpdate<'a> {
    pub name: Option<&'a str>,
    pub access: Option<Access>,
    pub status: Option<Status>,
}

/// Renames a device, changes its access level, disables or enables it.
/// Every change applies to the device's next request.
pub async fn update(
    store: &Store,
    actor: Actor<'_>,
    id: &str,
    update: &DeviceUpdate<'_>,
) -> Result<DeviceSummary, ServiceError> {
    let name = update
        .name
        .map(|name| domain::display_text("name", name))
        .transpose()?;
    let changes = DeviceChanges {
        name: name.as_deref(),
        access: update.access.map(Access::as_str),
        status: update.status.map(Status::as_str),
    };
    let audit = actor
        .audit("device.updated")
        .target("device", id)
        .detail(serde_json::json!({
            "name": changes.name,
            "access": changes.access,
            "status": changes.status,
        }));
    if !store.update_device(id, &changes, &audit).await? {
        return Err(ServiceError::NotFound("device".to_owned()));
    }
    get(store, id).await
}

/// Deletes a device; its token stops working at once.
pub async fn delete(store: &Store, actor: Actor<'_>, id: &str) -> Result<(), ServiceError> {
    let device = get(store, id).await?;
    let audit = actor
        .audit("device.deleted")
        .target("device", id)
        .detail(serde_json::json!({ "login": device.login, "vault": device.vault_name }));
    if !store.delete_device(id, &audit).await? {
        return Err(ServiceError::NotFound("device".to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        crypto::MasterKey,
        service::{users, vaults},
        store::StoreError,
    };

    async fn fixture() -> (tempfile::TempDir, Store, Url) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let (key, _) = MasterKey::generate();
        users::create(&store, Actor::Cli, "alice", None)
            .await
            .unwrap();
        vaults::create(&store, &key, Actor::Cli, None, "Notes")
            .await
            .unwrap();
        (dir, store, Url::parse("https://sync.example.com/").unwrap())
    }

    fn request<'a>(name: &'a str, login: Option<&'a str>) -> NewDeviceRequest<'a> {
        NewDeviceRequest {
            user_name: None,
            vault_name: "Notes",
            name,
            platform: Some(Platform::Iphone),
            access: Access::ReadWrite,
            login,
        }
    }

    async fn stored_digest(store: &Store, login: &str) -> Vec<u8> {
        sqlx::query_scalar("SELECT token_sha256 FROM devices WHERE login = ?")
            .bind(login)
            .fetch_one(store.pool())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn issues_connection_info_and_stores_only_the_digest() {
        let (_dir, store, url) = fixture().await;
        let issued = create(&store, Actor::Cli, &url, &request("My iPhone", None))
            .await
            .unwrap();
        let info = &issued.connection;
        assert_eq!(info.server_url, "https://sync.example.com");
        assert_eq!(info.username, "alice-my-iphone");
        assert!(info.database.starts_with("v_"));
        assert!(info.password.starts_with("obs_"));
        assert_eq!(issued.vault_state, "provisioning");

        let digest = stored_digest(&store, "alice-my-iphone").await;
        assert_eq!(digest, token::digest(&info.password));

        // The audit log never contains the token.
        let details: Vec<String> = sqlx::query_scalar("SELECT detail FROM audit_events")
            .fetch_all(store.pool())
            .await
            .unwrap();
        assert!(details.iter().all(|d| !d.contains(info.password.as_str())));
    }

    #[tokio::test]
    async fn derived_logins_get_suffixes_and_explicit_ones_conflict() {
        let (_dir, store, url) = fixture().await;
        create(&store, Actor::Cli, &url, &request("Mac", None))
            .await
            .unwrap();
        let second = create(&store, Actor::Cli, &url, &request("Mac", None))
            .await
            .unwrap();
        assert_eq!(second.connection.username, "alice-mac-2");
        assert!(matches!(
            create(&store, Actor::Cli, &url, &request("Mac", Some("alice-mac"))).await,
            Err(ServiceError::Store(StoreError::Conflict(_)))
        ));
        assert!(matches!(
            create(&store, Actor::Cli, &url, &request("Mac", Some("a:b"))).await,
            Err(ServiceError::Rule(_))
        ));
    }

    #[tokio::test]
    async fn rotation_replaces_the_token() {
        let (_dir, store, url) = fixture().await;
        let issued = create(&store, Actor::Cli, &url, &request("Pad", None))
            .await
            .unwrap();
        let rotated = rotate_token(&store, Actor::Cli, &url, "alice-pad")
            .await
            .unwrap();
        assert_ne!(*rotated.connection.password, *issued.connection.password);
        assert_eq!(rotated.connection.database, issued.connection.database);
        assert_eq!(
            stored_digest(&store, "alice-pad").await,
            token::digest(&rotated.connection.password)
        );
        assert!(matches!(
            rotate_token(&store, Actor::Cli, &url, "nobody").await,
            Err(ServiceError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn update_filter_and_delete() {
        let (_dir, store, url) = fixture().await;
        let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults")
            .fetch_one(store.pool())
            .await
            .unwrap();
        let spec = |name| DeviceSpec {
            name,
            platform: None,
            access: Access::ReadWrite,
            login: None,
        };
        let a = create_in_vault(&store, Actor::Cli, &url, &vault_id, &spec("Mac"))
            .await
            .unwrap();
        let b = create_in_vault(&store, Actor::Cli, &url, &vault_id, &spec("Phone"))
            .await
            .unwrap();

        let updated = update(
            &store,
            Actor::Cli,
            &a.device_id,
            &DeviceUpdate {
                name: Some("Work Mac"),
                access: Some(Access::ReadOnly),
                status: Some(Status::Disabled),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            (
                updated.name.as_str(),
                updated.access.as_str(),
                updated.status.as_str()
            ),
            ("Work Mac", "read_only", "disabled")
        );

        let disabled = DeviceFilter {
            status: Some("disabled"),
            ..DeviceFilter::default()
        };
        let listed = page(&store, &disabled, None, None).await.unwrap();
        assert_eq!(listed.items.len(), 1);
        let offline = DeviceFilter {
            online: Some(false),
            online_since: 1,
            ..DeviceFilter::default()
        };
        assert_eq!(
            page(&store, &offline, None, None)
                .await
                .unwrap()
                .items
                .len(),
            2
        );

        let rotated = rotate_token_by_id(&store, Actor::Cli, &url, &b.device_id)
            .await
            .unwrap();
        assert_ne!(*rotated.connection.password, *b.connection.password);

        delete(&store, Actor::Cli, &b.device_id).await.unwrap();
        assert!(matches!(
            get(&store, &b.device_id).await,
            Err(ServiceError::NotFound(_))
        ));
    }
}
