//! The master key encrypts secrets the gateway must be able to recover in
//! clear text (storage-account passwords). See `docs/03-security.md` §7.
//!
//! File format: the standard Base64 encoding of 32 random bytes, optionally
//! followed by whitespace — e.g. the output of `openssl rand -base64 32`.
//!
//! Sealed format: `nonce (24 bytes) || XChaCha20-Poly1305 ciphertext+tag`.
//! Every seal binds the ciphertext to a caller-chosen associated-data string
//! (for example `storage_account:<id>`), so a ciphertext copied into another
//! row or used for another purpose fails to open.

use std::{fmt, path::Path};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    KeyInit as _, XChaCha20Poly1305, XNonce,
    aead::{Aead as _, Generate as _, Payload},
};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
/// Bytes of the key's SHA-256 shown as its fingerprint.
const FINGERPRINT_LEN: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum MasterKeyError {
    #[error("failed to read master key file {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("master key file {path} must contain the Base64 encoding of exactly 32 bytes")]
    Format { path: String },
    #[error("sealed secret is malformed or was not produced by this master key")]
    Open,
    #[error("failed to encrypt secret")]
    Seal,
}

/// The 256-bit master key. Key material is zeroised on drop and never
/// printed by `Debug`.
pub struct MasterKey {
    cipher: XChaCha20Poly1305,
    fingerprint: [u8; FINGERPRINT_LEN],
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey(..)")
    }
}

impl MasterKey {
    /// Loads the key from `path` (see the module docs for the format).
    pub fn load(path: &Path) -> Result<Self, MasterKeyError> {
        let display = path.display().to_string();
        let contents = Zeroizing::new(std::fs::read_to_string(path).map_err(|source| {
            MasterKeyError::Read {
                path: display.clone(),
                source,
            }
        })?);
        Self::from_base64(contents.trim()).ok_or(MasterKeyError::Format { path: display })
    }

    /// Parses the Base64 text form. Returns `None` unless it decodes to
    /// exactly 32 bytes.
    pub fn from_base64(text: &str) -> Option<Self> {
        let bytes = Zeroizing::new(STANDARD.decode(text).ok()?);
        Self::from_bytes(&bytes)
    }

    /// Builds a key from raw bytes. Returns `None` unless `bytes` is 32 bytes.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != KEY_LEN {
            return None;
        }
        let cipher = XChaCha20Poly1305::new_from_slice(bytes).ok()?;
        Some(Self {
            cipher,
            fingerprint: fingerprint_of(bytes),
        })
    }

    /// Generates a fresh random key and returns it with its Base64 text form.
    pub fn generate() -> (Self, Zeroizing<String>) {
        let bytes = Zeroizing::new(<[u8; KEY_LEN]>::generate());
        let text = Zeroizing::new(STANDARD.encode(*bytes));
        let key = Self {
            cipher: XChaCha20Poly1305::new(&(*bytes).into()),
            fingerprint: fingerprint_of(&*bytes),
        };
        (key, text)
    }

    /// Identifies the key without revealing it: `sha256:` followed by the
    /// first 8 bytes of the key's SHA-256 in hex. Lets an operator tell
    /// which saved key belongs to a backup.
    pub fn fingerprint(&self) -> String {
        let hex: String = self
            .fingerprint
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("sha256:{hex}")
    }

    /// Encrypts `plaintext`, binding it to `aad`.
    pub fn seal(&self, plaintext: &[u8], aad: &str) -> Result<Vec<u8>, MasterKeyError> {
        let nonce = XNonce::generate();
        let ciphertext = self
            .cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| MasterKeyError::Seal)?;
        let mut sealed = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        sealed.extend_from_slice(nonce.as_slice());
        sealed.extend_from_slice(&ciphertext);
        Ok(sealed)
    }

    /// Decrypts a value produced by [`MasterKey::seal`] with the same `aad`.
    pub fn open(&self, sealed: &[u8], aad: &str) -> Result<Zeroizing<Vec<u8>>, MasterKeyError> {
        if sealed.len() < NONCE_LEN {
            return Err(MasterKeyError::Open);
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
        let nonce = XNonce::try_from(nonce).map_err(|_| MasterKeyError::Open)?;
        self.cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: ciphertext,
                    aad: aad.as_bytes(),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| MasterKeyError::Open)
    }
}

