//! The `PlayerBackend` seam for native Tier 2 players (ADR-0004, ADR-0016).
//!
//! All types here are Swarm-owned; no Tauri, Kotlin, or Media3 type crosses the
//! boundary. Backends are driven by `swarm-core`, which polls
//! [`PlayerBackend::snapshot`] and [`PlayerBackend::drain_events`] at the
//! coalesced statistics cadence.

use async_trait::async_trait;

/// Identifies which native/Tier 1 backend owns a playback session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerBackendKind {
    /// WebView `<video>` element over the loopback stream server (Tier 1).
    Tier1,
    /// Android Media3 ExoPlayer through the Tauri mobile plugin (Tier 2).
    AndroidMedia3,
    /// Windows libmpv embedding (deferred; see ADR-0018).
    WindowsLibmpv,
}

impl PlayerBackendKind {
    /// Stable lowercase token used in snapshots and IPC.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tier1 => "tier1",
            Self::AndroidMedia3 => "android_media3",
            Self::WindowsLibmpv => "windows_libmpv",
        }
    }
}

/// Track kind reported by a backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerTrackKind {
    /// Video track.
    Video,
    /// Audio track.
    Audio,
    /// Subtitle/text track (embedded or external WebVTT).
    Subtitle,
}

/// One track reported by a backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerTrack {
    /// Backend-specific opaque track identifier.
    pub id: String,
    /// Track kind.
    pub kind: PlayerTrackKind,
    /// Display label from the container/track (untrusted text).
    pub label: String,
    /// ISO language code when known.
    pub language: Option<String>,
    /// Codec/MIME description when known.
    pub codec: Option<String>,
    /// Whether this track is currently selected.
    pub selected: bool,
    /// Whether the backend reports it can decode this track.
    pub supported: bool,
}

/// Player lifecycle status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlayerStatus {
    /// No media loaded.
    Idle,
    /// Media is preparing.
    Loading,
    /// Ready but not playing.
    Ready,
    /// Playing.
    Playing,
    /// Paused.
    Paused,
    /// Buffering / waiting for data.
    Buffering,
    /// Reached end of media.
    Ended,
    /// Backend reported an error.
    Error,
}

impl PlayerStatus {
    /// Stable lowercase token used in snapshots and IPC.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Buffering => "buffering",
            Self::Ended => "ended",
            Self::Error => "error",
        }
    }
}

/// Error information reported by a backend (stable code, never user prose).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerErrorInfo {
    /// Stable lowercase error code the UI maps to localized copy.
    pub code: String,
    /// Whether the failure means the backend cannot play this media at all.
    pub unsupported: bool,
}

/// One sidecar WebVTT subtitle served from the loopback server.
///
/// Backends that support external subtitles (Android Media3) register these
/// as subtitle sources when loading media.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerSubtitleSource {
    /// Stable backend-facing subtitle id.
    pub id: String,
    /// Display label (untrusted text; never markup).
    pub label: String,
    /// ISO language code when known.
    pub language: Option<String>,
    /// Loopback WebVTT URL.
    pub url: String,
}

/// Request passed to [`PlayerBackend::load`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerLoadRequest {
    /// Loopback stream URL (already validated by core).
    pub url: String,
    /// Display title (untrusted text; backend must not interpret markup).
    pub title: String,
    /// Resume position in milliseconds.
    pub start_position_ms: u64,
    /// Whether playback starts automatically after loading.
    pub autoplay: bool,
    /// Preferred audio track id, if selected before load.
    pub audio_track_id: Option<String>,
    /// Preferred subtitle track id, if selected before load.
    pub subtitle_track_id: Option<String>,
    /// Sidecar WebVTT subtitle sources served by the loopback server.
    pub subtitles: Vec<PlayerSubtitleSource>,
}

/// Point-in-time backend state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerSnapshot {
    /// Lifecycle status.
    pub status: PlayerStatus,
    /// Current position in milliseconds.
    pub position_ms: u64,
    /// Known duration in milliseconds (zero when unknown).
    pub duration_ms: u64,
    /// Current tracks reported by the backend.
    pub tracks: Vec<PlayerTrack>,
    /// Last error, if any.
    pub error: Option<PlayerErrorInfo>,
}

impl Default for PlayerSnapshot {
    fn default() -> Self {
        Self {
            status: PlayerStatus::Idle,
            position_ms: 0,
            duration_ms: 0,
            tracks: Vec::new(),
            error: None,
        }
    }
}

/// Incremental event emitted by a backend for coalesced forwarding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEvent {
    /// Lifecycle status changed.
    StateChanged(PlayerStatus),
    /// Position/duration advanced.
    Position {
        /// Position in milliseconds.
        position_ms: u64,
        /// Known duration in milliseconds (zero when unknown).
        duration_ms: u64,
    },
    /// Track list or selection changed.
    TracksChanged(Vec<PlayerTrack>),
    /// Backend hit an error.
    Error(PlayerErrorInfo),
    /// Playback reached the end of media.
    Ended,
    /// Buffering state changed.
    Buffering(bool),
}

/// Errors returned by backend commands.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("player backend error: {code}")]
pub struct PlayerError {
    /// Stable machine code.
    pub code: String,
    /// Whether the media is unsupported by this backend.
    pub unsupported: bool,
}

impl PlayerError {
    /// Creates an error from a stable code.
    #[must_use]
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            unsupported: false,
        }
    }

    /// Creates an unsupported-media error (the UI offers "Open externally").
    #[must_use]
    pub fn unsupported(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            unsupported: true,
        }
    }
}

/// Seam implemented by native Tier 2 players.
#[async_trait]
pub trait PlayerBackend: Send + Sync {
    /// Backend identity reported in playback snapshots.
    fn kind(&self) -> PlayerBackendKind;

    /// Loads a loopback stream URL and starts or pauses per request.
    async fn load(&self, request: PlayerLoadRequest) -> Result<(), PlayerError>;

    /// Resumes playback.
    async fn play(&self) -> Result<(), PlayerError>;

    /// Pauses playback.
    async fn pause(&self) -> Result<(), PlayerError>;

    /// Seeks to an absolute position in milliseconds.
    async fn seek(&self, position_ms: u64) -> Result<(), PlayerError>;

    /// Selects an audio track by id.
    async fn select_audio(&self, track_id: &str) -> Result<(), PlayerError>;

    /// Selects a subtitle track by id, or disables subtitles with `None`.
    async fn select_subtitle(&self, track_id: Option<&str>) -> Result<(), PlayerError>;

    /// Stops playback and releases native player resources.
    async fn stop(&self) -> Result<(), PlayerError>;

    /// Returns the current state snapshot.
    fn snapshot(&self) -> PlayerSnapshot;

    /// Drains queued events since the last call (never blocks).
    fn drain_events(&self) -> Vec<PlayerEvent>;
}
