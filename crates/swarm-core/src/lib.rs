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
//!   down in a fixed order (stop sampling, persist queue order, shut down the
//!   engine).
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
    AddTorrentRequest, Core, CoreOptions, DEFAULT_SAMPLE_INTERVAL, STATS_MIN_INTERVAL_MS,
    StartupReport,
};
pub use error::CoreError;
pub use events::{CoreEvent, RemovalReason, TorrentSnapshot, TorrentStatsSnapshot};
pub use goals::{MAX_SEED_MINUTES, SeedGoal, SeedGoalAction, SeedTimer};
pub use queue::{
    DEFAULT_MAX_ACTIVE_DOWNLOADS, DEFAULT_MAX_ACTIVE_SEEDS, QueueEntry, QueueFacts, QueueIntent,
    QueueLimits, QueueManager, QueuePlan, QueueStart, SlotClass,
};
pub use scheduler::{DaySet, MINUTES_PER_DAY, SpeedSchedule};
pub use settings::{
    AppSettings, DEFAULT_ALT_DOWNLOAD_BPS, DEFAULT_ALT_UPLOAD_BPS, SETTING_COMPLETION_KEY,
    SETTING_QUEUE_KEY, SETTING_SEEDING_KEY, SETTING_SPEED_KEY, SettingsService, SpeedLimits,
    SpeedSettings,
};
