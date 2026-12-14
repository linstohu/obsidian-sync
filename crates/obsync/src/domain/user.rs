//! Users: the people whose vaults are synced. Users never log in.

use super::RuleError;

/// Validates a user name: `^[a-z0-9][a-z0-9-]{1,31}$`. It prefixes device
/// logins, so it is restricted to characters valid there.
pub fn validate_name(name: &str) -> Result<(), RuleError> {
    if super::is_identifier(name, 2, 32, b"-") {
        Ok(())
    } else {
        Err(RuleError::new(
            "name",
            "must be 2–32 characters of a-z, 0-9 or '-', starting with a letter or digit",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(validate_name("alice").is_ok());
        assert!(validate_name("team-2").is_ok());
        assert!(validate_name("Alice").is_err());
        assert!(validate_name("a.b").is_err());
        assert!(validate_name("x").is_err());
    }
}
