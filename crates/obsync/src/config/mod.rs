//! Configuration loading and validation.
//!
//! Precedence: built-in defaults < config file < `OBSYNC__<SECTION>__<KEY>`
//! environment variables. See `docs/08-deployment-operations.md` §3.

mod load;
mod model;
mod validate;

pub use load::ENV_PREFIX;
pub use model::*;
pub use validate::ConfigError;
