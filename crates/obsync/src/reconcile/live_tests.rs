//! Reconciler tests against a real CouchDB. They run only when
//! `OBSYNC_TEST_COUCHDB_URL` is set, e.g.
//! `http://admin:password@127.0.0.1:5984`; otherwise they pass trivially.

use std::sync::Arc;

use url::Url;

use super::*;
use crate::{
    couch::{Probe, Security},
    domain::vault::{VaultState, storage_account_aad},
    service::{self, Actor},
    store::VaultRow,
};

struct Fixture {
    _dir: tempfile::TempDir,
    store: Store,
    couch: CouchAdmin,
    key: Arc<MasterKey>,
    reconciler: Reconciler,
}

async fn fixture() -> Option<Fixture> {
    let Ok(raw) = std::env::var("OBSYNC_TEST_COUCHDB_URL") else {
        eprintln!("OBSYNC_TEST_COUCHDB_URL is not set; skipping live CouchDB test");
        return None;
    };
    let mut url = Url::parse(&raw).expect("OBSYNC_TEST_COUCHDB_URL");
    let user = url.username().to_owned();
    let password = url.password().unwrap_or_default().to_owned();
    url.set_username("").unwrap();
    url.set_password(None).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
    let couch = CouchAdmin::new(url, &user, &password).unwrap();
    let key = Arc::new(MasterKey::generate().0);
    let reconciler = Reconciler::new(store.clone(), couch.clone(), key.clone());
    reconciler.reconcile_node().await.unwrap();
    Some(Fixture {
        _dir: dir,
        store,
        couch,
        key,
        reconciler,
    })
}

impl Fixture {
    async fn vault(&self) -> VaultRow {
        let name = format!("u{}", &uuid::Uuid::now_v7().simple().to_string()[20..]);
        service::users::create(&self.store, Actor::Cli, &name, None)
            .await
            .unwrap();
        service::vaults::create(&self.store, &self.key, Actor::Cli, Some(&name), "Notes")
            .await
            .unwrap()
            .1
    }

    async fn account(&self, vault: &VaultRow) -> (String, String) {
        let row = self
            .store
            .default_storage_account(&vault.id)
            .await
            .unwrap()
            .unwrap();
        let password = self
            .key
            .open(&row.password_enc, &storage_account_aad(&row.id))
            .unwrap();
        (row.username, String::from_utf8(password.to_vec()).unwrap())
    }

    async fn state(&self, vault: &VaultRow) -> Option<String> {
        sqlx::query_scalar("SELECT state FROM vaults WHERE id = ?")
            .bind(&vault.id)
            .fetch_optional(self.store.pool())
            .await
            .unwrap()
    }

    async fn set_state(&self, vault: &VaultRow, state: VaultState) {
        sqlx::query("UPDATE vaults SET state = ? WHERE id = ?")
            .bind(state.as_str())
            .bind(&vault.id)
            .execute(self.store.pool())
            .await
            .unwrap();
    }

    async fn doc_count(&self, vault: &VaultRow) -> Option<u64> {
        self.couch
            .db_info(&vault.couch_db)
            .await
            .unwrap()
            .map(|info| info["doc_count"].as_u64().unwrap())
    }
}

#[tokio::test]
async fn provisioning_creates_everything_and_is_idempotent() {
    let Some(f) = fixture().await else { return };
    let vault = f.vault().await;
    let (account, password) = f.account(&vault).await;

    let outcome = f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    assert_eq!(
        outcome,
        Outcome::Converged {
            transition: Some((VaultState::Provisioning, VaultState::Ready)),
            repairs: vec![
                Repair::CreatedDatabase,
                Repair::CreatedAccount(account.clone()),
                Repair::RewroteSecurity,
            ],
        }
    );
    assert_eq!(f.state(&vault).await.as_deref(), Some("ready"));
    assert_eq!(
        f.couch
            .probe(&vault.couch_db, &account, &password)
            .await
            .unwrap(),
        Probe::Ok
    );
    assert_eq!(
        f.couch
            .probe(&vault.couch_db, &account, "wrong")
            .await
            .unwrap(),
        Probe::Unauthorized
    );

    let again = f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    assert_eq!(
        again,
        Outcome::Converged {
            transition: None,
            repairs: vec![],
        }
    );
}

