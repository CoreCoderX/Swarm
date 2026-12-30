//! Validated per-platform external-player launch construction (T5.6).
//!
//! The launcher builds a [`std::process::Command`] with the target as a
//! separate argument; no shell string interpolation is ever used. Callers in
//! `swarm-core` spawn the returned command. Android external handoff goes
//! through the player plugin intent path instead of `std::process::Command`.

use std::ffi::OsString;
use std::path::{Component, Path};
use std::process::Command;

use crate::playlist::is_playable_media;

/// Errors produced while validating an external target or platform.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExternalLaunchError {
    /// The current target platform has no `std::process::Command` external
    /// launcher (for example Android, which uses an intent).
    #[error("external launch is not supported on this platform")]
    UnsupportedPlatform,
    /// The URL did not match the active loopback stream session.
    #[error("external stream URL is not the active session URL")]
    NotActiveStream,
    /// The URL was not a loopback HTTP URL.
    #[error("external target is not a loopback stream URL")]
    InvalidUrl,
    /// The local path was not absolute.
    #[error("external target path must be absolute")]
    RelativePath,
    /// The path contained a control character or was not valid UTF-8.
    #[error("external target contains an unsupported character")]
    InvalidCharacter,
    /// The target would be interpreted as a command-line option.
    #[error("external target starts with a dash")]
    LeadingDash,
    /// The local path escaped the torrent output folder or used `..`.
    #[error("external target is outside the torrent output folder")]
    OutsideRoot,
    /// Canonicalization failed or the path does not exist.
    #[error("external target does not exist or cannot be resolved")]
    MissingFile,
    /// Canonicalization showed a symlink escape outside the output folder.
    #[error("external target resolves outside the torrent output folder")]
    SymlinkEscape,
    /// The local file was not a recognized playable media extension.
    #[error("external target is not a playable media file")]
    NotPlayableMedia,
}

impl ExternalLaunchError {
    /// Returns the stable lowercase rule token reported in IPC errors.
    #[must_use]
    pub const fn rule(&self) -> &'static str {
        match self {
            Self::UnsupportedPlatform => "unsupported_platform",
            Self::NotActiveStream => "not_active_stream",
            Self::InvalidUrl => "invalid_url",
            Self::RelativePath => "relative_path",
            Self::InvalidCharacter => "invalid_character",
            Self::LeadingDash => "leading_dash",
            Self::OutsideRoot => "outside_root",
            Self::MissingFile => "missing_file",
            Self::SymlinkEscape => "symlink_escape",
            Self::NotPlayableMedia => "not_playable",
        }
    }
}

/// A validated target for external playback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTarget {
    argument: OsString,
    kind: ExternalTargetKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExternalTargetKind {
    LoopbackUrl,
    LocalFile,
}

impl ExternalTarget {
    /// Validates the active loopback stream URL exactly.
    pub fn loopback_url(url: &str, active_url: &str) -> Result<Self, ExternalLaunchError> {
        if url != active_url {
            return Err(ExternalLaunchError::NotActiveStream);
        }
        if !url.starts_with("http://127.0.0.1:") {
            return Err(ExternalLaunchError::InvalidUrl);
        }
        validate_argument_text(url)?;
        Ok(Self {
            argument: OsString::from(url),
            kind: ExternalTargetKind::LoopbackUrl,
        })
    }

    /// Validates a fully downloaded local media file inside the torrent output
    /// folder. Performs lexical checks, requires a playable media extension,
    /// and resolves canonical paths to reject symlink escapes.
    pub fn local_file(path: &Path, output_root: &Path) -> Result<Self, ExternalLaunchError> {
        if !path.is_absolute() || !output_root.is_absolute() {
            return Err(ExternalLaunchError::RelativePath);
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(ExternalLaunchError::OutsideRoot);
        }
        if !path.starts_with(output_root) {
            return Err(ExternalLaunchError::OutsideRoot);
        }
        if !is_playable_media(path) {
            return Err(ExternalLaunchError::NotPlayableMedia);
        }
        let Some(text) = path.to_str() else {
            return Err(ExternalLaunchError::InvalidCharacter);
        };
        validate_argument_text(text)?;
        let canonical_root =
            std::fs::canonicalize(output_root).map_err(|_| ExternalLaunchError::MissingFile)?;
        let canonical_path =
            std::fs::canonicalize(path).map_err(|_| ExternalLaunchError::MissingFile)?;
        if !canonical_path.starts_with(&canonical_root) {
            return Err(ExternalLaunchError::SymlinkEscape);
        }
        if !canonical_path.is_file() {
            return Err(ExternalLaunchError::MissingFile);
        }
        Ok(Self {
            argument: canonical_path.into_os_string(),
            kind: ExternalTargetKind::LocalFile,
        })
    }

    /// Returns the target argument as passed to the launcher.
    #[must_use]
    pub fn argument(&self) -> &std::ffi::OsStr {
        &self.argument
    }

