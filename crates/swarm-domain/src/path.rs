//! Pure path sanitization and lexical containment checks for torrent paths.
//!
//! Torrent file lists are hostile input (`AGENTS.md` §5.2): every relative path
//! is validated before it is joined to the download root. Validation is a
//! pure function of the path string so it can be property-tested and fuzzed;
//! containment against symlinks takes an injected probe so the same logic is
//! testable without touching the filesystem.

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Maximum length of a single path component in bytes.
pub const MAX_COMPONENT_BYTES: usize = 255;

/// Maximum number of path components accepted below the download root.
pub const MAX_PATH_COMPONENTS: usize = 32;

/// Maximum total length of a raw or sanitized path in bytes.
const MAX_PATH_BYTES: usize = 4_096;

/// Windows device names that are reserved in every directory, with or without
/// an extension.
const RESERVED_DEVICE_NAMES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"];

/// Reasons a torrent-controlled path can be rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    /// The path was empty.
    #[error("path is empty")]
    Empty,
    /// The path exceeded the total length budget.
    #[error("path exceeds {max} bytes")]
    PathTooLong {
        /// Maximum accepted length in bytes.
        max: usize,
    },
    /// The path contained a NUL byte.
    #[error("path contains a NUL byte")]
    Nul,
    /// The path contained an ASCII or Unicode control character.
    #[error("path contains a control character")]
    ControlCharacter,
    /// The path contained a backslash, which is treated as a separator on
    /// Windows and as an ambiguous character elsewhere.
    #[error("path contains a backslash")]
    Backslash,
    /// The path started with `/`.
    #[error("path is absolute")]
    Absolute,
    /// The path started with a Windows drive prefix such as `C:`.
    #[error("path has a drive prefix")]
    DrivePrefix,
    /// The path contained a colon (for example an NTFS alternate data stream).
    #[error("path contains a colon")]
    Colon,
    /// The path contained an empty component (leading, trailing, or doubled
    /// separator).
    #[error("path contains an empty component")]
    EmptyComponent,
    /// A component was `.`.
    #[error("path contains a dot segment")]
    DotSegment,
    /// A component was `..`.
    #[error("path contains a parent-directory segment")]
    ParentTraversal,
    /// A component contained a character Windows forbids (`<`, `>`, `"`, `|`,
    /// `?`, `*`).
    #[error("path contains a forbidden character")]
    ForbiddenCharacter,
    /// A component ended with a dot or space, which Windows silently strips.
    #[error("path component ends with a dot or space")]
    TrailingDotOrSpace,
    /// A component is a reserved Windows device name (for example `CON`,
    /// `NUL`, `COM1`, or `LPT1`, with or without an extension).
    #[error("path contains a reserved device name")]
    ReservedDeviceName,
    /// A component exceeded [`MAX_COMPONENT_BYTES`].
    #[error("path component exceeds {max} bytes")]
    ComponentTooLong {
        /// Maximum accepted component length in bytes.
        max: usize,
    },
    /// The path had more than [`MAX_PATH_COMPONENTS`] components.
    #[error("path exceeds {max} components")]
    TooDeep {
        /// Maximum accepted component count.
        max: usize,
    },
    /// The download root is empty, relative, or contains `..`.
    #[error("download root is invalid")]
    InvalidRoot,
    /// A component between the download root and the target is a symlink.
    #[error("path traverses a symlink")]
    SymlinkTraversal,
    /// The joined path escaped the download root lexically.
    #[error("path escapes the download root")]
    EscapesRoot,
}

impl PathError {
    /// Returns the stable machine token describing the violated rule.
    #[must_use]
    pub const fn rule(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::PathTooLong { .. } => "path_too_long",
            Self::Nul => "nul",
            Self::ControlCharacter => "control_character",
            Self::Backslash => "backslash",
            Self::Absolute => "absolute",
            Self::DrivePrefix => "drive_prefix",
            Self::Colon => "colon",
            Self::EmptyComponent => "empty_component",
            Self::DotSegment => "dot_segment",
            Self::ParentTraversal => "parent_traversal",
            Self::ForbiddenCharacter => "forbidden_character",
            Self::TrailingDotOrSpace => "trailing_dot_or_space",
            Self::ReservedDeviceName => "reserved_device_name",
            Self::ComponentTooLong { .. } => "component_too_long",
            Self::TooDeep { .. } => "too_deep",
            Self::InvalidRoot => "invalid_root",
            Self::SymlinkTraversal => "symlink_traversal",
            Self::EscapesRoot => "escapes_root",
        }
    }
}

