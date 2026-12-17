//! Backup and restore of the control store.
//! See `docs/08-deployment-operations.md` §7.
//!
//! A backup is a directory `obsync-backup-<UTC time>/` holding a
//! transactionally consistent copy of the store (`obsync.db`, written with
//! `VACUUM INTO` while the server runs) and `manifest.json`. The master key
//! is never written into it; the manifest records only its fingerprint.

use std::{
    collections::BTreeMap,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
};

use sha2::{Digest as _, Sha256};

use super::Actor;
use crate::{
    crypto::{MasterKey, MasterKeyError},
    domain::time::{compact, now_ms, rfc3339},
    store::{self, InventoryVault, Store, StoreError},
};

pub const MANIFEST_FILE: &str = "manifest.json";
pub const DATABASE_FILE: &str = "obsync.db";
const FORMAT: u32 = 1;
const KIND: &str = "control_store";

/// `manifest.json`. Contains no secrets.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub kind: String,
    pub created_at: String,
    pub obsync_version: String,
    pub schema_version: i64,
    pub installation_id: String,
    /// `None` for a store that never recorded a master key.
    pub master_key_fingerprint: Option<String>,
    /// File name → `sha256:<hex>`.
    pub files: BTreeMap<String, String>,
    pub counts: Counts,
    pub vaults: Vec<InventoryVault>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Counts {
    pub admins: i64,
    pub users: i64,
    pub vaults: i64,
    pub devices: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    MasterKey(#[from] MasterKeyError),
    #[error(
        "control store schema version {found} is newer than this obsync supports ({supported})"
    )]
    NewerSchema { found: i64, supported: i64 },
    #[error("{0} is not an obsync control store backup: {1}")]
    Manifest(PathBuf, String),
    #[error("{0} does not match the checksum in the manifest; the backup is damaged")]
    Checksum(PathBuf),
    #[error("the backed-up control store was never initialised (it has no master key check)")]
    NotInitialised,
    #[error(
        "master key file {path} does not exist; put back the master key with fingerprint \
         {expected} (or pass it with --master-key). A new key is never generated"
    )]
    MasterKeyMissing { path: PathBuf, expected: String },
    #[error(
        "the master key {found} does not belong to this backup, which needs {expected}; \
         put back the matching master key"
    )]
    MasterKeyMismatch { expected: String, found: String },
    #[error(
        "--master-key ({supplied}) differs from the existing master key file {path} \
         ({existing}); it is never overwritten. Remove the file first if it is wrong"
    )]
    MasterKeyConflict {
        path: PathBuf,
        existing: String,
        supplied: String,
    },
    #[error(
        "{0} exists, so the control store looks in use; stop obsync first. \
         If obsync is stopped and the file is left over from a crash, pass --force"
    )]
    InUse(PathBuf),
    #[error("the backup's installation id does not match its manifest")]
    InstallationMismatch,
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> BackupError + '_ {
    move |source| BackupError::Io {
        path: path.to_owned(),
        source,
    }
}