    /// Returns the target argument as UTF-8 text when it is valid UTF-8.
    ///
    /// Mobile shell wiring uses this for intent URLs and file URIs; desktop
    /// launch uses [`Self::argument`] directly with [`build_external_command`].
    #[must_use]
    pub fn argument_str(&self) -> Option<&str> {
        self.argument.to_str()
    }

    /// Returns whether this target is a loopback stream URL.
    #[must_use]
    pub const fn is_loopback_url(&self) -> bool {
        matches!(self.kind, ExternalTargetKind::LoopbackUrl)
    }
}

fn validate_argument_text(text: &str) -> Result<(), ExternalLaunchError> {
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(ExternalLaunchError::InvalidCharacter);
    }
    if text.starts_with('-') {
        return Err(ExternalLaunchError::LeadingDash);
    }
    Ok(())
}

/// Builds the platform launcher command without spawning it.
///
/// Windows uses `explorer.exe <target>`, macOS uses `open <target>`, and Linux
/// uses `xdg-open <target>`. The target is always a separate argument; no shell
/// is involved.
pub fn build_external_command(target: &ExternalTarget) -> Result<Command, ExternalLaunchError> {
    let (program, argument): (&str, OsString) = if cfg!(target_os = "windows") {
        ("explorer.exe", target.argument.clone())
    } else if cfg!(target_os = "macos") {
        ("open", target.argument.clone())
    } else if cfg!(target_os = "linux") {
        ("xdg-open", target.argument.clone())
    } else {
        return Err(ExternalLaunchError::UnsupportedPlatform);
    };
    let mut command = Command::new(program);
    command.arg(argument);
    Ok(command)
}

/// Resolves an already validated command into a display-safe (program, args)
/// pair for tests and diagnostics.
#[must_use]
pub fn command_parts(command: &Command) -> (String, Vec<String>) {
    let program = command.get_program().to_string_lossy().into_owned();
    let args = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    (program, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_target_requires_exact_active_url() {
        let active = "http://127.0.0.1:41234/stream/64hex";
        let target = ExternalTarget::loopback_url(active, active).expect("valid target");
        assert!(target.is_loopback_url());
        assert_eq!(target.argument().to_string_lossy(), active);
        assert_eq!(
            ExternalTarget::loopback_url("http://127.0.0.1:41234/stream/other", active),
            Err(ExternalLaunchError::NotActiveStream)
        );
        assert_eq!(
            ExternalTarget::loopback_url("https://example.com/x", "https://example.com/x"),
            Err(ExternalLaunchError::InvalidUrl)
        );
        assert_eq!(
            ExternalTarget::loopback_url("http://127.0.0.1:1/a\nb", "http://127.0.0.1:1/a\nb"),
            Err(ExternalLaunchError::InvalidCharacter)
        );
    }

    #[test]
    fn local_target_enforces_root_extension_and_non_control() {
        let root = tempfile::tempdir().expect("temp root");
        let media = root.path().join("movie.mp4");
        std::fs::write(&media, b"synthetic").expect("write media");
        let target = ExternalTarget::local_file(&media, root.path()).expect("valid file");
        assert!(!target.is_loopback_url());

        let text = root.path().join("notes.txt");
        std::fs::write(&text, b"x").expect("write notes");
        assert_eq!(
            ExternalTarget::local_file(&text, root.path()),
            Err(ExternalLaunchError::NotPlayableMedia)
        );

        let outside = tempfile::tempdir().expect("outside");
        let outside_media = outside.path().join("other.mp4");
        std::fs::write(&outside_media, b"x").expect("write outside");
        assert_eq!(
            ExternalTarget::local_file(&outside_media, root.path()),
            Err(ExternalLaunchError::OutsideRoot)
        );
        assert_eq!(
            ExternalTarget::local_file(Path::new("movie.mp4"), root.path()),
            Err(ExternalLaunchError::RelativePath)
        );
    }

    #[test]
    fn command_uses_direct_program_and_separate_argument() {
        let root = tempfile::tempdir().expect("temp root");
        let media = root.path().join("episode 1; echo pwned.mp4");
        std::fs::write(&media, b"synthetic").expect("write media");
        let target = ExternalTarget::local_file(&media, root.path()).expect("valid file");
        let command = build_external_command(&target).expect("command builds");
        let (program, args) = command_parts(&command);
        let expected_program = if cfg!(target_os = "windows") {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(target_os = "linux") {
            "xdg-open"
        } else {
            return;
        };
        assert_eq!(program, expected_program);
        assert_eq!(args.len(), 1);
        let argument = args.first().expect("one argument");
        assert_eq!(
            Path::new(argument),
            std::fs::canonicalize(&media).expect("canonical media")
        );
        assert!(argument.contains("episode 1; echo pwned.mp4"));
    }
}
