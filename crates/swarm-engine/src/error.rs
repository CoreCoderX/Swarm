//! Typed adapter errors and their mapping to the stable IPC envelope.
//!
//! Engine errors carry only stable operation and rule tokens. Raw librqbit,
//! `reqwest`, or operating-system error text is never stored in an error or
//! logged, so it cannot cross the IPC boundary or leak user data.

use swarm_domain::{
    AppError, CODE_ENGINE, CODE_INVALID_MAGNET, CODE_INVALID_REQUEST, CODE_INVALID_VALUE,
    CODE_TORRENT_EXISTS, CODE_TORRENT_NOT_FOUND, CODE_UNSAFE_PATH, InfoHash, MESSAGE_ENGINE,
    MESSAGE_INVALID_MAGNET, MESSAGE_INVALID_REQUEST, MESSAGE_INVALID_VALUE, MESSAGE_TORRENT_EXISTS,
    MESSAGE_TORRENT_NOT_FOUND, MESSAGE_UNSAFE_PATH,
};

/// The engine operation that failed.
///
/// Operations are short machine tokens used in logs and error details; they
/// never contain torrent names, URLs, file paths, or peer data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EngineOperation {
    /// Starting the engine session.
    Start,
    /// Adding a torrent from raw torrent-file bytes.
    AddTorrent,
    /// Adding a torrent from a magnet link.
    AddMagnet,
    /// Adding a torrent from an HTTP(S) URL.
    AddUrl,
    /// Previews a torrent source without adding it.
    Preview,
    /// Pausing a torrent.
    Pause,
    /// Resuming a torrent.
    Resume,
    /// Removing a torrent.
    Remove,
    /// Updating the selected files of a torrent.
    SetFileSelection,
    /// Updating the per-file priority tiers of a torrent.
    SetFilePriorities,
    /// Re-checking a torrent's files on disk.
    ForceRecheck,
    /// Opening a byte stream for one file.
    OpenStream,
    /// Updating the session's transfer rate limits.
    SetRateLimits,
    /// Listing torrents.
    List,
    /// Reading a torrent summary.
    Summary,
    /// Reading torrent statistics.
    Stats,
    /// Reading peer statistics.
    Peers,
    /// Reading web-seed statistics.
    WebSeeds,
    /// Reading tracker URLs.
    Trackers,
    /// Replacing a torrent's tracker list.
    SetTrackers,
    /// Reading a torrent's piece have-map.
    PieceMap,
    /// Replacing a torrent's per-torrent rate limits.
    SetTorrentRateLimits,
    /// Creating a `.torrent` file.
    CreateTorrent,
    /// Stopping the engine session.
    Shutdown,
    /// Subscribing to engine events.
    Subscribe,
}

impl EngineOperation {
    /// Returns the stable `snake_case` token for this operation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::AddTorrent => "add_torrent",
            Self::AddMagnet => "add_magnet",
            Self::AddUrl => "add_url",
            Self::Preview => "preview",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Remove => "remove",
            Self::SetFileSelection => "set_file_selection",
            Self::SetFilePriorities => "set_file_priorities",
            Self::ForceRecheck => "force_recheck",
            Self::OpenStream => "open_stream",
            Self::SetRateLimits => "set_rate_limits",
            Self::List => "list",
            Self::Summary => "summary",
            Self::Stats => "stats",
            Self::Peers => "peers",
            Self::WebSeeds => "web_seeds",
            Self::Trackers => "trackers",
            Self::SetTrackers => "set_trackers",
            Self::PieceMap => "piece_map",
            Self::SetTorrentRateLimits => "set_torrent_rate_limits",
            Self::CreateTorrent => "create_torrent",
            Self::Shutdown => "shutdown",
            Self::Subscribe => "subscribe",
        }
    }
}

