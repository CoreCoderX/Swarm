//! Engine-independent snapshots and events returned by the adapter.

use std::path::PathBuf;

use swarm_domain::{
    Bytes, FileIndex, InfoHash, Percent, RATIO_MAX_HUNDREDTHS, Rate, Ratio, SafeRelativePath,
    TorrentState,
};

/// One entry in a torrent's file list.
///
/// Entries mirror the torrent metadata order one-to-one, including BEP 47
/// padding entries, so [`TorrentFile::index`] is the same zero-based index used
/// by [`crate::FileSelection`] and [`crate::TorrentEngine::open_stream`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentFile {
    /// Zero-based index in the torrent's file list.
    pub index: FileIndex,
    /// Validated, relative on-disk path (padding entries carry their synthetic
    /// metadata path and are never materialized).
    pub path: SafeRelativePath,
    /// File length in bytes.
    pub length: Bytes,
    /// Whether this file is currently selected for download.
    pub selected: bool,
}

/// Point-in-time statistics for one torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentStats {
    /// Lifecycle state derived from the backend state.
    pub state: TorrentState,
    /// Total bytes covered by the current file selection.
    ///
    /// Equals the full torrent length when all files are selected.
    pub total_bytes: Bytes,
    /// Selected bytes verified or downloaded so far.
    pub progress_bytes: Bytes,
    /// Bytes uploaded so far.
    pub uploaded_bytes: Bytes,
    /// Current download speed in bytes per second.
    pub download_speed_bps: Rate,
    /// Current upload speed in bytes per second.
    pub upload_speed_bps: Rate,
    /// Whether all selected torrent data is verified on disk.
    pub finished: bool,
}

impl TorrentStats {
    /// Returns selected download progress as a percentage in basis points.
    #[must_use]
    pub fn progress(&self) -> Percent {
        Percent::from_ratio(self.progress_bytes.get(), self.total_bytes.get())
    }

    /// Returns the seed ratio (`uploaded / downloaded`) in hundredths.
    ///
    /// The division uses integer arithmetic and clamps at
    /// [`RATIO_MAX_HUNDREDTHS`]. When nothing has been downloaded, any upload
    /// yields the maximum ratio and no upload yields zero.
    #[must_use]
    pub fn ratio(&self) -> Ratio {
        let downloaded = self.progress_bytes.get();
        let uploaded = self.uploaded_bytes.get();
        let raw = if downloaded == 0 {
            if uploaded > 0 {
                u128::from(RATIO_MAX_HUNDREDTHS)
            } else {
                0
            }
        } else {
            u128::from(uploaded)
                .saturating_mul(100)
                .checked_div(u128::from(downloaded))
                .unwrap_or(0)
        };
        let clamped = raw.min(u128::from(RATIO_MAX_HUNDREDTHS));
        let hundredths = u32::try_from(clamped).unwrap_or(RATIO_MAX_HUNDREDTHS);
        Ratio::from_hundredths(hundredths).unwrap_or(Ratio::ONE)
    }
}

/// Summary of one managed torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentSummary {
    /// Canonical v1 info hash used as the engine's identity key.
    pub info_hash: InfoHash,
    /// Display name of the torrent.
    pub name: String,
    /// Directory below which this torrent's relative file paths are written.
    pub output_folder: PathBuf,
    /// Files in metadata order with their current selection flags.
    pub files: Vec<TorrentFile>,
    /// Latest statistics snapshot.
    pub stats: TorrentStats,
}

/// Transport used by a connected peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PeerConnectionKind {
    /// Plain TCP.
    Tcp,
    /// uTP over UDP.
    Utp,
    /// TCP through a SOCKS proxy.
    Socks,
}

/// Lifecycle state of one peer as reported by the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PeerState {
    /// Waiting for a connection slot.
    Queued,
    /// Performing a handshake.
    Connecting,
    /// Connected and exchanging pieces.
    Live,
    /// Connection ended or failed.
    Dead,
    /// Not currently needed by the piece picker.
    NotNeeded,
}

/// Snapshot of one peer known to a live torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerSnapshot {
    /// Peer address as reported by the backend (for example `ip:port`).
    pub address: String,
    /// Client name advertised in the extended handshake, when available.
    pub client_name: Option<String>,
    /// Transport used, when the peer is live and the backend reports it.
    pub connection: Option<PeerConnectionKind>,
    /// Peer lifecycle state.
    pub state: PeerState,
    /// Bytes fetched from this peer.
    pub downloaded_bytes: Bytes,
    /// Bytes uploaded to this peer.
    pub uploaded_bytes: Bytes,
    /// Number of connection or protocol errors observed for this peer.
    pub errors: u32,
}

/// Events emitted by the engine on its bounded broadcast channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    /// Metadata for an added torrent was validated and the torrent is managed.
    MetadataResolved {
        /// Canonical v1 info hash.
        info_hash: InfoHash,
        /// Display name of the torrent.
        name: String,
        /// Files in metadata order with selection flags matching the add.
        files: Vec<TorrentFile>,
    },
}

#[cfg(test)]
mod tests {
    use swarm_domain::{Bytes, RATIO_MAX_HUNDREDTHS, Rate, Ratio, TorrentState};

    use super::TorrentStats;

    fn stats(progress: u64, uploaded: u64) -> TorrentStats {
        TorrentStats {
            state: TorrentState::Downloading,
            total_bytes: Bytes::new(1_000),
            progress_bytes: Bytes::new(progress),
            uploaded_bytes: Bytes::new(uploaded),
            download_speed_bps: Rate::ZERO,
            upload_speed_bps: Rate::ZERO,
            finished: false,
        }
    }

    #[test]
    fn progress_uses_basis_points_and_handles_zero_total() {
        assert_eq!(stats(0, 0).progress().basis_points(), 0);
        assert_eq!(stats(500, 0).progress().basis_points(), 5_000);
        assert_eq!(stats(1_000, 0).progress().basis_points(), 10_000);
        let mut empty = stats(0, 0);
        empty.total_bytes = Bytes::ZERO;
        assert_eq!(empty.progress().basis_points(), 0);
    }

    #[test]
    fn ratio_uses_integer_hundredths_and_clamps() {
        assert_eq!(stats(1_000, 0).ratio().hundredths(), 0);
        assert_eq!(stats(1_000, 500).ratio().hundredths(), 50);
        assert_eq!(stats(1_000, 1_500).ratio().hundredths(), 150);
        assert_eq!(
            stats(1_000, 1_500).ratio(),
            Ratio::from_hundredths(150).unwrap_or(Ratio::ONE)
        );
        assert_eq!(stats(0, 100).ratio().hundredths(), RATIO_MAX_HUNDREDTHS);
        assert_eq!(stats(0, 0).ratio().hundredths(), 0);
        assert_eq!(
            stats(1, u64::MAX).ratio().hundredths(),
            RATIO_MAX_HUNDREDTHS
        );
        assert_eq!(stats(u64::MAX, u64::MAX).ratio().hundredths(), 100);
    }
}
