//! Stored domain records and validation rules.
//!
//! All records are plain owned data; no database or keychain type appears in
//! this module. Timestamps are supplied by the caller (milliseconds since the
//! Unix epoch) so the store never reads the system clock and remains
//! deterministic under an injected clock.

use std::path::{Path, PathBuf};

use swarm_domain::{FileIndex, InfoHash};

use crate::error::StoreError;

/// Inclusive maximum length of a torrent name in Unicode scalar values.
pub const MAX_TORRENT_NAME_CHARS: usize = 1_024;

/// Inclusive maximum length of an output folder path in bytes.
pub const MAX_PATH_BYTES: usize = 32_768;

/// Inclusive maximum length of a label in Unicode scalar values.
pub const MAX_LABEL_CHARS: usize = 64;

/// Inclusive maximum length of a setting key in characters.
pub const MAX_SETTING_KEY_CHARS: usize = 128;

/// Inclusive maximum size of a setting JSON value in bytes.
pub const MAX_SETTING_VALUE_BYTES: usize = 64 * 1024;

/// Inclusive maximum length of a search query in Unicode scalar values.
pub const MAX_SEARCH_QUERY_CHARS: usize = 512;

/// Maximum number of search-history entries retained (newest kept).
pub const MAX_SEARCH_HISTORY_ENTRIES: usize = 100;

/// Metadata supplied when adding a torrent to the app-level store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTorrent {
    /// Canonical torrent info hash.
    pub info_hash: InfoHash,
    /// Display name (torrent name or user rename).
    pub name: String,
    /// Absolute output folder where the engine stores this torrent's files.
    pub output_folder: PathBuf,
    /// Time the torrent was added, in milliseconds since the Unix epoch.
    pub added_at_ms: u64,
}

impl NewTorrent {
    /// Validates every field before it reaches SQLite.
    pub fn validate(&self) -> Result<(), StoreError> {
        validate_torrent_name(&self.name)?;
        validate_output_folder(&self.output_folder)?;
        validate_u64("added_at_ms", self.added_at_ms)
    }
}

/// App-level metadata for a stored torrent.
///
/// Engine-owned data (torrent bytes, fastresume bits, runtime stats) lives in
/// `swarm-engine` persistence; this record holds only the application's own
/// metadata, labels, and queue position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentMeta {
    /// Canonical torrent info hash.
    pub info_hash: InfoHash,
    /// Display name.
    pub name: String,
    /// Absolute output folder.
    pub output_folder: PathBuf,
    /// Time the torrent was added, in milliseconds since the Unix epoch.
    pub added_at_ms: u64,
    /// Zero-based position in the queue; lower positions run first.
    pub queue_position: u64,
    /// Attached labels in canonical order (case-insensitive, then exact).
    pub labels: Vec<String>,
    /// Lifetime uploaded bytes persisted across restarts.
    pub uploaded_bytes: u64,
    /// Lifetime downloaded payload bytes persisted across restarts and used
    /// as the ratio denominator.
    pub downloaded_bytes: u64,
}

/// A label and the number of torrents that currently use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelSummary {
    /// Canonical label name.
    pub name: String,
    /// Number of torrents carrying this label.
    pub torrent_count: u64,
}

/// One recorded search query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHistoryEntry {
    /// Row identifier used to delete the entry.
    pub id: i64,
    /// Normalized query text.
    pub query: String,
    /// Time the query was last searched, in milliseconds since the Unix epoch.
    pub searched_at_ms: u64,
}

/// Resume position of one media file inside a torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackPosition {
    /// Torrent that contains the file.
    pub info_hash: InfoHash,
    /// File index inside the torrent's metadata order.
    pub file_index: FileIndex,
    /// Playback position in milliseconds.
    pub position_ms: u64,
    /// Known duration in milliseconds; zero means the duration is unknown.
    pub duration_ms: u64,
    /// Whether the file has been marked as fully watched.
    pub watched: bool,
    /// Time this position was recorded, in milliseconds since the Unix epoch.
    pub updated_at_ms: u64,
}

impl PlaybackPosition {
    /// Validates ranges and timestamps before they reach SQLite.
    pub fn validate(&self) -> Result<(), StoreError> {
        if self.duration_ms > 0 && self.position_ms > self.duration_ms {
            return Err(StoreError::InvalidInput {
                field: "position_ms",
                rule: "exceeds_duration",
            });
        }
        validate_u64("position_ms", self.position_ms)?;
        validate_u64("duration_ms", self.duration_ms)?;
        validate_u64("updated_at_ms", self.updated_at_ms)
    }
}

/// Validates a torrent display name.
pub(crate) fn validate_torrent_name(name: &str) -> Result<(), StoreError> {
    if name.is_empty() {
        return Err(StoreError::InvalidInput {
            field: "name",
            rule: "empty",
        });
    }
    if name.chars().any(char::is_control) {
        return Err(StoreError::InvalidInput {
            field: "name",
            rule: "control_character",
        });
    }
    if name.chars().count() > MAX_TORRENT_NAME_CHARS {
        return Err(StoreError::InvalidInput {
            field: "name",
            rule: "too_long",
        });
    }
    Ok(())
}

