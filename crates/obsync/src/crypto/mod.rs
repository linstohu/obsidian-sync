//! Cryptographic primitives: SHA-256 digests with constant-time comparison,
//! Argon2id password hashing, XChaCha20-Poly1305 secret encryption and
//! CSPRNG-backed token generation. See `docs/03-security.md`.

mod master_key;

pub use master_key::{MasterKey, MasterKeyError};
