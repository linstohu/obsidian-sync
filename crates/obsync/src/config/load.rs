use std::path::Path;

use figment::{
    Figment,
    providers::{Env, Format as _, Toml},
};

use super::{Config, ConfigError};

/// Prefix of environment variables that override configuration keys,
/// e.g. `OBSYNC__SYNC__PUBLIC_URL` overrides `sync.public_url`.
pub const ENV_PREFIX: &str = "OBSYNC__";

impl Config {
    /// Loads the configuration file at `path` and applies environment overrides.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        if !path.is_file() {
            return Err(ConfigError::NotFound(path.to_owned()));
        }
        Self::extract(
            Figment::new()
                .merge(Toml::file_exact(path))
                .merge(Env::prefixed(ENV_PREFIX).split("__")),
        )
    }

    /// Extracts a configuration from an arbitrary figment (used by tests and
    /// future configuration sources).
    pub fn extract(figment: Figment) -> Result<Self, ConfigError> {
        figment
            .extract()
            .map_err(|error| ConfigError::Load(Box::new(error)))
    }
}
