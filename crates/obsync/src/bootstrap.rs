//! First-start provisioning so that obsync works out of the box.
//! See `docs/05-admin-plane.md` §6 and `docs/08-deployment-operations.md` §2.
//!
//! - The master key and the CouchDB admin password are generated when their
//!   files do not exist yet.
//! - The initial administrator is created from the deployer's settings, or
//!   with a generated password that is shown once and must be changed at
//!   first login.

use std::{
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
};

use zeroize::Zeroizing;

use crate::{
    crypto::{MasterKey, MasterKeyError, PasswordError, PasswordHasher, random},
    domain::admin::{self, AdminRuleError},
    store::{ActorKind, AuditRecord, NewAdmin, Store, StoreError},
};

#[derive(Debug, thiserror::Error)]
pub enum BootstrapError {
    #[error("failed to access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("secret file {} is empty", .0.display())]
    EmptySecret(PathBuf),
    #[error(
        "master key file {} is missing, but this control store already uses a master key; \
         restore the original file (generating a new key would make stored secrets unreadable)",
        .0.display()
    )]
    MasterKeyMissing(PathBuf),
    #[error("initial administrator: {0}")]
    InvalidAdmin(#[from] AdminRuleError),
    #[error(transparent)]
    MasterKey(#[from] MasterKeyError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Password(#[from] PasswordError),
    #[error(transparent)]
    Random(#[from] random::RandomError),
}

/// Whether a secret was found or created by this call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    Existing,
    Generated,
}

// ------------------------------------------------------------- secret files

/// Reads the secret at `path`, generating it with `generate` if the file
/// does not exist. Generated files are created exclusively with mode 0600
/// inside a 0700 directory; if another process wins the race, its value is
/// used.
pub fn ensure_secret_file(
    path: &Path,
    generate: impl FnOnce() -> Result<Zeroizing<String>, BootstrapError>,
) -> Result<(Zeroizing<String>, Provenance), BootstrapError> {
    match read_secret(path) {
        Ok(secret) => return Ok((secret, Provenance::Existing)),
        Err(BootstrapError::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let secret = generate()?;
    match write_new_secret(path, &secret) {
        Ok(()) => Ok((secret, Provenance::Generated)),
        Err(BootstrapError::Io { source, .. }) if source.kind() == ErrorKind::AlreadyExists => {
            Ok((read_secret(path)?, Provenance::Existing))
        }
        Err(error) => Err(error),
    }
}

fn read_secret(path: &Path) -> Result<Zeroizing<String>, BootstrapError> {
    let contents =
        Zeroizing::new(
            std::fs::read_to_string(path).map_err(|source| BootstrapError::Io {
                path: path.to_owned(),
                source,
            })?,
        );
    let trimmed = contents.trim();
    if trimmed.is_empty() {
        return Err(BootstrapError::EmptySecret(path.to_owned()));
    }
    Ok(Zeroizing::new(trimmed.to_owned()))
}

fn write_new_secret(path: &Path, secret: &str) -> Result<(), BootstrapError> {
    let io_error = |source| BootstrapError::Io {
        path: path.to_owned(),
        source,
    };
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(parent)
            .map_err(|source| BootstrapError::Io {
                path: parent.to_owned(),
                source,
            })?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).map_err(io_error)?;
    file.write_all(secret.as_bytes()).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    Ok(())
}

// --------------------------------------------------------------- master key

/// Loads the master key, generating it only for a store that has never
/// recorded one. A missing key file for an initialised store is an error.
pub async fn ensure_master_key(
    path: &Path,
    store: &Store,
) -> Result<(MasterKey, Provenance), BootstrapError> {
    if !path.exists() && store.has_master_key().await? {
        return Err(BootstrapError::MasterKeyMissing(path.to_owned()));
    }
    let (_, provenance) = ensure_secret_file(path, || Ok(MasterKey::generate().1))?;
    Ok((MasterKey::load(path)?, provenance))
}

// ---------------------------------------------------- initial administrator

/// The deployer's settings for the initial administrator.
#[derive(Debug, Clone)]
pub struct InitialAdmin {
    pub username: String,
    /// `None` asks obsync to generate a password.
    pub password: Option<Zeroizing<String>>,
}

/// Result of [`ensure_admin`].
#[derive(Debug)]
pub enum AdminBootstrap {
    /// Administrators already exist; `password_ignored` reports whether an
    /// initial password was supplied anyway (it should be removed).
    AlreadyPresent { password_ignored: bool },
    /// The initial administrator was created.
    Created {
        username: String,
        /// Set when obsync generated the password. It must be shown to the
        /// deployer exactly once and changed at first login.
        generated_password: Option<Zeroizing<String>>,
    },
}

/// Creates the initial administrator if none exists.
pub async fn ensure_admin(
    store: &Store,
    hasher: &PasswordHasher,
    initial: &InitialAdmin,
) -> Result<AdminBootstrap, BootstrapError> {
    if store.admin_count().await? > 0 {
        return Ok(AdminBootstrap::AlreadyPresent {
            password_ignored: initial.password.is_some(),
        });
    }

    admin::validate_username(&initial.username)?;
    let (password, generated) = match &initial.password {
        Some(password) => {
            admin::check_password_strength(password, &initial.username)?;
            (password.clone(), false)
        }
        None => (random::human_password()?, true),
    };

    let id = uuid::Uuid::now_v7().to_string();
    let password_hash = hasher.hash(&password)?;
    store
        .insert_admin(
            &NewAdmin {
                id: &id,
                username: &initial.username,
                password_hash: &password_hash,
                must_change_password: generated,
            },
            &AuditRecord::new(ActorKind::System, "admin.created")
                .target("admin", &id)
                .detail(serde_json::json!({
                    "username": initial.username,
                    "source": "bootstrap",
                    "password": if generated { "generated" } else { "provided" },
                })),
        )
        .await?;

    Ok(AdminBootstrap::Created {
        username: initial.username.clone(),
        generated_password: generated.then_some(password),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MasterKeyCheck;

    async fn store_in(dir: &Path) -> Store {
        Store::open(&dir.join("obsync.db")).await.unwrap().0
    }

    fn initial(password: Option<&str>) -> InitialAdmin {
        InitialAdmin {
            username: "admin".to_owned(),
            password: password.map(|p| Zeroizing::new(p.to_owned())),
        }
    }

    #[test]
    fn secret_file_is_generated_once_then_reused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets/couchdb_admin_password");
        let (first, provenance) =
            ensure_secret_file(&path, || Ok(random::machine_secret()?)).unwrap();
        assert_eq!(provenance, Provenance::Generated);
        let (second, provenance) =
            ensure_secret_file(&path, || panic!("must not regenerate")).unwrap();
        assert_eq!(provenance, Provenance::Existing);
        assert_eq!(*first, *second);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
        }
    }

    #[test]
    fn existing_secret_is_trimmed_and_empty_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        std::fs::write(&path, "value\n").unwrap();
        let (secret, _) = ensure_secret_file(&path, || panic!("exists")).unwrap();
        assert_eq!(&*secret, "value");

        std::fs::write(&path, " \n").unwrap();
        assert!(matches!(
            ensure_secret_file(&path, || panic!("exists")),
            Err(BootstrapError::EmptySecret(_))
        ));
    }

    #[tokio::test]
    async fn master_key_is_generated_for_a_fresh_store_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path()).await;
        let path = dir.path().join("master_key");

        let (key, provenance) = ensure_master_key(&path, &store).await.unwrap();
        assert_eq!(provenance, Provenance::Generated);
        assert_eq!(
            store.verify_master_key(&key).await.unwrap(),
            MasterKeyCheck::Initialised
        );

        let (key, provenance) = ensure_master_key(&path, &store).await.unwrap();
        assert_eq!(provenance, Provenance::Existing);
        assert_eq!(
            store.verify_master_key(&key).await.unwrap(),
            MasterKeyCheck::Verified
        );
    }

    #[tokio::test]
    async fn missing_master_key_for_an_initialised_store_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path()).await;
        let path = dir.path().join("master_key");
        let (key, _) = ensure_master_key(&path, &store).await.unwrap();
        store.verify_master_key(&key).await.unwrap();

        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            ensure_master_key(&path, &store).await,
            Err(BootstrapError::MasterKeyMissing(_))
        ));
        assert!(!path.exists(), "no replacement key may be generated");
    }

    #[tokio::test]
    async fn generated_admin_password_must_be_changed() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path()).await;
        let hasher = PasswordHasher::insecure_fast();

        let AdminBootstrap::Created {
            username,
            generated_password: Some(password),
        } = ensure_admin(&store, &hasher, &initial(None)).await.unwrap()
        else {
            panic!("expected a generated password");
        };
        assert_eq!(username, "admin");

        let (hash, must_change): (String, bool) = sqlx::query_as(
            "SELECT password_hash, must_change_password FROM admins WHERE username = 'admin'",
        )
        .fetch_one(store.pool())
        .await
        .unwrap();
        assert!(must_change);
        assert!(hasher.verify(&password, &hash).unwrap());
        assert!(!hash.contains(password.as_str()));

        let audit: (String, String) = sqlx::query_as("SELECT action, detail FROM audit_events")
            .fetch_one(store.pool())
            .await
            .unwrap();
        assert_eq!(audit.0, "admin.created");
        assert!(audit.1.contains("generated") && !audit.1.contains(password.as_str()));
    }

    #[tokio::test]
    async fn provided_admin_password_is_used_as_is() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path()).await;
        let hasher = PasswordHasher::insecure_fast();
        let result = ensure_admin(&store, &hasher, &initial(Some("violet-harbor-quantum-7x")))
            .await
            .unwrap();
        assert!(matches!(
            result,
            AdminBootstrap::Created {
                generated_password: None,
                ..
            }
        ));
        let must_change: bool = sqlx::query_scalar("SELECT must_change_password FROM admins")
            .fetch_one(store.pool())
            .await
            .unwrap();
        assert!(!must_change);
    }

    #[tokio::test]
    async fn weak_provided_password_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path()).await;
        let result = ensure_admin(
            &store,
            &PasswordHasher::insecure_fast(),
            &initial(Some("passwordpassword")),
        )
        .await;
        assert!(matches!(result, Err(BootstrapError::InvalidAdmin(_))));
        assert_eq!(store.admin_count().await.unwrap(), 0);
    }

    #[tokio::test]
    async fn existing_admin_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path()).await;
        let hasher = PasswordHasher::insecure_fast();
        ensure_admin(&store, &hasher, &initial(None)).await.unwrap();
        let again = ensure_admin(&store, &hasher, &initial(Some("violet-harbor-quantum-7x")))
            .await
            .unwrap();
        assert!(matches!(
            again,
            AdminBootstrap::AlreadyPresent {
                password_ignored: true
            }
        ));
        assert_eq!(store.admin_count().await.unwrap(), 1);
    }
}
