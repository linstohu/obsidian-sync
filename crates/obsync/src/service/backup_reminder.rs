//! The console's backup reminder (docs/06 §3.1). Backups are written on the
//! host (`obsync backup`); this only tells administrators whether they are
//! overdue, and lets them dismiss the reminder for one interval.

use std::time::Duration;

use super::Actor;
use crate::{
    domain::{
        backup::{ReminderInputs, reminder_due},
        time::now_ms,
    },
    store::{Store, StoreError},
};

/// `backup` in the overview and system views.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct BackupStatus {
    /// The last successful backup (ms), `null` if there has been none.
    pub last_at: Option<i64>,
    /// Whether to remind administrators now.
    pub due: bool,
    /// `storage.backup_reminder` in days; 0 when the reminder is off.
    pub reminder_days: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum DismissError {
    #[error("the backup reminder is not due")]
    NotDue,
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone)]
pub struct BackupReminder {
    store: Store,
    interval: Duration,
}

impl BackupReminder {
    pub fn new(store: Store, interval: Duration) -> Self {
        Self { store, interval }
    }

    pub async fn status(&self) -> Result<BackupStatus, StoreError> {
        self.status_at(now_ms()).await
    }

    async fn status_at(&self, now: i64) -> Result<BackupStatus, StoreError> {
        let last_at = self.store.last_backup_at().await?;
        let due = reminder_due(ReminderInputs {
            now,
            last_backup_at: last_at,
            installed_at: self.store.installed_at().await?,
            snoozed_until: self.store.backup_reminder_snoozed_until().await?,
            interval_ms: self.interval_ms(),
        });
        Ok(BackupStatus {
            last_at,
            due,
            reminder_days: self.interval.as_secs() / 86_400,
        })
    }

    /// Dismisses a due reminder for one interval.
    pub async fn dismiss(&self, actor: Actor<'_>) -> Result<BackupStatus, DismissError> {
        let now = now_ms();
        if !self.status_at(now).await?.due {
            return Err(DismissError::NotDue);
        }
        let until = now + self.interval_ms();
        let record = actor
            .audit("system.backup_reminder_dismissed")
            .detail(serde_json::json!({ "until": until }));
        self.store.snooze_backup_reminder(until, &record).await?;
        Ok(self.status_at(now).await?)
    }

    fn interval_ms(&self) -> i64 {
        i64::try_from(self.interval.as_millis()).unwrap_or(i64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    async fn reminder(interval: Duration) -> (tempfile::TempDir, BackupReminder) {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&dir.path().join("obsync.db")).await.unwrap();
        (dir, BackupReminder::new(store, interval))
    }

    #[tokio::test]
    async fn a_new_installation_is_not_due_and_cannot_be_dismissed() {
        let (_dir, reminder) = reminder(30 * DAY).await;
        let status = reminder.status().await.unwrap();
        assert_eq!(
            status,
            BackupStatus {
                last_at: None,
                due: false,
                reminder_days: 30
            }
        );
        assert!(matches!(
            reminder.dismiss(Actor::Cli).await,
            Err(DismissError::NotDue)
        ));
    }

    #[tokio::test]
    async fn an_overdue_reminder_is_dismissed_for_one_interval_and_audited() {
        let (_dir, reminder) = reminder(30 * DAY).await;
        let store = &reminder.store;
        let long_ago = now_ms() - 31 * 86_400_000;
        store.set_last_backup_at(Some(long_ago)).await.unwrap();
        assert!(reminder.status().await.unwrap().due);

        let status = reminder.dismiss(Actor::Cli).await.unwrap();
        assert!(!status.due);
        assert_eq!(status.last_at, Some(long_ago));
        let until = store
            .backup_reminder_snoozed_until()
            .await
            .unwrap()
            .unwrap();
        let expected = now_ms() + 30 * 86_400_000;
        assert!((expected - until).abs() < 60_000, "{until} vs {expected}");

        let rows = store
            .audit_page(&crate::store::AuditFilter::default(), None, 10)
            .await
            .unwrap();
        assert!(
            rows.iter()
                .any(|row| row.action == "system.backup_reminder_dismissed")
        );
    }

    #[tokio::test]
    async fn zero_turns_the_reminder_off() {
        let (_dir, reminder) = reminder(Duration::ZERO).await;
        reminder.store.set_last_backup_at(Some(0)).await.unwrap();
        let status = reminder.status().await.unwrap();
        assert!(!status.due);
        assert_eq!(status.reminder_days, 0);
    }
}
