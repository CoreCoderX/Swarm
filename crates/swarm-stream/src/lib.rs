//! Loopback media stream server for active playback sessions.
//!
//! The crate owns [`server`]: a loopback-only HTTP Range server with
//! per-session unguessable tokens and strict request validation.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod server;

pub use server::{
    MAX_STREAM_SESSIONS, STREAM_READ_BUFFER_BYTES, StreamError, StreamReader, StreamServer,
    StreamSession, StreamSource, media_content_type,
};
