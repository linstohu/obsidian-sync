//! Administrator persistence.

use super::{AuditRecord, Store, StoreError, audit};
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
        .await?;
        audit::append(&mut tx, audit_record).await?;
        tx.commit().await?;
        Ok(())
    }
}
