//! Circuit breaker in front of CouchDB. See `docs/04-sync-plane.md` §8.
//! Pure bookkeeping: the caller passes the current time.
//!
//! - Closed: everything passes; outcomes are counted in a sliding window.
//! - Open: everything is refused until the open period ends.
//! - Half-open: one probe request at a time passes; success closes the
//!   breaker, failure opens it again for twice as long (up to the maximum).

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use crate::config::BreakerConfig;

/// A probe whose outcome never arrives (e.g. the client went away) stops
/// blocking further probes after this long.
const PROBE_EXPIRY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    /// Connecting failed or timed out.
    ConnectFailure,
    /// Waiting for response headers timed out, or CouchDB answered `5xx`.
    Failure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Allow,
    /// Allowed as the half-open probe; report its outcome with `probe`.
    Probe,
    Refuse {
        retry_after: Duration,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Closed,
    Open { until: Instant },
    HalfOpen { probe_since: Option<Instant> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    Opened { until: Instant, level: u32 },
    Closed,
}

#[derive(Debug)]
pub struct Breaker {
    config: BreakerConfig,
    /// `(when, failed)` within the window, oldest first.
    outcomes: VecDeque<(Instant, bool)>,
    consecutive_connect_failures: u32,
    state: State,
    /// Openings in a row without a successful probe; sizes the next one.
    level: u32,
}

impl Breaker {
    pub fn new(config: &BreakerConfig) -> Self {
        Self {
            config: config.clone(),
            outcomes: VecDeque::new(),
            consecutive_connect_failures: 0,
            state: State::Closed,
            level: 0,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn level(&self) -> u32 {
        self.level
    }

    fn open_for(&self, level: u32) -> Duration {
        let factor = 1u32
            .checked_shl(level.saturating_sub(1))
            .unwrap_or(u32::MAX);
        self.config
            .open_initial
            .saturating_mul(factor)
            .min(self.config.open_max)
    }

    pub fn admit(&mut self, now: Instant) -> Admission {
        match self.state {
            State::Closed => Admission::Allow,
            State::Open { until } if now < until => Admission::Refuse {
                retry_after: until - now,
            },
            State::Open { .. } => {
                self.state = State::HalfOpen {
                    probe_since: Some(now),
                };
                Admission::Probe
            }
            State::HalfOpen { probe_since } => {
                if probe_since
                    .is_some_and(|since| now.saturating_duration_since(since) < PROBE_EXPIRY)
                {
                    Admission::Refuse {
                        retry_after: Duration::from_secs(1),
                    }
                } else {
                    self.state = State::HalfOpen {
                        probe_since: Some(now),
                    };
                    Admission::Probe
                }
            }
        }
    }

    /// A probe ended without an outcome that says anything about CouchDB
    /// (e.g. `4xx`, or the client went away): let the next request probe.
    pub fn probe_inconclusive(&mut self) {
        if let State::HalfOpen { .. } = self.state {
            self.state = State::HalfOpen { probe_since: None };
        }
    }

    pub fn record(&mut self, now: Instant, outcome: Outcome, probe: bool) -> Option<Transition> {
        if probe {
            return match outcome {
                Outcome::Success => Some(self.close()),
                Outcome::ConnectFailure | Outcome::Failure => Some(self.open(now)),
            };
        }
        if !matches!(self.state, State::Closed) {
            // Requests admitted before the breaker opened; their outcomes
            // no longer matter.
            return None;
        }
        let failed = outcome != Outcome::Success;
        self.consecutive_connect_failures = match outcome {
            Outcome::ConnectFailure => self.consecutive_connect_failures + 1,
            _ => 0,
        };
        self.outcomes.push_back((now, failed));
        while self
            .outcomes
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > self.config.window)
        {
            self.outcomes.pop_front();
        }
        let total = self.outcomes.len();
        let failures = self.outcomes.iter().filter(|(_, failed)| *failed).count();
        let ratio_trips = total >= self.config.min_requests as usize
            && failures as f64 >= self.config.failure_ratio * total as f64;
        let connect_trips =
            self.consecutive_connect_failures >= self.config.consecutive_connect_failures;
        (failed && (ratio_trips || connect_trips)).then(|| self.open(now))
    }

    fn open(&mut self, now: Instant) -> Transition {
        self.level = self.level.saturating_add(1);
        let until = now + self.open_for(self.level);
        self.state = State::Open { until };
        self.outcomes.clear();
        self.consecutive_connect_failures = 0;
        Transition::Opened {
            until,
            level: self.level,
        }
    }

    fn close(&mut self) -> Transition {
        self.state = State::Closed;
        self.level = 0;
        self.outcomes.clear();
        self.consecutive_connect_failures = 0;
        Transition::Closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> BreakerConfig {
        BreakerConfig {
            window: Duration::from_secs(30),
            min_requests: 4,
            failure_ratio: 0.5,
            consecutive_connect_failures: 3,
            open_initial: Duration::from_secs(10),
            open_max: Duration::from_secs(25),
        }
    }

    fn secs(start: Instant, s: u64) -> Instant {
        start + Duration::from_secs(s)
    }

    #[test]
    fn opens_on_the_failure_ratio_once_enough_requests_were_seen() {
        let t = Instant::now();
        let mut breaker = Breaker::new(&config());
        assert_eq!(breaker.record(t, Outcome::Failure, false), None);
        assert_eq!(breaker.record(t, Outcome::Success, false), None);
        assert_eq!(
            breaker.record(t, Outcome::Failure, false),
            None,
            "3 < min_requests"
        );
        assert_eq!(
            breaker.record(t, Outcome::Failure, false),
            Some(Transition::Opened {
                until: secs(t, 10),
                level: 1
            })
        );
        assert_eq!(
            breaker.admit(secs(t, 3)),
            Admission::Refuse {
                retry_after: Duration::from_secs(7)
            }
        );
    }

    #[test]
    fn old_outcomes_leave_the_window() {
        let t = Instant::now();
        let mut breaker = Breaker::new(&config());
        for _ in 0..3 {
            breaker.record(t, Outcome::Failure, false);
        }
        for _ in 0..3 {
            assert_eq!(breaker.record(secs(t, 31), Outcome::Success, false), None);
        }
        assert_eq!(breaker.record(secs(t, 31), Outcome::Failure, false), None);
        assert_eq!(breaker.state(), State::Closed);
    }

    #[test]
    fn opens_on_consecutive_connect_failures_regardless_of_volume() {
        let t = Instant::now();
        let mut breaker = Breaker::new(&config());
        breaker.record(t, Outcome::ConnectFailure, false);
        breaker.record(t, Outcome::ConnectFailure, false);
        assert!(matches!(
            breaker.record(t, Outcome::ConnectFailure, false),
            Some(Transition::Opened { .. })
        ));
    }

    #[test]
    fn half_open_lets_one_probe_through_and_closes_on_success() {
        let t = Instant::now();
        let mut breaker = Breaker::new(&config());
        for _ in 0..3 {
            breaker.record(t, Outcome::ConnectFailure, false);
        }
        assert_eq!(breaker.admit(secs(t, 10)), Admission::Probe);
        assert!(matches!(
            breaker.admit(secs(t, 10)),
            Admission::Refuse { .. }
        ));
        assert_eq!(
            breaker.record(secs(t, 11), Outcome::Success, true),
            Some(Transition::Closed)
        );
        assert_eq!(breaker.admit(secs(t, 11)), Admission::Allow);
        assert_eq!(breaker.level(), 0);
    }

    #[test]
    fn failed_probes_reopen_for_longer_up_to_the_maximum() {
        let t = Instant::now();
        let mut breaker = Breaker::new(&config());
        for _ in 0..3 {
            breaker.record(t, Outcome::ConnectFailure, false);
        }
        assert_eq!(breaker.admit(secs(t, 10)), Admission::Probe);
        assert_eq!(
            breaker.record(secs(t, 10), Outcome::Failure, true),
            Some(Transition::Opened {
                until: secs(t, 30),
                level: 2
            })
        );
        assert_eq!(breaker.admit(secs(t, 30)), Admission::Probe);
        assert_eq!(
            breaker.record(secs(t, 30), Outcome::Failure, true),
            Some(Transition::Opened {
                until: secs(t, 55),
                level: 3
            }),
            "capped at open_max"
        );
    }

    #[test]
    fn an_inconclusive_or_lost_probe_does_not_block_forever() {
        let t = Instant::now();
        let mut breaker = Breaker::new(&config());
        for _ in 0..3 {
            breaker.record(t, Outcome::ConnectFailure, false);
        }
        assert_eq!(breaker.admit(secs(t, 10)), Admission::Probe);
        breaker.probe_inconclusive();
        assert_eq!(breaker.admit(secs(t, 10)), Admission::Probe);
        assert!(matches!(
            breaker.admit(secs(t, 11)),
            Admission::Refuse { .. }
        ));
        assert_eq!(
            breaker.admit(secs(t, 41)),
            Admission::Probe,
            "expired probe"
        );
    }

    #[test]
    fn late_outcomes_while_open_are_ignored() {
        let t = Instant::now();
        let mut breaker = Breaker::new(&config());
        for _ in 0..3 {
            breaker.record(t, Outcome::ConnectFailure, false);
        }
        assert_eq!(breaker.record(t, Outcome::Success, false), None);
        assert!(matches!(breaker.state(), State::Open { .. }));
    }
}
