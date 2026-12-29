//! Engine-independent snapshots and events returned by the adapter.

use std::path::PathBuf;

use swarm_domain::{
    Bytes, FileIndex, InfoHash, Percent, RATIO_MAX_HUNDREDTHS, Rate, Ratio, SafeRelativePath,
    TorrentState,
};

/// Per-file download priority tier.
///
/// `Skip` files are not selected for download. `High` files are fetched before
/// `Normal` files, which are fetched before `Low` files. `Normal` is the
/// default for selected files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FilePriority {
    /// Do not download this file.
    Skip,
    /// Download after normal and high priority files.
    Low,
    /// Default priority for selected files.
    #[default]
    Normal,
    /// Download before normal and low priority files.
    High,
}

impl FilePriority {
    /// Returns `true` when the tier selects the file for download.
    #[must_use]
    pub const fn is_selected(self) -> bool {
        !matches!(self, Self::Skip)
    }

    /// Stable lowercase token used on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }
}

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
    /// Whether this file is currently selected for download
    /// (`priority != FilePriority::Skip`).
    pub selected: bool,
    /// Current download priority tier.
    pub priority: FilePriority,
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
    /// Cumulative payload bytes downloaded over the torrent's lifetime,
    /// persisted across restarts and used as the seed-ratio denominator.
    pub downloaded_bytes: Bytes,
    /// Cumulative bytes uploaded over the torrent's lifetime.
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
    /// The denominator is [`TorrentStats::downloaded_bytes`], the cumulative
    /// payload downloaded over the torrent's lifetime, not the selected-size
    /// progress. The division uses integer arithmetic and clamps at
    /// [`RATIO_MAX_HUNDREDTHS`]. When nothing has been downloaded, any upload
    /// yields the maximum ratio and no upload yields zero.
    #[must_use]
    pub fn ratio(&self) -> Ratio {
        let downloaded = self.downloaded_bytes.get();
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
    /// Files in metadata order with their current selection flags and priorities.
    pub files: Vec<TorrentFile>,
    /// Latest statistics snapshot.
    pub stats: TorrentStats,
}

/// Metadata preview for a torrent source before it is added.
///
/// Every file carries `selected = true` and `priority = Normal`; the caller
/// chooses a subset when the torrent is eventually added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentPreview {
    /// Canonical v1 info hash.
    pub info_hash: InfoHash,
    /// Display name derived from the metadata.
    pub name: String,
    /// Resolved output folder the torrent would be written to.
    pub output_folder: PathBuf,
    /// Files in metadata order.
    pub files: Vec<TorrentFile>,
    /// Sum of all file lengths in bytes.
    pub total_bytes: Bytes,
    /// Merged, validated, deduplicated tracker URLs.
    pub trackers: Vec<String>,
}

/// Have-map and peer availability of a torrent's pieces.
///
/// `pieces` holds one byte per piece (`1` when the piece is verified on disk,
/// `0` otherwise) in piece-index order. `availability` holds one count per
/// piece: how many connected peers advertise having that piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceMap {
    /// Piece length in bytes from the torrent metadata.
    pub piece_length: u32,
    /// Total number of pieces in the torrent.
    pub total_pieces: u32,
    /// One flag byte per piece: `1` present, `0` missing.
    pub pieces: Vec<u8>,
    /// One peer-availability count per piece, in piece-index order.
    pub availability: Vec<u32>,
}

impl PieceMap {
    /// Returns how many pieces are present.
    #[must_use]
    pub fn have_count(&self) -> u32 {
        let present = self.pieces.iter().filter(|flag| **flag != 0).count();
        u32::try_from(present).unwrap_or(u32::MAX)
    }
}

/// Activity state of one BEP 19 web seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum WebSeedState {
    /// Not currently downloaded from (paused, finished, or other seeds active).
    Idle,
    /// Actively requesting pieces.
    Downloading,
    /// Failed transiently and waiting to retry with backoff.
    BackingOff,
    /// Disabled for the current run after unusable answers or hash failures.
    Disabled,
}

/// Snapshot of one BEP 19 web seed of a torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSeedSnapshot {
    /// Validated web seed base URL.
    pub url: String,
    /// Current worker state.
    pub state: WebSeedState,
    /// Bytes received from this web seed and written to the torrent's files
    /// since the torrent was added in this process.
    pub downloaded_bytes: Bytes,
}

/// Torrent file creation request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateTorrentRequest {
    /// Absolute path of the file or directory to include.
    pub path: PathBuf,
    /// Optional display name override (single safe path component).
    pub name: Option<String>,
    /// Tracker URLs written into the torrent's announce list.
    pub trackers: Vec<String>,
    /// Explicit piece length in bytes; `None` uses the engine's 2 MiB default.
    pub piece_length: Option<u32>,
    /// Absolute path of the `.torrent` file to write.
    pub output_path: PathBuf,
    /// When `true`, mark the torrent as private (BEP 27, no DHT/PEX/LSD).
    pub private: bool,
}

