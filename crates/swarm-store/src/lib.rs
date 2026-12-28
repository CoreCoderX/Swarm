//! SQLite persistence, schema migrations, and OS-keychain secrets for Swarm.
//!
//! This crate owns the [`Store`] and [`SecretStore`] seams used by
//! `swarm-core`:
//!
//! - [`SqliteStore`] implements [`Store`] over bundled SQLite with WAL mode,
//!   full synchronous durability, forward-only versioned migrations, and
//!   quarantine-based recovery from corrupt database files.
//! - [`DesktopSecretStore`] implements [`SecretStore`] over the operating
//!   system keychain on Windows, macOS, and Linux. It is absent on Android;
//!   T7.1 adds an Android Keystore implementation behind the same trait and
//!   there is deliberately no stub or plaintext fallback.
//!
//! No SQLite or keyring type appears in a public signature, and secrets are
//! never stored in SQLite, logged, or included in error values.

#![forbid(unsafe_code)]

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
mod desktop;
mod error;
mod migrations;
mod model;
mod secret;
mod sqlite;
mod store;

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub use desktop::{DesktopSecretStore, KEYCHAIN_SERVICE};
pub use error::{DatabaseErrorKind, SecretError, SecretKeyError, StoreError};
pub use migrations::CURRENT_SCHEMA_VERSION;
pub use model::{
    LabelSummary, MAX_LABEL_CHARS, MAX_PATH_BYTES, MAX_SEARCH_HISTORY_ENTRIES,
    MAX_SEARCH_QUERY_CHARS, MAX_SETTING_KEY_CHARS, MAX_SETTING_VALUE_BYTES, MAX_TORRENT_NAME_CHARS,
    NewTorrent, PlaybackPosition, SearchHistoryEntry, TorrentMeta,
};
pub use secret::{
    MAX_SECRET_BYTES, MAX_SECRET_KEY_CHARS, SecretKey, SecretStore, validate_secret_value,
};
pub use sqlite::{OpenReport, Recovery, RecoveryReason, SqliteStore};
pub use store::Store;
