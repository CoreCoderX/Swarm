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
