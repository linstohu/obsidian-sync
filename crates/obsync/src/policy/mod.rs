//! Pure policies: which requests a device may make (`docs/04-sync-plane.md`
//! §3–4) and failure budgets (`docs/03-security.md` §5.3). No HTTP framework
//! types and no I/O.

pub mod breaker;
pub mod budget;
pub mod bulk_docs;
pub mod rate;
pub mod reset;
pub mod route;
