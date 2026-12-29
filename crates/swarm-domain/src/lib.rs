//! Pure domain model for Swarm.
//!
//! This crate owns the vocabulary shared by every other Rust crate:
//! identifiers, unit newtypes, repository-independent error envelopes,
//! domain validation errors, torrent state, magnet parsing, path
//! sanitization, and redacted secrets.
//!
//! It performs no IO, spawns no tasks, and depends only on pure libraries
//! (`serde`, `thiserror`, `url`, `hex`) so it can be used from synchronous and
//! asynchronous code alike and tested deterministically.

#![forbid(unsafe_code)]

mod error;
mod ids;
mod magnet;
mod net;
mod path;
mod secret;
mod torrent;
mod value;

pub use error::{
    AppError, CODE_ENGINE, CODE_INTERNAL, CODE_INVALID_MAGNET, CODE_INVALID_REQUEST,
    CODE_INVALID_VALUE, CODE_IPC_UNAVAILABLE, CODE_TORRENT_EXISTS, CODE_TORRENT_NOT_FOUND,
    CODE_UNSAFE_PATH, MESSAGE_ENGINE, MESSAGE_INTERNAL, MESSAGE_INVALID_MAGNET,
    MESSAGE_INVALID_REQUEST, MESSAGE_INVALID_VALUE, MESSAGE_IPC_UNAVAILABLE,
    MESSAGE_TORRENT_EXISTS, MESSAGE_TORRENT_NOT_FOUND, MESSAGE_UNSAFE_PATH,
};
pub use ids::{FileIndex, InfoHash, InfoHashError, TorrentId, TorrentIdError};
pub use magnet::{MAX_MAGNET_BYTES, MAX_MAGNET_TRACKERS, MagnetError, MagnetLink};
pub use net::{
    MAX_HTTP_REDIRECTS, PublicUrlError, is_forbidden_hostname, is_public_ip, is_public_socket_addr,
    validate_public_http_url,
};
pub use path::{
    MAX_COMPONENT_BYTES, MAX_PATH_COMPONENTS, PathError, SafeRelativePath, ensure_within_root,
    resolve_download_target, sanitize_path,
};
pub use secret::Secret;
pub use torrent::TorrentState;
pub use value::{Bytes, Percent, PercentError, RATIO_MAX_HUNDREDTHS, Rate, Ratio, RatioError};
