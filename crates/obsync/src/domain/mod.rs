//! Business rules and state machines for users, vaults, devices and
//! administrators. Must not depend on HTTP or perform I/O.

pub mod admin;
pub mod backup;
pub mod device;
pub mod time;
pub mod user;
pub mod vault;

/// A violated business rule, phrased for the person who caused it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{field}: {message}")]
pub struct RuleError {
    pub field: &'static str,
    pub message: String,
}

impl RuleError {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

/// `active` / `disabled`, shared by users and devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Active,
    Disabled,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

/// Validates a free-text name shown to people: 1–100 characters after
/// trimming, no control characters. Returns the trimmed name.
pub fn display_text(field: &'static str, value: &str) -> Result<String, RuleError> {
    let trimmed = value.trim();
    let length = trimmed.chars().count();
    if length == 0 {
        return Err(RuleError::new(field, "must not be empty"));
    }
    if length > 100 {
        return Err(RuleError::new(field, "must be at most 100 characters"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(RuleError::new(field, "must not contain control characters"));
    }
    Ok(trimmed.to_owned())
}

/// Validates a free-text note: at most 1000 characters after trimming; line
/// breaks and tabs allowed, other control characters not. An empty note is
/// no note.
pub fn note_text(value: &str) -> Result<Option<String>, RuleError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > 1000 {
        return Err(RuleError::new("note", "must be at most 1000 characters"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(RuleError::new(
            "note",
            "must not contain control characters",
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

/// Checks `value` against `^[a-z0-9][a-z0-9<extra>]{min-1,max-1}$`.
pub(crate) fn is_identifier(value: &str, min: usize, max: usize, extra: &[u8]) -> bool {
    let bytes = value.as_bytes();
    (min..=max).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || extra.contains(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_text_trims_and_validates() {
        assert_eq!(display_text("name", "  Notes  ").unwrap(), "Notes");
        assert_eq!(display_text("name", "工作笔记").unwrap(), "工作笔记");
        assert!(display_text("name", "   ").is_err());
        assert!(display_text("name", "a\u{7}b").is_err());
        assert!(display_text("name", &"x".repeat(101)).is_err());
    }

    #[test]
    fn notes() {
        assert_eq!(note_text("  ").unwrap(), None);
        assert_eq!(note_text(" a\nb ").unwrap().as_deref(), Some("a\nb"));
        assert!(note_text("a\u{7}b").is_err());
        assert!(note_text(&"x".repeat(1001)).is_err());
    }

    #[test]
    fn identifiers() {
        assert!(is_identifier("ab", 2, 32, b"-"));
        assert!(!is_identifier("a", 2, 32, b"-"));
        assert!(!is_identifier("-ab", 2, 32, b"-"));
        assert!(!is_identifier("a.b", 2, 32, b"-"));
        assert!(!is_identifier("", 2, 32, b"-"));
    }
}