/// A validated, relative torrent path that is safe to join to a download root
/// on every supported platform.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SafeRelativePath {
    normalized: String,
    components: Vec<String>,
}

impl SafeRelativePath {
    /// Returns the original path (already restricted to `/` separators).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.normalized
    }

    /// Returns the validated components from outermost to innermost.
    #[must_use]
    pub fn components(&self) -> &[String] {
        &self.components
    }
}

impl fmt::Display for SafeRelativePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.normalized)
    }
}

/// Validates an untrusted relative torrent path.
///
/// Rejects absolute paths, drive prefixes, UNC paths and any backslash, `.`
/// and `..` segments, empty segments, colons, NUL/control characters,
/// characters Windows forbids, trailing dots or spaces, reserved Windows
/// device names (including names with extensions), over-long components, and
/// paths exceeding the depth or length budgets.
pub fn sanitize_path(raw: &str) -> Result<SafeRelativePath, PathError> {
    if raw.is_empty() {
        return Err(PathError::Empty);
    }
    if raw.len() > MAX_PATH_BYTES {
        return Err(PathError::PathTooLong {
            max: MAX_PATH_BYTES,
        });
    }
    if raw.contains('\0') {
        return Err(PathError::Nul);
    }
    if raw.chars().any(char::is_control) {
        return Err(PathError::ControlCharacter);
    }
    if raw.contains('\\') {
        return Err(PathError::Backslash);
    }
    if raw.starts_with('/') {
        return Err(PathError::Absolute);
    }
    if has_drive_prefix(raw.as_bytes()) {
        return Err(PathError::DrivePrefix);
    }
    if raw.contains(':') {
        return Err(PathError::Colon);
    }

    let mut components = Vec::new();
    for segment in raw.split('/') {
        if segment.is_empty() {
            return Err(PathError::EmptyComponent);
        }
        if segment == "." {
            return Err(PathError::DotSegment);
        }
        if segment == ".." {
            return Err(PathError::ParentTraversal);
        }
        if segment.len() > MAX_COMPONENT_BYTES {
            return Err(PathError::ComponentTooLong {
                max: MAX_COMPONENT_BYTES,
            });
        }
        if segment
            .chars()
            .any(|character| matches!(character, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return Err(PathError::ForbiddenCharacter);
        }
        if segment.ends_with('.') || segment.ends_with(' ') {
            return Err(PathError::TrailingDotOrSpace);
        }
        if is_reserved_device_name(segment) {
            return Err(PathError::ReservedDeviceName);
        }
        components.push(segment.to_owned());
        if components.len() > MAX_PATH_COMPONENTS {
            return Err(PathError::TooDeep {
                max: MAX_PATH_COMPONENTS,
            });
        }
    }

    Ok(SafeRelativePath {
        normalized: raw.to_owned(),
        components,
    })
}

fn has_drive_prefix(bytes: &[u8]) -> bool {
    match (bytes.first(), bytes.get(1)) {
        (Some(first), Some(b':')) => first.is_ascii_alphabetic(),
        _ => false,
    }
}

/// Returns `true` when the component names a Windows device.
///
/// Windows matches device names case-insensitively, ignores a trailing
/// extension (including multiple dots), and strips trailing spaces before the
/// extension separator, so `con.txt`, `NUL.tar.gz`, and `COM1 .log` are all
/// reserved.
fn is_reserved_device_name(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or_default();
    let normalized = stem.trim_end_matches(' ').to_ascii_uppercase();
    if RESERVED_DEVICE_NAMES.contains(&normalized.as_str()) {
        return true;
    }
    let numbered = normalized
        .strip_prefix("COM")
        .or_else(|| normalized.strip_prefix("LPT"));
    matches!(numbered, Some(rest) if matches!(rest.as_bytes(), [b'1'..=b'9']))
}

fn validate_root(root: &Path) -> Result<(), PathError> {
    if !root.is_absolute() || root.as_os_str().is_empty() {
        return Err(PathError::InvalidRoot);
    }
    if root
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(PathError::InvalidRoot);
    }
    Ok(())
}

/// Joins a validated relative path to `root`, rejecting any component whose
/// probe reports it as a symlink and verifying lexical containment.
///
/// `is_symlink` is called with the cumulative path for every component below
/// the root; production callers use [`resolve_download_target`], while tests
/// inject a predicate to exercise symlink handling without filesystem access.
pub fn ensure_within_root(
    root: &Path,
    relative: &SafeRelativePath,
    mut is_symlink: impl FnMut(&Path) -> bool,
) -> Result<PathBuf, PathError> {
    validate_root(root)?;
    let mut candidate = root.to_path_buf();
    for component in &relative.components {
        candidate.push(component);
        if is_symlink(&candidate) {
            return Err(PathError::SymlinkTraversal);
        }
    }
    if !candidate.starts_with(root) {
        return Err(PathError::EscapesRoot);
    }
    Ok(candidate)
}

