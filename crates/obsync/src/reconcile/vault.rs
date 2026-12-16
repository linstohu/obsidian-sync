//! Converging one vault. See `docs/02-architecture.md` §3.5.

use zeroize::Zeroizing;

use super::{ReconcileError, Reconciler};
use crate::{
    couch::{Probe, Security},
    domain::time::now_ms,
    domain::vault::{VaultState, storage_account_aad},
    store::{ActorKind, AuditRecord, VaultTarget},
};

/// What reconciling a vault achieved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The vault no longer exists in the control store.
    Gone,
    /// CouchDB matches the desired state; `repairs` lists what was fixed.
    Converged {
        transition: Option<(VaultState, VaultState)>,
        repairs: Vec<Repair>,
    },
    /// The vault was deleted from CouchDB and the control store.
    Removed,
}

/// One corrective action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repair {
    CreatedDatabase,
    DeletedDatabase,
    CreatedAccount(String),
    ResetAccountPassword(String),
    RewroteSecurity,
    /// A pending account took over from the one it replaces.
    RotatedAccount(String),
    /// A replaced account was removed after its grace period.
    RemovedAccount(String),
}

impl std::fmt::Display for Repair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CreatedDatabase => f.write_str("created database"),
            Self::DeletedDatabase => f.write_str("deleted database"),
            Self::CreatedAccount(name) => write!(f, "created storage account {name}"),
            Self::ResetAccountPassword(name) => write!(f, "reset password of {name}"),
            Self::RewroteSecurity => f.write_str("rewrote _security"),
            Self::RotatedAccount(name) => write!(f, "switched devices to storage account {name}"),
            Self::RemovedAccount(name) => write!(f, "removed retired storage account {name}"),
        }
    }
}

const PASSWORD_PROPAGATION_ATTEMPTS: u32 = 50;
const PASSWORD_PROPAGATION_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

/// How long a replaced storage account keeps working, so that requests
/// already sent with it (e.g. `_changes` long polls) can finish.
const RETIRE_GRACE_MS: i64 = 2 * 60 * 1000;

struct Account {
    id: String,
    username: String,
    password: Zeroizing<String>,
    state: String,
    replaces: Option<String>,
    retire_after: Option<i64>,
}

impl Account {
    /// A replaced account whose grace period is over.
    fn expired(&self, now: i64) -> bool {
        self.state == "retiring" && self.retire_after.is_some_and(|at| at <= now)
    }
}

impl Reconciler {
    pub async fn reconcile_vault(&self, vault_id: &str) -> Result<Outcome, ReconcileError> {
        let Some(target) = self.store.vault_target(vault_id).await? else {
            return Ok(Outcome::Gone);
        };
        let state = VaultState::parse(&target.state)
            .ok_or_else(|| ReconcileError::UnknownState(target.state.clone()))?;

        match state {
            VaultState::Deleting => self.delete_vault(&target).await,
            VaultState::Resetting => {
                let mut repairs = Vec::new();
                if self.couch.delete_db(&target.couch_db).await? {
                    repairs.push(Repair::DeletedDatabase);
                }
                repairs.extend(self.converge(&target).await?);
                self.finish(&target, Some((state, VaultState::Ready)), repairs)
                    .await
            }
            VaultState::Provisioning => {
                let repairs = self.converge(&target).await?;
                self.finish(&target, Some((state, VaultState::Ready)), repairs)
                    .await
            }
            VaultState::Ready | VaultState::Disabled => {
                let repairs = self.converge(&target).await?;
                self.finish(&target, None, repairs).await
            }
        }
    }

    async fn finish(
        &self,
        target: &VaultTarget,
        transition: Option<(VaultState, VaultState)>,
        repairs: Vec<Repair>,
    ) -> Result<Outcome, ReconcileError> {
        let moved = self
            .store
            .reconcile_succeeded(&target.id, transition)
            .await?;
        Ok(Outcome::Converged {
            transition: transition.filter(|_| moved),
            repairs,
        })
    }

    async fn accounts(&self, vault_id: &str) -> Result<Vec<Account>, ReconcileError> {
        let rows = self.store.storage_accounts(vault_id).await?;
        if rows.is_empty() {
            return Err(ReconcileError::NoStorageAccount);
        }
        rows.into_iter()
            .map(|row| {
                let plain = self
                    .master_key
                    .open(&row.password_enc, &storage_account_aad(&row.id))?;
                let password = String::from_utf8(plain.to_vec())
                    .map_err(|_| crate::crypto::MasterKeyError::Open)?;
                Ok(Account {
                    id: row.id,
                    username: row.username,
                    password: Zeroizing::new(password),
                    state: row.state,
                    replaces: row.replaces,
                    retire_after: row.retire_after,
                })
            })
            .collect()
    }

