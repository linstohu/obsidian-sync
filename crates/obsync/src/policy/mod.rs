//! Pure request policies for the sync plane: which requests a device may
//! make. No HTTP framework types and no I/O. See `docs/04-sync-plane.md` §3–4.

pub mod bulk_docs;
pub mod reset;
pub mod route;
