//! Application update settings, status, and stream DTOs.
//!
//! The updater is off by default, reports fail-closed states when the build is
//! not provisioned with a signing key and channel endpoint, and never exposes
//! raw plugin or network errors to the UI. Release notes and version strings
//! arrive from a remote release manifest and are sanitized before crossing the
//! wire: control characters, bidi/format controls, and unbounded text are
//! stripped here.

use serde::{Deserialize, Serialize};
use specta::Type;
use swarm_core::{UpdateChannel, UpdateSettings};
use swarm_domain::AppError;

/// Error code when the build has no valid update key or endpoint configured.
pub const CODE_UPDATE_UNCONFIGURED: &str = "update_unconfigured";
/// Message key for [`CODE_UPDATE_UNCONFIGURED`].
pub const MESSAGE_UPDATE_UNCONFIGURED: &str = "error.update.unconfigured";
/// Error code when updates are disabled in settings.
pub const CODE_UPDATE_DISABLED: &str = "update_disabled";
/// Message key for [`CODE_UPDATE_DISABLED`].
pub const MESSAGE_UPDATE_DISABLED: &str = "error.update.disabled";
/// Error code when updates are unsupported on this platform or network policy.
pub const CODE_UPDATE_UNSUPPORTED: &str = "update_unsupported";
/// Message key for [`CODE_UPDATE_UNSUPPORTED`].
pub const MESSAGE_UPDATE_UNSUPPORTED: &str = "error.update.unsupported";
/// Error code when an update check fails.
pub const CODE_UPDATE_CHECK_FAILED: &str = "update_check_failed";
/// Message key for [`CODE_UPDATE_CHECK_FAILED`].
pub const MESSAGE_UPDATE_CHECK_FAILED: &str = "error.update.check_failed";
/// Error code when downloading an update fails.
pub const CODE_UPDATE_DOWNLOAD_FAILED: &str = "update_download_failed";
/// Message key for [`CODE_UPDATE_DOWNLOAD_FAILED`].
pub const MESSAGE_UPDATE_DOWNLOAD_FAILED: &str = "error.update.download_failed";
/// Error code when installing an update fails.
pub const CODE_UPDATE_INSTALL_FAILED: &str = "update_install_failed";
/// Message key for [`CODE_UPDATE_INSTALL_FAILED`].
pub const MESSAGE_UPDATE_INSTALL_FAILED: &str = "error.update.install_failed";
/// Error code when an in-progress update operation is cancelled.
pub const CODE_UPDATE_CANCELLED: &str = "update_cancelled";
/// Message key for [`CODE_UPDATE_CANCELLED`].
pub const MESSAGE_UPDATE_CANCELLED: &str = "error.update.cancelled";
/// Error code when another update operation is already active.
pub const CODE_UPDATE_BUSY: &str = "update_busy";
/// Message key for [`CODE_UPDATE_BUSY`].
pub const MESSAGE_UPDATE_BUSY: &str = "error.update.busy";
/// Error code when an update command is not valid for the current phase.
pub const CODE_UPDATE_NOT_READY: &str = "update_not_ready";
/// Message key for [`CODE_UPDATE_NOT_READY`].
pub const MESSAGE_UPDATE_NOT_READY: &str = "error.update.not_ready";

/// Rule token for an unconfigured updater.
pub const RULE_UPDATE_UNCONFIGURED: &str = "unconfigured";
/// Rule token for an unsupported updater operation.
pub const RULE_UPDATE_UNSUPPORTED: &str = "unsupported";
/// Rule token for updates disabled in settings.
pub const RULE_UPDATE_DISABLED: &str = "disabled";
/// Rule token for a network failure.
pub const RULE_UPDATE_NETWORK: &str = "network";
/// Rule token for a network timeout.
pub const RULE_UPDATE_TIMEOUT: &str = "timeout";
/// Rule token for a non-success HTTP response.
pub const RULE_UPDATE_HTTP: &str = "http";
/// Rule token for a malformed or unsafe release response.
pub const RULE_UPDATE_INVALID_RESPONSE: &str = "invalid_response";
/// Rule token for a failed update signature verification.
pub const RULE_UPDATE_SIGNATURE: &str = "signature";
/// Rule token for an unsupported update artifact format.
pub const RULE_UPDATE_UNSUPPORTED_FORMAT: &str = "unsupported_format";
/// Rule token for an artifact that exceeds the download size cap.
pub const RULE_UPDATE_DOWNLOAD_SIZE: &str = "download_size";
/// Rule token when interface binding is not available for update requests.
pub const RULE_UPDATE_INTERFACE_UNSUPPORTED: &str = "interface_unsupported";
/// Rule token for an OS installer failure.
pub const RULE_UPDATE_INSTALL: &str = "install";
/// Rule token when another update operation is active.
pub const RULE_UPDATE_BUSY: &str = "busy";
/// Rule token when the updater is not in a phase that accepts the action.
pub const RULE_UPDATE_NOT_READY: &str = "not_ready";
/// Rule token when an update operation was cancelled.
pub const RULE_UPDATE_CANCELLED: &str = "cancelled";

