//! Per-device request rate and concurrency. See `docs/04-sync-plane.md` §7.
//!
//! A [`Permit`] is held for as long as the request is being answered,
//! including a streamed response body, and releases its slots on drop.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use crate::{config::SyncLimits, policy::rate::TokenBucket};

/// Devices tracked before idle entries are swept.
const SWEEP_ABOVE: usize = 4_096;

/// Why a request was refused, and when to try again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Rate { retry_after: Duration },
    InFlight,
    Longpoll,
}

impl Refusal {
    /// Whole seconds for `Retry-After`, at least 1.
    pub fn retry_after_secs(self) -> u64 {
        match self {
            Self::Rate { retry_after } => retry_after.as_secs_f64().ceil().max(1.0) as u64,
            Self::InFlight | Self::Longpoll => 1,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rate { .. } => "rate",
            Self::InFlight => "in_flight",
            Self::Longpoll => "longpoll",
        }
    }
}

#[derive(Debug)]
struct DeviceState {
    bucket: TokenBucket,
    in_flight: u32,
    longpoll: u32,
}

#[derive(Debug)]
pub struct DeviceLimits {
    limits: SyncLimits,
    devices: Mutex<HashMap<String, DeviceState>>,
}

/// Slots taken by one request; released on drop.
#[derive(Debug)]
pub struct Permit {
    owner: Arc<DeviceLimits>,
    device_id: String,
    longpoll: bool,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut devices = self.owner.devices();
        if let Some(state) = devices.get_mut(&self.device_id) {
            state.in_flight = state.in_flight.saturating_sub(1);
            if self.longpoll {
                state.longpoll = state.longpoll.saturating_sub(1);
            }
        }
    }
}

impl DeviceLimits {
    pub fn new(limits: &SyncLimits) -> Arc<Self> {
        Arc::new(Self {
            limits: limits.clone(),
            devices: Mutex::new(HashMap::new()),
        })
    }

    /// Open longpoll and continuous `_changes` feeds of all devices.
    pub fn active_longpolls(&self) -> u64 {
        self.devices()
            .values()
            .map(|state| u64::from(state.longpoll))
            .sum()
    }

    fn devices(&self) -> MutexGuard<'_, HashMap<String, DeviceState>> {
        // Counters only; a panic cannot leave them meaningfully broken.
        self.devices.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Admits a request of `device_id`; `longpoll` marks a `_changes` feed
    /// that stays open.
    pub fn admit(self: &Arc<Self>, device_id: &str, longpoll: bool) -> Result<Permit, Refusal> {
        let now = Instant::now();
        let mut devices = self.devices();
        if devices.len() >= SWEEP_ABOVE && !devices.contains_key(device_id) {
            devices.retain(|_, state| state.in_flight > 0 || !state.bucket.is_full(now));
        }
        let state = devices
            .entry(device_id.to_owned())
            .or_insert_with(|| DeviceState {
                bucket: TokenBucket::new(self.limits.rate_per_second, self.limits.burst, now),
                in_flight: 0,
                longpoll: 0,
            });
        if state.in_flight >= self.limits.max_in_flight {
            return Err(Refusal::InFlight);
        }
        if longpoll && state.longpoll >= self.limits.max_longpoll {
            return Err(Refusal::Longpoll);
        }
        state
            .bucket
            .take(now)
            .map_err(|retry_after| Refusal::Rate { retry_after })?;
        state.in_flight += 1;
        if longpoll {
            state.longpoll += 1;
        }
        Ok(Permit {
            owner: Arc::clone(self),
            device_id: device_id.to_owned(),
            longpoll,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Arc<DeviceLimits> {
        DeviceLimits::new(&SyncLimits {
            rate_per_second: 1,
            burst: 100,
            max_in_flight: 3,
            max_longpoll: 1,
        })
    }

    #[test]
    fn in_flight_requests_are_capped_per_device() {
        let limits = limits();
        let held: Vec<_> = (0..3).map(|_| limits.admit("a", false).unwrap()).collect();
        assert_eq!(limits.admit("a", false).unwrap_err(), Refusal::InFlight);
        assert!(
            limits.admit("b", false).is_ok(),
            "other devices are unaffected"
        );
        drop(held);
        assert!(limits.admit("a", false).is_ok());
    }

    #[test]
    fn longpoll_feeds_are_capped_separately() {
        let limits = limits();
        let feed = limits.admit("a", true).unwrap();
        assert_eq!(limits.admit("a", true).unwrap_err(), Refusal::Longpoll);
        assert!(limits.admit("a", false).is_ok());
        drop(feed);
        assert!(limits.admit("a", true).is_ok());
    }

    #[test]
    fn rate_refusals_say_when_to_retry() {
        let limits = DeviceLimits::new(&SyncLimits {
            rate_per_second: 1,
            burst: 2,
            max_in_flight: 16,
            max_longpoll: 2,
        });
        drop(limits.admit("a", false).unwrap());
        drop(limits.admit("a", false).unwrap());
        let refusal = limits.admit("a", false).unwrap_err();
        assert!(matches!(refusal, Refusal::Rate { .. }));
        assert_eq!(refusal.retry_after_secs(), 1);
    }

    #[test]
    fn refused_requests_take_no_slot() {
        let limits = limits();
        let _feed = limits.admit("a", true).unwrap();
        for _ in 0..10 {
            assert!(limits.admit("a", true).is_err());
        }
        let _one = limits.admit("a", false).unwrap();
        let _two = limits.admit("a", false).unwrap();
        assert_eq!(limits.admit("a", false).unwrap_err(), Refusal::InFlight);
    }
}
