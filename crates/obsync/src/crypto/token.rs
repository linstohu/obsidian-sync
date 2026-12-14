//! Device tokens. See `docs/03-security.md` §4.1.
//!
//! A token is `obs_` followed by 32 random bytes in URL-safe Base64 without
//! padding (47 characters). Only its SHA-256 digest is stored; a slow hash is
//! unnecessary because the token carries 256 bits of entropy, which holds
//! only because tokens are always generated here, never chosen by people.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

use super::random::{self, RandomError};

/// Prefix that lets secret scanners recognise leaked tokens.
pub const TOKEN_PREFIX: &str = "obs_";

/// A SHA-256 digest of a device token.
pub type TokenDigest = [u8; 32];

/// Generates a new device token.
pub fn generate_token() -> Result<Zeroizing<String>, RandomError> {
    let bytes = random::bytes::<32>()?;
    Ok(Zeroizing::new(format!(
        "{TOKEN_PREFIX}{}",
        URL_SAFE_NO_PAD.encode(*bytes)
    )))
}

/// SHA-256 of `token`.
pub fn digest(token: &str) -> TokenDigest {
    Sha256::digest(token.as_bytes()).into()
}

/// Compares two digests in constant time.
pub fn digests_match(a: &TokenDigest, b: &TokenDigest) -> bool {
    a.ct_eq(b).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_have_the_documented_shape() {
        let token = generate_token().unwrap();
        assert_eq!(token.len(), 47);
        assert!(token.starts_with(TOKEN_PREFIX));
        assert!(
            token[TOKEN_PREFIX.len()..]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
        assert_ne!(*token, *generate_token().unwrap());
    }

    #[test]
    fn digest_is_sha256() {
        // SHA-256("abc"), FIPS 180-2 test vector.
        assert_eq!(digest("abc")[..4], [0xba, 0x78, 0x16, 0xbf],);
    }

    #[test]
    fn digests_match_only_for_equal_input() {
        let token = generate_token().unwrap();
        assert!(digests_match(&digest(&token), &digest(&token)));
        assert!(!digests_match(&digest(&token), &digest("obs_other")));
    }
}
