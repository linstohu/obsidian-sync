//! Devices: issuing, rotating and listing device credentials.

use url::Url;
use zeroize::Zeroizing;

use super::{Actor, ServiceError, new_id, vaults};
use crate::{
    crypto::token,
    domain::{
        self,
        device::{self, Access, Platform},
    },
    store::{DeviceSummary, NewDevice, Store},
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
}
