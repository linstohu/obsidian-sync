//! obsync: a self-hosted sync server for Obsidian Self-hosted LiveSync.
//!
//! See `docs/02-architecture.md` for the module layout and dependency rules:
//! `plane → domain / policy → store / couch`.

pub mod bootstrap;
pub mod cli;
pub mod config;
pub mod couch;
pub mod crypto;
pub mod domain;
pub mod observe;
pub mod plane;
pub mod policy;
pub mod reconcile;
pub mod service;
pub mod store;
