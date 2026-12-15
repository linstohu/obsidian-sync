//! Administrator credentials and sessions. Session IDs are stored only as
//! their SHA-256 digest. See `docs/03-security.md` §5.4.

use super::{AuditRecord, Store, StoreError, audit};

/// SHA-256 digest of a session ID.
pub type SessionDigest = [u8; 32];

/// What login needs to know about an administrator.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AdminCredentials {
    pub id: String,
    pub username: String,
    pub password_hash: String,
    pub must_change_password: bool,
}

/// A session joined with its administrator.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SessionRow {
    pub admin_id: String,
    pub username: String,
    pub must_change_password: bool,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub reauth_at: Option<i64>,
}

/// A session as listed to its administrator. `id` is a public handle: the
/// first 16 bytes of the digest, in hex; it cannot be turned into a cookie.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SessionListing {
    pub id: String,
    pub digest: Vec<u8>,
    pub created_at: i64,
    pub last_seen_at: i64,
    pub ip: String,
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewSession<'a> {
    pub digest: &'a SessionDigest,
    pub admin_id: &'a str,
    pub ip: &'a str,
    pub user_agent: Option<&'a str>,
    pub now: i64,
}

/// Outcome of [`Store::insert_session`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginRecorded {
    /// The administrator had logged in before, but never from this IP.
    pub new_ip: bool,
}

impl Store {
    pub async fn admin_credentials(
        &self,
        username: &str,
    ) -> Result<Option<AdminCredentials>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, username, password_hash, must_change_password FROM admins \
             WHERE username = ?",
        )
        .bind(username)
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn admin_credentials_by_id(
        &self,
        admin_id: &str,
    ) -> Result<Option<AdminCredentials>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, username, password_hash, must_change_password FROM admins WHERE id = ?",
        )
        .bind(admin_id)
        .fetch_optional(self.pool())
        .await?)
    }

    /// Creates a session after a successful login, records the login time
    /// and the client IP, and appends the audit event, atomically.
    pub async fn insert_session(
        &self,
        session: &NewSession<'_>,
        audit_record: &AuditRecord<'_>,
    ) -> Result<LoginRecorded, StoreError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "INSERT INTO admin_sessions \
             (id_sha256, admin_id, created_at, last_seen_at, reauth_at, ip, user_agent) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(session.digest.as_slice())
        .bind(session.admin_id)
        .bind(session.now)
        .bind(session.now)
        // Logging in proves knowledge of the password just now.
        .bind(session.now)
        .bind(session.ip)
        .bind(session.user_agent)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE admins SET last_login_at = ? WHERE id = ?")
            .bind(session.now)
            .bind(session.admin_id)
            .execute(&mut *tx)
            .await?;
        let known: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM admin_known_ips WHERE admin_id = ?")
                .bind(session.admin_id)
                .fetch_one(&mut *tx)
                .await?;
        let inserted = sqlx::query(
            "INSERT INTO admin_known_ips (admin_id, ip, first_seen_at) VALUES (?, ?, ?) \
             ON CONFLICT (admin_id, ip) DO NOTHING",
        )
        .bind(session.admin_id)
        .bind(session.ip)
        .bind(session.now)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(LoginRecorded {
            new_ip: known > 0 && inserted > 0,
        })
    }

    pub async fn session(&self, digest: &SessionDigest) -> Result<Option<SessionRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT s.admin_id, a.username, a.must_change_password, s.created_at, \
             s.last_seen_at, s.reauth_at \
             FROM admin_sessions s JOIN admins a ON a.id = s.admin_id \
             WHERE s.id_sha256 = ?",
        )
        .bind(digest.as_slice())
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn touch_session(&self, digest: &SessionDigest, now: i64) -> Result<(), StoreError> {
        sqlx::query("UPDATE admin_sessions SET last_seen_at = ? WHERE id_sha256 = ?")
            .bind(now)
            .bind(digest.as_slice())
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub async fn set_session_reauth(
        &self,
        digest: &SessionDigest,
        now: i64,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE admin_sessions SET reauth_at = ?, last_seen_at = ? WHERE id_sha256 = ?",
        )
        .bind(now)
        .bind(now)
        .bind(digest.as_slice())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    /// Ends a session, with an audit event. Returns whether it existed.
    pub async fn delete_session(
        &self,
        digest: &SessionDigest,
        audit_record: &AuditRecord<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        let deleted = sqlx::query("DELETE FROM admin_sessions WHERE id_sha256 = ?")
            .bind(digest.as_slice())
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if deleted > 0 {
            audit::append(&mut tx, audit_record).await?;
        }
        tx.commit().await?;
        Ok(deleted > 0)
    }

    /// Ends one of `admin_id`'s sessions by its public ID, with an audit
    /// event. Returns whether it existed.
    pub async fn delete_session_by_public_id(
        &self,
        admin_id: &str,
        public_id: &str,
        audit_record: &AuditRecord<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        let deleted = sqlx::query(
            "DELETE FROM admin_sessions \
             WHERE admin_id = ? AND lower(hex(substr(id_sha256, 1, 16))) = lower(?)",
        )
        .bind(admin_id)
        .bind(public_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if deleted > 0 {
            audit::append(&mut tx, audit_record).await?;
        }
        tx.commit().await?;
        Ok(deleted > 0)
    }

    pub async fn list_sessions(&self, admin_id: &str) -> Result<Vec<SessionListing>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT lower(hex(substr(id_sha256, 1, 16))) AS id, id_sha256 AS digest, created_at, \
             last_seen_at, ip, user_agent FROM admin_sessions WHERE admin_id = ? \
             ORDER BY last_seen_at DESC",
        )
        .bind(admin_id)
        .fetch_all(self.pool())
        .await?)
    }

    /// Deletes sessions idle since before `idle_before` or created before
    /// `created_before`.
    pub async fn purge_expired_sessions(
        &self,
        idle_before: i64,
        created_before: i64,
    ) -> Result<u64, StoreError> {
        Ok(
            sqlx::query("DELETE FROM admin_sessions WHERE last_seen_at < ? OR created_at < ?")
                .bind(idle_before)
                .bind(created_before)
                .execute(self.pool())
                .await?
                .rows_affected(),
        )
    }

    /// An administrator changes their own password: clears the
    /// must-change flag and ends every other session, atomically.
    pub async fn change_own_password(
        &self,
        admin_id: &str,
        password_hash: &str,
        keep: &SessionDigest,
        now: i64,
        audit_record: &AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "UPDATE admins SET password_hash = ?, must_change_password = 0, \
             password_changed_at = ? WHERE id = ?",
        )
        .bind(password_hash)
        .bind(now)
        .bind(admin_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM admin_sessions WHERE admin_id = ? AND id_sha256 != ?")
            .bind(admin_id)
            .bind(keep.as_slice())
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE admin_sessions SET reauth_at = ?, last_seen_at = ? WHERE id_sha256 = ?",
        )
        .bind(now)
        .bind(now)
        .bind(keep.as_slice())
        .execute(&mut *tx)
        .await?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Whether the control store answers.
    pub async fn ping(&self) -> Result<(), StoreError> {
        sqlx::query("SELECT 1").execute(self.pool()).await?;
        Ok(())
    }
}
