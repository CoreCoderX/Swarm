//! Loopback media stream server and subtitle pipeline.
//!
//! The crate owns:
//!
//! - [`server`]: a loopback-only HTTP Range server with per-session
//!   unguessable tokens and strict request validation;
//! - [`subtitle`]: sidecar detection, encoding detection, and SRT/ASS to WebVTT
//!   conversion with hostile-input caps.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod server;
pub mod subtitle;

pub use server::{
    MAX_STREAM_SESSIONS, STREAM_READ_BUFFER_BYTES, StreamError, StreamReader, StreamServer,
    StreamSession, StreamSource, media_content_type,
};
pub use subtitle::{
    MAX_CUE_CHARS, MAX_SIDECAR_SUBTITLES, MAX_SUBTITLE_CUES, MAX_SUBTITLE_INPUT_BYTES,
    MAX_SUBTITLE_OUTPUT_BYTES, SidecarSubtitle, SubtitleError, SubtitleFormat, convert_to_vtt,
    decode_subtitle, detect_sidecar_subtitles, detect_subtitle_format,
};
