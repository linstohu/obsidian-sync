//! Failure budgets: sliding-window failure counts that lock a key out with
//! exponentially growing durations, and a global surge detector that slows
//! every attempt down. Pure bookkeeping: the caller passes the current time.
//! See `docs/03-security.md` §5.3 and `docs/04-sync-plane.md` §6.

use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
    time::{Duration, Instant},
};

/// Lockout durations: `initial`, doubled on every further lockout, capped
/// at `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Escalation {
    pub initial: Duration,
    pub max: Duration,
}

impl Escalation {
    /// 1 minute, doubling, at most 1 hour.
    pub const STANDARD: Self = Self {
        initial: Duration::from_secs(60),
        max: Duration::from_secs(60 * 60),
    };

    fn duration(self, level: u32) -> Duration {
        let factor = 1u32
            .checked_shl(level.saturating_sub(1))
            .unwrap_or(u32::MAX);
        self.initial.saturating_mul(factor).min(self.max)
    }
}

#[derive(Debug, Default)]
struct Entry {
    failures: VecDeque<Instant>,
    /// Number of lockouts so far; decides the next duration.
    level: u32,
    locked_until: Option<Instant>,
    last_activity: Option<Instant>,
}

/// A current lockout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lockout<K> {
    pub key: K,
    pub until: Instant,
    pub level: u32,
}

/// `failures` within `window` lock a key out.
#[derive(Debug)]
pub struct FailureBudget<K> {
    failures: u32,
    window: Duration,
    escalation: Escalation,
    entries: HashMap<K, Entry>,
}

/// Entries are swept once the map grows past this many keys.
const SWEEP_THRESHOLD: usize = 4096;

impl<K: Eq + Hash + Clone> FailureBudget<K> {
    pub fn new(failures: u32, window: Duration, escalation: Escalation) -> Self {
        Self {
            failures: failures.max(1),
            window,
            escalation,
            entries: HashMap::new(),
        }
    }

    /// Remaining lockout time for `key`, if it is locked out.
    pub fn locked(&self, key: &K, now: Instant) -> Option<Duration> {
        let until = self.entries.get(key)?.locked_until?;
        (until > now).then(|| until - now)
    }

    /// Records a failure. Returns the new lockout if this failure caused one.
    pub fn fail(&mut self, key: &K, now: Instant) -> Option<Lockout<K>> {
        if self.entries.len() >= SWEEP_THRESHOLD {
            self.sweep(now);
        }
        let entry = self.entries.entry(key.clone()).or_default();
        entry.last_activity = Some(now);
        while entry
            .failures
            .front()
            .is_some_and(|at| now.duration_since(*at) >= self.window)
        {
            entry.failures.pop_front();
        }
        entry.failures.push_back(now);
        if entry.failures.len() < self.failures as usize {
            return None;
        }
        entry.failures.clear();
        entry.level = entry.level.saturating_add(1);
        let until = now + self.escalation.duration(entry.level);
        entry.locked_until = Some(until);
        Some(Lockout {
            key: key.clone(),
            until,
            level: entry.level,
        })
    }

    /// A success forgets the key's failures and lockout level.
    pub fn succeed(&mut self, key: &K) {
        self.entries.remove(key);
    }

    /// Lifts a lockout early. Returns whether the key was locked out.
    pub fn clear(&mut self, key: &K, now: Instant) -> bool {
        let was_locked = self.locked(key, now).is_some();
        self.entries.remove(key);
        was_locked
    }

    /// Current lockouts.
    pub fn lockouts(&self, now: Instant) -> Vec<Lockout<K>> {
        self.entries
            .iter()
            .filter_map(|(key, entry)| {
                let until = entry.locked_until.filter(|until| *until > now)?;
                Some(Lockout {
                    key: key.clone(),
                    until,
                    level: entry.level,
                })
            })
            .collect()
    }

    /// Forgets keys that are not locked out and have been quiet for longer
    /// than both the window and the longest lockout, so that their level
    /// decays.
    pub fn sweep(&mut self, now: Instant) {
        let quiet = self.window.max(self.escalation.max);
        self.entries.retain(|_, entry| {
            entry.locked_until.is_some_and(|until| until > now)
                || entry
                    .last_activity
                    .is_some_and(|at| now.duration_since(at) < quiet)
        });
    }
}

/// Counts failures across all keys; above `failures` within `window` every
/// attempt is delayed, growing with the excess up to `max_delay`.
#[derive(Debug)]
pub struct Surge {
    failures: u32,
    window: Duration,
    max_delay: Duration,
    recent: VecDeque<Instant>,
}

