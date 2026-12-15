//! Administrator persistence.

use super::{AuditRecord, Store, StoreError, audit, conflict_or};
use crate::domain::time::now_ms;

/// An administrator to insert. `password_hash` is an Argon2id PHC string.
#[derive(Debug, Clone)]
pub struct NewAdmin<'a> {
    pub id: &'a str,
    pub username: &'a str,
    pub password_hash: &'a str,
    pub must_change_password: bool,
}

impl Store {
    pub async fn admin_count(&self) -> Result<i64, StoreError> {
        Ok(sqlx::query_scalar("SELECT COUNT(*) FROM admins")
            .fetch_one(self.pool())
            .await?)
    }

    /// Inserts an administrator and its audit event atomically.
    pub async fn insert_admin(
        &self,
        admin: &NewAdmin<'_>,
        audit_record: &AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let now = now_ms();
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "INSERT INTO admins \
             (id, username, password_hash, must_change_password, password_changed_at, created_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(admin.id)
        .bind(admin.username)
        .bind(admin.password_hash)
        .bind(admin.must_change_password)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| conflict_or(error, || format!("administrator `{}`", admin.username)))?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, utoipa::ToSchema)]
pub struct AdminRow {
    pub id: String,
    pub username: String,
    pub must_change_password: bool,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
}

impl Store {
    pub async fn list_admins(&self) -> Result<Vec<AdminRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, username, must_change_password, created_at, last_login_at \
             FROM admins ORDER BY username",
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn find_admin_by_username(
        &self,
        username: &str,
    ) -> Result<Option<AdminRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, username, must_change_password, created_at, last_login_at \
             FROM admins WHERE username = ?",
        )
        .bind(username)
        .fetch_optional(self.pool())
        .await?)
    }

    /// Replaces an administrator's password and ends all of their sessions.
    pub async fn set_admin_password(
        &self,
        admin_id: &str,
        password_hash: &str,
        must_change_password: bool,
        audit_record: &AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "UPDATE admins SET password_hash = ?, must_change_password = ?, \
             password_changed_at = ? WHERE id = ?",
        )
        .bind(password_hash)
        .bind(must_change_password)
        .bind(now_ms())
        .bind(admin_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM admin_sessions WHERE admin_id = ?")
            .bind(admin_id)
            .execute(&mut *tx)
            .await?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Outcome of [`Store::delete_admin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminDeletion {
    Deleted,
    NotFound,
    LastAdmin,
}

impl Store {
    pub async fn admin(&self, id: &str) -> Result<Option<AdminRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, username, must_change_password, created_at, last_login_at \
             FROM admins WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await?)
    }

    /// Deletes an administrator (and, by cascade, their sessions) unless it
    /// is the last one.
    pub async fn delete_admin(
        &self,
        id: &str,
        audit_record: &AuditRecord<'_>,
    ) -> Result<AdminDeletion, StoreError> {
        let mut tx = self.pool().begin().await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admins")
            .fetch_one(&mut *tx)
            .await?;
        let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admins WHERE id = ?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        if exists == 0 {
            return Ok(AdminDeletion::NotFound);
        }
        if count <= 1 {
            return Ok(AdminDeletion::LastAdmin);
        }
        sqlx::query("DELETE FROM admins WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(AdminDeletion::Deleted)
    }
}
