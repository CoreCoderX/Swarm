//! Typed errors returned by `swarm-core` services.
//!
//! Core errors carry only stable operation, field, and rule tokens plus domain
//! identifiers. Backend, storage, and engine errors are wrapped as Swarm-owned
//! enums whose own variants are token-only, so no raw third-party text reaches
//! callers or logs.

use swarm_domain::InfoHash;
use swarm_engine::EngineError;
use swarm_store::StoreError;

/// Error returned by a `swarm-core` operation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CoreError {
    /// A request field or queue item failed validation.
    #[error("invalid {field} ({rule})")]
    InvalidInput {
        /// Stable field name.
        field: &'static str,
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// No managed torrent has this info hash.
    #[error("torrent not found: {info_hash}")]
    TorrentNotFound {
        /// Info hash that was looked up.
        info_hash: InfoHash,
    },
    /// A torrent with this info hash is already managed by the core.
    #[error("torrent already exists: {info_hash}")]
    TorrentExists {
        /// Info hash that already exists.
        info_hash: InfoHash,
    },
    /// The engine adapter rejected an operation.
    #[error("engine failure: {0}")]
    Engine(#[from] EngineError),
    /// The persistence adapter rejected an operation.
    #[error("storage failure: {0}")]
    Store(#[from] StoreError),
    /// A settings section could not be encoded for persistence.
    #[error("failed to encode settings section {section}")]
    Encode {
        /// Stable settings section name.
        section: &'static str,
    },
    /// A search query failed validation.
    #[error("invalid search query ({rule})")]
    SearchInvalidQuery {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A search was cancelled by a newer search, an explicit cancel command,
    /// or core shutdown.
    #[error("search cancelled")]
    SearchCancelled,
    /// A provider connection test or setup check failed with a typed provider
    /// error. `code` is one of the stable search error codes.
    #[error("search provider {provider} failed ({code} / {reason})")]
    SearchProviderFailed {
        /// Provider token (`prowlarr` or `torznab`).
        provider: &'static str,
        /// Stable search error code.
        code: &'static str,
        /// Stable reason token.
        reason: &'static str,
        /// Server-requested retry delay when known.
        retry_after_secs: Option<u64>,
    },
    /// Fetching or validating a search download failed with a typed provider
    /// error. `code` is one of the stable search error codes.
    #[error("search download failed ({code} / {reason})")]
    SearchDownloadFailed {
        /// Stable search error code.
        code: &'static str,
        /// Stable reason token.
        reason: &'static str,
        /// Server-requested retry delay when known.
        retry_after_secs: Option<u64>,
    },
    /// The OS secret store failed, was unavailable, or was not configured.
    #[error("secret store failed during {operation} ({kind})")]
    Secret {
        /// Stable operation token (`load`, `store`, `delete`).
        operation: &'static str,
        /// Stable secret-store failure category.
        kind: &'static str,
    },
    /// No playback session is currently active.
    #[error("no active playback session")]
    PlaybackNotActive,
    /// The loopback stream server failed during `operation` with rule token
    /// `rule`.
    #[error("stream server failed during {operation} ({rule})")]
    Stream {
        /// Stable operation token.
        operation: &'static str,
        /// Stable rule token.
        rule: &'static str,
    },
    /// External-player handoff validation failed with rule token `rule`.
    #[error("external playback handoff rejected ({rule})")]
    External {
        /// Stable rule token.
        rule: &'static str,
    },
    /// A player backend rejected an operation with stable code `code`.
    #[error("player backend failed ({code})")]
    Player {
        /// Stable sanitized error code.
        code: String,
    },
    /// The core is shutting down or has stopped and accepts no new work.
    #[error("core is not accepting commands")]
    Unavailable,
    /// A background task failed or was cancelled.
    #[error("background task failed during {operation}")]
    Task {
        /// Stable operation token.
        operation: &'static str,
    },
}