/// A backup that was written.
#[derive(Debug)]
pub struct Backup {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

/// Writes a backup of `store` into a new directory under `output`.
/// `master_key` is the key verified against the store, if it has one.
pub async fn create(
    store: &Store,
    master_key: Option<&MasterKey>,
    output: &Path,
) -> Result<Backup, BackupError> {
    let supported = Store::supported_schema_version();
    let found = store.schema_version().await?;
    if found > supported {
        return Err(BackupError::NewerSchema { found, supported });
    }

    let now = now_ms();
    // Recorded before the snapshot so that the copy carries it too, and a
    // store restored from this backup knows when it was taken; undone when
    // the backup fails.
    let previous = store.last_backup_at().await?;
    store.set_last_backup_at(Some(now)).await?;
    match write(store, master_key, output, now).await {
        Ok(backup) => {
            record_backup(store, &backup).await;
            Ok(backup)
        }
        Err(error) => {
            if let Err(undo) = store.set_last_backup_at(previous).await {
                tracing::warn!(error = %undo, "failed to undo the last backup time");
            }
            Err(error)
        }
    }
}

/// Writes `system.backup_completed`. The backup is complete either way.
async fn record_backup(store: &Store, backup: &Backup) {
    let name = backup
        .dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let record = Actor::Cli
        .audit("system.backup_completed")
        .detail(serde_json::json!({
            "name": name,
            "counts": backup.manifest.counts,
        }));
    if let Err(error) = store.append_audit(&record).await {
        tracing::warn!(error = %error, "failed to record the backup in the audit log");
    }
}

async fn write(
    store: &Store,
    master_key: Option<&MasterKey>,
    output: &Path,
    now: i64,
) -> Result<Backup, BackupError> {
    let dir = output.join(format!("obsync-backup-{}", compact(now)));
    private_dir_all(output)?;
    private_dir(&dir)?;

    // The installation id is created lazily; make sure the copy carries
    // the live store's id rather than minting its own.
    store.installation_id().await?;
    let database = dir.join(DATABASE_FILE);
    store.snapshot(&database).await?;

    // Read the inventory from the snapshot, so that it matches the copy.
    let copy = Store::open_existing(&database).await?;
    let read = async {
        Ok::<_, StoreError>((
            copy.schema_version().await?,
            copy.installation_id().await?,
            copy.inventory().await?,
        ))
    }
    .await;
    copy.close().await;
    let (schema_version, installation_id, inventory) = read?;

    let manifest = Manifest {
        format: FORMAT,
        kind: KIND.to_owned(),
        created_at: rfc3339(now),
        obsync_version: env!("CARGO_PKG_VERSION").to_owned(),
        schema_version,
        installation_id,
        master_key_fingerprint: master_key.map(MasterKey::fingerprint),
        files: BTreeMap::from([(DATABASE_FILE.to_owned(), sha256_file(&database)?)]),
        counts: Counts {
            admins: inventory.admins,
            users: inventory.users,
            vaults: inventory.vaults,
            devices: inventory.devices,
        },
        vaults: inventory.vault_list,
    };
    let path = dir.join(MANIFEST_FILE);
    let mut json = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| BackupError::Manifest(path.clone(), error.to_string()))?;
    json.push(b'\n');
    write_private(&path, &json)?;
    Ok(Backup { dir, manifest })
}

/// Where the restored store goes and how to find the master key.
#[derive(Debug, Clone, Copy)]
pub struct RestoreTarget<'a> {
    /// `storage.path`.
    pub store: &'a Path,
    /// `storage.master_key_file`.
    pub master_key_file: &'a Path,
    /// A saved master key to install when `master_key_file` is missing.
    pub install_master_key: Option<&'a Path>,
    /// Restore even though the store's `-wal`/`-shm` files exist.
    pub force: bool,
}

/// A completed restore.
#[derive(Debug)]
pub struct Restored {
    pub manifest: Manifest,
    /// Where the replaced store was moved, if there was one.
    pub moved_aside: Option<PathBuf>,
    pub master_key_installed: bool,
    /// The backup predates this build's schema; `serve` will migrate it.
    pub migration_pending: bool,
}

