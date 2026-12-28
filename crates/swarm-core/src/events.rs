//! Snapshots and coalesced events emitted by the core event bus.

use std::path::PathBuf;

use swarm_domain::{InfoHash, TorrentState};
use swarm_engine::TorrentStats;

use crate::actions::CompletionActions;
use crate::goals::SeedGoal;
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
        stats: Vec<TorrentStatsSnapshot>,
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
}
