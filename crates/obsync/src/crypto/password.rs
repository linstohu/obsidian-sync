//! Administrator password hashing with Argon2id (PHC string format).
//! See `docs/03-security.md` §5.1.

use argon2::{Algorithm, Argon2, Params, PasswordHasher as _, PasswordVerifier as _, Version};

#[derive(Debug, thiserror::Error)]
pub enum PasswordError {
    #[error("password hashing failed: {0}")]
    Hash(String),
    #[error("stored password hash is malformed")]
    MalformedHash,
}

/// Hashes and verifies administrator passwords.
#[derive(Clone)]
pub struct PasswordHasher {
    argon2: Argon2<'static>,
}

impl std::fmt::Debug for PasswordHasher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasswordHasher").finish_non_exhaustive()
    }
}

impl PasswordHasher {
    /// Production parameters: m = 64 MiB, t = 3, p = 1.
    pub fn production() -> Self {
        Self::with_params(64 * 1024, 3, 1)
    }

    /// Minimal parameters for tests only. Never use in production.
    pub fn insecure_fast() -> Self {
        Self::with_params(Params::MIN_M_COST, 1, 1)
    }

    fn with_params(m_cost_kib: u32, t_cost: u32, p_cost: u32) -> Self {
        let params = Params::new(m_cost_kib, t_cost, p_cost, None).unwrap_or(Params::DEFAULT);
        Self {
            argon2: Argon2::new(Algorithm::Argon2id, Version::V0x13, params),
        }
    }

    /// Hashes `password` with a fresh random salt; returns a PHC string.
    pub fn hash(&self, password: &str) -> Result<String, PasswordError> {
        self.argon2
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
            .map_err(|error| PasswordError::Hash(error.to_string()))
    }

    /// Verifies `password` against a PHC string produced by [`Self::hash`].
    /// The cost parameters embedded in the hash are used.
    pub fn verify(&self, password: &str, phc: &str) -> Result<bool, PasswordError> {
        match self.argon2.verify_password(password.as_bytes(), phc) {
            Ok(()) => Ok(true),
            Err(argon2::password_hash::Error::PasswordInvalid) => Ok(false),
            Err(_) => Err(PasswordError::MalformedHash),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let hasher = PasswordHasher::insecure_fast();
        let hash = hasher.hash("correct horse battery staple").unwrap();
        assert!(hash.starts_with("$argon2id$v=19$"), "{hash}");
        assert!(
            hasher
                .verify("correct horse battery staple", &hash)
                .unwrap()
        );
        assert!(!hasher.verify("wrong", &hash).unwrap());
    }

    #[test]
    fn salts_differ() {
        let hasher = PasswordHasher::insecure_fast();
        assert_ne!(hasher.hash("same").unwrap(), hasher.hash("same").unwrap());
    }

    #[test]
    fn production_parameters_are_encoded() {
        let hash = PasswordHasher::production().hash("pw").unwrap();
        assert!(hash.contains("m=65536,t=3,p=1"), "{hash}");
    }

    #[test]
    fn malformed_hash_is_an_error() {
        let hasher = PasswordHasher::insecure_fast();
        assert!(matches!(
            hasher.verify("pw", "not a phc string"),
            Err(PasswordError::MalformedHash)
        ));
    }
}