/// Validates and converts an absolute UTF-8 output folder path into its stored
/// text form.
pub(crate) fn validate_output_folder(path: &Path) -> Result<String, StoreError> {
    if path.as_os_str().is_empty() {
        return Err(StoreError::InvalidInput {
            field: "output_folder",
            rule: "empty",
        });
    }
    if !path.is_absolute() {
        return Err(StoreError::InvalidInput {
            field: "output_folder",
            rule: "relative",
        });
    }
    let text = path.to_str().ok_or(StoreError::InvalidInput {
        field: "output_folder",
        rule: "encoding",
    })?;
    if text.contains('\0') {
        return Err(StoreError::InvalidInput {
            field: "output_folder",
            rule: "nul",
        });
    }
    if text.len() > MAX_PATH_BYTES {
        return Err(StoreError::InvalidInput {
            field: "output_folder",
            rule: "too_long",
        });
    }
    Ok(text.to_owned())
}

/// Trims and validates a label, returning its stored text.
pub(crate) fn normalize_label(raw: &str) -> Result<String, StoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(StoreError::InvalidInput {
            field: "label",
            rule: "empty",
        });
    }
    if trimmed.chars().any(char::is_control) {
        return Err(StoreError::InvalidInput {
            field: "label",
            rule: "control_character",
        });
    }
    if trimmed.chars().count() > MAX_LABEL_CHARS {
        return Err(StoreError::InvalidInput {
            field: "label",
            rule: "too_long",
        });
    }
    Ok(trimmed.to_owned())
}

/// Validates a setting key and rejects keys that name secret material.
pub(crate) fn validate_setting_key(key: &str) -> Result<(), StoreError> {
    if key.is_empty() {
        return Err(StoreError::InvalidInput {
            field: "key",
            rule: "empty",
        });
    }
    if key.chars().count() > MAX_SETTING_KEY_CHARS {
        return Err(StoreError::InvalidInput {
            field: "key",
            rule: "too_long",
        });
    }
    if !key
        .chars()
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-'))
    {
        return Err(StoreError::InvalidInput {
            field: "key",
            rule: "invalid_character",
        });
    }
    // Dots separate non-empty segments; each segment must start and end with a
    // letter or digit so keys like `a..b`, `.a`, `a.`, and `a.-b` are rejected.
    let segments_valid = key.split('.').all(|segment| {
        let starts_alphanumeric = segment
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
        let ends_alphanumeric = segment
            .chars()
            .next_back()
            .is_some_and(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit());
        starts_alphanumeric && ends_alphanumeric
    });
    if !segments_valid {
        return Err(StoreError::InvalidInput {
            field: "key",
            rule: "invalid_edges",
        });
    }
    if names_secret_material(key) {
        return Err(StoreError::InvalidInput {
            field: "key",
            rule: "secret_material",
        });
    }
    Ok(())
}

/// Returns `true` when a setting key contains a segment that conventionally
/// holds API keys, tokens, passwords, or other credentials.
///
/// Secrets belong in [`crate::SecretStore`], never in SQLite. Rejecting these
/// keys here turns an accidental plaintext-storage bug into a testable error.
fn names_secret_material(key: &str) -> bool {
    const SENSITIVE: [&str; 10] = [
        "secret",
        "secrets",
        "password",
        "passwords",
        "passwd",
        "apikey",
        "credential",
        "credentials",
        "token",
        "tokens",
    ];
    let tokens: Vec<&str> = key
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.iter().any(|token| SENSITIVE.contains(token)) {
        return true;
    }
    tokens
        .windows(2)
        .any(|pair| matches!(pair, ["api" | "private", "key"]))
}

/// Validates that a setting value is bounded, well-formed JSON.
pub(crate) fn validate_setting_value(value_json: &str) -> Result<(), StoreError> {
    if value_json.len() > MAX_SETTING_VALUE_BYTES {
        return Err(StoreError::InvalidInput {
            field: "value_json",
            rule: "too_large",
        });
    }
    if serde_json::from_str::<serde_json::Value>(value_json).is_err() {
        return Err(StoreError::InvalidInput {
            field: "value_json",
            rule: "invalid_json",
        });
    }
    Ok(())
}

/// Trims and validates a search query, returning its stored text.
pub(crate) fn normalize_search_query(raw: &str) -> Result<String, StoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(StoreError::InvalidInput {
            field: "query",
            rule: "empty",
        });
    }
    if trimmed.chars().any(char::is_control) {
        return Err(StoreError::InvalidInput {
            field: "query",
            rule: "control_character",
        });
    }
    if trimmed.chars().count() > MAX_SEARCH_QUERY_CHARS {
        return Err(StoreError::InvalidInput {
            field: "query",
            rule: "too_long",
        });
    }
    Ok(trimmed.to_owned())
}

