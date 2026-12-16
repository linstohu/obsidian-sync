//! Administrator login, sessions, re-authentication and the login failure
//! budget. See `docs/03-security.md` §5.
//!
//! Session IDs are 32 random bytes (URL-safe Base64 in the cookie); only
//! their SHA-256 digest is stored. Password verification runs on blocking
//! threads, at most [`MAX_CONCURRENT_HASHES`] at a time, because each
//! Argon2id evaluation takes 64 MiB of memory.

use std::{
    net::IpAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest as _, Sha256};
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

use super::{Actor, ServiceError};
use crate::{
    config::AdminConfig,
    crypto::{PasswordHasher, random},
    domain::{admin, time::now_ms},
    policy::budget::{Escalation, FailureBudget, Surge},
    store::{
        ActorKind, AuditRecord, NewAlert, NewSession, SessionDigest, Severity, Store, StoreError,
    },
};

/// Concurrent Argon2id evaluations (each needs 64 MiB).
pub const MAX_CONCURRENT_HASHES: usize = 2;
/// `last_seen_at` is written at most this often per session.
const TOUCH_INTERVAL_MS: i64 = 60_000;
const SURGE_ALERT: &str = "admin_login_surge";

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// Wrong username or password; deliberately indistinguishable.
    #[error("invalid username or password")]
    InvalidCredentials,
    #[error("too many failed login attempts from this address")]
    Locked { retry_after: Duration },
    #[error("the new password must differ from the current one")]
    PasswordUnchanged,
    #[error(transparent)]
    Service(#[from] ServiceError),
}

impl From<StoreError> for AuthError {
    fn from(error: StoreError) -> Self {
        Self::Service(error.into())
    }
}

/// Who is making an authentication request.
#[derive(Debug, Clone, Copy)]
pub struct Caller<'a> {
    pub ip: IpAddr,
    pub user_agent: Option<&'a str>,
    pub request_id: Option<&'a str>,
}

/// An authenticated session.
#[derive(Debug, Clone)]
pub struct Session {
    pub digest: SessionDigest,
    pub admin_id: String,
    pub username: String,
    pub must_change_password: bool,
    pub created_at: i64,
    pub reauth_at: Option<i64>,
}

impl Session {
    /// The public ID shown in session lists.
    pub fn public_id(&self) -> String {
        public_id(&self.digest)
    }
}

/// A new session; `token` goes into the cookie and nowhere else.
#[derive(Debug)]
pub struct LoggedIn {
    pub token: Zeroizing<String>,
    pub session: Session,
}

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct SessionView {
    pub id: String,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub ip: String,
    pub user_agent: Option<String>,
    pub current: bool,
}

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct LockoutView {
    /// `admin_login:<ip>`.
    pub key: String,
    pub until: i64,
    pub level: u32,
}

#[derive(Debug)]
struct Budget {
    ip: FailureBudget<IpAddr>,
    surge: Surge,
    surge_alerted: bool,
}

