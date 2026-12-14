//! Devices: one LiveSync configuration bound to one vault.
//! See `docs/03-security.md` §4.1 and `docs/04-sync-plane.md` §4.

use super::RuleError;

/// What a device may do on its vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadWrite,
    ReadOnly,
}

impl Access {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadWrite => "read_write",
            Self::ReadOnly => "read_only",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "read_write" => Some(Self::ReadWrite),
            "read_only" => Some(Self::ReadOnly),
            _ => None,
        }
    }

    pub fn can_write(self) -> bool {
        self == Self::ReadWrite
    }
}

/// Device platform, used only for display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Iphone,
    Ipad,
    Android,
    Mac,
    Windows,
    Linux,
    Other,
}

impl Platform {
    pub const ALL: [Self; 7] = [
        Self::Iphone,
        Self::Ipad,
        Self::Android,
        Self::Mac,
        Self::Windows,
        Self::Linux,
        Self::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Iphone => "iphone",
            Self::Ipad => "ipad",
            Self::Android => "android",
            Self::Mac => "mac",
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == value)
    }
}

const LOGIN_MIN: usize = 3;
const LOGIN_MAX: usize = 64;

/// Validates a device login: `^[a-z0-9][a-z0-9._-]{2,63}$` (never contains
/// `:`, which would break HTTP Basic).
pub fn validate_login(login: &str) -> Result<(), RuleError> {
    if super::is_identifier(login, LOGIN_MIN, LOGIN_MAX, b"._-") {
        Ok(())
    } else {
        Err(RuleError::new(
            "login",
            "must be 3–64 characters of a-z, 0-9, '.', '_' or '-', starting with a letter or digit",
        ))
    }
}

/// Suggests a login `<user>-<device slug>`, e.g. `alice-my-iphone`.
/// Non-ASCII device names fall back to `<user>-device`.
pub fn suggest_login(user_name: &str, device_name: &str) -> String {
    // "Alice's iPhone" → "alice iphone": drop possessives before slugging.
    let name = device_name
        .to_lowercase()
        .replace("'s ", " ")
        .replace("\u{2019}s ", " ");
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    // Avoid "alice-alice-iphone" when the device name repeats the user.
    let slug = slug
        .strip_prefix(user_name)
        .and_then(|rest| rest.strip_prefix('-'))
        .unwrap_or(if slug == user_name { "" } else { slug });
    let slug = if slug.is_empty() { "device" } else { slug };

    let mut login = format!("{user_name}-{slug}");
    // Leave room for a numeric suffix added on collision.
    login.truncate(LOGIN_MAX - 4);
    login.trim_end_matches('-').to_owned()
}

/// The `n`-th alternative for a taken login: `base-2`, `base-3`, ...
pub fn login_candidate(base: &str, n: u32) -> String {
    if n <= 1 {
        base.to_owned()
    } else {
        format!("{base}-{n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins() {
        assert!(validate_login("alice-iphone").is_ok());
        assert!(validate_login("a.b_c").is_ok());
        assert!(validate_login("ab").is_err());
        assert!(validate_login("alice:iphone").is_err());
        assert!(validate_login("Alice").is_err());
    }

    #[test]
    fn suggested_logins() {
        assert_eq!(suggest_login("alice", "My iPhone 15"), "alice-my-iphone-15");
        assert_eq!(
            suggest_login("alice", "  --Work  Mac--  "),
            "alice-work-mac"
        );
        assert_eq!(suggest_login("alice", "我的手机"), "alice-device");
        assert_eq!(
            suggest_login("alice", "Alice's iPhone 15"),
            "alice-iphone-15"
        );
        assert_eq!(suggest_login("alice", "Alice\u{2019}s Mac"), "alice-mac");
        assert_eq!(suggest_login("alice", "Alice"), "alice-device");
        assert_eq!(suggest_login("alice", "Alicebook"), "alice-alicebook");
        let long = suggest_login("alice", &"x".repeat(100));
        assert!(long.len() <= LOGIN_MAX - 4);
        assert!(validate_login(&long).is_ok());
        assert!(validate_login(&login_candidate(&long, 99)).is_ok());
        assert_eq!(login_candidate("alice-mac", 1), "alice-mac");
        assert_eq!(login_candidate("alice-mac", 3), "alice-mac-3");
    }

    #[test]
    fn enums_round_trip() {
        for platform in Platform::ALL {
            assert_eq!(Platform::parse(platform.as_str()), Some(platform));
        }
        assert_eq!(Access::parse("read_only"), Some(Access::ReadOnly));
        assert!(!Access::ReadOnly.can_write());
    }
}