/// Restores the backup in `source` over the store at `target.store`.
/// obsync must not be running.
pub async fn restore(source: &Path, target: RestoreTarget<'_>) -> Result<Restored, BackupError> {
    let manifest = read_manifest(source)?;
    let backup_db = source.join(DATABASE_FILE);
    let expected = manifest
        .files
        .get(DATABASE_FILE)
        .ok_or_else(|| BackupError::Manifest(source.to_owned(), "no obsync.db entry".into()))?;
    if &sha256_file(&backup_db)? != expected {
        return Err(BackupError::Checksum(backup_db));
    }
    let supported = Store::supported_schema_version();
    if manifest.schema_version > supported {
        return Err(BackupError::NewerSchema {
            found: manifest.schema_version,
            supported,
        });
    }
    if !target.force
        && let Some(side) = store::side_files(target.store)
            .into_iter()
            .find(|path| path.exists())
    {
        return Err(BackupError::InUse(side));
    }

    let expected_key = manifest
        .master_key_fingerprint
        .clone()
        .ok_or(BackupError::NotInitialised)?;
    let master_key_installed = ensure_master_key(&target, &expected_key)?;
    let key = MasterKey::load(target.master_key_file)?;
    if key.fingerprint() != expected_key {
        return Err(BackupError::MasterKeyMismatch {
            expected: expected_key,
            found: key.fingerprint(),
        });
    }

    let dir = parent_of(target.store);
    private_dir_all(dir)?;
    let staging = staging_path(target.store);
    remove_with_side_files(&staging)?;
    std::fs::copy(&backup_db, &staging).map_err(io(&staging))?;
    set_private(&staging)?;

    let checked = check_staged(&staging, &manifest, &key).await;
    let checked = match checked {
        Ok(checked) => checked,
        Err(error) => {
            let _ = remove_with_side_files(&staging);
            return Err(error);
        }
    };
    if let Some(side) = store::side_files(&staging)
        .into_iter()
        .find(|path| path.exists())
    {
        return Err(BackupError::Io {
            path: side,
            source: std::io::Error::other("left behind after closing the restored store"),
        });
    }

    let moved_aside = store::install_restored(&staging, target.store)?;
    Ok(Restored {
        manifest,
        moved_aside,
        master_key_installed,
        migration_pending: checked < supported,
    })
}

/// Verifies the staged copy against the manifest and the master key and
/// records the restore in its audit log. Returns its schema version.
async fn check_staged(
    staging: &Path,
    manifest: &Manifest,
    key: &MasterKey,
) -> Result<i64, BackupError> {
    let staged = Store::open_existing(staging).await?;
    let result = async {
        if !staged.has_master_key().await? {
            return Err(BackupError::NotInitialised);
        }
        if staged.installation_id().await? != manifest.installation_id {
            return Err(BackupError::InstallationMismatch);
        }
        match staged.verify_master_key(key).await {
            Ok(_) => {}
            Err(StoreError::MasterKeyMismatch) => {
                return Err(BackupError::MasterKeyMismatch {
                    expected: manifest.master_key_fingerprint.clone().unwrap_or_default(),
                    found: key.fingerprint(),
                });
            }
            Err(error) => return Err(error.into()),
        }
        let version = staged.schema_version().await?;
        staged
            .append_audit(
                &Actor::Cli
                    .audit("system.restored")
                    .detail(serde_json::json!({
                        "created_at": manifest.created_at,
                        "installation_id": manifest.installation_id,
                        "schema_version": version,
                    })),
            )
            .await?;
        Ok(version)
    }
    .await;
    staged.close().await;
    result
}

/// Installs the saved master key when the key file is missing. Returns
/// whether it did. Never overwrites an existing key file.
fn ensure_master_key(target: &RestoreTarget<'_>, expected: &str) -> Result<bool, BackupError> {
    let path = target.master_key_file;
    if path.exists() {
        // A supplied key must agree with the one in place; it is never
        // silently ignored and never overwrites it.
        if let Some(saved) = target.install_master_key {
            let (saved, existing) = (MasterKey::load(saved)?, MasterKey::load(path)?);
            if saved.fingerprint() != existing.fingerprint() {
                return Err(BackupError::MasterKeyConflict {
                    path: path.to_owned(),
                    existing: existing.fingerprint(),
                    supplied: saved.fingerprint(),
                });
            }
        }
        return Ok(false);
    }
    let Some(saved) = target.install_master_key else {
        return Err(BackupError::MasterKeyMissing {
            path: path.to_owned(),
            expected: expected.to_owned(),
        });
    };
    let key = MasterKey::load(saved)?;
    if key.fingerprint() != expected {
        return Err(BackupError::MasterKeyMismatch {
            expected: expected.to_owned(),
            found: key.fingerprint(),
        });
    }
    let contents = zeroize::Zeroizing::new(std::fs::read(saved).map_err(io(saved))?);
    let dir = parent_of(path);
    private_dir_all(dir)?;
    write_private(path, &contents)?;
    store::match_owner(path, dir)?;
    Ok(true)
}

