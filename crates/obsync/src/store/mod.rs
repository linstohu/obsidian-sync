//! Control store: SQLite repositories and migrations.
//! See `docs/07-data-model.md` and `docs/08-deployment-operations.md` §6.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use sqlx::{
    SqlitePool,
    migrate::{MigrateError, Migrator},
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use crate::crypto::{MasterKey, MasterKeyError};

mod admins;
mod alerts;
mod audit;
mod backup;
mod devices;
mod overview;
mod reconcile;
mod sessions;
mod users;
mod vaults;

pub use admins::{AdminDeletion, AdminRow, NewAdmin};
pub use alerts::{AlertFilter, AlertRow, NewAlert, Severity};
pub use audit::{ActorKind, AuditFilter, AuditRecord, AuditRow};
pub use backup::{Inventory, InventoryVault, install_restored, match_owner, side_files};
pub use devices::{
    DeviceChanges, DeviceConnectionRow, DeviceCredentialRow, DeviceFilter, DeviceSeen,
    DeviceSummary, NewDevice,
};
pub use overview::{DeviceCounts, DeviceSnapshot, VaultCounts, VaultSnapshot};
pub use reconcile::{AccountTarget, VaultTarget};
pub use sessions::{
    AdminCredentials, LoginRecorded, NewSession, SessionDigest, SessionListing, SessionRow,
};
pub use users::{NewUser, UserChanges, UserDeletion, UserRow, UserSummary};
pub use vaults::{
    NewStorageAccount, NewVault, RotationRequest, StorageAccountRow, StorageAccountView, VaultRow,
    VaultSummary,
};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Known plaintext sealed under the master key to detect a wrong key at startup.
const MASTER_KEY_CANARY: &[u8] = b"obsync master key check v1";
const MASTER_KEY_CHECK_AAD: &str = "meta:master_key_check";

const META_MASTER_KEY_CHECK: &str = "master_key_check";
const META_INSTALLATION_ID: &str = "installation_id";
const META_INSTALLED_AT: &str = "installed_at";
const META_LAST_BACKUP_AT: &str = "last_backup_at";
const META_BACKUP_SNOOZED_UNTIL: &str = "backup_reminder_snoozed_until";

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("failed to prepare control store at {path}: {source}")]
    Prepare {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("control store error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("control store migration failed: {0}")]
    Migrate(#[from] MigrateError),
    #[error(
        "control store schema version {applied} is newer than this obsync supports \
         ({supported}); downgrades are not supported"
    )]
    NewerSchema { applied: i64, supported: i64 },
    #[error("{0} already exists")]
    Conflict(String),
    #[error("control store value `{0}` is corrupt")]
    CorruptMeta(&'static str),
    #[error(
        "the master key does not match the one this control store was created with; \
         check storage.master_key_file"
    )]
    MasterKeyMismatch,
    #[error(transparent)]
    MasterKey(#[from] MasterKeyError),
    #[error("control store {0} does not exist")]
    Missing(PathBuf),
}

/// Outcome of [`Store::verify_master_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterKeyCheck {
    /// No key had been recorded yet; this key is now the store's key.
    Initialised,
    /// The key matches the recorded one.
    Verified,
}

/// Outcome of migrating the control store on open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    /// Schema version after migrating.
    pub version: i64,
    /// Versions applied during this open.
    pub applied: Vec<i64>,
    /// Snapshot written before migrating an existing store, if any.
    pub snapshot: Option<PathBuf>,
}

