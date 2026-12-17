//! When to remind administrators to back up (docs/06 §3.1).

/// What the reminder depends on, in milliseconds since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderInputs {
    pub now: i64,
    /// The last successful backup, if there was one.
    pub last_backup_at: Option<i64>,
    /// When the installation was first used; counts as the start when
    /// there has never been a backup.
    pub installed_at: i64,
    /// An administrator dismissed the reminder until then.
    pub snoozed_until: Option<i64>,
    /// `storage.backup_reminder`; zero turns the reminder off.
    pub interval_ms: i64,
}

/// Whether the console should remind administrators to back up now.
pub fn reminder_due(inputs: ReminderInputs) -> bool {
    if inputs.interval_ms <= 0 {
        return false;
    }
    let since = inputs.last_backup_at.unwrap_or(inputs.installed_at);
    let overdue = inputs.now.saturating_sub(since) >= inputs.interval_ms;
    let snoozed = inputs.snoozed_until.is_some_and(|until| inputs.now < until);
    overdue && !snoozed
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 60 * 60 * 1000;

    fn at(now_days: i64) -> ReminderInputs {
        ReminderInputs {
            now: now_days * DAY,
            last_backup_at: None,
            installed_at: 0,
            snoozed_until: None,
            interval_ms: 30 * DAY,
        }
    }

    #[test]
    fn counts_from_the_installation_until_the_first_backup() {
        assert!(!reminder_due(at(29)));
        assert!(reminder_due(at(30)));
    }

    #[test]
    fn a_backup_restarts_the_count() {
        let backed_up = |now| ReminderInputs {
            last_backup_at: Some(40 * DAY),
            ..at(now)
        };
        assert!(!reminder_due(backed_up(41)));
        assert!(!reminder_due(backed_up(69)));
        assert!(reminder_due(backed_up(70)));
    }

    #[test]
    fn dismissing_waits_until_the_snooze_ends() {
        let snoozed = |now| ReminderInputs {
            snoozed_until: Some(61 * DAY),
            ..at(now)
        };
        assert!(!reminder_due(snoozed(31)));
        assert!(!reminder_due(snoozed(60)));
        assert!(reminder_due(snoozed(61)));
    }

    #[test]
    fn a_backup_during_a_snooze_ends_the_reminder() {
        let inputs = ReminderInputs {
            last_backup_at: Some(45 * DAY),
            snoozed_until: Some(61 * DAY),
            ..at(62)
        };
        assert!(!reminder_due(inputs));
    }

    #[test]
    fn zero_turns_the_reminder_off() {
        let off = ReminderInputs {
            interval_ms: 0,
            ..at(1000)
        };
        assert!(!reminder_due(off));
    }
}
