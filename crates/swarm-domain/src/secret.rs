//! Redacted wrapper for secret material such as API keys and credentials.

use std::fmt;

/// Wraps a secret value so accidental formatting or logging cannot leak it.
///
/// `Debug` and `Display` always print a fixed redaction marker. `Serialize`
/// is deliberately not implemented, which makes storing a `Secret` in plain
/// configuration or database rows a compile error. Access the value only at
/// the boundary that actually needs it (`expose_secret` / `into_inner`).
#[derive(Clone, PartialEq, Eq)]
pub struct Secret<T>(T);

impl<T> Secret<T> {
    /// Wraps a value.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self(value)
    }

    /// Borrows the wrapped secret at the boundary that needs it.
    #[must_use]
    pub const fn expose_secret(&self) -> &T {
        &self.0
    }

    /// Unwraps the secret, consuming the wrapper.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret([REDACTED])")
    }
}

impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

impl<T> From<T> for Secret<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn debug_and_display_never_reveal_the_value() {
        let secret = Secret::new("super-secret-api-key".to_owned());
        let debug = format!("{secret:?}");
        let display = format!("{secret}");
        assert!(!debug.contains("super-secret"));
        assert!(!display.contains("super-secret"));
        assert_eq!(debug, "Secret([REDACTED])");
        assert_eq!(display, "[REDACTED]");
        assert_eq!(secret.expose_secret(), "super-secret-api-key");
        assert_eq!(secret.into_inner(), "super-secret-api-key");
    }
}
