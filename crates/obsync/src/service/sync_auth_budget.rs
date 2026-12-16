//! Failure budget for device authentication on the sync plane. See
//! `docs/04-sync-plane.md` §6.
//!
//! - Per client IP: too many failures lock the address out.
//! - Per `(login, IP)`: fewer failures lock that pair out. Only counted for
//!   logins that exist, so made-up logins cannot lock out real devices.
//! - Per login: failures from several addresses raise a "token may have
//!   leaked" alert instead of a lockout, so that someone who knows a login
//!   cannot lock the real device out.
//!
//! Lockouts live in memory only and are lost on restart (`docs/03` §9).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    net::IpAddr,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use super::{
    Actor, ServiceError, admin_auth::LockoutView, device_auth::AuthFailure, devices::leak_alert_key,
};
use crate::{
    config::{LeakAlertRule, SyncAuthBudget},
    domain::{device, time::now_ms},
    policy::budget::{Escalation, FailureBudget, Lockout},
    store::{ActorKind, AuditRecord, NewAlert, Severity, Store},
};

const IP_PREFIX: &str = "sync_ip:";
const LOGIN_PREFIX: &str = "sync_login:";
/// Logins tracked for the leak alert before old entries are swept.
const MAX_TRACKED_LOGINS: usize = 10_000;
const LEAK_ALERT: &str = "token_suspected_leak";

fn ip_key(ip: IpAddr) -> String {
    format!("{IP_PREFIX}{ip}")
}