/// Resolves a validated relative path below `root`, checking the real
/// filesystem for symlinks in every component below the root.
pub fn resolve_download_target(
    root: &Path,
    relative: &SafeRelativePath,
) -> Result<PathBuf, PathError> {
    ensure_within_root(root, relative, |candidate| {
        std::fs::symlink_metadata(candidate).is_ok_and(|metadata| metadata.file_type().is_symlink())
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use proptest::prelude::*;

    use super::{
        MAX_COMPONENT_BYTES, MAX_PATH_COMPONENTS, PathError, ensure_within_root, sanitize_path,
    };

    fn absolute_root() -> PathBuf {
        std::env::temp_dir().join("swarm-path-tests")
    }

    #[test]
    fn accepts_ordinary_relative_paths() {
        let path = sanitize_path("folder/sub/file.txt").expect("valid path");
        assert_eq!(path.as_str(), "folder/sub/file.txt");
        assert_eq!(path.components(), ["folder", "sub", "file.txt"]);
        assert_eq!(path.to_string(), "folder/sub/file.txt");
        assert!(sanitize_path("file").is_ok());
        assert!(sanitize_path("a.bin").is_ok());
        assert!(sanitize_path("COM10").is_ok());
        assert!(sanitize_path("console.txt").is_ok());
        assert!(sanitize_path(".hidden").is_ok());
    }

    #[test]
    fn rejects_traversal_and_absolute_forms() {
        assert_eq!(sanitize_path(""), Err(PathError::Empty));
        assert_eq!(sanitize_path("/etc/passwd"), Err(PathError::Absolute));
        assert_eq!(sanitize_path(".."), Err(PathError::ParentTraversal));
        assert_eq!(sanitize_path("a/../../b"), Err(PathError::ParentTraversal));
        assert_eq!(sanitize_path("a/./b"), Err(PathError::DotSegment));
        assert_eq!(sanitize_path("C:/Windows"), Err(PathError::DrivePrefix));
        assert_eq!(sanitize_path("c:file"), Err(PathError::DrivePrefix));
        assert_eq!(
            sanitize_path("\\\\server\\share"),
            Err(PathError::Backslash)
        );
        assert_eq!(sanitize_path("a\\b"), Err(PathError::Backslash));
        assert_eq!(sanitize_path("a//b"), Err(PathError::EmptyComponent));
        assert_eq!(sanitize_path("a/"), Err(PathError::EmptyComponent));
        assert_eq!(sanitize_path("a:b"), Err(PathError::DrivePrefix));
        assert_eq!(sanitize_path("ab:cd"), Err(PathError::Colon));
    }

    #[test]
    fn rejects_nul_controls_and_forbidden_characters() {
        assert_eq!(sanitize_path("a\0b"), Err(PathError::Nul));
        assert_eq!(sanitize_path("a\nb"), Err(PathError::ControlCharacter));
        assert_eq!(sanitize_path("a\x7fb"), Err(PathError::ControlCharacter));
        for bad in ["a<b", "a>b", "a\"b", "a|b", "a?b", "a*b"] {
            assert_eq!(
                sanitize_path(bad),
                Err(PathError::ForbiddenCharacter),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn rejects_windows_trailing_dots_spaces_and_device_names() {
        assert_eq!(sanitize_path("file."), Err(PathError::TrailingDotOrSpace));
        assert_eq!(
            sanitize_path("dir /file"),
            Err(PathError::TrailingDotOrSpace)
        );
        for bad in [
            "CON",
            "con",
            "Con.txt",
            "NUL.tar.gz",
            "aux",
            "PRN.log",
            "COM1",
            "com9.bin",
            "LPT1",
            "lpt9.old",
            "CONOUT$",
            "conin$.txt",
            "NUL .txt",
            "folder/COM3/file",
        ] {
            assert_eq!(
                sanitize_path(bad),
                Err(PathError::ReservedDeviceName),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn enforces_component_length_and_depth_limits() {
        let at_limit = "a".repeat(MAX_COMPONENT_BYTES);
        assert!(sanitize_path(&at_limit).is_ok());
        let over_limit = "a".repeat(MAX_COMPONENT_BYTES + 1);
        assert_eq!(
            sanitize_path(&over_limit),
            Err(PathError::ComponentTooLong {
                max: MAX_COMPONENT_BYTES
            })
        );

        let depth_ok = vec!["d"; MAX_PATH_COMPONENTS].join("/");
        assert!(sanitize_path(&depth_ok).is_ok());
        let depth_too_deep = vec!["d"; MAX_PATH_COMPONENTS + 1].join("/");
        assert_eq!(
            sanitize_path(&depth_too_deep),
            Err(PathError::TooDeep {
                max: MAX_PATH_COMPONENTS
            })
        );
    }

    #[test]
    fn symlink_probe_rejects_traversal_and_accepts_clean_paths() {
        let root = absolute_root();
        let relative = sanitize_path("dir/file.bin").expect("valid path");

        let clean = ensure_within_root(&root, &relative, |_| false).expect("clean path");
        assert_eq!(clean, root.join("dir").join("file.bin"));
        assert!(clean.starts_with(&root));

        let blocked = root.join("dir");
        let result = ensure_within_root(&root, &relative, |probe| probe == blocked);
        assert_eq!(result, Err(PathError::SymlinkTraversal));
    }

    #[test]
    fn rejects_invalid_roots() {
        let relative = sanitize_path("file.bin").expect("valid path");
        assert_eq!(
            ensure_within_root(Path::new("relative/root"), &relative, |_| false),
            Err(PathError::InvalidRoot)
        );
        let with_parent = absolute_root().join("..").join("other");
        assert_eq!(
            ensure_within_root(&with_parent, &relative, |_| false),
            Err(PathError::InvalidRoot)
        );
    }

    #[test]
    fn resolves_real_targets_on_disk_without_symlinks() {
        let root = std::env::temp_dir().join("swarm-resolve-target-tests");
        std::fs::create_dir_all(&root).expect("create temp root");
        let relative = sanitize_path("nested/file.bin").expect("valid path");
        let resolved = super::resolve_download_target(&root, &relative).expect("resolved");
        assert_eq!(resolved, root.join("nested").join("file.bin"));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn safe_component() -> impl Strategy<Value = String> {
        "[A-Za-z0-9_ -]{1,24}".prop_filter("component must not be a device name", |part| {
            !part.trim_end().eq_ignore_ascii_case("con")
                && !part.trim_end().eq_ignore_ascii_case("nul")
                && !part.trim_end().eq_ignore_ascii_case("aux")
                && !part.trim_end().eq_ignore_ascii_case("prn")
                && !part.starts_with(' ')
                && !part.ends_with(' ')
        })
    }

    proptest! {
        #[test]
        fn sanitized_components_are_always_safe(
            raw in proptest::collection::vec(safe_component(), 1..=8).prop_map(|parts| parts.join("/")),
        ) {
            let sanitized = sanitize_path(&raw).map_err(|error| TestCaseError::fail(error.to_string()))?;
            prop_assert_eq!(sanitized.as_str(), raw.as_str());
            prop_assert!(!sanitized.components().is_empty());
            for component in sanitized.components() {
                prop_assert!(!component.is_empty());
                prop_assert!(component.as_str() != "." && component.as_str() != "..");
                prop_assert!(!component.ends_with('.') && !component.ends_with(' '));
                prop_assert!(component.len() <= MAX_COMPONENT_BYTES);
                prop_assert!(!component.chars().any(char::is_control));
                prop_assert!(!component.contains('/'));
                prop_assert!(!component.contains('\\'));
                prop_assert!(!component.contains(':'));
                let root = absolute_root();
                let target = ensure_within_root(&root, &sanitized, |_| false)
                    .map_err(|error| TestCaseError::fail(error.to_string()))?;
                prop_assert!(target.starts_with(&root));
            }
        }

        #[test]
        fn traversal_components_are_always_rejected(
            prefix in proptest::collection::vec(safe_component(), 0..4),
            suffix in proptest::collection::vec(safe_component(), 0..4),
        ) {
            let mut parts = prefix;
            parts.push("..".to_owned());
            parts.extend(suffix);
            let raw = parts.join("/");
            prop_assert_eq!(sanitize_path(&raw), Err(PathError::ParentTraversal));
        }

        #[test]
        fn arbitrary_strings_never_panic(input in ".*") {
            if let Ok(path) = sanitize_path(&input) {
                prop_assert!(!path.as_str().contains('\0'));
                prop_assert!(!path.as_str().starts_with('/'));
                prop_assert!(!path.as_str().contains('\\'));
                prop_assert!(!path.components().iter().any(|part| part.as_str() == ".." || part.as_str() == "."));
            }
        }
    }
}
