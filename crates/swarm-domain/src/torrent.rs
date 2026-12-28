//! Engine-independent torrent lifecycle state.

use std::fmt;

use serde::{Deserialize, Serialize};

/// User-visible lifecycle state of a torrent.
///
/// The engine adapter maps runtime-specific states onto this enum so `core`,
/// `store`, and later IPC layers never depend on engine types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum TorrentState {
    /// Waiting for an active slot in the queue.
    Queued,
    /// Verifying data already on disk or fetching torrent metadata.
    Checking,
    /// Actively downloading pieces.
    Downloading,
    /// Download is complete and pieces are being uploaded.
    Seeding,
    /// Stopped by the user, the queue, or a seeding goal.
    Paused,
    /// The engine reported an error for this torrent.
    Failed,
}

impl TorrentState {
    /// Returns the stable `snake_case` token used on the wire and in storage.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Checking => "checking",
            Self::Downloading => "downloading",
            Self::Seeding => "seeding",
            Self::Paused => "paused",
            Self::Failed => "failed",
        }
    }

    /// Returns `true` when the torrent is making progress without user action.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Checking | Self::Downloading | Self::Seeding)
    }

    /// Returns `true` when the user (or scheduler) has stopped the torrent.
    #[must_use]
    pub const fn is_paused(self) -> bool {
        matches!(self, Self::Paused)
    }
}

impl fmt::Display for TorrentState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::TorrentState;

    #[test]
    fn state_helpers_match_the_lifecycle() {
        assert!(TorrentState::Checking.is_active());
        assert!(TorrentState::Downloading.is_active());
        assert!(TorrentState::Seeding.is_active());
        assert!(!TorrentState::Queued.is_active());
        assert!(!TorrentState::Paused.is_active());
        assert!(!TorrentState::Failed.is_active());
        assert!(TorrentState::Paused.is_paused());
        assert_eq!(TorrentState::Downloading.as_str(), "downloading");
        assert_eq!(TorrentState::Seeding.to_string(), "seeding");
    }

    #[test]
    fn state_serializes_as_snake_case() {
        let json = serde_json::to_string(&TorrentState::Downloading).expect("serialize");
        assert_eq!(json, "\"downloading\"");
        let parsed: TorrentState = serde_json::from_str("\"seeding\"").expect("deserialize");
        assert_eq!(parsed, TorrentState::Seeding);
    }
}
