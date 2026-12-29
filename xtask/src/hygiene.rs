//! Scans repository text files for forbidden markers and skipped tests.
//!
//! `AGENTS.md` §0.2 forbids leaving completion markers, stubs, or skipped/ignored tests
//! in committed code, and requires CI to fail when they appear. This module implements
//! that gate without third-party dependencies so it runs fast on every platform.

use std::fs;
use std::io;
use std::path::Path;

/// Files larger than this are treated as data and skipped.
const MAX_SCAN_BYTES: u64 = 2 * 1024 * 1024;

/// Directory names that never contain hand-written source.
const SKIPPED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".svelte-kit",
    "dist",
    "build",
    "coverage",
    "playwright-report",
    "test-results",
    ".turbo",
    ".pnpm-store",
    "fixtures",
    "gen",
    // Tauri CLI copies its Android API project into plugin projects during
    // `tauri android build`; it is generated third-party code, not ours.
    ".tauri",
    // Vendored librqbit crates carry upstream unfinished notes and ignored
    // tests; they are third-party source under patch, not hand-written here.
    "vendor",
];

/// Extensions that are scanned at all.
const SCANNED_EXTENSIONS: &[&str] = &[
    "rs", "js", "jsx", "ts", "tsx", "svelte", "mjs", "cjs", "kt", "kts", "java", "toml", "yml",
    "yaml", "json", "sh", "ps1", "py",
];

/// Extension-less files that are scanned.
const SCANNED_FILE_NAMES: &[&str] = &["justfile", "Dockerfile"];

const RUST_EXTENSIONS: &[&str] = &["rs"];
const JS_EXTENSIONS: &[&str] = &["js", "jsx", "ts", "tsx", "svelte", "mjs", "cjs"];

/// A single forbidden-marker occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// File path relative to the scanned root, using forward slashes.
    pub path: String,
    /// 1-based line number.
    pub line: usize,
    /// The marker text that matched.
    pub marker: &'static str,
}

/// Outcome of scanning a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Number of files that were read and checked.
    pub files_scanned: usize,
    /// Violations ordered by path, line, then marker.
    pub violations: Vec<Violation>,
}

#[derive(Debug, Clone, Copy)]
enum MatchKind {
    /// The token must not be adjacent to identifier characters on either side.
    Identifier,
    /// The token must not be preceded by an identifier character (for call-like tokens).
    WordStart,
    /// Plain substring match.
    Substring,
}

struct Rule {
    marker: &'static str,
    kind: MatchKind,
    extensions: Option<&'static [&'static str]>,
}

/// Rules are written with `concat!` so this source file does not contain the
/// forbidden literals it looks for and can be scanned by itself.
const RULES: &[Rule] = &[
    Rule {
        marker: concat!("TO", "DO"),
        kind: MatchKind::Identifier,
        extensions: None,
    },
    Rule {
        marker: concat!("FIX", "ME"),
        kind: MatchKind::Identifier,
        extensions: None,
    },
    Rule {
        marker: concat!("HA", "CK"),
        kind: MatchKind::Identifier,
        extensions: None,
    },
    Rule {
        marker: concat!("XX", "X"),
        kind: MatchKind::Identifier,
        extensions: None,
    },
    Rule {
        marker: concat!("todo", "!("),
        kind: MatchKind::Substring,
        extensions: Some(RUST_EXTENSIONS),
    },
    Rule {
        marker: concat!("unimplemented", "!("),
        kind: MatchKind::Substring,
        extensions: Some(RUST_EXTENSIONS),
    },
    Rule {
        marker: concat!("#[ig", "nore"),
        kind: MatchKind::Substring,
        extensions: Some(RUST_EXTENSIONS),
    },
    Rule {
        marker: concat!("it", ".skip("),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("test", ".skip("),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("describe", ".skip("),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("it", ".only("),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("test", ".only("),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("describe", ".only("),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("xit", "("),
        kind: MatchKind::WordStart,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("xtest", "("),
        kind: MatchKind::WordStart,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("xdescribe", "("),
        kind: MatchKind::WordStart,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("fit", "("),
        kind: MatchKind::WordStart,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("fdescribe", "("),
        kind: MatchKind::WordStart,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("@ts-ig", "nore"),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
    Rule {
        marker: concat!("@ts-no", "check"),
        kind: MatchKind::Substring,
        extensions: Some(JS_EXTENSIONS),
    },
];

/// Scans `root` recursively and returns every forbidden-marker violation.
///
/// Only source and configuration files with known extensions are read; generated
/// output, dependency caches, fixtures, and Markdown documentation are skipped.
pub fn scan_tree(root: &Path) -> io::Result<Report> {
    let mut report = Report {
        files_scanned: 0,
        violations: Vec::new(),
    };
    scan_dir(root, Path::new(""), &mut report)?;
    report.violations.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.line.cmp(&right.line))
            .then(left.marker.cmp(right.marker))
    });
    Ok(report)
}

