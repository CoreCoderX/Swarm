//! Provider identity, validated release model and provider trait.
//!
//! Everything a provider returns is untrusted input. Releases only reach the
//! core after titles, hashes, sizes, categories and download sources have been
//! validated. The actual download source is opaque to callers: the core keeps
//! validated releases and resolves a download by provider and opaque result id.

use std::fmt;

use async_trait::async_trait;
use bytes::Bytes;
use swarm_domain::{InfoHash, MagnetLink};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::{ProviderError, SearchConfigError};

/// Maximum accepted characters in a user search query before provider rules.
pub const MAX_QUERY_CHARS: usize = 128;

/// Maximum accepted characters in a displayed release title.
pub const MAX_TITLE_CHARS: usize = 512;

/// Maximum accepted characters in a provider/source label.
pub const MAX_SOURCE_LABEL_CHARS: usize = 128;

/// Maximum accepted characters in an opaque result identifier.
pub const MAX_RESULT_ID_CHARS: usize = 128;

/// Maximum accepted release size (1 PiB) used to reject absurd values.
pub const MAX_RELEASE_BYTES: u64 = 1 << 50;

/// Maximum accepted category identifiers per release.
pub const MAX_RELEASE_CATEGORIES: usize = 16;

/// Maximum accepted torrent payload size for download validation.
pub const MAX_TORRENT_BYTES: usize = 5 * 1_024 * 1_024;

/// Maximum accepted provider JSON/XML response size.
pub const MAX_PROVIDER_RESPONSE_BYTES: usize = 2 * 1_024 * 1_024;

/// Identifier of a search provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProviderId {
    /// Built-in keyless Torrents-CSV provider (disabled by default).
    TorrentsCsv,
    /// Built-in keyless Internet Archive provider (enabled by default).
    InternetArchive,
    /// Optional user-run Prowlarr instance.
    Prowlarr,
    /// Optional generic Torznab endpoint.
    Torznab,
}

impl ProviderId {
    /// All providers in stable display order.
    pub const ALL: [Self; 4] = [
        Self::InternetArchive,
        Self::TorrentsCsv,
        Self::Prowlarr,
        Self::Torznab,
    ];

    /// Stable snake-case token used in IPC, logs and settings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TorrentsCsv => "torrents_csv",
            Self::InternetArchive => "internet_archive",
            Self::Prowlarr => "prowlarr",
            Self::Torznab => "torznab",
        }
    }

    /// Parses a stable provider token.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "torrents_csv" => Some(Self::TorrentsCsv),
            "internet_archive" => Some(Self::InternetArchive),
            "prowlarr" => Some(Self::Prowlarr),
            "torznab" => Some(Self::Torznab),
            _ => None,
        }
    }

    /// Human-facing provider name (not localized; UI supplies translations).
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::TorrentsCsv => "Torrents-CSV",
            Self::InternetArchive => "Internet Archive",
            Self::Prowlarr => "Prowlarr",
            Self::Torznab => "Torznab",
        }
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// How a provider handles API keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeyPolicy {
    /// No API key is used.
    None,
    /// API key is optional (generic Torznab).
    Optional,
    /// API key is required before searching or testing (Prowlarr).
    Required,
}

/// Provider capabilities reported to the settings and status surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct ProviderCapabilities {
    /// Stable provider identifier.
    pub id: ProviderId,
    /// Whether the provider is enabled by default.
    pub default_enabled: bool,
    /// Whether the provider needs a user-configured base URL.
    pub configurable_url: bool,
    /// Whether the provider supports a connection test action.
    pub supports_connection_test: bool,
    /// How the provider uses an API key.
    pub api_key: ApiKeyPolicy,
    /// Whether downloads fetch `.torrent` bytes (otherwise a magnet is built).
    pub fetches_torrent_bytes: bool,
}

impl ProviderCapabilities {
    /// Returns the capabilities of a provider id.
    #[must_use]
    pub const fn of(id: ProviderId) -> Self {
        match id {
            ProviderId::TorrentsCsv => Self {
                id,
                default_enabled: false,
                configurable_url: false,
                supports_connection_test: false,
                api_key: ApiKeyPolicy::None,
                fetches_torrent_bytes: false,
            },
            ProviderId::InternetArchive => Self {
                id,
                default_enabled: true,
                configurable_url: false,
                supports_connection_test: false,
                api_key: ApiKeyPolicy::None,
                fetches_torrent_bytes: true,
            },
            ProviderId::Prowlarr => Self {
                id,
                default_enabled: false,
                configurable_url: true,
                supports_connection_test: true,
                api_key: ApiKeyPolicy::Required,
                fetches_torrent_bytes: true,
            },
            ProviderId::Torznab => Self {
                id,
                default_enabled: false,
                configurable_url: true,
                supports_connection_test: true,
                api_key: ApiKeyPolicy::Optional,
                fetches_torrent_bytes: true,
            },
        }
    }
}

/// A search request after global query validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSearchRequest {
    /// Validated query text (trimmed, no control characters, at most 128 chars).
    pub query: String,
    /// Requested result limit (1..=200).
    pub limit: u32,
}

/// A torrent-facing metadata object for a validated release.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ReleaseSource {
    /// A validated magnet URI.
    Magnet(MagnetLink),
    /// A validated HTTP(S) torrent URL (same-origin for configurable providers).
    TorrentUrl(Url),
    /// A Prowlarr proxy download URL with `apikey` already removed.
    ProwlarrProxy(Url),
}

impl fmt::Debug for ReleaseSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Magnet(_) => formatter.write_str("ReleaseSource::Magnet(..)"),
            Self::TorrentUrl(_) => formatter.write_str("ReleaseSource::TorrentUrl(..)"),
            Self::ProwlarrProxy(_) => formatter.write_str("ReleaseSource::ProwlarrProxy(..)"),
        }
    }
}

