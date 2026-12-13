//! Secret generation from the operating system's CSPRNG.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use zeroize::Zeroizing;

/// Error raised when the operating system RNG is unavailable.
#[derive(Debug, thiserror::Error)]
#[error("the operating system random number generator failed: {0}")]
pub struct RandomError(getrandom::Error);

/// Returns `N` random bytes.
pub fn bytes<const N: usize>() -> Result<Zeroizing<[u8; N]>, RandomError> {
    let mut buffer = Zeroizing::new([0u8; N]);
    getrandom::fill(buffer.as_mut_slice()).map_err(RandomError)?;
    Ok(buffer)
}

/// A machine secret: 32 random bytes, URL-safe Base64 without padding
/// (43 characters).
pub fn machine_secret() -> Result<Zeroizing<String>, RandomError> {
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(*bytes::<32>()?)))
}

/// Unambiguous lowercase alphabet for passwords people may have to type:
/// no `0/o`, `1/l/i`.
const HUMAN_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
const HUMAN_GROUPS: usize = 4;
const HUMAN_GROUP_LEN: usize = 5;

/// A human-typable password such as `k7m2q-x9tfa-3hwze-p4nrb`:
/// 20 characters from a 31-symbol alphabet (~99 bits of entropy).
pub fn human_password() -> Result<Zeroizing<String>, RandomError> {
    // Largest multiple of the alphabet size that fits in a byte; bytes at or
    // above it are rejected so that every symbol is equally likely.
    let limit = (256 / HUMAN_ALPHABET.len() * HUMAN_ALPHABET.len()) as u16;
    let mut password = Zeroizing::new(String::with_capacity(HUMAN_GROUPS * (HUMAN_GROUP_LEN + 1)));
    let mut produced = 0;
    while produced < HUMAN_GROUPS * HUMAN_GROUP_LEN {
        for byte in bytes::<32>()?.iter() {
            if u16::from(*byte) >= limit {
                continue;
            }
            if produced > 0 && produced % HUMAN_GROUP_LEN == 0 {
                password.push('-');
            }
            password.push(char::from(
                HUMAN_ALPHABET[usize::from(*byte) % HUMAN_ALPHABET.len()],
            ));
            produced += 1;
            if produced == HUMAN_GROUPS * HUMAN_GROUP_LEN {
                break;
            }
        }
    }
    Ok(password)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_secrets_are_43_url_safe_chars_and_unique() {
        let a = machine_secret().unwrap();
        let b = machine_secret().unwrap();
        assert_eq!(a.len(), 43);
        assert!(
            a.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
        assert_ne!(*a, *b);
    }

    #[test]
    fn human_passwords_have_the_documented_shape() {
        for _ in 0..50 {
            let password = human_password().unwrap();
            let groups: Vec<&str> = password.split('-').collect();
            assert_eq!(groups.len(), HUMAN_GROUPS);
            for group in groups {
                assert_eq!(group.len(), HUMAN_GROUP_LEN);
                assert!(group.bytes().all(|c| HUMAN_ALPHABET.contains(&c)));
            }
        }
    }
}