/// Checks a single file's contents, returning violations with 1-based line numbers.
pub fn scan_contents(relative_path: &str, contents: &str) -> Vec<Violation> {
    let extension = Path::new(relative_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let active_rules: Vec<&Rule> = RULES
        .iter()
        .filter(|rule| match rule.extensions {
            None => true,
            Some(allowed) => extension
                .as_deref()
                .is_some_and(|ext| allowed.contains(&ext)),
        })
        .collect();

    let mut violations = Vec::new();
    for (line_index, line) in contents.lines().enumerate() {
        for rule in &active_rules {
            if line_contains(line, rule) {
                violations.push(Violation {
                    path: relative_path.to_owned(),
                    line: line_index.saturating_add(1),
                    marker: rule.marker,
                });
            }
        }
    }
    violations
}

fn line_contains(line: &str, rule: &Rule) -> bool {
    let bytes = line.as_bytes();
    for (index, _) in line.match_indices(rule.marker) {
        let before_ok = match rule.kind {
            MatchKind::Substring => true,
            MatchKind::Identifier | MatchKind::WordStart => index
                .checked_sub(1)
                .and_then(|previous| bytes.get(previous))
                .is_none_or(|byte| !is_ident_byte(*byte)),
        };
        if !before_ok {
            continue;
        }
        let end = index.saturating_add(rule.marker.len());
        let after_ok = match rule.kind {
            MatchKind::Identifier => bytes.get(end).is_none_or(|byte| !is_ident_byte(*byte)),
            MatchKind::WordStart | MatchKind::Substring => true,
        };
        if after_ok {
            return true;
        }
    }
    false
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn scan_dir(root: &Path, relative: &Path, report: &mut Report) -> io::Result<()> {
    let directory = root.join(relative);
    let mut entries: Vec<_> = fs::read_dir(&directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);

    for entry in entries {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let file_type = entry.file_type()?;
        let child_relative = relative.join(name);
        if file_type.is_dir() {
            if !SKIPPED_DIRS.contains(&name) {
                scan_dir(root, &child_relative, report)?;
            }
            continue;
        }
        if !file_type.is_file() || !should_scan(name) {
            continue;
        }
        let metadata = entry.metadata()?;
        if metadata.len() > MAX_SCAN_BYTES {
            continue;
        }
        let Ok(contents) = fs::read_to_string(entry.path()) else {
            continue;
        };
        report.files_scanned = report.files_scanned.saturating_add(1);
        let display_path = to_forward_slashes(&child_relative);
        report
            .violations
            .extend(scan_contents(&display_path, &contents));
    }
    Ok(())
}

fn should_scan(file_name: &str) -> bool {
    if SCANNED_FILE_NAMES.contains(&file_name) {
        return true;
    }
    let Some(extension) = Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
    else {
        return false;
    };
    let lower = extension.to_ascii_lowercase();
    SCANNED_EXTENSIONS.contains(&lower.as_str())
}

fn to_forward_slashes(path: &Path) -> String {
    let mut parts = Vec::new();
    for component in path.components() {
        let text = component.as_os_str().to_string_lossy();
        parts.push(text.into_owned());
    }
    parts.join("/")
}

/// Formats a human-readable summary for the command line.
pub fn format_report(report: &Report) -> String {
    use std::fmt::Write as _;

    let mut output = String::new();
    for violation in &report.violations {
        let _ = writeln!(
            output,
            "{}:{}: forbidden marker `{}`",
            violation.path, violation.line, violation.marker
        );
    }
    if report.violations.is_empty() {
        let _ = writeln!(
            output,
            "hygiene: OK ({} files scanned)",
            report.files_scanned
        );
    } else {
        let _ = writeln!(
            output,
            "hygiene: FAILED ({} violation(s) in {} scanned files)",
            report.violations.len(),
            report.files_scanned
        );
    }
    output
}

/// Convenience wrapper used by the binary.
pub fn check_root(root: &Path) -> io::Result<Report> {
    let metadata = fs::metadata(root)?;
    if !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a directory", root.display()),
        ));
    }
    scan_tree(root)
}
