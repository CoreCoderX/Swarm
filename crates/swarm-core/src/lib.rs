//! Application services for Swarm.
//!
//! `swarm-core` orchestrates the `TorrentEngine` and `Store` seams:
//!
//! - [`QueueManager`]: pure active-slot queue rules for downloads and seeds,
//!   verified with property tests (limits never exceeded, stable order,
//!   force-start honored).
//! - [`SpeedSchedule`] and [`SpeedSettings`]: weekly alternate-speed schedule
//!   and effective session rate limits applied through the engine.
//! - [`SeedGoal`]: ratio and seeded-time goals that pause a torrent or remove
//!   it from management (always keeping its files).
//! - [`CompletionActions`]: validated completion requests emitted to the
//!   platform shell; running a program is off by default.
//! - [`SettingsService`]: typed, versioned JSON settings persisted over
//!   [`swarm_store::Store`] with safe fallback for invalid stored sections.
//! - [`Core`]: a task-owned actor that serializes mutable state, coalesces
//!   statistics events to at most 4 Hz, restores state on startup, and tears
//!   down in a fixed order (stop sampling, persist queue order, persist and
//!   stop playback, shut down the loopback stream server, shut down the
//!   engine). It also owns the active playback session: playlists, resume and
//!   watched state, sidecar subtitle registration, backend control, and
//!   validated external-player handoff.
//!
//! Time is injected through [`Clock`] so queue, scheduler, seeding, and event
//! tests run deterministically with [`ManualClock`].

#![forbid(unsafe_code)]

mod actions;
mod clock;
mod core;
mod error;
mod events;
mod goals;
mod mobile;
mod playback;
mod queue;
mod scheduler;
mod settings;

pub use actions::{
    CompletionActions, MAX_ARG_BYTES, MAX_PROGRAM_ARGS, MAX_PROGRAM_BYTES, ProgramAction,
};
#[cfg(any(test, feature = "testing"))]
pub use clock::ManualClock;
pub use clock::{Clock, LocalTime, SystemClock, Weekday};
pub use core::{
    AddTorrentRequest, Core, CoreOptions, DEFAULT_SAMPLE_INTERVAL, HISTORY_CAPACITY,
    HISTORY_MIN_INTERVAL_MS, MAX_WATCH_FILES_PER_SCAN, PROWLARR_API_KEY_SECRET,
    SEARCH_PROVIDER_LIMIT, SEARCH_RESULT_CAP, STATS_MIN_INTERVAL_MS, SearchDegradedIndexer,
    SearchProviderInfo, SearchProviderState, SearchProviderStatus, SearchRequest, SearchResponse,
    SearchResult, StartupReport, TORZNAB_API_KEY_SECRET, WATCH_SCAN_INTERVAL_MS,
};
pub use error::CoreError;
pub use events::{
    CoreEvent, GlobalStats, RemovalReason, SpeedSample, TorrentSnapshot, TorrentStatsSnapshot,
};
pub use goals::{MAX_SEED_MINUTES, SeedGoal, SeedGoalAction, SeedTimer};
pub use mobile::{
    BATTERY_AWARE_MIN_PERCENT, LOW_STORAGE_THRESHOLD_BYTES, MobileConditions, MobileSettings,
    TransferBlocker, TransferWork, storage_deficit, transfer_blockers,
};
pub use playback::{
    ExternalHandoff, ExternalPlaybackSource, MAX_PLAYER_TRACKS, PLAYBACK_PERSIST_INTERVAL_MS,
    PLAYBACK_PERSIST_POSITION_DELTA_MS, PlaybackAvailability, PlaybackControl,
    PlaybackPlaylistEntry, PlaybackProgress, PlaybackReport, PlaybackSnapshot, PlaybackSubtitle,
};
pub use queue::{
    DEFAULT_MAX_ACTIVE_DOWNLOADS, DEFAULT_MAX_ACTIVE_SEEDS, QueueEntry, QueueFacts, QueueIntent,
    QueueLimits, QueueManager, QueuePlan, QueueStart, SlotClass,
};
pub use scheduler::{DaySet, MINUTES_PER_DAY, SpeedSchedule};
pub use settings::{
    AdvancedSettings, AppSettings, DEFAULT_ALT_DOWNLOAD_BPS, DEFAULT_ALT_UPLOAD_BPS,
    DesktopSettings, ListenModeSetting, MAX_PENDING_HANDSHAKE_CHECKS, MIN_PENDING_HANDSHAKE_CHECKS,
    NetworkSettings, PathsSettings, SETTING_ADVANCED_KEY, SETTING_COMPLETION_KEY,
    SETTING_DESKTOP_KEY, SETTING_MOBILE_KEY, SETTING_NETWORK_KEY, SETTING_PATHS_KEY,
    SETTING_QUEUE_KEY, SETTING_SEARCH_KEY, SETTING_SEED_GOALS_KEY, SETTING_SEEDING_KEY,
    SETTING_SPEED_KEY, SETTING_TORRENT_LIMITS_KEY, SETTING_UI_KEY, SETTING_UPDATE_KEY,
    SETTING_WATCH_KEY, SearchSettings, SettingsService, SpeedLimits, SpeedSettings, UiDensity,
    UiDirection, UiSettings, UiTheme, UpdateChannel, UpdateSettings, WatchSettings,
    engine_config_from_settings,
};
pub use swarm_engine::{
    CreateTorrentRequest, CreatedTorrent, FilePriority, FileSelection, PeerConnectionKind,
    PeerSnapshot, PeerState, PieceMap, RateLimits, TorrentFile, TorrentPreview, TorrentSource,
    TrackerAnnounceState, TrackerStatusSnapshot,
};
pub use swarm_search::{ApiKeyPolicy, ProviderCapabilities, ProviderId};
pub use swarm_store::LabelSummary;