/// A validated release returned by a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRelease {
    /// Provider that produced the release.
    pub provider: ProviderId,
    /// Opaque provider-scoped identifier used to request a download.
    pub result_id: String,
    /// Sanitized text title (control characters removed, at most 512 chars).
    pub title: String,
    /// Validated v1 info hash when the provider supplied one.
    pub info_hash: Option<InfoHash>,
    /// Validated size in bytes.
    pub size_bytes: Option<u64>,
    /// Optional non-negative seeder count.
    pub seeders: Option<u32>,
    /// Optional non-negative leecher count.
    pub leechers: Option<u32>,
    /// Validated category identifiers (bounded, unique, positive).
    pub category_ids: Vec<i32>,
    /// Sanitized source/indexer label when available.
    pub source_label: Option<String>,
    /// Publication time as Unix seconds when parseable.
    pub published_unix_secs: Option<i64>,
    /// Opaque validated download source; never crosses IPC.
    pub(crate) source: ReleaseSource,
}

#[cfg(any(test, feature = "testing"))]
impl SearchRelease {
    /// Creates a magnet-backed release for unit tests and loopback harnesses.
    ///
    /// Only available with the non-default `testing` feature or in crate unit
    /// tests. Callers may freely adjust the public metadata fields afterwards.
    pub fn test_magnet(
        provider: ProviderId,
        result_id: impl Into<String>,
        title: impl Into<String>,
        info_hash: InfoHash,
    ) -> Result<Self, swarm_domain::MagnetError> {
        let magnet = MagnetLink::parse(&format!("magnet:?xt=urn:btih:{}", info_hash.to_hex()))?;
        Ok(Self {
            provider,
            result_id: result_id.into(),
            title: title.into(),
            info_hash: Some(info_hash),
            size_bytes: None,
            seeders: None,
            leechers: None,
            category_ids: Vec::new(),
            source_label: None,
            published_unix_secs: None,
            source: ReleaseSource::Magnet(magnet),
        })
    }
}

impl SearchRelease {
    /// Returns whether this release resolves to a validated magnet.
    #[must_use]
    pub fn is_magnet(&self) -> bool {
        matches!(self.source, ReleaseSource::Magnet(_))
    }

    /// Returns the validated magnet link when this release downloads directly
    /// as a magnet, without contacting the provider.
    #[must_use]
    pub fn magnet_link(&self) -> Option<&MagnetLink> {
        match &self.source {
            ReleaseSource::Magnet(link) => Some(link),
            _ => None,
        }
    }

    /// Returns whether this release fetches torrent bytes on download.
    #[must_use]
    pub fn fetches_torrent_bytes(&self) -> bool {
        !self.is_magnet()
    }
}

/// A torrent payload validated by the search transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedTorrent {
    /// Raw `.torrent` bytes.
    pub bytes: Bytes,
    /// SHA-1 of the v1 `info` dictionary.
    pub info_hash: InfoHash,
}

/// A resolved download ready for the engine add path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchDownload {
    /// A validated magnet link.
    Magnet(MagnetLink),
    /// A validated `.torrent` payload with its computed info hash.
    Torrent(ValidatedTorrent),
}

/// An indexer reported as degraded for a partial provider result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DegradedIndexer {
    /// Provider-side indexer identifier.
    pub indexer_id: i64,
    /// Sanitized indexer name when available.
    pub name: Option<String>,
    /// Remaining backoff in seconds when known.
    pub retry_after_secs: Option<u64>,
}

/// Outcome of one provider search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderSearchResult {
    /// Validated releases in provider order.
    pub releases: Vec<SearchRelease>,
    /// Indexers that failed or are blocked while other indexers returned results.
    pub degraded: Vec<DegradedIndexer>,
}

/// Result of a provider connection test.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectionInfo {
    /// Reported application name, sanitized.
    pub app_name: Option<String>,
    /// Reported version, sanitized.
    pub version: Option<String>,
    /// Reported instance name, sanitized.
    pub instance_name: Option<String>,
}

/// The search provider seam.
#[async_trait]
pub trait SearchProvider: Send + Sync {
    /// Stable provider identity.
    fn id(&self) -> ProviderId;

    /// Static capabilities.
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::of(self.id())
    }

    /// Searches this provider. Cancellation aborts in-flight requests.
    async fn search(
        &self,
        request: ProviderSearchRequest,
        cancel: &CancellationToken,
    ) -> Result<ProviderSearchResult, ProviderError>;

    /// Resolves the download for a release previously returned by this
    /// provider. Only results stored by the core are ever passed here.
    async fn download(
        &self,
        release: &SearchRelease,
        cancel: &CancellationToken,
    ) -> Result<SearchDownload, ProviderError>;
}

/// A validated API key. Its `Debug` and `Display` implementations never show
/// the secret value.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// Validates and wraps an API key.
    ///
    /// Keys must be non-empty, at most 1,024 bytes, free of control
    /// characters and not start or end with whitespace.
    pub fn new(raw: impl AsRef<str>) -> Result<Self, SearchConfigError> {
        let value = raw.as_ref();
        if value.is_empty() {
            return Err(SearchConfigError {
                field: "api_key",
                rule: "empty",
            });
        }
        if value.len() > 1_024 {
            return Err(SearchConfigError {
                field: "api_key",
                rule: "too_long",
            });
        }
        if value.chars().any(char::is_control) || value.trim() != value {
            return Err(SearchConfigError {
                field: "api_key",
                rule: "invalid_character",
            });
        }
        Ok(Self(value.to_owned()))
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ApiKey(<redacted>)")
    }
}
