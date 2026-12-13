//! Pure policy logic: request scope allowlist, access levels, failure
//! budgets, rate limiting and the circuit breaker. Must not depend on HTTP
//! or perform I/O. See `docs/04-sync-plane.md`.