/// Reads and checks `manifest.json` in `source`.
pub fn read_manifest(source: &Path) -> Result<Manifest, BackupError> {
    let path = source.join(MANIFEST_FILE);
    let text = std::fs::read(&path).map_err(io(&path))?;
    let manifest: Manifest = serde_json::from_slice(&text)
        .map_err(|error| BackupError::Manifest(source.to_owned(), error.to_string()))?;
    if manifest.kind != KIND || manifest.format != FORMAT {
        return Err(BackupError::Manifest(
            source.to_owned(),
            format!(
                "unsupported kind `{}` or format {}",
                manifest.kind, manifest.format
            ),
        ));
    }
    Ok(manifest)
}

/// `sha256:<hex>` of a file's contents.
pub fn sha256_file(path: &Path) -> Result<String, BackupError> {
    let mut file = std::fs::File::open(path).map_err(io(path))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(io(path))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(format!("sha256:{hex}"))
}

fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn staging_path(target: &Path) -> PathBuf {
    let mut name = target
        .file_name()
        .map_or_else(|| "obsync.db".into(), ToOwned::to_owned);
    name.push(".restoring");
    target.with_file_name(name)
}

fn remove_with_side_files(path: &Path) -> Result<(), BackupError> {
    for file in [path.to_owned()].into_iter().chain(store::side_files(path)) {
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(io(&file)(error)),
        }
    }
    Ok(())
}

/// Creates `dir` and missing parents; directories it creates are `0700`.
fn private_dir_all(dir: &Path) -> Result<(), BackupError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(io(dir))
}

/// Creates `dir` with mode `0700`; fails if it exists.
fn private_dir(dir: &Path) -> Result<(), BackupError> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(io(dir))
}

/// Writes a new file readable only by its owner; fails if it exists.
fn write_private(path: &Path, contents: &[u8]) -> Result<(), BackupError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).map_err(io(path))?;
    file.write_all(contents).map_err(io(path))?;
    file.sync_all().map_err(io(path))
}

