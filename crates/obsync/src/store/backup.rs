//! Backup inventory and installing a restored control store.
//! See `docs/08-deployment-operations.md` §7.

use std::path::{Path, PathBuf};

use super::{StoreError, create_private_dir, restrict_permissions};
use crate::domain::time::now_ms;

/// What a backup contains, recorded in its manifest for checking a restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    pub admins: i64,
    pub users: i64,
    pub vaults: i64,
    pub devices: i64,
    pub vault_list: Vec<InventoryVault>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow, serde::Serialize, serde::Deserialize)]
pub struct InventoryVault {
    pub name: String,
    pub couch_db: String,
}

impl super::Store {
    /// Counts of the stored objects and the vaults with their databases.
    pub async fn inventory(&self) -> Result<Inventory, StoreError> {
        let (admins, users, vaults, devices): (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM admins), (SELECT COUNT(*) FROM users), \
             (SELECT COUNT(*) FROM vaults), (SELECT COUNT(*) FROM devices)",
        )
        .fetch_one(self.pool())
        .await?;
        Ok(Inventory {
            admins,
            users,
            vaults,
            devices,
            vault_list: sqlx::query_as("SELECT name, couch_db FROM vaults ORDER BY id")
                .fetch_all(self.pool())
                .await?,
        })
    }
}

/// The SQLite side files of a database in WAL mode.
pub fn side_files(database: &Path) -> [PathBuf; 2] {
    ["-wal", "-shm"].map(|suffix| {
        let mut name = database.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    })
}

/// Replaces the store at `target` with the closed database at `staging`.
///
/// The current store, with its `-wal` and `-shm` files, is first moved to
/// `<dir>/backups/<name>.before-restore.<unix ms>`; that path is returned
/// (`None` when there was no store). The installed file and a newly
/// created `backups/` directory take the owner of the store's directory,
/// so that a restore run as root leaves files the server can use.
pub fn install_restored(staging: &Path, target: &Path) -> Result<Option<PathBuf>, StoreError> {
    let io = |path: &Path| {
        let path = path.to_owned();
        move |source| StoreError::Prepare { path, source }
    };
    let dir = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let moved = if target.exists() {
        let backups = dir.join("backups");
        let created = !backups.exists();
        create_private_dir(&backups)?;
        if created {
            match_owner(&backups, dir)?;
        }
        let name = target
            .file_name()
            .map_or_else(|| "obsync.db".into(), |name| name.to_string_lossy());
        let aside = backups.join(format!("{name}.before-restore.{}", now_ms()));
        for (from, to) in [target.to_owned()]
            .into_iter()
            .chain(side_files(target))
            .zip([aside.clone()].into_iter().chain(side_files(&aside)))
        {
            if from.exists() {
                std::fs::rename(&from, &to).map_err(io(&from))?;
            }
        }
        Some(aside)
    } else {
        create_private_dir(dir)?;
        None
    };

    std::fs::rename(staging, target).map_err(io(staging))?;
    restrict_permissions(target)?;
    match_owner(target, dir)?;
    Ok(moved)
}

/// Gives `path` the owner of `reference` if they differ.
pub fn match_owner(path: &Path, reference: &Path) -> Result<(), StoreError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let io = |source| StoreError::Prepare {
            path: path.to_owned(),
            source,
        };
        let want = std::fs::metadata(reference).map_err(io)?;
        let have = std::fs::metadata(path).map_err(io)?;
        if (have.uid(), have.gid()) != (want.uid(), want.gid()) {
            std::os::unix::fs::chown(path, Some(want.uid()), Some(want.gid())).map_err(io)?;
        }
    }
    #[cfg(not(unix))]
    let _ = (path, reference);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[tokio::test]
    async fn inventory_counts_objects() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&dir.path().join("obsync.db")).await.unwrap();
        let inventory = store.inventory().await.unwrap();
        assert_eq!(
            inventory,
            Inventory {
                admins: 0,
                users: 0,
                vaults: 0,
                devices: 0,
                vault_list: Vec::new(),
            }
        );
    }

    #[test]
    fn install_moves_the_old_store_and_its_side_files_aside() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("data/obsync.db");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "old").unwrap();
        let [wal, shm] = side_files(&target);
        std::fs::write(&wal, "old wal").unwrap();
        std::fs::write(&shm, "old shm").unwrap();
        let staging = dir.path().join("data/obsync.db.restoring");
        std::fs::write(&staging, "new").unwrap();

        let aside = install_restored(&staging, &target).unwrap().unwrap();

        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        assert!(!wal.exists() && !shm.exists() && !staging.exists());
        assert!(aside.starts_with(dir.path().join("data/backups")));
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "old");
        let [aside_wal, aside_shm] = side_files(&aside);
        assert_eq!(std::fs::read_to_string(aside_wal).unwrap(), "old wal");
        assert_eq!(std::fs::read_to_string(aside_shm).unwrap(), "old shm");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn install_into_an_empty_directory() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("fresh/obsync.db");
        let staging = dir.path().join("staged.db");
        std::fs::write(&staging, "new").unwrap();
        assert_eq!(install_restored(&staging, &target).unwrap(), None);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
    }
}