/// Handle to the control store.
#[derive(Debug, Clone)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    /// Opens (creating if needed) the store at `path` and applies pending
    /// migrations. An existing store is snapshotted before migrating.
    pub async fn open(path: &Path) -> Result<(Self, MigrationReport), StoreError> {
        prepare_file(path)?;
        let store = Self::connect(path, true).await?;
        let report = store.migrate(path).await?;
        Ok((store, report))
    }

    /// Opens an existing store without creating or migrating it, for
    /// backup and restore. Callers check [`Store::schema_version`].
    pub async fn open_existing(path: &Path) -> Result<Self, StoreError> {
        if !path.is_file() {
            return Err(StoreError::Missing(path.to_owned()));
        }
        Self::connect(path, false).await
    }

    async fn connect(path: &Path, create: bool) -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(create)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await?;
        Ok(Self { pool })
    }

    /// The newest schema version applied to this store (0 for an empty file).
    pub async fn schema_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .applied_versions()
            .await?
            .into_iter()
            .max()
            .unwrap_or(0))
    }

    /// The newest schema version this build knows.
    pub fn supported_schema_version() -> i64 {
        MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0)
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Closes all connections, checkpointing the WAL.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    async fn migrate(&self, path: &Path) -> Result<MigrationReport, StoreError> {
        let applied = self.applied_versions().await?;
        let supported = Self::supported_schema_version();
        if let Some(&newest) = applied.iter().max()
            && newest > supported
        {
            return Err(StoreError::NewerSchema {
                applied: newest,
                supported,
            });
        }

        let pending: Vec<i64> = MIGRATOR
            .iter()
            .map(|m| m.version)
            .filter(|version| !applied.contains(version))
            .collect();

        let snapshot = match pending.first() {
            Some(first) if !applied.is_empty() => {
                let destination = snapshot_path(path, *first);
                self.snapshot(&destination).await?;
                Some(destination)
            }
            _ => None,
        };

        if !pending.is_empty() {
            MIGRATOR.run(&self.pool).await?;
        }

        Ok(MigrationReport {
            version: supported,
            applied: pending,
            snapshot,
        })
    }

    async fn applied_versions(&self) -> Result<Vec<i64>, StoreError> {
        let table: Option<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations'",
        )
        .fetch_optional(&self.pool)
        .await?;
        if table.is_none() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_scalar(
            "SELECT version FROM _sqlx_migrations WHERE success = 1 ORDER BY version",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Writes a transactionally consistent copy of the store to `destination`
    /// using `VACUUM INTO`. Safe to call while the store is in use.
    pub async fn snapshot(&self, destination: &Path) -> Result<(), StoreError> {
        if let Some(parent) = destination.parent() {
            create_private_dir(parent)?;
        }
        let destination_text = destination.to_str().ok_or_else(|| StoreError::Prepare {
            path: destination.to_owned(),
            source: std::io::Error::other("snapshot path is not valid UTF-8"),
        })?;
        sqlx::query("VACUUM INTO ?")
            .bind(destination_text)
            .execute(&self.pool)
            .await?;
        restrict_permissions(destination)?;
        Ok(())
    }

    async fn meta_get(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(sqlx::query_scalar("SELECT value FROM meta WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Inserts `value` unless `key` already exists; returns the stored value.
    async fn meta_get_or_insert(&self, key: &str, value: &str) -> Result<String, StoreError> {
        sqlx::query("INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT (key) DO NOTHING")
            .bind(key)
            .bind(value)
            .execute(&self.pool)
            .await?;
        self.meta_get(key)
            .await?
            .ok_or(StoreError::CorruptMeta("meta row vanished"))
    }

    /// Whether a master key has already been recorded in this store.
    pub async fn has_master_key(&self) -> Result<bool, StoreError> {
        Ok(self.meta_get(META_MASTER_KEY_CHECK).await?.is_some())
    }

    /// Verifies `key` against the check value recorded in the store, recording
    /// it on first use.
    pub async fn verify_master_key(&self, key: &MasterKey) -> Result<MasterKeyCheck, StoreError> {
        let fresh = STANDARD.encode(key.seal(MASTER_KEY_CANARY, MASTER_KEY_CHECK_AAD)?);
        let stored = self
            .meta_get_or_insert(META_MASTER_KEY_CHECK, &fresh)
            .await?;
        if stored == fresh {
            return Ok(MasterKeyCheck::Initialised);
        }
        let sealed = STANDARD
            .decode(&stored)
            .map_err(|_| StoreError::CorruptMeta(META_MASTER_KEY_CHECK))?;
        match key.open(&sealed, MASTER_KEY_CHECK_AAD) {
            Ok(plaintext) if plaintext.as_slice() == MASTER_KEY_CANARY => {
                Ok(MasterKeyCheck::Verified)
            }
            _ => Err(StoreError::MasterKeyMismatch),
        }
    }

    /// Returns this installation's stable identifier, creating it on first use.
    pub async fn installation_id(&self) -> Result<String, StoreError> {
        self.meta_get_or_insert(META_INSTALLATION_ID, &uuid::Uuid::now_v7().to_string())
            .await
    }

    /// When this installation was first used (ms), recorded on first ask.
    /// Stores from before this was recorded take their first administrator's
    /// creation time.
    pub async fn installed_at(&self) -> Result<i64, StoreError> {
        if let Some(at) = self.meta_i64(META_INSTALLED_AT).await? {
            return Ok(at);
        }
        let first: Option<i64> = sqlx::query_scalar("SELECT MIN(created_at) FROM admins")
            .fetch_one(&self.pool)
            .await?;
        let at = first.unwrap_or_else(crate::domain::time::now_ms);
        let stored = self
            .meta_get_or_insert(META_INSTALLED_AT, &at.to_string())
            .await?;
        stored
            .parse()
            .map_err(|_| StoreError::CorruptMeta(META_INSTALLED_AT))
    }

    /// The last successful backup (ms), if any (docs/08 §7.1).
    pub async fn last_backup_at(&self) -> Result<Option<i64>, StoreError> {
        self.meta_i64(META_LAST_BACKUP_AT).await
    }

    /// Records the last successful backup; `None` forgets it.
    pub async fn set_last_backup_at(&self, at: Option<i64>) -> Result<(), StoreError> {
        self.meta_set(META_LAST_BACKUP_AT, at).await
    }

    /// Until when administrators dismissed the backup reminder (ms).
    pub async fn backup_reminder_snoozed_until(&self) -> Result<Option<i64>, StoreError> {
        self.meta_i64(META_BACKUP_SNOOZED_UNTIL).await
    }

    /// Dismisses the backup reminder until `until` (ms), recording `audit`
    /// in the same transaction.
    pub async fn snooze_backup_reminder(
        &self,
        until: i64,
        audit: &audit::AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO meta (key, value) VALUES (?, ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(META_BACKUP_SNOOZED_UNTIL)
        .bind(until.to_string())
        .execute(&mut *tx)
        .await?;
        audit::append(&mut tx, audit).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn meta_i64(&self, key: &'static str) -> Result<Option<i64>, StoreError> {
        self.meta_get(key)
            .await?
            .map(|value| value.parse().map_err(|_| StoreError::CorruptMeta(key)))
            .transpose()
    }

    /// Sets `key` to `value`, or removes it for `None`.
    async fn meta_set(&self, key: &str, value: Option<i64>) -> Result<(), StoreError> {
        match value {
            Some(value) => {
                sqlx::query(
                    "INSERT INTO meta (key, value) VALUES (?, ?) \
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                )
                .bind(key)
                .bind(value.to_string())
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM meta WHERE key = ?")
                    .bind(key)
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }
}

/// Maps a unique-constraint violation to [`StoreError::Conflict`].
pub(crate) fn conflict_or(error: sqlx::Error, what: impl FnOnce() -> String) -> StoreError {
    match &error {
        sqlx::Error::Database(db) if db.is_unique_violation() => StoreError::Conflict(what()),
        _ => StoreError::Database(error),
    }
}

/// `<store dir>/backups/<store name>.pre-<version>.<unix ms>`.
fn snapshot_path(store: &Path, version: i64) -> PathBuf {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let name = store
        .file_name()
        .map_or_else(|| "obsync.db".into(), |name| name.to_string_lossy());
    store
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("backups")
        .join(format!("{name}.pre-{version:04}.{millis}"))
}

/// Ensures the parent directory exists and pre-creates the database file
/// with owner-only permissions (SQLite derives WAL/SHM permissions from it).
fn prepare_file(path: &Path) -> Result<(), StoreError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        create_private_dir(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map_err(|source| StoreError::Prepare {
        path: path.to_owned(),
        source,
    })?;
    Ok(())
}

fn create_private_dir(dir: &Path) -> Result<(), StoreError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(|source| StoreError::Prepare {
        path: dir.to_owned(),
        source,
    })
}

fn restrict_permissions(path: &Path) -> Result<(), StoreError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(
            |source| StoreError::Prepare {
                path: path.to_owned(),
                source,
            },
        )?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn open_in(dir: &Path) -> (Store, MigrationReport) {
        Store::open(&dir.join("data").join("obsync.db"))
            .await
            .unwrap()
    }

    async fn tables(store: &Store) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' AND name != '_sqlx_migrations' ORDER BY name",
        )
        .fetch_all(store.pool())
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn fresh_store_gets_full_schema_without_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let (store, report) = open_in(dir.path()).await;
        assert_eq!(report.applied, vec![1, 2]);
        assert_eq!(report.version, 2);
        assert_eq!(report.snapshot, None);
        assert_eq!(
            tables(&store).await,
            [
                "admin_known_ips",
                "admin_sessions",
                "admins",
                "alerts",
                "audit_events",
                "devices",
                "meta",
                "storage_accounts",
                "users",
                "vaults",
            ]
        );
    }

    #[tokio::test]
    async fn reopening_is_a_no_op() {
        let dir = tempfile::tempdir().unwrap();
        open_in(dir.path()).await.0.close().await;
        let (_, report) = open_in(dir.path()).await;
        assert!(report.applied.is_empty());
        assert_eq!(report.snapshot, None);
    }

    #[tokio::test]
    async fn pragmas_are_applied() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open_in(dir.path()).await;
        let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(store.pool())
            .await
            .unwrap();
        let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(store.pool())
            .await
            .unwrap();
        assert_eq!(journal, "wal");
        assert_eq!(foreign_keys, 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn files_are_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        open_in(dir.path()).await;
        let mode = |path: PathBuf| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.path().join("data/obsync.db")), 0o600);
        assert_eq!(mode(dir.path().join("data")), 0o700);
    }

    #[tokio::test]
    async fn newer_schema_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open_in(dir.path()).await;
        sqlx::query(
            "INSERT INTO _sqlx_migrations \
             (version, description, success, checksum, execution_time) \
             VALUES (9999, 'from the future', 1, x'00', 0)",
        )
        .execute(store.pool())
        .await
        .unwrap();
        store.close().await;
        let error = Store::open(&dir.path().join("data/obsync.db"))
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                StoreError::NewerSchema {
                    applied: 9999,
                    supported: 2
                }
            ),
            "{error}"
        );
    }

    #[tokio::test]
    async fn snapshot_is_a_usable_private_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open_in(dir.path()).await;
        let id = store.installation_id().await.unwrap();
        let destination = snapshot_path(&dir.path().join("data/obsync.db"), 2);
        assert!(destination.starts_with(dir.path().join("data/backups")));
        store.snapshot(&destination).await.unwrap();

        let copy = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&destination))
            .await
            .unwrap();
        let copied: String =
            sqlx::query_scalar("SELECT value FROM meta WHERE key = 'installation_id'")
                .fetch_one(&copy)
                .await
                .unwrap();
        assert_eq!(copied, id);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&destination)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[tokio::test]
    async fn master_key_is_recorded_then_verified() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open_in(dir.path()).await;
        let (key, text) = MasterKey::generate();
        assert_eq!(
            store.verify_master_key(&key).await.unwrap(),
            MasterKeyCheck::Initialised
        );
        let same = MasterKey::from_base64(&text).unwrap();
        assert_eq!(
            store.verify_master_key(&same).await.unwrap(),
            MasterKeyCheck::Verified
        );
        let (other, _) = MasterKey::generate();
        assert!(matches!(
            store.verify_master_key(&other).await,
            Err(StoreError::MasterKeyMismatch)
        ));
    }

    #[tokio::test]
    async fn installation_id_is_stable() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = open_in(dir.path()).await;
        let first = store.installation_id().await.unwrap();
        assert_eq!(store.installation_id().await.unwrap(), first);
    }
}