#[tokio::test]
async fn accounts_cannot_reach_other_vaults() {
    let Some(f) = fixture().await else { return };
    let first = f.vault().await;
    let second = f.vault().await;
    f.reconciler.reconcile_vault(&first.id).await.unwrap();
    f.reconciler.reconcile_vault(&second.id).await.unwrap();
    let (account, password) = f.account(&first).await;
    assert_eq!(
        f.couch
            .probe(&second.couch_db, &account, &password)
            .await
            .unwrap(),
        Probe::Forbidden
    );
}

#[tokio::test]
async fn drift_is_repaired() {
    let Some(f) = fixture().await else { return };
    let vault = f.vault().await;
    let (account, password) = f.account(&vault).await;
    f.reconciler.reconcile_vault(&vault.id).await.unwrap();

    // Someone opens the database to everyone and changes the password.
    f.couch
        .set_security(&vault.couch_db, &Security::default())
        .await
        .unwrap();
    let rev = f.couch.user(&account).await.unwrap().unwrap().rev;
    f.couch
        .put_user(&account, "changed", Some(&rev))
        .await
        .unwrap();
    // CouchDB's authentication cache picks up the change asynchronously;
    // until it does, the old password still works and there is no drift to
    // see. Wait for the change to take effect, as it would in real life.
    let mut rejected = false;
    for _ in 0..50 {
        let probe = f
            .couch
            .probe(&vault.couch_db, &account, &password)
            .await
            .unwrap();
        if probe == Probe::Unauthorized {
            rejected = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(rejected, "CouchDB kept accepting the old password");

    let outcome = f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    assert_eq!(
        outcome,
        Outcome::Converged {
            transition: None,
            repairs: vec![
                Repair::RewroteSecurity,
                Repair::ResetAccountPassword(account.clone()),
            ],
        }
    );
    assert_eq!(
        f.couch
            .probe(&vault.couch_db, &account, &password)
            .await
            .unwrap(),
        Probe::Ok
    );

    // The database disappears entirely.
    f.couch.delete_db(&vault.couch_db).await.unwrap();
    let outcome = f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    assert_eq!(
        outcome,
        Outcome::Converged {
            transition: None,
            repairs: vec![Repair::CreatedDatabase, Repair::RewroteSecurity],
        }
    );
}

#[tokio::test]
async fn reset_empties_the_database() {
    let Some(f) = fixture().await else { return };
    let vault = f.vault().await;
    f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    f.couch
        .put_doc(&vault.couch_db, "note", &serde_json::json!({"text": "hi"}))
        .await
        .unwrap();
    assert_eq!(f.doc_count(&vault).await, Some(1));

    f.set_state(&vault, VaultState::Resetting).await;
    let outcome = f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    assert!(matches!(
        outcome,
        Outcome::Converged {
            transition: Some((VaultState::Resetting, VaultState::Ready)),
            ..
        }
    ));
    assert_eq!(f.doc_count(&vault).await, Some(0));
    let (account, password) = f.account(&vault).await;
    assert_eq!(
        f.couch
            .probe(&vault.couch_db, &account, &password)
            .await
            .unwrap(),
        Probe::Ok
    );
}

#[tokio::test]
async fn delete_removes_couchdb_state_and_records() {
    let Some(f) = fixture().await else { return };
    let vault = f.vault().await;
    let (account, _) = f.account(&vault).await;
    f.reconciler.reconcile_vault(&vault.id).await.unwrap();

    f.set_state(&vault, VaultState::Deleting).await;
    assert_eq!(
        f.reconciler.reconcile_vault(&vault.id).await.unwrap(),
        Outcome::Removed
    );
    assert_eq!(f.doc_count(&vault).await, None);
    assert!(f.couch.user(&account).await.unwrap().is_none());
    assert_eq!(f.state(&vault).await, None);
    assert_eq!(
        f.reconciler.reconcile_vault(&vault.id).await.unwrap(),
        Outcome::Gone
    );
}

#[tokio::test]
async fn node_configuration_converges() {
    let Some(f) = fixture().await else { return };
    f.couch
        .set_config("chttpd", "enable_cors", "true")
        .await
        .unwrap();
    let changes = f.reconciler.reconcile_node().await.unwrap();
    assert_eq!(changes, ["set chttpd/enable_cors = false"]);
    assert!(f.reconciler.reconcile_node().await.unwrap().is_empty());
}

#[tokio::test]
async fn rotation_replaces_the_account_without_a_gap() {
    let Some(f) = fixture().await else { return };
    let vault = f.vault().await;
    f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    let (old_name, old_password) = f.account(&vault).await;
    let issued = service::devices::create(
        &f.store,
        Actor::Cli,
        &Url::parse("https://sync.example.com").unwrap(),
        &service::devices::NewDeviceRequest {
            user_name: None,
            vault_name: "Notes",
            name: "Mac",
            platform: None,
            access: crate::domain::device::Access::ReadWrite,
            login: Some(&format!(
                "m{}",
                &uuid::Uuid::now_v7().simple().to_string()[20..]
            )),
        },
    )
    .await
    .unwrap();
    let device_id = issued.device_id;
    let old_id: String = sqlx::query_scalar("SELECT storage_account_id FROM devices WHERE id = ?")
        .bind(&device_id)
        .fetch_one(f.store.pool())
        .await
        .unwrap();

    let accounts =
        service::vaults::rotate_storage_account(&f.store, &f.key, Actor::Cli, &vault.id, &old_id)
            .await
            .unwrap();
    assert_eq!(accounts.len(), 2);
    let new = accounts.iter().find(|a| a.state == "pending").unwrap();
    assert!(matches!(
        service::vaults::rotate_storage_account(&f.store, &f.key, Actor::Cli, &vault.id, &old_id)
            .await,
        Err(service::ServiceError::Conflict(_))
    ));
    assert!(
        f.store
            .pending_vaults()
            .await
            .unwrap()
            .iter()
            .any(|v| v.id == vault.id),
        "a pending rotation asks for reconciliation"
    );

    let outcome = f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    let Outcome::Converged { repairs, .. } = outcome else {
        panic!("{outcome:?}")
    };
    assert!(repairs.contains(&Repair::CreatedAccount(new.username.clone())));
    assert!(repairs.contains(&Repair::RotatedAccount(new.username.clone())));

    // The device now uses the new account, which CouchDB accepts; the old
    // one keeps working during its grace period.
    let bound: String = sqlx::query_scalar("SELECT storage_account_id FROM devices WHERE id = ?")
        .bind(&device_id)
        .fetch_one(f.store.pool())
        .await
        .unwrap();
    assert_eq!(bound, new.id);
    let (active_name, active_password) = f.account(&vault).await;
    assert_eq!(active_name, new.username);
    assert_eq!(
        f.couch
            .probe(&vault.couch_db, &active_name, &active_password)
            .await
            .unwrap(),
        Probe::Ok
    );
    assert_eq!(
        f.couch
            .probe(&vault.couch_db, &old_name, &old_password)
            .await
            .unwrap(),
        Probe::Ok
    );

    // After the grace period the old account disappears everywhere.
    sqlx::query("UPDATE storage_accounts SET retire_after = 0 WHERE id = ?")
        .bind(&old_id)
        .execute(f.store.pool())
        .await
        .unwrap();
    let outcome = f.reconciler.reconcile_vault(&vault.id).await.unwrap();
    let Outcome::Converged { repairs, .. } = outcome else {
        panic!("{outcome:?}")
    };
    assert!(repairs.contains(&Repair::RemovedAccount(old_name.clone())));
    assert!(f.couch.user(&old_name).await.unwrap().is_none());
    assert_eq!(
        f.couch.security(&vault.couch_db).await.unwrap(),
        Security::members_only([active_name.as_str()])
    );
    assert_eq!(
        f.store
            .storage_account_views(&vault.id)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        !f.store
            .pending_vaults()
            .await
            .unwrap()
            .iter()
            .any(|v| v.id == vault.id)
    );

    // Compaction starts and finishes.
    f.couch.compact(&vault.couch_db).await.unwrap();
}
