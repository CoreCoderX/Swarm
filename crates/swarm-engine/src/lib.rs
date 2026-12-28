//! Embedded BitTorrent engine for Swarm.
//!
//! This crate owns the [`TorrentEngine`] seam and its only implementation,
//! [`LibrqbitEngine`]. It is the only workspace crate allowed to import
//! librqbit; every public type is expressed in Swarm domain types or owned
//! engine types. librqbit failures are converted to [`EngineError`] tokens and
//! never leak backend error text or types.
//!
//! With the `testing` feature enabled, [`testing`] provides a strict,
//! production-quality loopback tracker/HTTP server, deterministic data
//! generation, torrent creation, and bounded-deadline wait helpers used by the
//! integration tests and the CLI scenario.

#![forbid(unsafe_code)]

mod config;
mod engine;
mod error;
mod stream;
#[cfg(feature = "testing")]
pub mod testing;
mod types;

pub use config::{
    AddOptions, DEFAULT_MAX_PENDING_HANDSHAKE_CHECKS, EngineConfig, FileSelection, ListenMode,
    MAX_ADD_TRACKERS, MAX_RATE_BPS, MAX_TORRENT_URL_BYTES, MAX_TRACKER_URL_BYTES, RateLimits,
    TorrentSource,
};
pub use engine::{LibrqbitEngine, TorrentEngine};
pub use error::{EngineError, EngineOperation};
pub use stream::TorrentStream;
pub use types::{
    EngineEvent, PeerConnectionKind, PeerSnapshot, PeerState, TorrentFile, TorrentStats,
    TorrentSummary,
};
