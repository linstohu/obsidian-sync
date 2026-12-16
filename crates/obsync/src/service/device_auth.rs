//! Device authentication for the sync plane. See `docs/03-security.md` §4.2.
//!
//! Every request reads the device straight from the control store (a
//! unique-index lookup), so token rotation, disabling and deletion take
//! effect immediately, including when done by the CLI in another process.

use std::sync::Arc;

use zeroize::Zeroizing;

use super::ServiceError;
use crate::{
    crypto::{
        MasterKey, MasterKeyError, random,
        token::{self, TokenDigest},
    },
    domain::{
        Status,
        device::{self, Access},
        vault::{VaultState, storage_account_aad},
    },
    store::Store,
};

/// A device that passed authentication and authorisation.
pub struct AuthenticatedDevice {
    pub device_id: String,
    pub vault_id: String,
    pub couch_db: String,
    pub access: Access,
    pub first_seen: bool,
    pub storage_username: String,
    pub storage_password: Zeroizing<String>,
}

impl std::fmt::Debug for AuthenticatedDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthenticatedDevice")
            .field("device_id", &self.device_id)
            .field("vault_id", &self.vault_id)
            .field("access", &self.access)
            .finish_non_exhaustive()
    }
}

/// Why authentication failed. Only ever written to the audit log; the
/// device always sees the same `401`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthFailure {
    MissingCredentials,
    MalformedCredentials,
    UnknownLogin,
    WrongToken,
    DeviceDisabled,
    UserDisabled,
    VaultNotReady,
    /// The address, or this login from this address, is locked out by the
    /// failure budget; the credentials were not checked.
    LockedOut,
}

impl AuthFailure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingCredentials => "missing_credentials",
            Self::MalformedCredentials => "malformed_credentials",
            Self::UnknownLogin => "unknown_login",
            Self::WrongToken => "wrong_token",
            Self::DeviceDisabled => "device_disabled",
            Self::UserDisabled => "user_disabled",
            Self::VaultNotReady => "vault_not_ready",
            Self::LockedOut => "locked_out",
        }
    }

    /// Whether the failure proves the caller does not hold valid
    /// credentials (as opposed to a valid device that is switched off).
    pub fn is_credential_failure(self) -> bool {
        matches!(
            self,
            Self::MissingCredentials
                | Self::MalformedCredentials
                | Self::UnknownLogin
                | Self::WrongToken
        )
    }
}

pub struct DeviceAuthenticator {
    store: Store,
    master_key: Arc<MasterKey>,
    /// Compared against when the login does not exist, so that both paths
    /// cost one digest and one comparison.
    dummy_digest: TokenDigest,
}

impl std::fmt::Debug for DeviceAuthenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceAuthenticator")
            .finish_non_exhaustive()
    }
}

impl DeviceAuthenticator {
    pub fn new(store: Store, master_key: Arc<MasterKey>) -> Result<Self, random::RandomError> {
        Ok(Self {
            store,
            master_key,
            dummy_digest: *random::bytes::<32>()?,
        })
    }

    pub async fn authenticate(
        &self,
        login: &str,
        token: &str,
    ) -> Result<Result<AuthenticatedDevice, AuthFailure>, ServiceError> {
        let digest = token::digest(token);
        let row = if device::validate_login(login).is_ok() {
            self.store.device_credentials(login).await?
        } else {
            None
        };

        let expected: TokenDigest = row
            .as_ref()
            .and_then(|row| <[u8; 32]>::try_from(row.token_sha256.as_slice()).ok())
            .unwrap_or(self.dummy_digest);
        let token_ok = token::digests_match(&digest, &expected);

        let Some(row) = row else {
            return Ok(Err(AuthFailure::UnknownLogin));
        };
        if !token_ok {
            return Ok(Err(AuthFailure::WrongToken));
        }
        if Status::parse(&row.device_status) != Some(Status::Active) {
            return Ok(Err(AuthFailure::DeviceDisabled));
        }
        if Status::parse(&row.user_status) != Some(Status::Active) {
            return Ok(Err(AuthFailure::UserDisabled));
        }
        if !VaultState::parse(&row.vault_state).is_some_and(VaultState::accepts_sync) {
            return Ok(Err(AuthFailure::VaultNotReady));
        }

        let access = Access::parse(&row.access).unwrap_or(Access::ReadOnly);
        let plain = self.master_key.open(
            &row.storage_password_enc,
            &storage_account_aad(&row.storage_account_id),
        )?;
        let storage_password =
            Zeroizing::new(String::from_utf8(plain.to_vec()).map_err(|_| MasterKeyError::Open)?);
        Ok(Ok(AuthenticatedDevice {
            device_id: row.device_id,
            vault_id: row.vault_id,
            couch_db: row.couch_db,
            access,
            first_seen: row.first_seen_at.is_none(),
            storage_username: row.storage_username,
            storage_password,
        }))
    }
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::*;
    use crate::{
        domain::device::Platform,
        service::{
            Actor,
            devices::{self, NewDeviceRequest},
            users, vaults,
        },
    };