/// Maximum characters kept for an update version string.
pub const MAX_UPDATE_VERSION_CHARS: usize = 64;
/// Maximum characters kept for update release notes.
pub const MAX_UPDATE_RELEASE_NOTES_CHARS: usize = 4_000;
/// Maximum characters kept for an update release date.
pub const MAX_UPDATE_RELEASE_DATE_CHARS: usize = 64;

/// Release channel DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannelDto {
    /// Stable releases only.
    Stable,
    /// Beta releases (may include pre-releases).
    Beta,
}

impl From<UpdateChannel> for UpdateChannelDto {
    fn from(channel: UpdateChannel) -> Self {
        match channel {
            UpdateChannel::Stable => Self::Stable,
            UpdateChannel::Beta => Self::Beta,
        }
    }
}

impl From<UpdateChannelDto> for UpdateChannel {
    fn from(channel: UpdateChannelDto) -> Self {
        match channel {
            UpdateChannelDto::Stable => Self::Stable,
            UpdateChannelDto::Beta => Self::Beta,
        }
    }
}

/// Update preferences DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsDto {
    /// Whether the user has enabled update checks.
    pub enabled: bool,
    /// Release channel queried when the user checks for updates.
    pub channel: UpdateChannelDto,
}

/// Converts update preferences from their DTO.
#[must_use]
pub fn update_settings_from_dto(dto: UpdateSettingsDto) -> UpdateSettings {
    UpdateSettings {
        enabled: dto.enabled,
        channel: dto.channel.into(),
    }
}

/// Converts update preferences into their wire DTO.
#[must_use]
pub const fn update_settings_to_dto(settings: &UpdateSettings) -> UpdateSettingsDto {
    UpdateSettingsDto {
        enabled: settings.enabled,
        channel: match settings.channel {
            UpdateChannel::Stable => UpdateChannelDto::Stable,
            UpdateChannel::Beta => UpdateChannelDto::Beta,
        },
    }
}

/// Lifecycle phase of the updater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhaseDto {
    /// Updates are disabled in settings.
    Disabled,
    /// The build has no valid update key or endpoint configured.
    Unconfigured,
    /// Updates are unsupported on this platform.
    Unsupported,
    /// Enabled and ready to check.
    Idle,
    /// A release manifest is being fetched.
    Checking,
    /// The current release is the newest on the selected channel.
    UpToDate,
    /// A newer release is available.
    Available,
    /// The update artifact is being downloaded and verified.
    Downloading,
    /// The download is verified and ready to install.
    Ready,
    /// The platform installer is running.
    Installing,
    /// The last operation failed; details are in `error`.
    Error,
}

/// Live update status DTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusDto {
    /// Current lifecycle phase.
    pub phase: UpdatePhaseDto,
    /// Version of the running application.
    pub current_version: String,
    /// Newer version announced by the selected channel, when known.
    pub available_version: Option<String>,
    /// Release notes for the available update, sanitized as plain text.
    pub release_notes: Option<String>,
    /// Release publish date for the available update, when supplied.
    pub release_date: Option<String>,
    /// Bytes downloaded for the available update so far.
    #[specta(type = specta_typescript::Number)]
    pub downloaded_bytes: u64,
    /// Total artifact size when announced by the server.
    #[specta(type = Option<specta_typescript::Number>)]
    pub total_bytes: Option<u64>,
    /// Last operation failure for the `error` phase.
    pub error: Option<AppError>,
}

/// Payload of an [`crate::EventEnvelope`] on the update channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum UpdateStreamEvent {
    /// First message on the channel; replaces the update projection.
    Snapshot {
        /// Current update status.
        status: UpdateStatusDto,
    },
    /// Update status changed (state transition or coalesced progress).
    Status {
        /// Current update status.
        status: UpdateStatusDto,
    },
}