fn set_private(path: &Path) -> Result<(), BackupError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io(path))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    use super::*;
    use crate::store::AuditFilter;

    struct Installation {
        _dir: tempfile::TempDir,
        root: PathBuf,
        store_path: PathBuf,
        key_path: PathBuf,
        key_text: String,
    }

    /// An initialised installation with one user, vault and storage account.
    async fn installation() -> (Installation, Store, MasterKey) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let store_path = root.join("data/obsync.db");
        let key_path = root.join("data/master_key");
        let (store, _) = Store::open(&store_path).await.unwrap();
        let (key, text) = MasterKey::generate();
        std::fs::write(&key_path, text.as_bytes()).unwrap();
        store.verify_master_key(&key).await.unwrap();
        crate::service::users::create(&store, Actor::Cli, "alice", None)
            .await
            .unwrap();
        crate::service::vaults::create(&store, &key, Actor::Cli, None, "Notes")
            .await
            .unwrap();
        let installation = Installation {
            _dir: dir,
            root,
            store_path,
            key_path,
            key_text: text.to_string(),
        };
        (installation, store, key)
    }

    fn target(installation: &Installation) -> RestoreTarget<'_> {
        RestoreTarget {
            store: &installation.store_path,
            master_key_file: &installation.key_path,
            install_master_key: None,
            force: false,
        }
    }

    #[tokio::test]
    async fn backup_writes_a_consistent_copy_and_manifest() {
        let (inst, store, key) = installation().await;
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();

        assert!(backup.dir.starts_with(inst.root.join("out")));
        let manifest = read_manifest(&backup.dir).unwrap();
        assert_eq!(manifest, backup.manifest);
        assert_eq!(manifest.schema_version, Store::supported_schema_version());
        assert_eq!(
            manifest.installation_id,
            store.installation_id().await.unwrap()
        );
        assert_eq!(manifest.master_key_fingerprint, Some(key.fingerprint()));
        assert_eq!(
            (
                manifest.counts.users,
                manifest.counts.vaults,
                manifest.counts.devices
            ),
            (1, 1, 0)
        );
        assert_eq!(manifest.vaults[0].name, "Notes");
        assert_eq!(
            manifest.files[DATABASE_FILE],
            sha256_file(&backup.dir.join(DATABASE_FILE)).unwrap()
        );
        // The snapshot was closed cleanly and the manifest holds no key.
        assert!(
            store::side_files(&backup.dir.join(DATABASE_FILE))
                .iter()
                .all(|path| !path.exists())
        );
        let json = std::fs::read_to_string(backup.dir.join(MANIFEST_FILE)).unwrap();
        assert!(!json.contains(&inst.key_text));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&backup.dir), 0o700);
            assert_eq!(mode(&backup.dir.join(MANIFEST_FILE)), 0o600);
            assert_eq!(mode(&backup.dir.join(DATABASE_FILE)), 0o600);
        }
    }

    #[tokio::test]
    async fn a_backup_records_its_time_in_the_store_and_in_the_copy() {
        let (inst, store, key) = installation().await;
        assert_eq!(store.last_backup_at().await.unwrap(), None);
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();

        let recorded = store.last_backup_at().await.unwrap().expect("recorded");
        assert_eq!(rfc3339(recorded), backup.manifest.created_at);
        let copy = Store::open_existing(&backup.dir.join(DATABASE_FILE))
            .await
            .unwrap();
        assert_eq!(copy.last_backup_at().await.unwrap(), Some(recorded));
        copy.close().await;

        let rows = store
            .audit_page(&store::AuditFilter::default(), None, 50)
            .await
            .unwrap();
        let row = rows
            .iter()
            .find(|row| row.action == "system.backup_completed")
            .expect("audited");
        assert_eq!(row.actor_kind, "cli");
    }

    #[tokio::test]
    async fn a_failed_backup_keeps_the_previous_time() {
        let (inst, store, key) = installation().await;
        store.set_last_backup_at(Some(1_000)).await.unwrap();
        // The output path is a file, so no backup directory can be made.
        let blocked = inst.root.join("blocked");
        std::fs::write(&blocked, b"").unwrap();
        create(&store, Some(&key), &blocked).await.unwrap_err();
        assert_eq!(store.last_backup_at().await.unwrap(), Some(1_000));
    }

    #[tokio::test]
    async fn restore_replaces_the_store_and_keeps_the_old_one() {
        let (inst, store, key) = installation().await;
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();
        // A change after the backup, which the restore undoes.
        crate::service::users::create(&store, Actor::Cli, "bob", None)
            .await
            .unwrap();
        store.close().await;

        let restored = restore(&backup.dir, target(&inst)).await.unwrap();
        assert!(!restored.master_key_installed);
        assert!(!restored.migration_pending);
        let aside = restored.moved_aside.unwrap();
        assert!(aside.starts_with(inst.root.join("data/backups")));

        let (store, _) = Store::open(&inst.store_path).await.unwrap();
        assert_eq!(store.inventory().await.unwrap().users, 1);
        let page = store
            .audit_page(
                &AuditFilter {
                    action: Some("system.restored"),
                    ..AuditFilter::default()
                },
                None,
                10,
            )
            .await
            .unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].actor_kind, "cli");
        store.close().await;

        let (old, _) = Store::open(&aside).await.unwrap();
        assert_eq!(old.inventory().await.unwrap().users, 2);
    }

    #[tokio::test]
    async fn restore_refuses_a_running_store_unless_forced() {
        let (inst, store, key) = installation().await;
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();
        // The store is still open, so its -wal file exists.
        let error = restore(&backup.dir, target(&inst)).await.unwrap_err();
        assert!(matches!(error, BackupError::InUse(_)), "{error}");
        store.close().await;
    }

    #[tokio::test]
    async fn restore_detects_a_damaged_backup() {
        let (inst, store, key) = installation().await;
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();
        store.close().await;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(backup.dir.join(DATABASE_FILE))
            .unwrap();
        file.write_all(b"x").unwrap();
        let error = restore(&backup.dir, target(&inst)).await.unwrap_err();
        assert!(matches!(error, BackupError::Checksum(_)), "{error}");
    }

    #[tokio::test]
    async fn restore_requires_the_matching_master_key() {
        let (inst, store, key) = installation().await;
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();
        store.close().await;

        // Missing key: refused, and never generated.
        std::fs::remove_file(&inst.key_path).unwrap();
        let error = restore(&backup.dir, target(&inst)).await.unwrap_err();
        assert!(
            matches!(error, BackupError::MasterKeyMissing { .. }),
            "{error}"
        );
        assert!(!inst.key_path.exists());

        // Wrong key: refused.
        let (_, other) = MasterKey::generate();
        std::fs::write(&inst.key_path, other.as_bytes()).unwrap();
        let error = restore(&backup.dir, target(&inst)).await.unwrap_err();
        assert!(
            matches!(error, BackupError::MasterKeyMismatch { .. }),
            "{error}"
        );
        std::fs::remove_file(&inst.key_path).unwrap();

        // Saved key supplied: installed, then the restore succeeds.
        let saved = inst.root.join("saved_key");
        std::fs::write(&saved, &inst.key_text).unwrap();
        let restored = restore(
            &backup.dir,
            RestoreTarget {
                install_master_key: Some(&saved),
                ..target(&inst)
            },
        )
        .await
        .unwrap();
        assert!(restored.master_key_installed);
        let installed = MasterKey::load(&inst.key_path).unwrap();
        assert_eq!(installed.fingerprint(), key.fingerprint());
        assert!(
            STANDARD
                .decode(std::fs::read_to_string(&inst.key_path).unwrap().trim())
                .is_ok()
        );
    }

    #[tokio::test]
    async fn restore_refuses_a_supplied_key_that_differs_from_the_existing_one() {
        let (inst, store, key) = installation().await;
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();
        store.close().await;
        let wrong = inst.root.join("wrong_key");
        std::fs::write(&wrong, MasterKey::generate().1.as_bytes()).unwrap();
        let error = restore(
            &backup.dir,
            RestoreTarget {
                install_master_key: Some(&wrong),
                ..target(&inst)
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(error, BackupError::MasterKeyConflict { .. }),
            "{error}"
        );
        assert_eq!(
            MasterKey::load(&inst.key_path).unwrap().fingerprint(),
            key.fingerprint()
        );

        // The matching key is accepted and leaves the file alone.
        let same = inst.root.join("same_key");
        std::fs::write(&same, &inst.key_text).unwrap();
        let restored = restore(
            &backup.dir,
            RestoreTarget {
                install_master_key: Some(&same),
                ..target(&inst)
            },
        )
        .await
        .unwrap();
        assert!(!restored.master_key_installed);
    }

    #[tokio::test]
    async fn restore_onto_a_fresh_machine() {
        let (inst, store, key) = installation().await;
        let backup = create(&store, Some(&key), &inst.root.join("out"))
            .await
            .unwrap();
        store.close().await;
        std::fs::remove_dir_all(inst.root.join("data")).unwrap();

        let saved = inst.root.join("saved_key");
        std::fs::write(&saved, &inst.key_text).unwrap();
        let restored = restore(
            &backup.dir,
            RestoreTarget {
                install_master_key: Some(&saved),
                ..target(&inst)
            },
        )
        .await
        .unwrap();
        assert_eq!(restored.moved_aside, None);
        let (store, _) = Store::open(&inst.store_path).await.unwrap();
        assert_eq!(store.inventory().await.unwrap().vaults, 1);
    }
}
