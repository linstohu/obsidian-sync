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

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserSummary {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub status: String,
    pub vaults: i64,
    pub devices: i64,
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

    /// All users; used when a command may omit the user because only one exists.
    pub async fn list_user_rows(&self) -> Result<Vec<UserRow>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id, name, display_name, status, created_at FROM users ORDER BY name",
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn list_users(&self) -> Result<Vec<UserSummary>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT u.id, u.name, u.display_name, u.status, \
                    (SELECT COUNT(*) FROM vaults v WHERE v.user_id = u.id) AS vaults, \
                    (SELECT COUNT(*) FROM devices d JOIN vaults v ON v.id = d.vault_id \
                      WHERE v.user_id = u.id) AS devices \
             FROM users u ORDER BY u.name",
        )
        .fetch_all(self.pool())
        .await?)
    }
}
