//! Desktop shell integration DTOs: desktop preferences, localized shell
//! labels, and external torrent sources opened through the OS (`magnet:` links
//! and `.torrent` file associations).
//!
//! Shell labels (tray menu, tray tooltip, notification templates) are supplied
//! by the UI localization catalog through `desktop_set_labels` so Rust never
//! carries user-facing prose. External sources come from untrusted operating
//! system arguments and are validated here before the shell queues them for
//! the UI: magnets must parse as BEP 9 links, and files must be `.torrent`
//! bytes within the same bound as the add-torrent command.

use std::path::Path;

use serde::{Deserialize, Serialize};
use specta::Type;
use swarm_core::DesktopSettings;
use swarm_domain::{AppError, CODE_INVALID_MAGNET, MESSAGE_INVALID_MAGNET, MagnetLink};

use crate::torrent::MAX_TORRENT_FILE_DTO_BYTES;

/// Error code when the OS login-item registration could not be updated.
pub const CODE_DESKTOP_AUTOSTART_FAILED: &str = "desktop_autostart_failed";
/// Message key for [`CODE_DESKTOP_AUTOSTART_FAILED`].
pub const MESSAGE_DESKTOP_AUTOSTART_FAILED: &str = "error.desktop.autostart_failed";

/// Maximum characters accepted for a tray label or tooltip.
pub const MAX_SHELL_LABEL_CHARS: usize = 120;
/// Maximum characters accepted for a notification title or body template.
pub const MAX_NOTIFICATION_TEMPLATE_CHARS: usize = 240;
/// Maximum characters kept in a rendered notification line.
pub const MAX_NOTIFICATION_RENDERED_CHARS: usize = 512;
/// Placeholder replaced with the torrent display name in notification templates.
pub const NOTIFICATION_NAME_PLACEHOLDER: &str = "{name}";
/// Maximum characters accepted for an opened `.torrent` file name.
pub const MAX_EXTERNAL_FILE_NAME_CHARS: usize = 255;

/// Platform family the UI is running on.
///
/// Desktop-only integrations (tray, login item, OS notifications, file and
/// link associations) are compiled for Windows, macOS, and Linux; Android has
/// its own notification and intent handling that the UI gates explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum AppPlatformDto {
    /// Desktop shell on Windows, macOS, or Linux.
    Desktop,
    /// Android mobile shell.
    Android,
    /// Linux desktop shell running inside a Flatpak sandbox.
    Flatpak,
}

/// Returns the platform family this process is compiled for.
#[cfg(target_os = "android")]
#[must_use]
pub const fn current_platform() -> AppPlatformDto {
    AppPlatformDto::Android
}

/// Returns the platform family this process is running on.
///
/// On Linux, a non-empty `FLATPAK_ID` environment variable (set by Flatpak for
/// every sandboxed process) selects [`AppPlatformDto::Flatpak`].
#[cfg(all(target_os = "linux", not(target_os = "android")))]
#[must_use]
pub fn current_platform() -> AppPlatformDto {
    platform_from_flatpak_env(std::env::var_os("FLATPAK_ID").as_deref())
}

/// Maps the `FLATPAK_ID` environment value to a platform family.
///
/// Split from [`current_platform`] so the sandbox rule is testable on every
/// host.
#[cfg(any(test, all(target_os = "linux", not(target_os = "android"))))]
fn platform_from_flatpak_env(flatpak_id: Option<&std::ffi::OsStr>) -> AppPlatformDto {
    match flatpak_id {
        Some(value) if !value.is_empty() => AppPlatformDto::Flatpak,
        _ => AppPlatformDto::Desktop,
    }
}

/// Returns the platform family this process was compiled for.
#[cfg(not(any(target_os = "android", target_os = "linux")))]
#[must_use]
pub const fn current_platform() -> AppPlatformDto {
    AppPlatformDto::Desktop
}

/// Desktop shell integration preferences DTO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSettingsDto {
    /// Whether the shell registers the app to launch at login.
    pub start_on_login: bool,
    /// Whether closing the main window hides it to the tray instead of exiting.
    pub hide_to_tray_on_close: bool,
}

/// Converts desktop preferences from their DTO.
#[must_use]
pub fn desktop_from_dto(dto: DesktopSettingsDto) -> DesktopSettings {
    DesktopSettings {
        start_on_login: dto.start_on_login,
        hide_to_tray_on_close: dto.hide_to_tray_on_close,
    }
}