    struct Fixture {
        _dir: tempfile::TempDir,
        store: Store,
        auth: DeviceAuthenticator,
        token: Zeroizing<String>,
    }

    async fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let key = Arc::new(MasterKey::generate().0);
        users::create(&store, Actor::Cli, "alice", None)
            .await
            .unwrap();
        let (_, vault) = vaults::create(&store, &key, Actor::Cli, None, "Notes")
            .await
            .unwrap();
        sqlx::query("UPDATE vaults SET state = 'ready' WHERE id = ?")
            .bind(&vault.id)
            .execute(store.pool())
            .await
            .unwrap();
        let issued = devices::create(
            &store,
            Actor::Cli,
            &Url::parse("https://sync.example.com").unwrap(),
            &NewDeviceRequest {
                user_name: None,
                vault_name: "Notes",
                name: "Mac",
                platform: Some(Platform::Mac),
                access: Access::ReadOnly,
                login: None,
            },
        )
        .await
        .unwrap();
        let auth = DeviceAuthenticator::new(store.clone(), key).unwrap();
        Fixture {
            _dir: dir,
            store,
            auth,
            token: issued.connection.password,
        }
    }

    async fn set(store: &Store, sql: &'static str) {
        sqlx::query(sql).execute(store.pool()).await.unwrap();
    }

    #[tokio::test]
    async fn valid_credentials_authenticate() {
        let f = fixture().await;
        let device = f
            .auth
            .authenticate("alice-mac", &f.token)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(device.access, Access::ReadOnly);
        assert!(device.couch_db.starts_with("v_"));
        assert!(device.storage_username.starts_with("sa_"));
        assert_eq!(device.storage_password.len(), 43);
        assert!(device.first_seen);
        assert!(!format!("{device:?}").contains(device.storage_password.as_str()));
    }

    #[tokio::test]
    async fn failures_are_classified() {
        let f = fixture().await;
        let fail = |login: &'static str, token: String| {
            let auth = &f.auth;
            async move { auth.authenticate(login, &token).await.unwrap().unwrap_err() }
        };
        let token = f.token.to_string();
        assert_eq!(
            fail("alice-mac", "obs_wrong".into()).await,
            AuthFailure::WrongToken
        );
        assert_eq!(
            fail("nobody", token.clone()).await,
            AuthFailure::UnknownLogin
        );
        assert_eq!(
            fail("Bad:Login", token.clone()).await,
            AuthFailure::UnknownLogin
        );

        set(&f.store, "UPDATE vaults SET state = 'disabled'").await;
        assert_eq!(
            fail("alice-mac", token.clone()).await,
            AuthFailure::VaultNotReady
        );
        set(&f.store, "UPDATE vaults SET state = 'ready'").await;

        set(&f.store, "UPDATE users SET status = 'disabled'").await;
        assert_eq!(
            fail("alice-mac", token.clone()).await,
            AuthFailure::UserDisabled
        );
        set(&f.store, "UPDATE users SET status = 'active'").await;

        set(&f.store, "UPDATE devices SET status = 'disabled'").await;
        assert_eq!(
            fail("alice-mac", token.clone()).await,
            AuthFailure::DeviceDisabled
        );
    }

    #[tokio::test]
    async fn rotation_takes_effect_immediately() {
        let f = fixture().await;
        let rotated = devices::rotate_token(
            &f.store,
            Actor::Cli,
            &Url::parse("https://sync.example.com").unwrap(),
            "alice-mac",
        )
        .await
        .unwrap();
        assert_eq!(
            f.auth
                .authenticate("alice-mac", &f.token)
                .await
                .unwrap()
                .unwrap_err(),
            AuthFailure::WrongToken
        );
        assert!(
            f.auth
                .authenticate("alice-mac", &rotated.connection.password)
                .await
                .unwrap()
                .is_ok()
        );
    }
}
