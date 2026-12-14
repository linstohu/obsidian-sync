//! Cryptographic primitives: SHA-256 digests with constant-time comparison,
//! Argon2id password hashing, XChaCha20-Poly1305 secret encryption and
//! CSPRNG-backed secret generation. See `docs/03-security.md`.

mod master_key;
mod password;
pub mod random;
pub mod token;

pub use master_key::{MasterKey, MasterKeyError};
pub use password::{PasswordError, PasswordHasher};