/// Converts desktop preferences into their wire DTO.
#[must_use]
pub const fn desktop_to_dto(settings: &DesktopSettings) -> DesktopSettingsDto {
    DesktopSettingsDto {
        start_on_login: settings.start_on_login,
        hide_to_tray_on_close: settings.hide_to_tray_on_close,
    }
}

/// Localized labels the UI supplies for OS-level shell surfaces.
///
/// Notification title and body are templates where [`NOTIFICATION_NAME_PLACEHOLDER`]
/// is replaced with the completed torrent's display name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ShellLabelsDto {
    /// Tooltip shown when hovering the tray icon.
    pub tray_tooltip: String,
    /// Tray menu entry that shows and focuses the main window.
    pub tray_show: String,
    /// Tray menu entry that quits the application.
    pub tray_quit: String,
    /// Completion notification title template.
    pub notification_title: String,
    /// Completion notification body template.
    pub notification_body: String,
}

/// Validates shell labels: every label is non-empty, bounded, and free of
/// control characters.
///
/// # Errors
///
/// Returns [`AppError::invalid_request`] with the offending field and rule.
pub fn validate_shell_labels(labels: &ShellLabelsDto) -> Result<(), AppError> {
    validate_label("tray_tooltip", &labels.tray_tooltip, MAX_SHELL_LABEL_CHARS)?;
    validate_label("tray_show", &labels.tray_show, MAX_SHELL_LABEL_CHARS)?;
    validate_label("tray_quit", &labels.tray_quit, MAX_SHELL_LABEL_CHARS)?;
    validate_label(
        "notification_title",
        &labels.notification_title,
        MAX_NOTIFICATION_TEMPLATE_CHARS,
    )?;
    validate_label(
        "notification_body",
        &labels.notification_body,
        MAX_NOTIFICATION_TEMPLATE_CHARS,
    )
}

fn validate_label(field: &str, value: &str, max_chars: usize) -> Result<(), AppError> {
    if value.trim().is_empty() {
        return Err(AppError::invalid_request(field, "empty"));
    }
    if value.chars().count() > max_chars {
        return Err(AppError::invalid_request(field, "too_long"));
    }
    if value.chars().any(char::is_control) {
        return Err(AppError::invalid_request(field, "control_chars"));
    }
    Ok(())
}

/// Renders one notification line by substituting the torrent display name for
/// [`NOTIFICATION_NAME_PLACEHOLDER`].
///
/// The name is torrent-controlled text: control characters are stripped and
/// the rendered line is bounded to [`MAX_NOTIFICATION_RENDERED_CHARS`]. The
/// substitution is single-pass, so a name that itself contains the placeholder
/// is not expanded again.
#[must_use]
pub fn render_notification(template: &str, name: &str) -> String {
    let safe_name: String = name
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let rendered = template.replace(NOTIFICATION_NAME_PLACEHOLDER, &safe_name);
    rendered
        .chars()
        .take(MAX_NOTIFICATION_RENDERED_CHARS)
        .collect()
}

/// One external torrent source opened through the OS.
///
/// `kind` is `magnet` (with `text` set) or `file` (with `file_name` and
/// `file_bytes` set). The unused fields are `None`/empty after validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSourceDto {
    /// `magnet` or `file`.
    pub kind: String,
    /// Magnet URI text for `magnet` sources; empty for files.
    pub text: String,
    /// Base file name for `file` sources; `null` for magnets.
    pub file_name: Option<String>,
    /// Raw `.torrent` bytes for `file` sources; `null` for magnets.
    pub file_bytes: Option<Vec<u8>>,
}

impl ExternalSourceDto {
    /// Builds a validated `magnet` source from a URI string.
    ///
    /// # Errors
    ///
    /// Returns `invalid_magnet` when the URI does not parse.
    pub fn magnet(raw: &str) -> Result<Self, AppError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(AppError::invalid_request("source", "empty"));
        }
        let link = MagnetLink::parse(trimmed).map_err(|error| {
            AppError::new(CODE_INVALID_MAGNET, MESSAGE_INVALID_MAGNET)
                .with_detail("rule", error.rule())
        })?;
        Ok(Self {
            kind: "magnet".to_owned(),
            text: link.to_string(),
            file_name: None,
            file_bytes: None,
        })
    }

    /// Builds a validated `file` source from a base name and bytes.
    ///
    /// # Errors
    ///
    /// Returns `invalid_request` when the name is empty, over-long, contains a
    /// path separator or control character, or does not end in `.torrent`, or
    /// when the bytes are empty or exceed [`MAX_TORRENT_FILE_DTO_BYTES`].
    pub fn torrent_file(name: &str, bytes: Vec<u8>) -> Result<Self, AppError> {
        let dto = Self {
            kind: "file".to_owned(),
            text: String::new(),
            file_name: Some(name.to_owned()),
            file_bytes: Some(bytes),
        };
        validate_external_source(&dto)
    }
}