fn fingerprint_of(bytes: &[u8]) -> [u8; FINGERPRINT_LEN] {
    let digest = Sha256::digest(bytes);
    let mut fingerprint = [0; FINGERPRINT_LEN];
    fingerprint.copy_from_slice(&digest[..FINGERPRINT_LEN]);
    fingerprint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_is_stable_and_distinct() {
        let (key, text) = MasterKey::generate();
        let again = MasterKey::from_base64(&text).unwrap();
        assert_eq!(key.fingerprint(), again.fingerprint());
        assert!(key.fingerprint().starts_with("sha256:"));
        assert_eq!(key.fingerprint().len(), "sha256:".len() + 16);
        let (other, _) = MasterKey::generate();
        assert_ne!(key.fingerprint(), other.fingerprint());
        // Known value: SHA-256 of 32 zero bytes starts with 66687aadf862bd77.
        let zero = MasterKey::from_bytes(&[0; 32]).unwrap();
        assert_eq!(zero.fingerprint(), "sha256:66687aadf862bd77");
    }

    #[test]
    fn seal_and_open_round_trip() {
        let (key, _) = MasterKey::generate();
        let sealed = key.seal(b"s3cret", "storage_account:1").unwrap();
        assert_eq!(sealed.len(), NONCE_LEN + 6 + 16);
        assert_eq!(
            &**key.open(&sealed, "storage_account:1").unwrap(),
            b"s3cret"
        );
    }

    #[test]
    fn nonces_are_unique() {
        let (key, _) = MasterKey::generate();
        let a = key.seal(b"same", "x").unwrap();
        let b = key.seal(b"same", "x").unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn wrong_aad_fails() {
        let (key, _) = MasterKey::generate();
        let sealed = key.seal(b"s3cret", "storage_account:1").unwrap();
        assert!(key.open(&sealed, "storage_account:2").is_err());
    }

    #[test]
    fn wrong_key_fails() {
        let (a, _) = MasterKey::generate();
        let (b, _) = MasterKey::generate();
        let sealed = a.seal(b"s3cret", "x").unwrap();
        assert!(b.open(&sealed, "x").is_err());
    }

    #[test]
    fn tampering_fails() {
        let (key, _) = MasterKey::generate();
        let mut sealed = key.seal(b"s3cret", "x").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert!(key.open(&sealed, "x").is_err());
        assert!(key.open(&sealed[..10], "x").is_err());
    }

    #[test]
    fn text_form_round_trips() {
        let (key, text) = MasterKey::generate();
        let sealed = key.seal(b"v", "x").unwrap();
        let reloaded = MasterKey::from_base64(&text).unwrap();
        assert_eq!(&**reloaded.open(&sealed, "x").unwrap(), b"v");
    }

    #[test]
    fn rejects_wrong_lengths_and_garbage() {
        assert!(MasterKey::from_base64(&STANDARD.encode([0u8; 31])).is_none());
        assert!(MasterKey::from_base64(&STANDARD.encode([0u8; 33])).is_none());
        assert!(MasterKey::from_base64("not base64!").is_none());
    }

    #[test]
    fn load_trims_whitespace_and_reports_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("master_key");
        std::fs::write(&path, format!("{}\n", STANDARD.encode([7u8; 32]))).unwrap();
        assert!(MasterKey::load(&path).is_ok());

        std::fs::write(&path, "short").unwrap();
        assert!(matches!(
            MasterKey::load(&path),
            Err(MasterKeyError::Format { .. })
        ));
        assert!(matches!(
            MasterKey::load(&dir.path().join("missing")),
            Err(MasterKeyError::Read { .. })
        ));
    }

    #[test]
    fn debug_does_not_leak_key_material() {
        let (key, _) = MasterKey::generate();
        assert_eq!(format!("{key:?}"), "MasterKey(..)");
    }
}
