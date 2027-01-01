//! Loopback media stream server, subtitle pipeline, playback rules, player
//! backend seam, and external handoff construction.
//!
//! The crate owns:
//!
//! - [`server`]: a loopback-only HTTP Range server with per-session
//!   unguessable tokens and strict request validation;
//! - [`subtitle`]: sidecar detection, encoding detection, and SRT/ASS to WebVTT
//!   conversion with hostile-input caps;
//! - [`playlist`]: pure natural-sort ordering, resume, and watched rules;
//! - [`player`]: the `PlayerBackend` seam for native Tier 2 players;
//! - [`external`]: validated per-platform external-player command construction.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod external;
#[cfg(feature = "fuzzing")]
pub mod fuzzing;
pub mod player;
pub mod playlist;
pub mod server;
pub mod subtitle;

pub use external::{ExternalLaunchError, ExternalTarget, build_external_command, command_parts};
pub use player::{
    PlayerBackend, PlayerBackendKind, PlayerError, PlayerErrorInfo, PlayerEvent, PlayerLoadRequest,
    PlayerSnapshot, PlayerStatus, PlayerSubtitleSource, PlayerTrack, PlayerTrackKind,
};
pub use playlist::{
    MediaCandidate, PlaybackEntry, WATCHED_PERCENT, build_playlist, is_playable_media, is_watched,
    natural_cmp, next_entry_index, resume_position_ms,
};
pub use server::{
    MAX_STREAM_SESSIONS, STREAM_READ_BUFFER_BYTES, StreamError, StreamReader, StreamServer,
    StreamSession, StreamSource, media_content_type,
};
pub use subtitle::{
    MAX_CUE_CHARS, MAX_SIDECAR_SUBTITLES, MAX_SUBTITLE_CUES, MAX_SUBTITLE_INPUT_BYTES,
    MAX_SUBTITLE_OUTPUT_BYTES, SidecarSubtitle, SubtitleError, SubtitleFormat, convert_to_vtt,
    decode_subtitle, detect_sidecar_subtitles, detect_subtitle_format,
};
