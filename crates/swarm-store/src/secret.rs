//! The secret-storage seam for API keys and other credentials.
//!
//! Secrets live only in the OS keystore on desktop. This crate deliberately
//! provides no Android implementation and no plaintext fallback; T7.1 adds the
//! Android Keystore-backed implementation behind this same trait.

use std::fmt;
use std::str::FromStr;

use async_trait::async_trait;
use swarm_domain::Secret;

use crate::error::{SecretError, SecretKeyError};

/// Inclusive maximum length of a secret key in characters.
pub const MAX_SECRET_KEY_CHARS: usize = 128;

/// Inclusive maximum size of a secret value in bytes.
///
/// Kept below Windows Credential Manager's 2,560-byte credential blob limit so
/// every supported desktop backend accepts the same values.
pub const MAX_SECRET_BYTES: usize = 2_048;

/// Validated identifier for one secret in a [`SecretStore`].
///
/// Keys are lower-case ASCII tokens such as `prowlarr.api_key`. The key is not
/// itself secret; values are always wrapped in [`Secret`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SecretKey(String);

impl SecretKey {
    /// Validates and creates a secret key.
    ///
    /// Keys are non-empty, at most [`MAX_SECRET_KEY_CHARS`] characters, use
    /// only lowercase ASCII letters, digits, `.`, `_`, and `-`, and start and
    /// end with a letter or digit.
    pub fn new(value: impl AsRef<str>) -> Result<Self, SecretKeyError> {
        let text = value.as_ref();
        if text.is_empty() {
            return Err(SecretKeyError::Empty);
        }
        if text.chars().count() > MAX_SECRET_KEY_CHARS {
            return Err(SecretKeyError::TooLong {
                max: MAX_SECRET_KEY_CHARS,
            });
        }
        if !text.chars().all(|ch| {
            ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-')
        }) {
            return Err(SecretKeyError::InvalidCharacter);
        }
        let starts_alphanumeric = text
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
        let ends_alphanumeric = text
            .chars()
            .next_back()
            .is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
        if !starts_alphanumeric || !ends_alphanumeric {
            return Err(SecretKeyError::InvalidEdges);
        }
        Ok(Self(text.to_owned()))
    }

    /// Borrows the key text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SecretKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for SecretKey {
    type Err = SecretKeyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        Self::new(input)
    }
}

/// Validates a secret value before it is sent to a [`SecretStore`].
///
/// Values must be non-empty, at most [`MAX_SECRET_BYTES`] UTF-8 bytes, and free
/// of NUL bytes. Errors never include the value.
pub fn validate_secret_value(value: &Secret<String>) -> Result<(), SecretError> {
    let raw = value.expose_secret();
    if raw.is_empty() {
        return Err(SecretError::InvalidValue { rule: "empty" });
    }
    if raw.len() > MAX_SECRET_BYTES {
        return Err(SecretError::InvalidValue { rule: "too_long" });
    }
    if raw.contains('\0') {
        return Err(SecretError::InvalidValue { rule: "nul" });
    }
    Ok(())
}

/// Storage seam for API keys and other credentials.
///
/// Production implementations store values in the operating system's secure
/// keystore (Keychain on macOS, Credential Manager on Windows, Secret Service
/// on Linux). Implementations must:
///
/// - validate values with [`validate_secret_value`] before storing them;
/// - never log, include in errors, or persist secrets in SQLite or plain
///   files;
/// - treat a missing entry as `Ok(None)` on [`SecretStore::load`] and as a
///   no-op on [`SecretStore::delete`];
/// - perform blocking keychain calls off the async runtime.
#[async_trait]
pub trait SecretStore: Send + Sync {
    /// Creates or replaces the secret stored under `key`.
    async fn store(&self, key: &SecretKey, value: &Secret<String>) -> Result<(), SecretError>;

    /// Loads the secret stored under `key`, or `Ok(None)` when absent.
    async fn load(&self, key: &SecretKey) -> Result<Option<Secret<String>>, SecretError>;

    /// Deletes the secret stored under `key`; absent entries succeed.
    async fn delete(&self, key: &SecretKey) -> Result<(), SecretError>;
}

#[cfg(test)]
mod tests {
    use swarm_domain::Secret;

    use super::{MAX_SECRET_BYTES, MAX_SECRET_KEY_CHARS, SecretKey, validate_secret_value};
    use crate::error::SecretKeyError;

    #[test]
    fn keys_are_validated_and_print_without_secret_material() {
        let key = SecretKey::new("prowlarr.api_key").expect("valid key");
        assert_eq!(key.as_str(), "prowlarr.api_key");
        assert_eq!(key.to_string(), "prowlarr.api_key");

        assert_eq!(SecretKey::new(""), Err(SecretKeyError::Empty));
        assert_eq!(
            SecretKey::new("Upper"),
            Err(SecretKeyError::InvalidCharacter)
        );
        assert_eq!(
            SecretKey::new("has space"),
            Err(SecretKeyError::InvalidCharacter)
        );
        assert_eq!(
            SecretKey::new(".leading"),
            Err(SecretKeyError::InvalidEdges)
        );
        assert_eq!(
            SecretKey::new("trailing."),
            Err(SecretKeyError::InvalidEdges)
        );
        assert_eq!(
            SecretKey::new("a".repeat(MAX_SECRET_KEY_CHARS + 1)),
            Err(SecretKeyError::TooLong {
                max: MAX_SECRET_KEY_CHARS
            })
        );
        assert!(SecretKey::new("a".repeat(MAX_SECRET_KEY_CHARS)).is_ok());
        assert!(SecretKey::new("a.b-c_1").is_ok());
    }

    #[test]
    fn values_are_bounded_without_reflecting_their_contents() {
        assert!(validate_secret_value(&Secret::new("api-key-value".to_owned())).is_ok());
        assert!(validate_secret_value(&Secret::new(String::new())).is_err());
        let oversized = "CANARY-SECRET-MARKER".repeat(MAX_SECRET_BYTES / 10);
        let error = validate_secret_value(&Secret::new(oversized)).expect_err("too long");
        assert!(!format!("{error} {error:?}").contains("CANARY-SECRET-MARKER"));
        let nul =
            validate_secret_value(&Secret::new("CANARY\0MARKER".to_owned())).expect_err("nul");
        assert!(!format!("{nul} {nul:?}").contains("CANARY"));
    }
}