/// `sync_login:<login>@<ip>`; logins never contain `@`.
fn login_key(login: &str, ip: IpAddr) -> String {
    format!("{LOGIN_PREFIX}{login}@{ip}")
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// Failures of one login: `(wall-clock ms, address)`, oldest first.
#[derive(Debug, Default)]
struct LoginFailures(VecDeque<(i64, IpAddr)>);

impl LoginFailures {
    fn push(&mut self, at: i64, ip: IpAddr, window_ms: i64) {
        while self.0.front().is_some_and(|(t, _)| at - t > window_ms) {
            self.0.pop_front();
        }
        self.0.push_back((at, ip));
    }

    /// Distinct addresses that failed at or after `since`.
    fn distinct_since(&self, since: i64) -> usize {
        self.0
            .iter()
            .filter(|(t, _)| *t >= since)
            .map(|(_, ip)| ip)
            .collect::<HashSet<_>>()
            .len()
    }
}

#[derive(Debug)]
struct Budgets {
    ip: FailureBudget<IpAddr>,
    login_ip: FailureBudget<(String, IpAddr)>,
    logins: HashMap<String, LoginFailures>,
}

#[derive(Debug)]
pub struct SyncAuthGuard {
    store: Store,
    leak: LeakAlertRule,
    budgets: Mutex<Budgets>,
}

impl SyncAuthGuard {
    pub fn new(store: Store, rules: &SyncAuthBudget) -> Self {
        let escalation = Escalation {
            initial: rules.lock_initial,
            max: rules.lock_max,
        };
        Self {
            store,
            leak: rules.leak_alert,
            budgets: Mutex::new(Budgets {
                ip: FailureBudget::new(rules.ip.failures, rules.ip.window, escalation),
                login_ip: FailureBudget::new(
                    rules.login_ip.failures,
                    rules.login_ip.window,
                    escalation,
                ),
                logins: HashMap::new(),
            }),
        }
    }

    fn budgets(&self) -> MutexGuard<'_, Budgets> {
        // The budgets hold no invariants a panic could break.
        self.budgets.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a request from `ip` presenting `login` is locked out. Checked
    /// before the credentials, which are then not looked at.
    pub fn locked(&self, login: Option<&str>, ip: IpAddr) -> bool {
        let now = Instant::now();
        let budgets = self.budgets();
        budgets.ip.locked(&ip, now).is_some()
            || login.is_some_and(|login| {
                budgets
                    .login_ip
                    .locked(&(login.to_owned(), ip), now)
                    .is_some()
            })
    }

    /// A successful authentication forgets the pair's failures and level.
    pub fn succeeded(&self, login: &str, ip: IpAddr) {
        self.budgets().login_ip.succeed(&(login.to_owned(), ip));
    }

    /// Counts a failed authentication. Only failures that show the caller
    /// lacks valid credentials count; a missing `Authorization` header is
    /// no attempt at all, and a valid but disabled device is no attack.
    pub async fn failed(
        &self,
        login: Option<&str>,
        ip: IpAddr,
        failure: AuthFailure,
    ) -> Result<(), ServiceError> {
        if !matches!(
            failure,
            AuthFailure::MalformedCredentials | AuthFailure::UnknownLogin | AuthFailure::WrongToken
        ) {
            return Ok(());
        }
        // Only a wrong token proves the login exists.
        let login = login
            .filter(|_| failure == AuthFailure::WrongToken)
            .filter(|login| device::validate_login(login).is_ok());

        let now = Instant::now();
        let wall = now_ms();
        let (ip_lockout, pair_lockout, leak_suspects) = {
            let mut budgets = self.budgets();
            let ip_lockout = budgets.ip.fail(&ip, now);
            let pair_lockout =
                login.and_then(|login| budgets.login_ip.fail(&(login.to_owned(), ip), now));
            let window_ms = millis(self.leak.window);
            let leak_suspects = login.and_then(|login| {
                if budgets.logins.len() >= MAX_TRACKED_LOGINS && !budgets.logins.contains_key(login)
                {
                    budgets.logins.retain(|_, failures| {
                        failures
                            .0
                            .back()
                            .is_some_and(|(t, _)| wall - t <= window_ms)
                    });
                }
                let failures = budgets.logins.entry(login.to_owned()).or_default();
                failures.push(wall, ip, window_ms);
                (failures.distinct_since(wall - window_ms) >= self.leak.distinct_ips as usize)
                    .then(|| (login.to_owned(), wall - window_ms))
            });
            (ip_lockout, pair_lockout, leak_suspects)
        };

        if let Some(lockout) = ip_lockout {
            self.record_lockout(ip_key(lockout.key), ip, &lockout, now)
                .await?;
        }
        if let (Some(lockout), Some(login)) = (pair_lockout.as_ref(), login) {
            self.record_lockout(login_key(login, ip), ip, lockout, now)
                .await?;
        }
        if let Some((login, window_start)) = leak_suspects {
            self.suspect_leak(&login, window_start).await?;
        }
        Ok(())
    }

    async fn record_lockout<K>(
        &self,
        key: String,
        ip: IpAddr,
        lockout: &Lockout<K>,
        now: Instant,
    ) -> Result<(), ServiceError> {
        let seconds = lockout.until.saturating_duration_since(now).as_secs();
        tracing::warn!(
            key,
            seconds,
            level = lockout.level,
            "device authentication locked out"
        );
        let ip = ip.to_string();
        self.store
            .append_audit(
                &AuditRecord {
                    ip: Some(&ip),
                    ..AuditRecord::new(ActorKind::Anonymous, "lockout.set")
                }
                .target("lockout", &key)
                .detail(serde_json::json!({ "seconds": seconds, "level": lockout.level })),
            )
            .await?;
        Ok(())
    }

    /// Raises the leak alert unless the token was rotated after the
    /// failures began: failures with the old token prove nothing about the
    /// new one.
    async fn suspect_leak(&self, login: &str, window_start: i64) -> Result<(), ServiceError> {
        let Some((device_id, rotated_at)) = self.store.device_token_issued(login).await? else {
            return Ok(());
        };
        let distinct = self.budgets().logins.get(login).map_or(0, |failures| {
            failures.distinct_since(window_start.max(rotated_at))
        });
        if distinct < self.leak.distinct_ips as usize {
            return Ok(());
        }
        let opened = self
            .store
            .raise_alert(&NewAlert {
                kind: LEAK_ALERT,
                severity: Severity::Warning,
                target: Some(("device", &device_id)),
                dedupe_key: &leak_alert_key(&device_id),
                message: "Authentication with this device's login failed from several addresses; \
                          its token may have leaked.",
            })
            .await?;
        if opened {
            tracing::warn!(device_id, distinct, "device token may have leaked");
        }
        Ok(())
    }

    /// Current lockouts, for the admin plane.
    pub fn lockouts(&self) -> Vec<LockoutView> {
        let now = Instant::now();
        let wall = now_ms();
        let view = |key: String, until: Instant, level: u32| LockoutView {
            key,
            until: wall + millis(until.saturating_duration_since(now)),
            level,
        };
        let budgets = self.budgets();
        let mut views: Vec<_> = budgets
            .ip
            .lockouts(now)
            .into_iter()
            .map(|l| view(ip_key(l.key), l.until, l.level))
            .chain(
                budgets
                    .login_ip
                    .lockouts(now)
                    .into_iter()
                    .map(|l| view(login_key(&l.key.0, l.key.1), l.until, l.level)),
            )
            .collect();
        views.sort_by(|a, b| a.key.cmp(&b.key));
        views
    }

    /// Lifts a sync-plane lockout. Returns whether it was in force; keys of
    /// other kinds are not ours and return `false`.
    pub async fn clear_lockout(&self, key: &str, actor: Actor<'_>) -> Result<bool, ServiceError> {
        let now = Instant::now();
        let cleared = if let Some(ip) = key.strip_prefix(IP_PREFIX) {
            ip.parse()
                .is_ok_and(|ip: IpAddr| self.budgets().ip.clear(&ip, now))
        } else if let Some((login, ip)) = key
            .strip_prefix(LOGIN_PREFIX)
            .and_then(|rest| rest.split_once('@'))
        {
            ip.parse()
                .is_ok_and(|ip: IpAddr| self.budgets().login_ip.clear(&(login.to_owned(), ip), now))
        } else {
            false
        };
        if cleared {
            self.store
                .append_audit(&actor.audit("lockout.cleared").target("lockout", key))
                .await?;
        }
        Ok(cleared)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use url::Url;

    use super::*;
    use crate::{
        config::WindowRule,
        crypto::MasterKey,
        domain::device::{Access, Platform},
        service::{
            devices::{self, NewDeviceRequest},
            users, vaults,
        },
    };

    fn rules() -> SyncAuthBudget {
        SyncAuthBudget {
            ip: WindowRule {
                failures: 4,
                window: Duration::from_secs(600),
            },
            login_ip: WindowRule {
                failures: 2,
                window: Duration::from_secs(600),
            },
            leak_alert: LeakAlertRule {
                distinct_ips: 3,
                window: Duration::from_secs(3600),
            },
            lock_initial: Duration::from_secs(60),
            lock_max: Duration::from_secs(3600),
        }
    }

    async fn setup() -> (tempfile::TempDir, Store, SyncAuthGuard, String) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let key = Arc::new(MasterKey::generate().0);
        users::create(&store, Actor::Cli, "alice", None)
            .await
            .unwrap();
        vaults::create(&store, &key, Actor::Cli, None, "Notes")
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
                access: Access::ReadWrite,
                login: None,
            },
        )
        .await
        .unwrap();
        let guard = SyncAuthGuard::new(store.clone(), &rules());
        (dir, store, guard, issued.device_id)
    }

    fn ip(last: u8) -> IpAddr {
        IpAddr::from([198, 51, 100, last])
    }

    async fn open_alerts(store: &Store) -> Vec<(String, String, String)> {
        store.open_alert_keys().await.unwrap()
    }

    #[tokio::test]
    async fn wrong_tokens_lock_the_pair_but_not_other_addresses() {
        let (_dir, _store, guard, _) = setup().await;
        for _ in 0..2 {
            guard
                .failed(Some("alice-mac"), ip(1), AuthFailure::WrongToken)
                .await
                .unwrap();
        }
        assert!(guard.locked(Some("alice-mac"), ip(1)));
        assert!(!guard.locked(Some("alice-mac"), ip(2)));
        assert!(
            !guard.locked(None, ip(1)),
            "the address itself is not locked yet"
        );
        assert_eq!(
            guard
                .lockouts()
                .iter()
                .map(|l| l.key.as_str())
                .collect::<Vec<_>>(),
            ["sync_login:alice-mac@198.51.100.1"]
        );
    }

    #[tokio::test]
    async fn unknown_logins_count_only_against_the_address() {
        let (_dir, _store, guard, _) = setup().await;
        for _ in 0..4 {
            guard
                .failed(Some("alice-mac"), ip(1), AuthFailure::UnknownLogin)
                .await
                .unwrap();
        }
        assert!(guard.locked(None, ip(1)));
        assert_eq!(
            guard
                .lockouts()
                .iter()
                .map(|l| l.key.as_str())
                .collect::<Vec<_>>(),
            ["sync_ip:198.51.100.1"]
        );
    }

    #[tokio::test]
    async fn valid_but_refused_devices_and_missing_credentials_do_not_count() {
        let (_dir, _store, guard, _) = setup().await;
        for failure in [
            AuthFailure::MissingCredentials,
            AuthFailure::DeviceDisabled,
            AuthFailure::UserDisabled,
            AuthFailure::VaultNotReady,
            AuthFailure::LockedOut,
        ] {
            for _ in 0..5 {
                guard
                    .failed(Some("alice-mac"), ip(1), failure)
                    .await
                    .unwrap();
            }
        }
        assert!(guard.lockouts().is_empty());
    }

    #[tokio::test]
    async fn success_forgets_the_pair() {
        let (_dir, _store, guard, _) = setup().await;
        guard
            .failed(Some("alice-mac"), ip(1), AuthFailure::WrongToken)
            .await
            .unwrap();
        guard.succeeded("alice-mac", ip(1));
        guard
            .failed(Some("alice-mac"), ip(1), AuthFailure::WrongToken)
            .await
            .unwrap();
        assert!(!guard.locked(Some("alice-mac"), ip(1)));
    }

    #[tokio::test]
    async fn failures_from_several_addresses_raise_a_leak_alert_until_rotation() {
        let (_dir, store, guard, device_id) = setup().await;
        for last in 1..=2 {
            guard
                .failed(Some("alice-mac"), ip(last), AuthFailure::WrongToken)
                .await
                .unwrap();
        }
        assert!(open_alerts(&store).await.is_empty());
        guard
            .failed(Some("alice-mac"), ip(3), AuthFailure::WrongToken)
            .await
            .unwrap();
        let alerts = open_alerts(&store).await;
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].1, "token_suspected_leak");
        assert!(
            !guard.locked(Some("alice-mac"), ip(4)),
            "no lockout by login"
        );

        devices::rotate_token_by_id(
            &store,
            Actor::Cli,
            &Url::parse("https://sync.example.com").unwrap(),
            &device_id,
        )
        .await
        .unwrap();
        assert!(open_alerts(&store).await.is_empty(), "rotation resolves it");
        // Failures from before the rotation do not raise it again.
        tokio::time::sleep(Duration::from_millis(2)).await;
        guard
            .failed(Some("alice-mac"), ip(5), AuthFailure::WrongToken)
            .await
            .unwrap();
        assert!(open_alerts(&store).await.is_empty());
    }

    #[tokio::test]
    async fn lockouts_can_be_lifted_and_are_audited() {
        let (_dir, store, guard, _) = setup().await;
        for _ in 0..4 {
            guard
                .failed(None, ip(1), AuthFailure::MalformedCredentials)
                .await
                .unwrap();
        }
        assert!(
            !guard
                .clear_lockout("admin_login:198.51.100.1", Actor::Cli)
                .await
                .unwrap()
        );
        assert!(
            guard
                .clear_lockout("sync_ip:198.51.100.1", Actor::Cli)
                .await
                .unwrap()
        );
        assert!(!guard.locked(None, ip(1)));
        let actions: Vec<String> =
            sqlx::query_scalar("SELECT action FROM audit_events WHERE action LIKE 'lockout.%'")
                .fetch_all(store.pool())
                .await
                .unwrap();
        assert_eq!(actions, ["lockout.set", "lockout.cleared"]);
    }
}