/// Validates and normalizes an external source, returning a canonical DTO.
///
/// # Errors
///
/// Returns `invalid_request` or `invalid_magnet` error envelopes for malformed
/// or oversized sources.
pub fn validate_external_source(dto: &ExternalSourceDto) -> Result<ExternalSourceDto, AppError> {
    match dto.kind.as_str() {
        "magnet" => {
            if dto.file_name.is_some() || dto.file_bytes.is_some() {
                return Err(AppError::invalid_request("file", "unexpected"));
            }
            ExternalSourceDto::magnet(&dto.text)
        }
        "file" => {
            if !dto.text.is_empty() {
                return Err(AppError::invalid_request("text", "unexpected"));
            }
            let Some(name) = dto.file_name.as_deref() else {
                return Err(AppError::invalid_request("file_name", "missing"));
            };
            validate_torrent_file_name(name)?;
            let Some(bytes) = dto.file_bytes.as_deref() else {
                return Err(AppError::invalid_request("file", "missing"));
            };
            if bytes.is_empty() {
                return Err(AppError::invalid_request("file", "empty"));
            }
            if bytes.len() > MAX_TORRENT_FILE_DTO_BYTES {
                return Err(AppError::invalid_request("file", "too_large"));
            }
            Ok(ExternalSourceDto {
                kind: "file".to_owned(),
                text: String::new(),
                file_name: Some(name.to_owned()),
                file_bytes: Some(bytes.to_vec()),
            })
        }
        _ => Err(AppError::invalid_request("kind", "invalid")),
    }
}

fn validate_torrent_file_name(name: &str) -> Result<(), AppError> {
    if name.trim().is_empty() {
        return Err(AppError::invalid_request("file_name", "empty"));
    }
    if name.chars().count() > MAX_EXTERNAL_FILE_NAME_CHARS {
        return Err(AppError::invalid_request("file_name", "too_long"));
    }
    if name.chars().any(char::is_control) {
        return Err(AppError::invalid_request("file_name", "control_chars"));
    }
    if name.contains(['/', '\\']) {
        return Err(AppError::invalid_request("file_name", "separator"));
    }
    let has_torrent_extension = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("torrent"));
    if !has_torrent_extension {
        return Err(AppError::invalid_request("file_name", "extension"));
    }
    Ok(())
}

