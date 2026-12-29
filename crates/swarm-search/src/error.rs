//! Typed provider errors and configuration validation errors.
//!
//! Errors carry only stable machine tokens. Raw response bodies, provider
//! error descriptions, URLs (which may contain API keys) and transport error
//! text are never stored in an error value or logged.

use std::fmt;

/// Stable IPC codes shared with `swarm-ipc`.
pub const CODE_SEARCH_INVALID_QUERY: &str = "search_invalid_query";
/// Stable IPC code for an unavailable provider or network policy failure.
pub const CODE_SEARCH_UNAVAILABLE: &str = "search_unavailable";
/// Stable IPC code for rate-limited or backing-off providers.
pub const CODE_SEARCH_RATE_LIMITED: &str = "search_rate_limited";
/// Stable IPC code for provider failures without a more specific code.
pub const CODE_SEARCH_PROVIDER_FAILED: &str = "search_provider_failed";
/// Stable IPC code for failed torrent downloads.
pub const CODE_SEARCH_DOWNLOAD_FAILED: &str = "search_download_failed";

/// Category of a provider failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProviderErrorKind {
    /// The query is empty, too long, has control characters, or violates a
    /// provider's query rules.
    InvalidQuery,
    /// The provider could not be reached, timed out, or has no available
    /// indexers.
    Unavailable,
    /// The provider asked the client to slow down or is cooling down.
    RateLimited,
    /// The provider rejected the request or returned an unusable response.
    Failed,
    /// Fetching or validating a torrent download failed.
    DownloadFailed,
}

impl ProviderErrorKind {
    /// Returns the stable IPC code for this error category.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidQuery => CODE_SEARCH_INVALID_QUERY,
            Self::Unavailable => CODE_SEARCH_UNAVAILABLE,
            Self::RateLimited => CODE_SEARCH_RATE_LIMITED,
            Self::Failed => CODE_SEARCH_PROVIDER_FAILED,
            Self::DownloadFailed => CODE_SEARCH_DOWNLOAD_FAILED,
        }
    }
}

/// A typed provider failure without any third-party text, URL or secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderError {
    /// Error category mapped to the stable IPC code.
    pub kind: ProviderErrorKind,
    /// Stable machine-readable reason token (for example `timeout`).
    pub reason: &'static str,
    /// Server-requested retry delay in seconds when known.
    pub retry_after_secs: Option<u64>,
}

impl ProviderError {
    /// Creates a provider error with a stable reason token.
    #[must_use]
    pub const fn new(kind: ProviderErrorKind, reason: &'static str) -> Self {
        Self {
            kind,
            reason,
            retry_after_secs: None,
        }
    }

    /// Creates a provider error with a retry delay in seconds.
    #[must_use]
    pub const fn rate_limited(reason: &'static str, retry_after_secs: Option<u64>) -> Self {
        Self {
            kind: ProviderErrorKind::RateLimited,
            reason,
            retry_after_secs,
        }
    }

    /// Returns the stable IPC code for this error.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.kind.code()
    }

    /// Returns the error with its retry delay replaced.
    #[must_use]
    pub const fn with_retry_after(mut self, retry_after_secs: Option<u64>) -> Self {
        self.retry_after_secs = retry_after_secs;
        self
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ({})", self.kind.code(), self.reason)
    }
}

impl std::error::Error for ProviderError {}

/// Invalid provider configuration (URL, API key or network policy field).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchConfigError {
    /// Stable field name.
    pub field: &'static str,
    /// Stable rule token.
    pub rule: &'static str,
}

impl fmt::Display for SearchConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid {} ({})", self.field, self.rule)
    }
}

impl std::error::Error for SearchConfigError {}
