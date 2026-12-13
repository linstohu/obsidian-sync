//! Administrator rules. See `docs/03-security.md` §5.1.

/// Minimum password length, in characters.
pub const MIN_PASSWORD_CHARS: usize = 12;
/// Minimum zxcvbn score (0–4).
pub const MIN_PASSWORD_SCORE: u8 = 3;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdminRuleError {
    #[error(
        "administrator username must be 2–32 characters of a-z, 0-9, '.', '_' or '-', \
         starting with a letter or digit"
    )]
    InvalidUsername,
    #[error("password must be at least {MIN_PASSWORD_CHARS} characters long")]
    PasswordTooShort,
    #[error("password is too weak{}", .0.as_deref().map(|hint| format!(": {hint}")).unwrap_or_default())]
    PasswordTooWeak(Option<String>),
}

/// Validates an administrator username: `^[a-z0-9][a-z0-9._-]{1,31}$`.
pub fn validate_username(username: &str) -> Result<(), AdminRuleError> {
    let bytes = username.as_bytes();
    let valid = (2..=32).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        });
    if valid {
        Ok(())
    } else {
        Err(AdminRuleError::InvalidUsername)
    }
}

/// Enforces the administrator password policy: minimum length and a zxcvbn
/// score of at least [`MIN_PASSWORD_SCORE`], penalising use of the username.
pub fn check_password_strength(password: &str, username: &str) -> Result<(), AdminRuleError> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(AdminRuleError::PasswordTooShort);
    }
    let estimate = zxcvbn::zxcvbn(password, &[username, "obsync", "obsidian", "admin"]);
    if u8::from(estimate.score()) >= MIN_PASSWORD_SCORE {
        return Ok(());
    }
    let hint = estimate.feedback().and_then(|feedback| {
        feedback
            .warning()
            .map(|warning| warning.to_string())
            .or_else(|| feedback.suggestions().first().map(ToString::to_string))
    });
    Err(AdminRuleError::PasswordTooWeak(hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames() {
        for ok in ["admin", "ops-1", "a.b_c", "x1"] {
            assert_eq!(validate_username(ok), Ok(()), "{ok}");
        }
        for bad in [
            "",
            "a",
            "Admin",
            "-admin",
            "admin!",
            "a".repeat(33).as_str(),
            "管理员",
        ] {
            assert_eq!(
                validate_username(bad),
                Err(AdminRuleError::InvalidUsername),
                "{bad}"
            );
        }
    }

    #[test]
    fn short_passwords_are_rejected() {
        assert_eq!(
            check_password_strength("Tr0ub4dor&3", "admin"),
            Err(AdminRuleError::PasswordTooShort)
        );
    }

    #[test]
    fn weak_long_passwords_are_rejected() {
        for weak in ["passwordpassword", "admin123456789", "qwertyuiopasdf"] {
            assert!(
                matches!(
                    check_password_strength(weak, "admin"),
                    Err(AdminRuleError::PasswordTooWeak(_))
                ),
                "{weak}"
            );
        }
    }

    #[test]
    fn password_based_on_username_is_rejected() {
        assert!(check_password_strength("alice-the-admin-1", "alice-the-admin").is_err());
    }

    #[test]
    fn strong_passwords_pass() {
        assert_eq!(
            check_password_strength("violet-harbor-quantum-7x", "admin"),
            Ok(())
        );
        let generated = crate::crypto::random::human_password().unwrap();
        assert_eq!(check_password_strength(&generated, "admin"), Ok(()));
    }
}
