//! Error envelope shared by every fallible command.
//!
//! The canonical definition lives here so engine, store, core, and IPC code
//! use the same stable codes and wire shape; `swarm-ipc` re-exports it for the
//! Tauri command boundary.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Stable machine-readable code for a malformed or out-of-range request.
pub const CODE_INVALID_REQUEST: &str = "invalid_request";

/// Stable machine-readable code for an unexpected failure inside the shell.
pub const CODE_INTERNAL: &str = "internal";

/// Stable code synthesized by the UI when the shell cannot be reached at all.
///
/// This code is never produced by Rust; it is part of the contract so the UI
/// can represent framework-level rejections in the same envelope shape.
pub const CODE_IPC_UNAVAILABLE: &str = "ipc_unavailable";

/// Message key for [`CODE_INVALID_REQUEST`].
pub const MESSAGE_INVALID_REQUEST: &str = "error.ipc.invalid_request";

/// Message key for [`CODE_INTERNAL`].
pub const MESSAGE_INTERNAL: &str = "error.ipc.internal";

/// Message key for [`CODE_IPC_UNAVAILABLE`].
pub const MESSAGE_IPC_UNAVAILABLE: &str = "error.ipc.unavailable";

/// Stable code for a request that names a torrent the core does not manage.
pub const CODE_TORRENT_NOT_FOUND: &str = "torrent_not_found";

/// Message key for [`CODE_TORRENT_NOT_FOUND`].
pub const MESSAGE_TORRENT_NOT_FOUND: &str = "error.core.torrent_not_found";

/// Stable code for a request whose torrent already exists in the core.
pub const CODE_TORRENT_EXISTS: &str = "torrent_exists";

/// Message key for [`CODE_TORRENT_EXISTS`].
pub const MESSAGE_TORRENT_EXISTS: &str = "error.core.torrent_exists";

/// Stable code for a rejected magnet link.
pub const CODE_INVALID_MAGNET: &str = "invalid_magnet";

/// Message key for [`CODE_INVALID_MAGNET`].
pub const MESSAGE_INVALID_MAGNET: &str = "error.domain.invalid_magnet";

/// Stable code for a rejected torrent file path.
pub const CODE_UNSAFE_PATH: &str = "unsafe_path";

/// Message key for [`CODE_UNSAFE_PATH`].
pub const MESSAGE_UNSAFE_PATH: &str = "error.domain.unsafe_path";

/// Stable code for a rejected value outside its valid domain.
pub const CODE_INVALID_VALUE: &str = "invalid_value";

/// Message key for [`CODE_INVALID_VALUE`].
pub const MESSAGE_INVALID_VALUE: &str = "error.domain.invalid_value";

/// Stable code for an engine adapter failure.
pub const CODE_ENGINE: &str = "engine_failure";

/// Message key for [`CODE_ENGINE`].
pub const MESSAGE_ENGINE: &str = "error.engine.failure";

/// The error envelope returned by every fallible command.
///
/// Wire shape (JSON):
///
/// ```json
/// {
///   "code": "invalid_request",
///   "message_key": "error.ipc.invalid_request",
///   "details": { "field": "label", "rule": "empty" }
/// }
/// ```
///
/// The three keys keep the exact names from `TASK.md` T0.7 (`code`,
/// `message_key`, `details`); unlike payload DTOs they are not camelCased.
///
/// * `code` is a stable `snake_case` identifier. The UI may branch on it;
///   codes are never reused with a different meaning. Unknown codes must be
///   treated like `internal`.
/// * `message_key` is the i18n key of the user-facing message. Rust never sends
///   prose. The UI owns the English catalog and localizes the key.
/// * `details` is always present (`{}` when there is nothing to add). Keys and
///   values are short machine-readable tokens (field names, rule names,
///   numeric limits) that the UI may interpolate; they never contain secrets,
///   file contents, or raw peer data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct AppError {
    /// Stable machine-readable error code.
    pub code: String,
    /// i18n key for the user-facing message.
    pub message_key: String,
    /// Short machine-readable context tokens, sorted for deterministic output.
    pub details: BTreeMap<String, String>,
}

impl AppError {
    /// Creates an envelope with no details.
    #[must_use]
    pub fn new(code: impl Into<String>, message_key: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message_key: message_key.into(),
            details: BTreeMap::new(),
        }
    }

    /// Adds a short machine-readable detail entry.
    #[must_use]
    pub fn with_detail(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.details.insert(key.into(), value.into());
        self
    }

    /// Creates the envelope for an invalid command argument.
    #[must_use]
    pub fn invalid_request(field: &str, rule: &str) -> Self {
        Self::new(CODE_INVALID_REQUEST, MESSAGE_INVALID_REQUEST)
            .with_detail("field", field)
            .with_detail("rule", rule)
    }

    /// Creates the envelope for an unexpected shell-side failure.
    ///
    /// `operation` is a short machine token such as `channel_send`; raw error
    /// text never crosses the IPC boundary.
    #[must_use]
    pub fn internal(operation: &str) -> Self {
        Self::new(CODE_INTERNAL, MESSAGE_INTERNAL).with_detail("operation", operation)
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} ({})", self.code, self.message_key)
    }
}

impl std::error::Error for AppError {}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        AppError, CODE_INTERNAL, CODE_INVALID_REQUEST, MESSAGE_INTERNAL, MESSAGE_INVALID_REQUEST,
    };

    #[test]
    fn serializes_the_error_envelope_exactly() {
        let error = AppError::invalid_request("label", "empty").with_detail("limit", "64");
        let value = serde_json::to_value(&error).expect("error envelope should serialize");
        assert_eq!(
            value,
            json!({
                "code": CODE_INVALID_REQUEST,
                "message_key": MESSAGE_INVALID_REQUEST,
                "details": { "field": "label", "rule": "empty", "limit": "64" }
            })
        );
    }

    #[test]
    fn serializes_internal_errors_with_the_exact_keys() {
        let value = serde_json::to_value(AppError::internal("channel_send"))
            .expect("error envelope should serialize");
        assert_eq!(
            value,
            json!({
                "code": CODE_INTERNAL,
                "message_key": MESSAGE_INTERNAL,
                "details": { "operation": "channel_send" }
            })
        );
    }

    #[test]
    fn details_is_always_present_and_unknown_fields_are_ignored() {
        let parsed: AppError = serde_json::from_value(json!({
            "code": "invalid_request",
            "message_key": "error.ipc.invalid_request",
            "details": {},
            "futureField": true
        }))
        .expect("envelope should deserialize");
        assert_eq!(parsed.code, "invalid_request");
        assert_eq!(parsed.message_key, "error.ipc.invalid_request");
        assert!(parsed.details.is_empty());
        let round_trip = serde_json::to_value(&parsed).expect("envelope should serialize");
        assert_eq!(round_trip.get("details"), Some(&json!({})));
    }
}
