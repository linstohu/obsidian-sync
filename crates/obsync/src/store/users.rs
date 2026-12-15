//! Users.

use super::{AuditRecord, Store, StoreError, audit, conflict_or};
use crate::domain::time::now_ms;

#[derive(Debug, Clone)]
pub struct NewUser<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub display_name: &'a str,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserRow {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub status: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, utoipa::ToSchema)]
pub struct UserSummary {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub note: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub vaults: i64,
    pub devices: i64,
}

/// Fields of a user to change; `None` leaves a field as it is.
#[derive(Debug, Clone, Default)]
pub struct UserChanges<'a> {
    pub display_name: Option<&'a str>,
    /// `Some(None)` clears the note.
    pub note: Option<Option<&'a str>>,
    pub status: Option<&'a str>,
}

/// Outcome of [`Store::delete_user`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserDeletion {
    Deleted,
    NotFound,
    HasVaults,
}

/// `SELECT … FROM users u` for [`UserSummary`], followed by `$tail`; a
/// macro so that the query stays a static string.
macro_rules! user_summary {
    ($tail:literal) => {
        concat!(
            "SELECT u.id, u.name, u.display_name, u.note, u.status, u.created_at, u.updated_at, \
             (SELECT COUNT(*) FROM vaults v WHERE v.user_id = u.id) AS vaults, \
             (SELECT COUNT(*) FROM devices d JOIN vaults v ON v.id = d.vault_id \
               WHERE v.user_id = u.id) AS devices \
             FROM users u ",
            $tail
        )
    };
}

impl Store {
    pub async fn insert_user(
        &self,
        user: &NewUser<'_>,
        audit_record: &AuditRecord<'_>,
    ) -> Result<(), StoreError> {
        let now = now_ms();
        let mut tx = self.pool().begin().await?;
        sqlx::query(
            "INSERT INTO users (id, name, display_name, status, created_at, updated_at) \
             VALUES (?, ?, ?, 'active', ?, ?)",
        )
        .bind(user.id)
        .bind(user.name)
        .bind(user.display_name)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(|error| conflict_or(error, || format!("user `{}`", user.name)))?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn find_user_by_name(&self, name: &str) -> Result<Option<UserRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, name, display_name, status, created_at FROM users WHERE name = ?",
        )
        .bind(name)
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn find_user_by_id(&self, id: &str) -> Result<Option<UserRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, name, display_name, status, created_at FROM users WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(self.pool())
        .await?)
    }

    /// All users; used when a command may omit the user because only one exists.
    pub async fn list_user_rows(&self) -> Result<Vec<UserRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, name, display_name, status, created_at FROM users ORDER BY name",
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn list_users(&self) -> Result<Vec<UserSummary>, StoreError> {
        Ok(sqlx::query_as(user_summary!("ORDER BY u.name"))
            .fetch_all(self.pool())
            .await?)
    }

    /// Users in creation order (IDs are UUIDv7), after `after`.
    pub async fn users_page(
        &self,
        after: Option<&str>,
        limit: i64,
    ) -> Result<Vec<UserSummary>, StoreError> {
        Ok(sqlx::query_as(user_summary!(
            "WHERE (? IS NULL OR u.id > ?) ORDER BY u.id LIMIT ?"
        ))
        .bind(after)
        .bind(after)
        .bind(limit)
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn user(&self, id: &str) -> Result<Option<UserSummary>, StoreError> {
        Ok(sqlx::query_as(user_summary!("WHERE u.id = ?"))
            .bind(id)
            .fetch_optional(self.pool())
            .await?)
    }

    /// Applies `changes`; returns `false` when the user does not exist.
    pub async fn update_user(
        &self,
        id: &str,
        changes: &UserChanges<'_>,
        audit_record: &AuditRecord<'_>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool().begin().await?;
        let updated = sqlx::query(
            "UPDATE users SET \
               display_name = COALESCE(?, display_name), \
               note = CASE WHEN ? THEN ? ELSE note END, \
               status = COALESCE(?, status), \
               updated_at = ? \
             WHERE id = ?",
        )
        .bind(changes.display_name)
        .bind(changes.note.is_some())
        .bind(changes.note.flatten())
        .bind(changes.status)
        .bind(now_ms())
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if updated {
            audit::append(&mut tx, audit_record).await?;
            tx.commit().await?;
        }
        Ok(updated)
    }

    /// Deletes a user that owns no vaults.
    pub async fn delete_user(
        &self,
        id: &str,
        audit_record: &AuditRecord<'_>,
    ) -> Result<UserDeletion, StoreError> {
        let mut tx = self.pool().begin().await?;
        let vaults: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vaults WHERE user_id = ?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        if vaults > 0 {
            return Ok(UserDeletion::HasVaults);
        }
        let deleted = sqlx::query("DELETE FROM users WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
            == 1;
        if !deleted {
            return Ok(UserDeletion::NotFound);
        }
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(UserDeletion::Deleted)
    }
}