#[derive(Debug)]
pub struct AdminAuth {
    store: Store,
    hasher: PasswordHasher,
    /// Verified against when the username does not exist, so that both
    /// cases take the same time.
    dummy_hash: String,
    hashing: Arc<Semaphore>,
    budget: Mutex<Budget>,
    session_idle_ms: i64,
    session_max_ms: i64,
    reauth_window_ms: i64,
    /// Failed authentications since start, for the metrics.
    failures: std::sync::atomic::AtomicU64,
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

fn digest(token: &str) -> SessionDigest {
    Sha256::digest(token.as_bytes()).into()
}

fn public_id(digest: &[u8]) -> String {
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn lockout_key(ip: IpAddr) -> String {
    format!("admin_login:{ip}")
}

impl AdminAuth {
    pub fn new(
        store: Store,
        hasher: PasswordHasher,
        config: &AdminConfig,
    ) -> Result<Self, ServiceError> {
        let dummy_hash = hasher.hash(&random::machine_secret()?)?;
        let rules = &config.login_budget;
        Ok(Self {
            store,
            hasher,
            dummy_hash,
            hashing: Arc::new(Semaphore::new(MAX_CONCURRENT_HASHES)),
            budget: Mutex::new(Budget {
                ip: FailureBudget::new(rules.ip.failures, rules.ip.window, Escalation::STANDARD),
                surge: Surge::new(
                    rules.global_surge.failures,
                    rules.global_surge.window,
                    rules.global_surge.max_delay,
                ),
                surge_alerted: false,
            }),
            session_idle_ms: millis(config.session_idle),
            session_max_ms: millis(config.session_max),
            reauth_window_ms: millis(config.reauth_window),
            failures: std::sync::atomic::AtomicU64::new(0),
        })
    }

    /// Failed authentications since start: wrong passwords at login,
    /// reauthentication and password change, and attempts refused during a
    /// lockout.
    pub fn failures(&self) -> u64 {
        self.failures.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn count_failure(&self) {
        self.failures
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    /// The hasher for new administrator passwords.
    pub fn hasher(&self) -> &PasswordHasher {
        &self.hasher
    }

    fn budget(&self) -> MutexGuard<'_, Budget> {
        // The budget holds no invariants a panic could break.
        self.budget.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `session` re-entered its password recently enough for a
    /// sensitive operation.
    pub fn reauthenticated(&self, session: &Session) -> bool {
        session
            .reauth_at
            .is_some_and(|at| now_ms().saturating_sub(at) < self.reauth_window_ms)
    }

    async fn verify(&self, password: &str, hash: &str) -> Result<bool, ServiceError> {
        let _permit = self
            .hashing
            .acquire()
            .await
            .map_err(|_| ServiceError::Unavailable("password hashing"))?;
        let hasher = self.hasher.clone();
        let password = Zeroizing::new(password.to_owned());
        let hash = hash.to_owned();
        tokio::task::spawn_blocking(move || hasher.verify(&password, &hash))
            .await
            .map_err(|_| ServiceError::Unavailable("password hashing"))?
            .map_err(ServiceError::from)
    }

    async fn hash(&self, password: &str) -> Result<String, ServiceError> {
        let _permit = self
            .hashing
            .acquire()
            .await
            .map_err(|_| ServiceError::Unavailable("password hashing"))?;
        let hasher = self.hasher.clone();
        let password = Zeroizing::new(password.to_owned());
        tokio::task::spawn_blocking(move || hasher.hash(&password))
            .await
            .map_err(|_| ServiceError::Unavailable("password hashing"))?
            .map_err(ServiceError::from)
    }

    /// Refuses locked-out addresses and applies the surge delay.
    async fn admit_attempt(&self, ip: IpAddr) -> Result<(), AuthError> {
        let now = Instant::now();
        let (delay, resolve_surge) = {
            let mut budget = self.budget();
            if let Some(retry_after) = budget.ip.locked(&ip, now) {
                drop(budget);
                self.count_failure();
                return Err(AuthError::Locked { retry_after });
            }
            let active = budget.surge.active(now);
            let resolve = budget.surge_alerted && !active;
            if resolve {
                budget.surge_alerted = false;
            }
            (budget.surge.delay(now), resolve)
        };
        if resolve_surge {
            self.store.resolve_alert(SURGE_ALERT).await?;
        }
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        Ok(())
    }

    /// Counts a failed password check against the caller's address.
    async fn record_failure(
        &self,
        caller: Caller<'_>,
        username: Option<&str>,
        stage: &str,
    ) -> Result<(), AuthError> {
        self.count_failure();
        let now = Instant::now();
        let (lockout, raise_surge) = {
            let mut budget = self.budget();
            let lockout = budget.ip.fail(&caller.ip, now);
            budget.surge.fail(now);
            let raise = !budget.surge_alerted && budget.surge.active(now);
            if raise {
                budget.surge_alerted = true;
            }
            (lockout, raise)
        };
        let ip = caller.ip.to_string();
        let anonymous = |action| AuditRecord {
            ip: Some(&ip),
            request_id: caller.request_id,
            ..AuditRecord::new(ActorKind::Anonymous, action)
        };
        self.store
            .append_audit(
                &anonymous("auth.admin.login_failed").detail(serde_json::json!({
                    // Only well-formed usernames: a password typed into the
                    // username field must not end up in the audit log.
                    "username": username.filter(|name| admin::validate_username(name).is_ok()),
                    "stage": stage,
                })),
            )
            .await?;
        if let Some(lockout) = lockout {
            let seconds = lockout.until.saturating_duration_since(now).as_secs();
            tracing::warn!(ip, seconds, level = lockout.level, "admin login locked out");
            let key = lockout_key(caller.ip);
            self.store
                .append_audit(
                    &anonymous("lockout.set")
                        .target("lockout", &key)
                        .detail(serde_json::json!({ "seconds": seconds, "level": lockout.level })),
                )
                .await?;
        }
        if raise_surge {
            tracing::warn!("admin login failures are surging; slowing down all logins");
            self.store
                .raise_alert(&NewAlert {
                    kind: SURGE_ALERT,
                    severity: Severity::Warning,
                    target: None,
                    dedupe_key: SURGE_ALERT,
                    message: "Failed administrator logins are surging; all logins are slowed down.",
                })
                .await?;
        }
        Ok(())
    }

    pub async fn login(
        &self,
        username: &str,
        password: &str,
        caller: Caller<'_>,
    ) -> Result<LoggedIn, AuthError> {
        self.admit_attempt(caller.ip).await?;
        let credentials = if admin::validate_username(username).is_ok() {
            self.store.admin_credentials(username).await?
        } else {
            None
        };
        let hash = credentials
            .as_ref()
            .map_or(self.dummy_hash.as_str(), |c| c.password_hash.as_str());
        let verified = self.verify(password, hash).await?;
        let Some(credentials) = credentials.filter(|_| verified) else {
            self.record_failure(caller, Some(username), "login").await?;
            return Err(AuthError::InvalidCredentials);
        };
        self.budget().ip.succeed(&caller.ip);

        let token = Zeroizing::new(
            URL_SAFE_NO_PAD.encode(*random::bytes::<32>().map_err(ServiceError::from)?),
        );
        let digest = digest(&token);
        let now = now_ms();
        self.store
            .purge_expired_sessions(now - self.session_idle_ms, now - self.session_max_ms)
            .await?;
        let ip = caller.ip.to_string();
        let actor = Actor::Admin {
            id: &credentials.id,
            ip: Some(&ip),
            request_id: caller.request_id,
        };
        let recorded = self
            .store
            .insert_session(
                &NewSession {
                    digest: &digest,
                    admin_id: &credentials.id,
                    ip: &ip,
                    user_agent: caller.user_agent,
                    now,
                },
                &actor
                    .audit("auth.admin.login")
                    .target("admin", &credentials.id),
            )
            .await?;
        if recorded.new_ip {
            let dedupe_key = format!("admin_login_new_ip:{}:{ip}", credentials.id);
            let message = format!(
                "Administrator {} logged in from a new address: {ip}.",
                credentials.username
            );
            self.store
                .raise_alert(&NewAlert {
                    kind: "admin_login_new_ip",
                    severity: Severity::Info,
                    target: Some(("admin", &credentials.id)),
                    dedupe_key: &dedupe_key,
                    message: &message,
                })
                .await?;
        }
        Ok(LoggedIn {
            token,
            session: Session {
                digest,
                admin_id: credentials.id,
                username: credentials.username,
                must_change_password: credentials.must_change_password,
                created_at: now,
                reauth_at: Some(now),
            },
        })
    }

    /// Resolves a session cookie. Expired sessions are deleted.
    pub async fn session(&self, token: &str) -> Result<Option<Session>, ServiceError> {
        let digest = digest(token);
        let Some(row) = self.store.session(&digest).await? else {
            return Ok(None);
        };
        let now = now_ms();
        if now - row.last_seen_at >= self.session_idle_ms
            || now - row.created_at >= self.session_max_ms
        {
            self.store
                .purge_expired_sessions(now - self.session_idle_ms, now - self.session_max_ms)
                .await?;
            return Ok(None);
        }
        if now - row.last_seen_at >= TOUCH_INTERVAL_MS {
            self.store.touch_session(&digest, now).await?;
        }
        Ok(Some(Session {
            digest,
            admin_id: row.admin_id,
            username: row.username,
            must_change_password: row.must_change_password,
            created_at: row.created_at,
            reauth_at: row.reauth_at,
        }))
    }

    /// Whether a session cookie is still valid, without counting this as
    /// activity: long-lived event streams must not keep a session alive.
    pub async fn session_alive(&self, token: &str) -> Result<bool, ServiceError> {
        let Some(row) = self.store.session(&digest(token)).await? else {
            return Ok(false);
        };
        let now = now_ms();
        Ok(now - row.last_seen_at < self.session_idle_ms
            && now - row.created_at < self.session_max_ms)
    }

    pub async fn logout(&self, session: &Session, caller: Caller<'_>) -> Result<(), ServiceError> {
        let ip = caller.ip.to_string();
        let actor = Actor::Admin {
            id: &session.admin_id,
            ip: Some(&ip),
            request_id: caller.request_id,
        };
        self.store
            .delete_session(
                &session.digest,
                &actor
                    .audit("auth.admin.logout")
                    .target("admin", &session.admin_id),
            )
            .await?;
        Ok(())
    }

    /// Re-enters the password, opening the re-authentication window.
    pub async fn reauth(
        &self,
        session: &Session,
        password: &str,
        caller: Caller<'_>,
    ) -> Result<(), AuthError> {
        self.check_own_password(session, password, caller, "reauth")
            .await?;
        self.store
            .set_session_reauth(&session.digest, now_ms())
            .await?;
        Ok(())
    }

    async fn check_own_password(
        &self,
        session: &Session,
        password: &str,
        caller: Caller<'_>,
        stage: &str,
    ) -> Result<(), AuthError> {
        self.admit_attempt(caller.ip).await?;
        let credentials = self
            .store
            .admin_credentials_by_id(&session.admin_id)
            .await?
            .ok_or(AuthError::InvalidCredentials)?;
        if !self.verify(password, &credentials.password_hash).await? {
            self.record_failure(caller, Some(&session.username), stage)
                .await?;
            return Err(AuthError::InvalidCredentials);
        }
        Ok(())
    }

    /// Changes the caller's own password; every other session ends.
    pub async fn change_password(
        &self,
        session: &Session,
        current: &str,
        new: &str,
        caller: Caller<'_>,
    ) -> Result<(), AuthError> {
        self.check_own_password(session, current, caller, "password_change")
            .await?;
        if current == new {
            return Err(AuthError::PasswordUnchanged);
        }
        admin::check_password_strength(new, &session.username).map_err(ServiceError::from)?;
        let hash = self.hash(new).await?;
        let ip = caller.ip.to_string();
        let actor = Actor::Admin {
            id: &session.admin_id,
            ip: Some(&ip),
            request_id: caller.request_id,
        };
        self.store
            .change_own_password(
                &session.admin_id,
                &hash,
                &session.digest,
                now_ms(),
                &actor
                    .audit("auth.admin.password_changed")
                    .target("admin", &session.admin_id),
            )
            .await?;
        Ok(())
    }

    pub async fn sessions(&self, session: &Session) -> Result<Vec<SessionView>, ServiceError> {
        Ok(self
            .store
            .list_sessions(&session.admin_id)
            .await?
            .into_iter()
            .map(|row| SessionView {
                current: row.digest.as_slice() == session.digest.as_slice(),
                id: row.id,
                created_at: row.created_at,
                last_seen_at: row.last_seen_at,
                ip: row.ip,
                user_agent: row.user_agent,
            })
            .collect())
    }

    /// Ends one of the caller's own sessions. Returns whether it existed.
    pub async fn revoke(
        &self,
        session: &Session,
        public_id: &str,
        caller: Caller<'_>,
    ) -> Result<bool, ServiceError> {
        let ip = caller.ip.to_string();
        let actor = Actor::Admin {
            id: &session.admin_id,
            ip: Some(&ip),
            request_id: caller.request_id,
        };
        Ok(self
            .store
            .delete_session_by_public_id(
                &session.admin_id,
                public_id,
                &actor
                    .audit("auth.admin.session_revoked")
                    .target("admin", &session.admin_id)
                    .detail(serde_json::json!({ "session": public_id })),
            )
            .await?)
    }

    /// Current admin-login lockouts.
    pub fn lockouts(&self) -> Vec<LockoutView> {
        let now = Instant::now();
        let wall = now_ms();
        let mut views: Vec<_> = self
            .budget()
            .ip
            .lockouts(now)
            .into_iter()
            .map(|lockout| LockoutView {
                key: lockout_key(lockout.key),
                until: wall + millis(lockout.until.saturating_duration_since(now)),
                level: lockout.level,
            })
            .collect();
        views.sort_by(|a, b| a.key.cmp(&b.key));
        views
    }

    /// Lifts an admin-login lockout. Returns whether it was in force.
    pub async fn clear_lockout(&self, key: &str, actor: Actor<'_>) -> Result<bool, ServiceError> {
        let Some(ip) = key
            .strip_prefix("admin_login:")
            .and_then(|ip| ip.parse::<IpAddr>().ok())
        else {
            return Ok(false);
        };
        let cleared = self.budget().ip.clear(&ip, Instant::now());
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
    use super::*;
    use crate::{config::AdminLoginBudget, service::admins};

    const PASSWORD: &str = "violet-harbor-quantum-7x";

    fn caller(ip: &str) -> Caller<'static> {
        Caller {
            ip: ip.parse().unwrap(),
            user_agent: Some("test"),
            request_id: None,
        }
    }

    async fn setup(budget: AdminLoginBudget) -> (tempfile::TempDir, Store, AdminAuth) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("obsync.db")).await.unwrap().0;
        let hasher = PasswordHasher::insecure_fast();
        admins::create(&store, &hasher, Actor::Cli, "ops", Some(PASSWORD))
            .await
            .unwrap();
        let mut config: AdminConfig = serde_json::from_value(serde_json::json!({
            "access": "private",
            "allowed_cidrs": ["127.0.0.1/32"],
        }))
        .unwrap();
        config.login_budget = budget;
        let auth = AdminAuth::new(store.clone(), hasher, &config).unwrap();
        (dir, store, auth)
    }

    async fn count(store: &Store, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(store.pool())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn login_creates_a_session_that_resolves() {
        let (_dir, store, auth) = setup(AdminLoginBudget::default()).await;
        let logged_in = auth
            .login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        assert!(!logged_in.session.must_change_password);
        assert!(auth.reauthenticated(&logged_in.session));
        let session = auth.session(&logged_in.token).await.unwrap().unwrap();
        assert_eq!(session.username, "ops");
        assert!(auth.session("not-a-session").await.unwrap().is_none());
        // Only the digest is stored.
        let stored: Vec<u8> = sqlx::query_scalar("SELECT id_sha256 FROM admin_sessions")
            .fetch_one(store.pool())
            .await
            .unwrap();
        assert_eq!(stored, digest(&logged_in.token).to_vec());
        assert_eq!(
            count(
                &store,
                "SELECT COUNT(*) FROM audit_events WHERE action = 'auth.admin.login'"
            )
            .await,
            1
        );

        auth.logout(&session, caller("10.0.0.1")).await.unwrap();
        assert!(auth.session(&logged_in.token).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn wrong_password_and_unknown_user_look_the_same() {
        let (_dir, store, auth) = setup(AdminLoginBudget::default()).await;
        for (user, password) in [("ops", "wrong"), ("nobody", PASSWORD), ("Not Valid!", "x")] {
            assert!(matches!(
                auth.login(user, password, caller("10.0.0.1")).await,
                Err(AuthError::InvalidCredentials)
            ));
        }
        let logged: Vec<Option<String>> = sqlx::query_scalar(
            "SELECT json_extract(detail, '$.username') FROM audit_events \
             WHERE action = 'auth.admin.login_failed' ORDER BY ts, id",
        )
        .fetch_all(store.pool())
        .await
        .unwrap();
        assert_eq!(logged, [Some("ops".into()), Some("nobody".into()), None]);
    }

    #[tokio::test]
    async fn repeated_failures_lock_the_address_out() {
        let mut budget = AdminLoginBudget::default();
        budget.ip.failures = 2;
        let (_dir, store, auth) = setup(budget).await;
        for _ in 0..2 {
            assert!(matches!(
                auth.login("ops", "wrong", caller("10.0.0.1")).await,
                Err(AuthError::InvalidCredentials)
            ));
        }
        // Even the right password is refused while locked out...
        assert!(matches!(
            auth.login("ops", PASSWORD, caller("10.0.0.1")).await,
            Err(AuthError::Locked { .. })
        ));
        // ...but only for that address.
        auth.login("ops", PASSWORD, caller("10.0.0.2"))
            .await
            .unwrap();

        let lockouts = auth.lockouts();
        assert_eq!(lockouts.len(), 1);
        assert_eq!(lockouts[0].key, "admin_login:10.0.0.1");
        assert!(
            auth.clear_lockout("admin_login:10.0.0.1", Actor::Cli)
                .await
                .unwrap()
        );
        auth.login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        assert_eq!(
            count(
                &store,
                "SELECT COUNT(*) FROM audit_events WHERE action LIKE 'lockout.%'"
            )
            .await,
            2
        );
    }

    #[tokio::test]
    async fn surge_raises_and_resolves_an_alert() {
        let mut budget = AdminLoginBudget::default();
        budget.global_surge.failures = 1;
        budget.global_surge.window = Duration::from_millis(300);
        budget.global_surge.max_delay = Duration::from_millis(10);
        let (_dir, store, auth) = setup(budget).await;
        for ip in ["10.0.0.1", "10.0.0.2"] {
            let _ = auth.login("ops", "wrong", caller(ip)).await;
        }
        let open = "SELECT COUNT(*) FROM alerts WHERE kind = 'admin_login_surge' \
                    AND resolved_at IS NULL";
        assert_eq!(count(&store, open).await, 1);
        tokio::time::sleep(Duration::from_millis(350)).await;
        auth.login("ops", PASSWORD, caller("10.0.0.3"))
            .await
            .unwrap();
        assert_eq!(count(&store, open).await, 0);
    }

    #[tokio::test]
    async fn new_address_raises_an_alert_after_the_first_login() {
        let (_dir, store, auth) = setup(AdminLoginBudget::default()).await;
        let alerts = "SELECT COUNT(*) FROM alerts WHERE kind = 'admin_login_new_ip'";
        auth.login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        auth.login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        assert_eq!(count(&store, alerts).await, 0);
        auth.login("ops", PASSWORD, caller("10.0.0.2"))
            .await
            .unwrap();
        assert_eq!(count(&store, alerts).await, 1);
    }

    #[tokio::test]
    async fn password_change_keeps_only_the_current_session() {
        let (_dir, _store, auth) = setup(AdminLoginBudget::default()).await;
        let here = auth
            .login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        let there = auth
            .login("ops", PASSWORD, caller("10.0.0.2"))
            .await
            .unwrap();
        assert_eq!(auth.sessions(&here.session).await.unwrap().len(), 2);

        assert!(matches!(
            auth.change_password(
                &here.session,
                "wrong",
                "amber-lantern-orbit-42",
                caller("10.0.0.1")
            )
            .await,
            Err(AuthError::InvalidCredentials)
        ));
        assert!(matches!(
            auth.change_password(&here.session, PASSWORD, PASSWORD, caller("10.0.0.1"))
                .await,
            Err(AuthError::PasswordUnchanged)
        ));
        assert!(matches!(
            auth.change_password(&here.session, PASSWORD, "short", caller("10.0.0.1"))
                .await,
            Err(AuthError::Service(ServiceError::AdminRule(_)))
        ));
        auth.change_password(
            &here.session,
            PASSWORD,
            "amber-lantern-orbit-42",
            caller("10.0.0.1"),
        )
        .await
        .unwrap();
        assert!(auth.session(&here.token).await.unwrap().is_some());
        assert!(auth.session(&there.token).await.unwrap().is_none());
        auth.login("ops", "amber-lantern-orbit-42", caller("10.0.0.1"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn sessions_can_be_listed_and_revoked() {
        let (_dir, _store, auth) = setup(AdminLoginBudget::default()).await;
        let here = auth
            .login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        let there = auth
            .login("ops", PASSWORD, caller("10.0.0.2"))
            .await
            .unwrap();
        let listed = auth.sessions(&here.session).await.unwrap();
        let current: Vec<_> = listed.iter().filter(|s| s.current).collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].id, here.session.public_id());

        let other = there.session.public_id();
        assert!(
            auth.revoke(&here.session, &other, caller("10.0.0.1"))
                .await
                .unwrap()
        );
        assert!(
            !auth
                .revoke(&here.session, &other, caller("10.0.0.1"))
                .await
                .unwrap()
        );
        assert!(auth.session(&there.token).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn reauth_checks_the_password() {
        let (_dir, store, auth) = setup(AdminLoginBudget::default()).await;
        let logged_in = auth
            .login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        sqlx::query("UPDATE admin_sessions SET reauth_at = 0")
            .execute(store.pool())
            .await
            .unwrap();
        let session = auth.session(&logged_in.token).await.unwrap().unwrap();
        assert!(!auth.reauthenticated(&session));
        assert!(matches!(
            auth.reauth(&session, "wrong", caller("10.0.0.1")).await,
            Err(AuthError::InvalidCredentials)
        ));
        auth.reauth(&session, PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        let session = auth.session(&logged_in.token).await.unwrap().unwrap();
        assert!(auth.reauthenticated(&session));
    }

    #[tokio::test]
    async fn idle_sessions_expire() {
        let (_dir, store, auth) = setup(AdminLoginBudget::default()).await;
        let logged_in = auth
            .login("ops", PASSWORD, caller("10.0.0.1"))
            .await
            .unwrap();
        sqlx::query("UPDATE admin_sessions SET last_seen_at = last_seen_at - 31 * 60 * 1000")
            .execute(store.pool())
            .await
            .unwrap();
        assert!(auth.session(&logged_in.token).await.unwrap().is_none());
        assert_eq!(
            count(&store, "SELECT COUNT(*) FROM admin_sessions").await,
            0
        );
    }
}