/// Ensures a `u64` value fits SQLite's signed 64-bit integer range.
pub(crate) fn validate_u64(field: &'static str, value: u64) -> Result<(), StoreError> {
    if i64::try_from(value).is_err() {
        return Err(StoreError::InvalidInput {
            field,
            rule: "out_of_range",
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_SEARCH_QUERY_CHARS, MAX_SETTING_KEY_CHARS, PlaybackPosition, names_secret_material,
        normalize_label, normalize_search_query, validate_output_folder, validate_setting_key,
        validate_setting_value, validate_torrent_name,
    };
    use std::path::Path;
    use swarm_domain::{FileIndex, InfoHash};

    #[test]
    fn labels_are_trimmed_and_bounded() {
        assert_eq!(
            normalize_label("  Movies  ").expect("valid label"),
            "Movies"
        );
        assert!(normalize_label("").is_err());
        assert!(normalize_label("   ").is_err());
        assert!(normalize_label("line\nbreak").is_err());
        assert!(normalize_label(&"a".repeat(65)).is_err());
        assert_eq!(
            normalize_label(&"a".repeat(64)).expect("max label"),
            "a".repeat(64)
        );
    }

    #[test]
    fn setting_keys_enforce_syntax_and_reject_secret_names() {
        for key in [
            "ui.theme",
            "downloads.max-active",
            "network.port",
            "prowlarr.url",
            "a",
            "a1.b_c-d",
        ] {
            assert!(
                validate_setting_key(key).is_ok(),
                "{key} should be accepted"
            );
        }
        for key in [
            "",
            ".leading",
            "trailing.",
            "Upper.case",
            "space key",
            "double..dot",
            &"a".repeat(MAX_SETTING_KEY_CHARS + 1),
        ] {
            assert!(
                validate_setting_key(key).is_err(),
                "{key} should be rejected"
            );
        }
        for key in [
            "prowlarr.api_key",
            "prowlarr.token",
            "proxy.password",
            "service.credentials",
            "secret.value",
            "auth.tokens",
            "ssl.private_key",
        ] {
            let error = validate_setting_key(key).expect_err("secret-like key rejected");
            assert!(
                matches!(
                    error,
                    crate::StoreError::InvalidInput {
                        field: "key",
                        rule: "secret_material"
                    }
                ),
                "{key} returned {error:?}"
            );
        }
        assert!(!names_secret_material("ui.show_details"));
    }

    #[test]
    fn setting_values_must_be_bounded_json() {
        assert!(validate_setting_value("null").is_ok());
        assert!(validate_setting_value("{\"download_limit\":0}").is_ok());
        assert!(validate_setting_value("\"dark\"").is_ok());
        assert!(validate_setting_value("not json").is_err());
        assert!(validate_setting_value("{\"a\":").is_err());
        let oversized = format!("\"{}\"", "x".repeat(64 * 1024));
        assert!(validate_setting_value(&oversized).is_err());
    }

    #[test]
    fn search_queries_are_trimmed_and_bounded() {
        assert_eq!(
            normalize_search_query("  linux iso  ").expect("valid query"),
            "linux iso"
        );
        assert!(normalize_search_query(" ").is_err());
        assert!(normalize_search_query("bad\tquery").is_err());
        assert!(normalize_search_query(&"q".repeat(MAX_SEARCH_QUERY_CHARS + 1)).is_err());
    }

    #[test]
    fn torrent_names_and_output_folders_are_validated() {
        assert!(validate_torrent_name("Ubuntu ISO").is_ok());
        assert!(validate_torrent_name("").is_err());
        assert!(validate_torrent_name("bad\nname").is_err());
        assert!(validate_torrent_name(&"n".repeat(1_025)).is_err());

        let absolute = if cfg!(windows) {
            Path::new(r"C:\Downloads")
        } else {
            Path::new("/downloads")
        };
        assert!(validate_output_folder(absolute).is_ok());
        assert!(validate_output_folder(Path::new("relative")).is_err());
        assert!(validate_output_folder(Path::new("")).is_err());
    }

    #[test]
    fn playback_position_rejects_position_past_known_duration() {
        let base = PlaybackPosition {
            info_hash: InfoHash::from_bytes([7; 20]),
            file_index: FileIndex::new(0),
            position_ms: 5_000,
            duration_ms: 10_000,
            watched: false,
            updated_at_ms: 1_700_000_000_000,
        };
        assert!(base.validate().is_ok());
        let mut past_end = base.clone();
        past_end.position_ms = 10_001;
        assert!(past_end.validate().is_err());
        let mut unknown_duration = base.clone();
        unknown_duration.duration_ms = 0;
        unknown_duration.position_ms = 10_001;
        assert!(unknown_duration.validate().is_ok());
        let mut too_large = base;
        too_large.updated_at_ms = u64::MAX;
        assert!(too_large.validate().is_err());
    }
}
