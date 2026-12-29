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
mod net;
mod stream;
#[cfg(feature = "testing")]
pub mod testing;
mod tracker_edit;
mod types;

pub use config::{
    AddOptions, DEFAULT_MAX_PENDING_HANDSHAKE_CHECKS, EngineConfig, FileSelection, ListenMode,
    MAX_ADD_TRACKERS, MAX_CREATE_PIECE_LENGTH, MAX_INTERFACE_NAME_BYTES, MAX_PROXY_URL_BYTES,
    MAX_RATE_BPS, MAX_TORRENT_URL_BYTES, MAX_TRACKER_URL_BYTES, MIN_CREATE_PIECE_LENGTH,
    PreviewOptions, RateLimits, TorrentSource, validate_interface_name, validate_proxy_url,
    validate_trackers,
};
pub use engine::{LibrqbitEngine, TorrentEngine};
pub use error::{EngineError, EngineOperation};
pub use stream::TorrentStream;
pub use types::{
    CreateTorrentRequest, CreatedTorrent, EngineEvent, FilePriority, PeerConnectionKind,
    PeerSnapshot, PeerState, PieceMap, TorrentFile, TorrentPreview, TorrentStats, TorrentSummary,
    TrackerAnnounceState, TrackerStatusSnapshot, WebSeedSnapshot, WebSeedState,
};

/// Returns whether the named network interface is operationally up.
///
/// Unknown interfaces and operating-system errors return `false`, so callers
/// implementing an interface-drop kill switch fail closed.
#[must_use]
pub fn interface_operational(name: &str) -> bool {
    librqbit::interface_operational(name).unwrap_or(false)
}

/// Resolves the primary IP address of the named network interface.
///
/// Returns `None` for unknown or unavailable interfaces so callers binding
/// HTTP clients to an interface fail closed instead of connecting directly.
#[must_use]
pub fn bind_device_primary_ip(name: &str) -> Option<std::net::IpAddr> {
    librqbit::BindDevice::new_from_name(name)
        .ok()
        .and_then(|device| device.primary_ip())
}
