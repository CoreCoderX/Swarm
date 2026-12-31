//! Snapshots and coalesced events emitted by the core event bus.

use std::path::PathBuf;
use std::sync::Arc;

use swarm_domain::{Bytes, InfoHash, Rate, TorrentState};
use swarm_engine::TorrentStats;

use crate::actions::CompletionActions;
use crate::goals::SeedGoal;
use crate::playback::{PlaybackProgress, PlaybackSnapshot};
use crate::settings::SpeedLimits;

/// Complete, read-only view of one managed torrent.
///
/// `stats.state` equals `state`; `state` is the core-visible lifecycle state,
/// which adds [`TorrentState::Queued`] for torrents waiting on a queue slot.
/// `queue_position` is the zero-based index in the live queue order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentSnapshot {
    /// Canonical torrent info hash.
    pub info_hash: InfoHash,
    /// Display name.
    pub name: String,
    /// Absolute output folder where the engine writes this torrent.
    pub output_folder: PathBuf,
    /// Zero-based position in the current queue order.
    pub queue_position: u64,
    /// Core-visible lifecycle state.
    pub state: TorrentState,
    /// Latest statistics, with `stats.state` synchronized to `state`.
    pub stats: TorrentStats,
    /// Whether the torrent bypasses active-slot limits.
    pub force_start: bool,
    /// Effective seeding goal for this torrent.
    pub seed_goal: SeedGoal,
    /// Whether the seeding goal has been reached and is stopping the torrent.
    pub seed_goal_reached: bool,
    /// Canonical labels attached to this torrent.
    pub labels: Vec<String>,
    /// Epoch milliseconds when the torrent was added.
    pub added_at_ms: u64,
    /// Per-torrent transfer limit override; `None` means unlimited.
    pub rate_limits: Option<SpeedLimits>,
}

/// One point in a speed history series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeedSample {
    /// Epoch milliseconds when the sample was recorded.
    pub at_ms: u64,
    /// Aggregate download speed in bytes per second.
    pub download_bps: Rate,
    /// Aggregate upload speed in bytes per second.
    pub upload_bps: Rate,
}

/// Aggregate statistics and recent speed history for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlobalStats {
    /// Current aggregate download speed.
    pub download_bps: Rate,
    /// Current aggregate upload speed.
    pub upload_bps: Rate,
    /// Sum of cumulative downloaded payload bytes across managed torrents.
    pub downloaded_bytes: Bytes,
    /// Sum of cumulative uploaded bytes across managed torrents.
    pub uploaded_bytes: Bytes,
    /// Number of managed torrents.
    pub torrent_count: u64,
    /// Torrents currently downloading.
    pub downloading: u64,
    /// Torrents currently seeding.
    pub seeding: u64,
    /// Torrents currently paused.
    pub paused: u64,
    /// Torrents currently queued.
    pub queued: u64,
    /// Recent aggregate speed samples, oldest first.
    pub history: Vec<SpeedSample>,
}

/// One torrent's entry in a coalesced statistics update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentStatsSnapshot {
    /// Canonical torrent info hash.
    pub info_hash: InfoHash,
    /// Core-visible lifecycle state.
    pub state: TorrentState,
    /// Latest statistics, with `stats.state` synchronized to `state`.
    pub stats: TorrentStats,
}

/// Why a torrent left the core's managed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RemovalReason {
    /// The user removed the torrent.
    User,
    /// A seeding goal with remove action was reached; files were kept.
    SeedGoal,
}

/// Events emitted on the core's bounded broadcast bus.
///
/// State transitions are emitted immediately. `StatsUpdated` carries a full
/// batch for all managed torrents and is coalesced to at most one event per
/// [`STATS_MIN_INTERVAL_MS`](crate::STATS_MIN_INTERVAL_MS). Slow subscribers may
/// observe lag; they recover by requesting a fresh snapshot through `list`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CoreEvent {
    /// A torrent was added and persisted.
    TorrentAdded {
        /// Canonical torrent info hash.
        info_hash: InfoHash,
        /// Display name.
        name: String,
        /// Epoch milliseconds when the torrent was added.
        at_ms: u64,
    },
    /// A torrent's core-visible lifecycle state changed.
    TorrentStateChanged {
        /// Canonical torrent info hash.
        info_hash: InfoHash,
        /// New core-visible lifecycle state.
        state: TorrentState,
        /// Epoch milliseconds of the transition.
        at_ms: u64,
    },
    /// One or more torrent rows changed a non-statistics field such as queue
    /// order, force-start, labels, seeding goal, or rate limits.
    ///
    /// Subscribers refresh structural row state; statistics-only changes are
    /// carried by [`CoreEvent::StatsUpdated`].
    TorrentsChanged {
        /// Epoch milliseconds when the row metadata changed.
        at_ms: u64,
    },
    /// A torrent finished downloading; the shell performs these actions.
    TorrentCompleted {
        /// Canonical torrent info hash.
        info_hash: InfoHash,
        /// Completion actions requested for this torrent.
        actions: CompletionActions,
        /// Epoch milliseconds when completion was observed.
        at_ms: u64,
    },
    /// A torrent was removed from management.
    TorrentRemoved {
        /// Canonical torrent info hash.
        info_hash: InfoHash,
        /// Why the torrent was removed.
        reason: RemovalReason,
        /// Epoch milliseconds when the removal happened.
        at_ms: u64,
    },
    /// Coalesced statistics batch for all managed torrents.
    StatsUpdated {
        /// Epoch milliseconds of the batch.
        at_ms: u64,
        /// Latest statistics in queue order.
        ///
        /// Shared so fan-out and repeated emissions do not deep-copy the batch.
        stats: Arc<[TorrentStatsSnapshot]>,
    },
    /// Effective session speed limits changed.
    SpeedLimitsChanged {
        /// Epoch milliseconds when the limits were applied.
        at_ms: u64,
        /// Effective limits.
        limits: SpeedLimits,
        /// Whether the alternate limits are active.
        alternate: bool,
    },
    /// The active playback session opened, changed, or closed.
    ///
    /// Emitted immediately on session open/close and structural or lifecycle
    /// transitions. A `None` snapshot means no playback session is active.
    PlaybackChanged {
        /// Current playback snapshot, or `None` when playback closed.
        snapshot: Option<Box<PlaybackSnapshot>>,
        /// Epoch milliseconds of the change.
        at_ms: u64,
    },
    /// Coalesced playback position and availability progress (at most 4 Hz).
    PlaybackProgress {
        /// Latest progress sample.
        progress: PlaybackProgress,
        /// Epoch milliseconds of the sample.
        at_ms: u64,
    },
}