/// Sanitizes a remote version string for display.
///
/// Control and bidi/format characters are removed, whitespace is trimmed, and
/// the result is bounded to [`MAX_UPDATE_VERSION_CHARS`] characters. Empty
/// results become `None`.
#[must_use]
pub fn sanitize_update_version(raw: &str) -> Option<String> {
    sanitize_bounded(raw, MAX_UPDATE_VERSION_CHARS, false)
}

/// Sanitizes remote release notes for plain-text display.
///
/// Line endings are normalized to `\n`, control and bidi/format characters are
/// removed, tabs become spaces, and the result is bounded to
/// [`MAX_UPDATE_RELEASE_NOTES_CHARS`] characters. Empty results become `None`.
#[must_use]
pub fn sanitize_update_release_notes(raw: &str) -> Option<String> {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    sanitize_bounded(&normalized, MAX_UPDATE_RELEASE_NOTES_CHARS, true)
}

/// Sanitizes a remote release date string for display.
///
/// Control and bidi/format characters are removed, whitespace is trimmed, and
/// the result is bounded to [`MAX_UPDATE_RELEASE_DATE_CHARS`] characters.
/// Empty results become `None`.
#[must_use]
pub fn sanitize_update_release_date(raw: &str) -> Option<String> {
    sanitize_bounded(raw, MAX_UPDATE_RELEASE_DATE_CHARS, false)
}