/// Payload of an [`crate::EventEnvelope`] on the external-source channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExternalSourceEvent {
    /// First message on a channel; replaces the pending queue.
    Snapshot {
        /// Sources queued before the UI subscribed, oldest first.
        pending: Vec<ExternalSourceDto>,
    },
    /// One source opened after the snapshot.
    Source {
        /// Validated external source.
        source: ExternalSourceDto,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_labels() -> ShellLabelsDto {
        ShellLabelsDto {
            tray_tooltip: "Swarm".to_owned(),
            tray_show: "Show Swarm".to_owned(),
            tray_quit: "Quit Swarm".to_owned(),
            notification_title: "Download complete".to_owned(),
            notification_body: "{name} finished downloading.".to_owned(),
        }
    }

    #[test]
    fn desktop_settings_round_trip() {
        let settings = DesktopSettings {
            start_on_login: true,
            hide_to_tray_on_close: true,
        };
        let dto = desktop_to_dto(&settings);
        assert!(dto.start_on_login);
        assert!(dto.hide_to_tray_on_close);
        assert_eq!(desktop_from_dto(dto), settings);
        let defaults = desktop_to_dto(&DesktopSettings::default());
        assert!(!defaults.start_on_login);
        assert!(!defaults.hide_to_tray_on_close);
    }

    #[test]
    fn shell_labels_validate_bounds_and_control_characters() {
        assert_eq!(validate_shell_labels(&valid_labels()), Ok(()));
        for (mutate, field, rule) in [
            (
                (|labels: &mut ShellLabelsDto| labels.tray_tooltip = "   ".to_owned())
                    as fn(&mut ShellLabelsDto),
                "tray_tooltip",
                "empty",
            ),
            (
                |labels: &mut ShellLabelsDto| {
                    labels.tray_show = "x".repeat(MAX_SHELL_LABEL_CHARS + 1);
                },
                "tray_show",
                "too_long",
            ),
            (
                |labels: &mut ShellLabelsDto| labels.tray_quit = "Quit\nSwarm".to_owned(),
                "tray_quit",
                "control_chars",
            ),
            (
                |labels: &mut ShellLabelsDto| {
                    labels.notification_title = "\t".to_owned();
                },
                "notification_title",
                "empty",
            ),
            (
                |labels: &mut ShellLabelsDto| {
                    labels.notification_body = "y".repeat(MAX_NOTIFICATION_TEMPLATE_CHARS + 1);
                },
                "notification_body",
                "too_long",
            ),
        ] {
            let mut labels = valid_labels();
            mutate(&mut labels);
            let error = validate_shell_labels(&labels).expect_err("invalid labels");
            assert_eq!(error.code, swarm_domain::CODE_INVALID_REQUEST);
            assert_eq!(error.details.get("field").map(String::as_str), Some(field));
            assert_eq!(error.details.get("rule").map(String::as_str), Some(rule));
        }
    }

    #[test]
    fn platform_dto_serializes_lowercase_and_matches_target() {
        assert_eq!(
            serde_json::to_string(&AppPlatformDto::Desktop).expect("serialize desktop"),
            "\"desktop\""
        );
        assert_eq!(
            serde_json::to_string(&AppPlatformDto::Android).expect("serialize android"),
            "\"android\""
        );
        assert_eq!(
            serde_json::to_string(&AppPlatformDto::Flatpak).expect("serialize flatpak"),
            "\"flatpak\""
        );
        #[cfg(target_os = "android")]
        assert_eq!(current_platform(), AppPlatformDto::Android);
        #[cfg(not(any(target_os = "android", target_os = "linux")))]
        assert_eq!(current_platform(), AppPlatformDto::Desktop);
    }

    #[test]
    fn flatpak_environment_selects_flatpak_platform() {
        use std::ffi::OsStr;

        assert_eq!(platform_from_flatpak_env(None), AppPlatformDto::Desktop);
        assert_eq!(
            platform_from_flatpak_env(Some(OsStr::new(""))),
            AppPlatformDto::Desktop
        );
        assert_eq!(
            platform_from_flatpak_env(Some(OsStr::new("dev.swarm.client"))),
            AppPlatformDto::Flatpak
        );
    }

    #[test]
    fn notification_template_substitutes_bounded_control_free_name() {
        let labels = valid_labels();
        assert_eq!(
            render_notification(&labels.notification_body, "Ubuntu 24.04"),
            "Ubuntu 24.04 finished downloading."
        );
        assert_eq!(render_notification("{name}: {name}", "A"), "A: A");
        assert_eq!(
            render_notification(&labels.notification_body, "bad\nname\r"),
            "badname finished downloading."
        );
        // A placeholder inside the torrent name is not expanded again.
        assert_eq!(
            render_notification("{name}", "{name} literal"),
            "{name} literal"
        );
        let long = render_notification("{name}", &"z".repeat(2_000));
        assert_eq!(long.chars().count(), MAX_NOTIFICATION_RENDERED_CHARS);
    }

    #[test]
    fn magnet_external_source_normalizes_and_rejects_invalid() {
        let raw = format!("  magnet:?xt=urn:btih:{}&dn=Swarm  ", "ab".repeat(20));
        let source = ExternalSourceDto::magnet(&raw).expect("valid magnet");
        let expected = MagnetLink::parse(raw.trim())
            .expect("magnet parses")
            .to_uri();
        assert_eq!(source.kind, "magnet");
        assert_eq!(source.text, expected);
        assert!(MagnetLink::parse(&source.text).is_ok());
        assert!(source.file_name.is_none());
        assert!(source.file_bytes.is_none());
        assert_eq!(validate_external_source(&source), Ok(source));

        let error =
            ExternalSourceDto::magnet("https://example.test/x.torrent").expect_err("not a magnet");
        assert_eq!(error.code, CODE_INVALID_MAGNET);
        let error = ExternalSourceDto::magnet("   ").expect_err("blank");
        assert_eq!(error.code, swarm_domain::CODE_INVALID_REQUEST);

        let with_file = ExternalSourceDto {
            kind: "magnet".to_owned(),
            text: format!("magnet:?xt=urn:btih:{}", "ab".repeat(20)),
            file_name: Some("x.torrent".to_owned()),
            file_bytes: None,
        };
        assert_eq!(
            validate_external_source(&with_file),
            Err(AppError::invalid_request("file", "unexpected"))
        );
    }

    #[test]
    fn torrent_file_external_source_validates_name_and_size() {
        let source =
            ExternalSourceDto::torrent_file("Ubuntu.TORRENT", vec![1, 2, 3]).expect("valid file");
        assert_eq!(source.kind, "file");
        assert_eq!(source.file_name.as_deref(), Some("Ubuntu.TORRENT"));
        assert_eq!(source.file_bytes.as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(validate_external_source(&source), Ok(source));

        for (name, rule) in [
            ("", "empty"),
            ("   ", "empty"),
            ("../evil.torrent", "separator"),
            ("dir/evil.torrent", "separator"),
            ("dir\\evil.torrent", "separator"),
            ("evil\u{0000}.torrent", "control_chars"),
            ("evil.exe", "extension"),
            ("torrent", "extension"),
        ] {
            let error =
                ExternalSourceDto::torrent_file(name, vec![1]).expect_err("invalid file name");
            assert_eq!(
                error.details.get("field").map(String::as_str),
                Some("file_name"),
                "name {name:?}"
            );
            assert_eq!(
                error.details.get("rule").map(String::as_str),
                Some(rule),
                "name {name:?}"
            );
        }
        let long_name = format!("{}.torrent", "a".repeat(MAX_EXTERNAL_FILE_NAME_CHARS));
        let error =
            ExternalSourceDto::torrent_file(&long_name, vec![1]).expect_err("over-long name");
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some("too_long")
        );

        let error =
            ExternalSourceDto::torrent_file("a.torrent", Vec::new()).expect_err("empty bytes");
        assert_eq!(error.details.get("field").map(String::as_str), Some("file"));
        assert_eq!(error.details.get("rule").map(String::as_str), Some("empty"));
        let error =
            ExternalSourceDto::torrent_file("a.torrent", vec![0; MAX_TORRENT_FILE_DTO_BYTES + 1])
                .expect_err("too large");
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some("too_large")
        );

        let wrong_kind = ExternalSourceDto {
            kind: "url".to_owned(),
            text: String::new(),
            file_name: None,
            file_bytes: None,
        };
        assert_eq!(
            validate_external_source(&wrong_kind),
            Err(AppError::invalid_request("kind", "invalid"))
        );
        let file_with_text = ExternalSourceDto {
            kind: "file".to_owned(),
            text: "extra".to_owned(),
            file_name: Some("a.torrent".to_owned()),
            file_bytes: Some(vec![1]),
        };
        assert_eq!(
            validate_external_source(&file_with_text),
            Err(AppError::invalid_request("text", "unexpected"))
        );
        let file_missing_bytes = ExternalSourceDto {
            kind: "file".to_owned(),
            text: String::new(),
            file_name: Some("a.torrent".to_owned()),
            file_bytes: None,
        };
        assert_eq!(
            validate_external_source(&file_missing_bytes),
            Err(AppError::invalid_request("file", "missing"))
        );
    }

    #[test]
    fn external_source_event_serializes_with_snake_case_tag() {
        let magnet = ExternalSourceDto::magnet(&format!("magnet:?xt=urn:btih:{}", "ab".repeat(20)))
            .expect("valid magnet");
        let event = ExternalSourceEvent::Source {
            source: magnet.clone(),
        };
        let json = serde_json::to_value(&event).expect("serialize");
        assert_eq!(
            json.get("type").and_then(serde_json::Value::as_str),
            Some("source")
        );
        assert_eq!(
            json.get("source")
                .and_then(|source| source.get("kind"))
                .and_then(serde_json::Value::as_str),
            Some("magnet")
        );
        let snapshot = ExternalSourceEvent::Snapshot {
            pending: vec![magnet],
        };
        let json = serde_json::to_value(&snapshot).expect("serialize snapshot");
        assert_eq!(
            json.get("type").and_then(serde_json::Value::as_str),
            Some("snapshot")
        );
        assert_eq!(
            json.get("pending")
                .and_then(serde_json::Value::as_array)
                .map(Vec::len),
            Some(1)
        );
    }
}
