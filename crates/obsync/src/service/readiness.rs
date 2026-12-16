//! Whether obsync is ready: CouchDB has accepted the admin credentials and
//! the first full reconciliation is done. Until then the listeners are open
//! but the sync plane forwards nothing. See `docs/02-architecture.md` §4.5.

use std::sync::{
    RwLock,
    atomic::{AtomicBool, Ordering},
};

/// Why obsync is not ready yet.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
pub struct NotReady {
    /// Stable code for the console, e.g. `couchdb_name_resolution`.
    pub code: &'static str,
    /// The cause in English, e.g. "the host name `couchdb` cannot be
    /// resolved".
    pub message: String,
    /// The next step in English, when there is one.
    pub hint: Option<String>,
}

#[derive(Debug)]
pub struct Readiness {
    ready: AtomicBool,
    reason: RwLock<Option<NotReady>>,
}

impl Default for Readiness {
    fn default() -> Self {
        Self::new()
    }
}

impl Readiness {
    /// Not ready, with nothing tried yet.
    pub fn new() -> Self {
        Self {
            ready: AtomicBool::new(false),
            reason: RwLock::new(Some(NotReady {
                code: "starting",
                message: "obsync is starting".to_owned(),
                hint: None,
            })),
        }
    }

    /// Already ready, for tests of the planes.
    pub fn ready_now() -> Self {
        let readiness = Self::new();
        readiness.set_ready();
        readiness
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// The reason while not ready; `None` once ready.
    pub fn reason(&self) -> Option<NotReady> {
        if self.is_ready() {
            return None;
        }
        self.reason
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Records why obsync is not ready; ignored once ready.
    pub fn set_not_ready(&self, reason: NotReady) {
        if !self.is_ready() {
            *self
                .reason
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason);
        }
    }

    pub fn set_ready(&self) {
        *self
            .reason
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.ready.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_not_ready_and_stays_ready() {
        let readiness = Readiness::new();
        assert!(!readiness.is_ready());
        assert_eq!(readiness.reason().unwrap().code, "starting");
        readiness.set_not_ready(NotReady {
            code: "couchdb_refused",
            message: "nothing is listening at couchdb:5984".to_owned(),
            hint: None,
        });
        assert_eq!(readiness.reason().unwrap().code, "couchdb_refused");
        readiness.set_ready();
        assert!(readiness.is_ready());
        assert_eq!(readiness.reason(), None);
        // Readiness is one-way: later trouble is the breaker's business.
        readiness.set_not_ready(NotReady {
            code: "couchdb_timeout",
            message: String::new(),
            hint: None,
        });
        assert!(readiness.is_ready());
        assert_eq!(readiness.reason(), None);
    }
}