fn sanitize_bounded(raw: &str, max_chars: usize, allow_newlines: bool) -> Option<String> {
    let mut out = String::new();
    let mut count = 0;
    for character in raw.chars() {
        if count >= max_chars {
            break;
        }
        if character == '\n' {
            if allow_newlines {
                out.push('\n');
                count += 1;
            }
            continue;
        }
        if character == '\t' {
            if allow_newlines {
                out.push(' ');
                count += 1;
            }
            continue;
        }
        if character.is_control() || is_format_or_bidi_control(character) {
            continue;
        }
        out.push(character);
        count += 1;
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn is_format_or_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Builds the unconfigured-updater error envelope.
#[must_use]
pub fn update_unconfigured() -> AppError {
    AppError::new(CODE_UPDATE_UNCONFIGURED, MESSAGE_UPDATE_UNCONFIGURED)
        .with_detail("rule", RULE_UPDATE_UNCONFIGURED)
}

/// Builds the updates-disabled error envelope.
#[must_use]
pub fn update_disabled() -> AppError {
    AppError::new(CODE_UPDATE_DISABLED, MESSAGE_UPDATE_DISABLED)
        .with_detail("rule", RULE_UPDATE_DISABLED)
}

/// Builds the unsupported-updater error envelope.
#[must_use]
pub fn update_unsupported(rule: &'static str) -> AppError {
    AppError::new(CODE_UPDATE_UNSUPPORTED, MESSAGE_UPDATE_UNSUPPORTED).with_detail("rule", rule)
}

/// Builds an update-check failure envelope with a stable rule token.
#[must_use]
pub fn update_check_failed(rule: &'static str) -> AppError {
    AppError::new(CODE_UPDATE_CHECK_FAILED, MESSAGE_UPDATE_CHECK_FAILED).with_detail("rule", rule)
}

/// Builds an update-download failure envelope with a stable rule token.
#[must_use]
pub fn update_download_failed(rule: &'static str) -> AppError {
    AppError::new(CODE_UPDATE_DOWNLOAD_FAILED, MESSAGE_UPDATE_DOWNLOAD_FAILED)
        .with_detail("rule", rule)
}

/// Builds an update-install failure envelope with a stable rule token.
#[must_use]
pub fn update_install_failed(rule: &'static str) -> AppError {
    AppError::new(CODE_UPDATE_INSTALL_FAILED, MESSAGE_UPDATE_INSTALL_FAILED)
        .with_detail("rule", rule)
}

/// Builds the update-cancelled error envelope.
#[must_use]
pub fn update_cancelled() -> AppError {
    AppError::new(CODE_UPDATE_CANCELLED, MESSAGE_UPDATE_CANCELLED)
        .with_detail("rule", RULE_UPDATE_CANCELLED)
}

/// Builds the update-busy error envelope.
#[must_use]
pub fn update_busy() -> AppError {
    AppError::new(CODE_UPDATE_BUSY, MESSAGE_UPDATE_BUSY).with_detail("rule", RULE_UPDATE_BUSY)
}

/// Builds the update-not-ready error envelope.
#[must_use]
pub fn update_not_ready() -> AppError {
    AppError::new(CODE_UPDATE_NOT_READY, MESSAGE_UPDATE_NOT_READY)
        .with_detail("rule", RULE_UPDATE_NOT_READY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_convert_between_core_and_dto() {
        for channel in [UpdateChannel::Stable, UpdateChannel::Beta] {
            let settings = UpdateSettings {
                enabled: true,
                channel,
            };
            let dto = update_settings_to_dto(&settings);
            assert!(dto.enabled);
            assert_eq!(update_settings_from_dto(dto), settings);
        }
        assert_eq!(
            serde_json::to_string(&UpdateSettingsDto {
                enabled: false,
                channel: UpdateChannelDto::Stable,
            })
            .expect("serialize settings"),
            r#"{"enabled":false,"channel":"stable"}"#
        );
    }

    #[test]
    fn sanitizers_strip_controls_bidi_and_bound_text() {
        assert_eq!(
            sanitize_update_version("  1.2.3\u{202e}\u{0007}  "),
            Some("1.2.3".to_owned())
        );
        assert_eq!(sanitize_update_version(" \n\t "), None);

        let notes =
            sanitize_update_release_notes("Line 1\r\nLine 2\rLine 3\u{202e}\u{0007}\tTabbed");
        assert_eq!(notes, Some("Line 1\nLine 2\nLine 3 Tabbed".to_owned()));
        let long = "a".repeat(MAX_UPDATE_RELEASE_NOTES_CHARS + 50);
        assert_eq!(
            sanitize_update_release_notes(&long)
                .expect("bounded")
                .chars()
                .count(),
            MAX_UPDATE_RELEASE_NOTES_CHARS
        );
        assert_eq!(
            sanitize_update_release_date("2026-12-31\u{200f}T00:00:00Z"),
            Some("2026-12-31T00:00:00Z".to_owned())
        );
    }

    #[test]
    fn update_errors_carry_only_stable_codes_and_rule_tokens() {
        assert_eq!(update_unconfigured().code, CODE_UPDATE_UNCONFIGURED);
        assert_eq!(
            update_unconfigured()
                .details
                .get("rule")
                .map(String::as_str),
            Some(RULE_UPDATE_UNCONFIGURED)
        );
        assert_eq!(update_disabled().code, CODE_UPDATE_DISABLED);
        assert_eq!(update_busy().code, CODE_UPDATE_BUSY);
        assert_eq!(update_not_ready().code, CODE_UPDATE_NOT_READY);
        assert_eq!(update_cancelled().code, CODE_UPDATE_CANCELLED);
        assert_eq!(
            update_unsupported(RULE_UPDATE_INTERFACE_UNSUPPORTED).code,
            CODE_UPDATE_UNSUPPORTED
        );
        assert_eq!(
            update_check_failed(RULE_UPDATE_NETWORK)
                .details
                .get("rule")
                .map(String::as_str),
            Some(RULE_UPDATE_NETWORK)
        );
        assert_eq!(
            update_download_failed(RULE_UPDATE_DOWNLOAD_SIZE).code,
            CODE_UPDATE_DOWNLOAD_FAILED
        );
        assert_eq!(
            update_install_failed(RULE_UPDATE_INSTALL).code,
            CODE_UPDATE_INSTALL_FAILED
        );
    }

    #[test]
    fn status_and_stream_events_use_camel_case_wire_fields() {
        let status = UpdateStatusDto {
            phase: UpdatePhaseDto::UpToDate,
            current_version: "0.1.0".to_owned(),
            available_version: None,
            release_notes: None,
            release_date: None,
            downloaded_bytes: 0,
            total_bytes: None,
            error: None,
        };
        let json = serde_json::to_value(UpdateStreamEvent::Snapshot {
            status: status.clone(),
        })
        .expect("serialize event");
        assert_eq!(
            json,
            serde_json::json!({
                "type": "snapshot",
                "status": {
                    "phase": "up_to_date",
                    "currentVersion": "0.1.0",
                    "availableVersion": null,
                    "releaseNotes": null,
                    "releaseDate": null,
                    "downloadedBytes": 0,
                    "totalBytes": null,
                    "error": null
                }
            })
        );
        let status_json =
            serde_json::to_value(UpdateStreamEvent::Status { status }).expect("serialize status");
        assert_eq!(
            status_json.get("type").and_then(serde_json::Value::as_str),
            Some("status")
        );
    }
}