/// Added delay per failure above the threshold.
const SURGE_STEP: Duration = Duration::from_millis(250);

impl Surge {
    pub fn new(failures: u32, window: Duration, max_delay: Duration) -> Self {
        Self {
            failures,
            window,
            max_delay,
            recent: VecDeque::new(),
        }
    }

    fn prune(&mut self, now: Instant) {
        while self
            .recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= self.window)
        {
            self.recent.pop_front();
        }
    }

    pub fn fail(&mut self, now: Instant) {
        self.prune(now);
        // Bounded: nothing beyond the threshold changes the outcome much.
        if self.recent.len() < (self.failures as usize).saturating_mul(4).max(64) {
            self.recent.push_back(now);
        }
    }

    /// Whether failures are currently above the threshold.
    pub fn active(&mut self, now: Instant) -> bool {
        self.prune(now);
        self.recent.len() > self.failures as usize
    }

    /// Delay to impose on an attempt now.
    pub fn delay(&mut self, now: Instant) -> Duration {
        self.prune(now);
        let excess = self.recent.len().saturating_sub(self.failures as usize);
        let excess = u32::try_from(excess).unwrap_or(u32::MAX);
        SURGE_STEP.saturating_mul(excess).min(self.max_delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    fn budget() -> FailureBudget<&'static str> {
        FailureBudget::new(3, 10 * MIN, Escalation::STANDARD)
    }

    #[test]
    fn locks_after_the_threshold_and_escalates() {
        let mut b = budget();
        let t0 = Instant::now();
        assert_eq!(b.fail(&"ip", t0), None);
        assert_eq!(b.fail(&"ip", t0), None);
        let first = b.fail(&"ip", t0).unwrap();
        assert_eq!((first.until - t0, first.level), (MIN, 1));
        assert_eq!(b.locked(&"ip", t0), Some(MIN));
        assert_eq!(b.locked(&"other", t0), None);

        let t1 = t0 + MIN;
        assert_eq!(b.locked(&"ip", t1), None);
        for _ in 0..2 {
            assert!(b.fail(&"ip", t1).is_none());
        }
        let second = b.fail(&"ip", t1).unwrap();
        assert_eq!((second.until - t1, second.level), (2 * MIN, 2));
    }

    #[test]
    fn old_failures_leave_the_window() {
        let mut b = budget();
        let t0 = Instant::now();
        b.fail(&"ip", t0);
        b.fail(&"ip", t0);
        assert_eq!(b.fail(&"ip", t0 + 10 * MIN), None);
    }

    #[test]
    fn escalation_is_capped() {
        let e = Escalation::STANDARD;
        assert_eq!(e.duration(1), MIN);
        assert_eq!(e.duration(3), 4 * MIN);
        assert_eq!(e.duration(7), 60 * MIN);
        assert_eq!(e.duration(200), 60 * MIN);
    }

    #[test]
    fn success_and_clear_forget_the_key() {
        let mut b = budget();
        let t0 = Instant::now();
        for _ in 0..3 {
            b.fail(&"ip", t0);
        }
        assert_eq!(b.lockouts(t0).len(), 1);
        assert!(b.clear(&"ip", t0));
        assert!(!b.clear(&"ip", t0));
        assert_eq!(b.locked(&"ip", t0), None);
        b.fail(&"ip", t0);
        b.succeed(&"ip");
        b.fail(&"ip", t0);
        assert_eq!(b.fail(&"ip", t0), None, "count restarted after success");
    }

    #[test]
    fn sweep_keeps_locked_and_recent_keys() {
        let mut b = budget();
        let t0 = Instant::now();
        for _ in 0..3 {
            b.fail(&"locked", t0);
        }
        b.fail(&"quiet", t0);
        b.sweep(t0 + 59 * MIN);
        assert_eq!(b.entries.len(), 2);
        b.sweep(t0 + 61 * MIN);
        assert!(b.entries.is_empty());
    }

    #[test]
    fn surge_delays_grow_with_the_excess() {
        let mut s = Surge::new(3, MIN, Duration::from_secs(1));
        let t0 = Instant::now();
        for _ in 0..3 {
            s.fail(t0);
        }
        assert!(!s.active(t0));
        assert_eq!(s.delay(t0), Duration::ZERO);
        s.fail(t0);
        assert!(s.active(t0));
        assert_eq!(s.delay(t0), SURGE_STEP);
        for _ in 0..20 {
            s.fail(t0);
        }
        assert_eq!(s.delay(t0), Duration::from_secs(1));
        assert!(!s.active(t0 + MIN));
    }
}