/// Result of creating a torrent file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedTorrent {
    /// Canonical v1 info hash of the created torrent.
    pub info_hash: InfoHash,
    /// Canonical display name from the created metadata.
    pub name: String,
    /// Total bytes of the included files.
    pub total_bytes: Bytes,
    /// Number of files in the created torrent.
    pub file_count: usize,
    /// Absolute path the `.torrent` file was written to.
    pub output_path: PathBuf,
    /// Serialized `.torrent` bytes.
    pub bytes: Vec<u8>,
    /// Magnet URI carrying the info hash and validated trackers.
    pub magnet: String,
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
#[allow(clippy::struct_excessive_bools)]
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
    /// Whether the peer connected to us (inbound) rather than us dialing it.
    pub incoming: bool,
    /// Whether the peer advertises the complete torrent.
    pub seeder: bool,
    /// Number of pieces the peer's bitfield advertises.
    pub pieces_have: u32,
    /// Total number of pieces in the torrent.
    pub pieces_total: u32,
    /// Whether we are choking the peer (currently always `false`).
    pub am_choking: bool,
    /// Whether we are interested in the peer.
    pub am_interested: bool,
    /// Whether the peer is choking us.
    pub peer_choking: bool,
    /// Whether the peer is interested in us.
    pub peer_interested: bool,
    /// Current download rate from this peer in bytes per second.
    pub download_speed_bps: Rate,
    /// Current upload rate to this peer in bytes per second.
    pub upload_speed_bps: Rate,
}

/// Last known announce state of one tracker URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrackerAnnounceState {
    /// The tracker was not contacted because the active privacy policy
    /// disables its transport (for example UDP while a proxy is configured).
    Disabled,
    /// An announce is in flight.
    Announcing,
    /// The most recent announce succeeded.
    Working,
    /// The most recent announce failed.
    Error,
}

/// Snapshot of one tracker's announce status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerStatusSnapshot {
    /// Tracker URL as configured.
    pub url: String,
    /// Last known announce state.
    pub state: TrackerAnnounceState,
    /// Stable, sanitized explanation for disabled or error states.
    pub message: Option<String>,
    /// Epoch milliseconds when the state last changed.
    pub updated_at_ms: u64,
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

    use super::{FilePriority, TorrentStats};

    fn stats(progress: u64, downloaded: u64, uploaded: u64) -> TorrentStats {
        TorrentStats {
            state: TorrentState::Downloading,
            total_bytes: Bytes::new(1_000),
            progress_bytes: Bytes::new(progress),
            downloaded_bytes: Bytes::new(downloaded),
            uploaded_bytes: Bytes::new(uploaded),
            download_speed_bps: Rate::ZERO,
            upload_speed_bps: Rate::ZERO,
            finished: false,
        }
    }

    #[test]
    fn progress_uses_basis_points_and_handles_zero_total() {
        assert_eq!(stats(0, 0, 0).progress().basis_points(), 0);
        assert_eq!(stats(500, 500, 0).progress().basis_points(), 5_000);
        assert_eq!(stats(1_000, 1_000, 0).progress().basis_points(), 10_000);
        let mut empty = stats(0, 0, 0);
        empty.total_bytes = Bytes::ZERO;
        assert_eq!(empty.progress().basis_points(), 0);
    }

    #[test]
    fn ratio_uses_cumulative_downloaded_bytes_not_progress() {
        assert_eq!(stats(1_000, 1_000, 0).ratio().hundredths(), 0);
        assert_eq!(stats(1_000, 1_000, 500).ratio().hundredths(), 50);
        assert_eq!(stats(1_000, 1_000, 1_500).ratio().hundredths(), 150);
        assert_eq!(
            stats(1_000, 1_000, 1_500).ratio(),
            Ratio::from_hundredths(150).unwrap_or(Ratio::ONE)
        );
        // A deselect and reselect changes progress_bytes, not cumulative
        // downloaded bytes, so the ratio baseline stays honest.
        assert_eq!(stats(200, 1_000, 1_500).ratio().hundredths(), 150);
        assert_eq!(stats(0, 0, 100).ratio().hundredths(), RATIO_MAX_HUNDREDTHS);
        assert_eq!(stats(0, 0, 0).ratio().hundredths(), 0);
        assert_eq!(
            stats(1, 1, u64::MAX).ratio().hundredths(),
            RATIO_MAX_HUNDREDTHS
        );
        assert_eq!(stats(1, u64::MAX, u64::MAX).ratio().hundredths(), 100);
    }

    #[test]
    fn file_priorities_report_selection() {
        assert!(!FilePriority::Skip.is_selected());
        assert!(FilePriority::Low.is_selected());
        assert!(FilePriority::Normal.is_selected());
        assert!(FilePriority::High.is_selected());
        assert_eq!(FilePriority::default(), FilePriority::Normal);
    }
}