    /// Database exists, every storage account exists with the stored
    /// password, and `_security` grants exactly those accounts.
    async fn converge(&self, target: &VaultTarget) -> Result<Vec<Repair>, ReconcileError> {
        let db = target.couch_db.as_str();
        let now = now_ms();
        let (expired, accounts): (Vec<Account>, Vec<Account>) = self
            .accounts(&target.id)
            .await?
            .into_iter()
            .partition(|account| account.expired(now));
        let mut repairs = Vec::new();

        if self.couch.ensure_db(db).await? {
            repairs.push(Repair::CreatedDatabase);
        }

        for account in &accounts {
            if self.couch.user(&account.username).await?.is_none() {
                self.couch
                    .put_user(&account.username, &account.password, None)
                    .await?;
                repairs.push(Repair::CreatedAccount(account.username.clone()));
            }
        }

        let desired = Security::members_only(accounts.iter().map(|a| a.username.as_str()));
        if !self.couch.security(db).await?.equivalent(&desired) {
            self.couch.set_security(db, &desired).await?;
            repairs.push(Repair::RewroteSecurity);
        }

        // End-to-end check with each account's own credentials; also detects
        // a password changed behind our back.
        for account in &accounts {
            let probe = self
                .couch
                .probe(db, &account.username, &account.password)
                .await?;
            if probe == Probe::Ok {
                continue;
            }
            if probe == Probe::Unauthorized {
                let rev = self
                    .couch
                    .user(&account.username)
                    .await?
                    .map(|user| user.rev);
                self.couch
                    .put_user(&account.username, &account.password, rev.as_deref())
                    .await?;
                repairs.push(Repair::ResetAccountPassword(account.username.clone()));
                let again = self.probe_after_password_change(db, account).await?;
                if again == Probe::Ok {
                    continue;
                }
                return Err(ReconcileError::AccessNotRestored {
                    account: account.username.clone(),
                    probe: again,
                });
            }
            return Err(ReconcileError::AccessNotRestored {
                account: account.username.clone(),
                probe,
            });
        }

        // Every account now works: hand devices over to verified
        // replacements (docs/05 §7.2).
        for account in accounts.iter().filter(|a| a.state == "pending") {
            let Some(old_id) = account.replaces.as_deref() else {
                continue;
            };
            let replaced = accounts
                .iter()
                .find(|a| a.id == old_id)
                .map_or("", |a| a.username.as_str());
            let audit = AuditRecord::new(ActorKind::System, "storage_account.rotated")
                .target("vault", &target.id)
                .detail(serde_json::json!({
                    "account": account.username,
                    "replaced": replaced,
                }));
            if self
                .store
                .complete_rotation(&account.id, old_id, now + RETIRE_GRACE_MS, &audit)
                .await?
            {
                repairs.push(Repair::RotatedAccount(account.username.clone()));
            }
        }

        // `_security` above no longer lists expired accounts; remove them.
        for account in &expired {
            if self.store.remove_retired_account(&account.id).await? {
                self.couch.delete_user(&account.username).await?;
                repairs.push(Repair::RemovedAccount(account.username.clone()));
            }
        }
        Ok(repairs)
    }

    /// CouchDB refreshes its authentication cache from `_users`
    /// asynchronously, so a new password can be rejected for a moment.
    async fn probe_after_password_change(
        &self,
        db: &str,
        account: &Account,
    ) -> Result<Probe, ReconcileError> {
        let mut probe = Probe::Unauthorized;
        for attempt in 0..PASSWORD_PROPAGATION_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(PASSWORD_PROPAGATION_DELAY).await;
            }
            probe = self
                .couch
                .probe(db, &account.username, &account.password)
                .await?;
            if probe != Probe::Unauthorized {
                break;
            }
        }
        Ok(probe)
    }

    async fn delete_vault(&self, target: &VaultTarget) -> Result<Outcome, ReconcileError> {
        self.couch.delete_db(&target.couch_db).await?;
        for row in self.store.storage_accounts(&target.id).await? {
            self.couch.delete_user(&row.username).await?;
        }
        if self.store.remove_deleted_vault(&target.id).await? {
            Ok(Outcome::Removed)
        } else {
            // State changed concurrently; the next pass will handle it.
            Ok(Outcome::Gone)
        }
    }
}