/// Typed failure returned by every [`crate::TorrentEngine`] operation.
///
/// The variants separate caller input errors from transient runtime failures.
/// None of them holds a third-party error, raw backend text, a URL, a
/// filesystem path, or a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// Engine configuration failed validation.
    #[error("invalid configuration for {field} ({rule})")]
    InvalidConfig {
        /// Configuration field name.
        field: &'static str,
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A torrent URL was rejected before fetching.
    #[error("invalid torrent URL ({rule})")]
    InvalidUrl {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A file selection was empty, duplicated, or out of range.
    #[error("invalid file selection ({rule})")]
    InvalidSelection {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// An explicit output folder was not a usable absolute directory.
    #[error("invalid output folder ({rule})")]
    InvalidOutputFolder {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A caller-supplied tracker URL was rejected.
    #[error("invalid tracker URL ({rule})")]
    InvalidTracker {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A file index argument was not valid for the torrent.
    #[error("invalid file index ({rule})")]
    InvalidFile {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// Torrent metadata was malformed, empty, or otherwise unsupported.
    #[error("invalid torrent metadata ({rule})")]
    InvalidTorrent {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A magnet link could not be parsed or lacked a v1 info hash.
    #[error("invalid magnet link ({rule})")]
    InvalidMagnet {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A torrent-controlled path or name failed the domain safety policy.
    #[error("unsafe torrent path or name ({rule})")]
    UnsafePath {
        /// Stable rule token describing the violation.
        rule: &'static str,
    },
    /// A torrent with this info hash is already managed.
    #[error("torrent already exists: {info_hash}")]
    TorrentExists {
        /// Info hash of the existing torrent.
        info_hash: InfoHash,
    },
    /// No managed torrent has this info hash.
    #[error("torrent not found: {info_hash}")]
    TorrentNotFound {
        /// Info hash that was looked up.
        info_hash: InfoHash,
    },
    /// The operation was cancelled because the engine is shutting down.
    #[error("operation cancelled: {}", .operation.as_str())]
    Cancelled {
        /// Operation that was cancelled.
        operation: EngineOperation,
    },
    /// A backend operation failed for a reason not worth distinguishing.
    #[error("backend failure during {}", .operation.as_str())]
    Backend {
        /// Operation that failed.
        operation: EngineOperation,
    },
    /// An operation exceeded its bounded deadline.
    #[error("operation timed out: {}", .operation.as_str())]
    Timeout {
        /// Operation that timed out.
        operation: EngineOperation,
    },
    /// A filesystem operation failed.
    #[error("filesystem failure during {}", .operation.as_str())]
    Io {
        /// Operation that failed.
        operation: EngineOperation,
    },
    /// Magnet metadata could not be resolved within the bounded timeout.
    #[error("metadata resolution timed out: {info_hash}")]
    MetadataTimeout {
        /// Info hash whose metadata was requested.
        info_hash: InfoHash,
    },
    /// Magnet metadata could not be obtained from peers, trackers, or DHT.
    #[error("metadata unavailable: {info_hash}")]
    MetadataUnavailable {
        /// Info hash whose metadata was requested.
        info_hash: InfoHash,
    },
}

impl EngineError {
    /// Returns the stable machine-readable error code used on the IPC wire.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidConfig { .. }
            | Self::InvalidUrl { .. }
            | Self::InvalidSelection { .. }
            | Self::InvalidOutputFolder { .. }
            | Self::InvalidTracker { .. }
            | Self::InvalidFile { .. } => CODE_INVALID_REQUEST,
            Self::InvalidTorrent { .. } => CODE_INVALID_VALUE,
            Self::InvalidMagnet { .. } => CODE_INVALID_MAGNET,
            Self::UnsafePath { .. } => CODE_UNSAFE_PATH,
            Self::TorrentExists { .. } => CODE_TORRENT_EXISTS,
            Self::TorrentNotFound { .. } => CODE_TORRENT_NOT_FOUND,
            Self::Cancelled { .. }
            | Self::Backend { .. }
            | Self::Timeout { .. }
            | Self::Io { .. }
            | Self::MetadataTimeout { .. }
            | Self::MetadataUnavailable { .. } => CODE_ENGINE,
        }
    }

    /// Returns the i18n key for the user-facing message.
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self {
            Self::InvalidConfig { .. }
            | Self::InvalidUrl { .. }
            | Self::InvalidSelection { .. }
            | Self::InvalidOutputFolder { .. }
            | Self::InvalidTracker { .. }
            | Self::InvalidFile { .. } => MESSAGE_INVALID_REQUEST,
            Self::InvalidTorrent { .. } => MESSAGE_INVALID_VALUE,
            Self::InvalidMagnet { .. } => MESSAGE_INVALID_MAGNET,
            Self::UnsafePath { .. } => MESSAGE_UNSAFE_PATH,
            Self::TorrentExists { .. } => MESSAGE_TORRENT_EXISTS,
            Self::TorrentNotFound { .. } => MESSAGE_TORRENT_NOT_FOUND,
            Self::Cancelled { .. }
            | Self::Backend { .. }
            | Self::Timeout { .. }
            | Self::Io { .. }
            | Self::MetadataTimeout { .. }
            | Self::MetadataUnavailable { .. } => MESSAGE_ENGINE,
        }
    }

    /// Converts this error into the canonical IPC error envelope.
    ///
    /// Details contain only stable field, rule, operation, and info-hash
    /// tokens. Raw backend error text is never included.
    #[must_use]
    pub fn to_app_error(&self) -> AppError {
        match self {
            Self::InvalidConfig { field, rule } => AppError::invalid_request(field, rule),
            Self::InvalidUrl { rule } => AppError::invalid_request("url", rule),
            Self::InvalidSelection { rule } => AppError::invalid_request("file_selection", rule),
            Self::InvalidOutputFolder { rule } => AppError::invalid_request("output_folder", rule),
            Self::InvalidTracker { rule } => AppError::invalid_request("trackers", rule),
            Self::InvalidFile { rule } => AppError::invalid_request("file", rule),
            Self::InvalidTorrent { rule } => {
                AppError::new(CODE_INVALID_VALUE, MESSAGE_INVALID_VALUE)
                    .with_detail("field", "torrent")
                    .with_detail("rule", *rule)
            }
            Self::InvalidMagnet { rule } => {
                AppError::new(CODE_INVALID_MAGNET, MESSAGE_INVALID_MAGNET)
                    .with_detail("rule", *rule)
            }
            Self::UnsafePath { rule } => {
                AppError::new(CODE_UNSAFE_PATH, MESSAGE_UNSAFE_PATH).with_detail("rule", *rule)
            }
            Self::TorrentExists { info_hash } => {
                AppError::new(CODE_TORRENT_EXISTS, MESSAGE_TORRENT_EXISTS)
                    .with_detail("info_hash", info_hash.to_hex())
            }
            Self::TorrentNotFound { info_hash } => {
                AppError::new(CODE_TORRENT_NOT_FOUND, MESSAGE_TORRENT_NOT_FOUND)
                    .with_detail("info_hash", info_hash.to_hex())
            }
            Self::Cancelled { operation } => AppError::new(CODE_ENGINE, MESSAGE_ENGINE)
                .with_detail("operation", operation.as_str())
                .with_detail("rule", "cancelled"),
            Self::Backend { operation } => AppError::new(CODE_ENGINE, MESSAGE_ENGINE)
                .with_detail("operation", operation.as_str())
                .with_detail("rule", "backend"),
            Self::Timeout { operation } => AppError::new(CODE_ENGINE, MESSAGE_ENGINE)
                .with_detail("operation", operation.as_str())
                .with_detail("rule", "timeout"),
            Self::Io { operation } => AppError::new(CODE_ENGINE, MESSAGE_ENGINE)
                .with_detail("operation", operation.as_str())
                .with_detail("rule", "io"),
            Self::MetadataTimeout { info_hash } => AppError::new(CODE_ENGINE, MESSAGE_ENGINE)
                .with_detail("operation", EngineOperation::AddMagnet.as_str())
                .with_detail("rule", "timeout")
                .with_detail("info_hash", info_hash.to_hex()),
            Self::MetadataUnavailable { info_hash } => AppError::new(CODE_ENGINE, MESSAGE_ENGINE)
                .with_detail("operation", EngineOperation::AddMagnet.as_str())
                .with_detail("rule", "metadata_unavailable")
                .with_detail("info_hash", info_hash.to_hex()),
        }
    }
}

#[cfg(test)]
mod tests {
    use swarm_domain::{
        CODE_ENGINE, CODE_INVALID_MAGNET, CODE_INVALID_REQUEST, CODE_INVALID_VALUE,
        CODE_TORRENT_EXISTS, CODE_TORRENT_NOT_FOUND, CODE_UNSAFE_PATH, InfoHash,
    };

    use super::{EngineError, EngineOperation};

    fn hash() -> InfoHash {
        InfoHash::from_bytes([0xAB; 20])
    }

    #[test]
    fn maps_validation_errors_to_the_canonical_request_envelope() {
        let error = EngineError::InvalidConfig {
            field: "download_root",
            rule: "invalid_root",
        };
        assert_eq!(error.code(), CODE_INVALID_REQUEST);
        assert_eq!(
            error.to_app_error(),
            swarm_domain::AppError::invalid_request("download_root", "invalid_root")
        );

        let error = EngineError::InvalidSelection { rule: "empty" };
        assert_eq!(error.code(), CODE_INVALID_REQUEST);
        assert_eq!(
            error
                .to_app_error()
                .details
                .get("field")
                .map(String::as_str),
            Some("file_selection")
        );

        let error = EngineError::InvalidTorrent { rule: "decode" };
        assert_eq!(error.code(), CODE_INVALID_VALUE);
        assert_eq!(
            error.to_app_error().details.get("rule").map(String::as_str),
            Some("decode")
        );

        assert_eq!(
            EngineError::InvalidMagnet { rule: "not_magnet" }.code(),
            CODE_INVALID_MAGNET
        );
        assert_eq!(
            EngineError::UnsafePath {
                rule: "reserved_device_name"
            }
            .code(),
            CODE_UNSAFE_PATH
        );
    }

    #[test]
    fn maps_identity_errors_with_the_info_hash_detail() {
        let exists = EngineError::TorrentExists { info_hash: hash() };
        assert_eq!(exists.code(), CODE_TORRENT_EXISTS);
        let envelope = exists.to_app_error();
        assert_eq!(
            envelope.details.get("info_hash").map(String::as_str),
            Some(hash().to_hex().as_str())
        );

        let missing = EngineError::TorrentNotFound { info_hash: hash() };
        assert_eq!(missing.code(), CODE_TORRENT_NOT_FOUND);
    }

    #[test]
    fn runtime_errors_carry_only_stable_tokens() {
        let cancelled = EngineError::Cancelled {
            operation: EngineOperation::OpenStream,
        };
        assert_eq!(cancelled.code(), CODE_ENGINE);
        let envelope = cancelled.to_app_error();
        assert_eq!(
            envelope.details.get("operation").map(String::as_str),
            Some("open_stream")
        );
        assert_eq!(
            envelope.details.get("rule").map(String::as_str),
            Some("cancelled")
        );

        let metadata = EngineError::MetadataTimeout { info_hash: hash() }.to_app_error();
        assert_eq!(metadata.code, CODE_ENGINE);
        assert_eq!(
            metadata.details.get("rule").map(String::as_str),
            Some("timeout")
        );
        assert_eq!(
            metadata.details.get("info_hash").map(String::as_str),
            Some(hash().to_hex().as_str())
        );
    }
}
