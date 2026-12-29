//! High-signal secret scanner for committed files.
//!
//! It deliberately reports only *where* and *what kind* of credential was found,
//! never the matched value, so CI logs do not become a leak channel.

use std::fs;
use std::io;
use std::path::Path;

const MAX_SCAN_BYTES: u64 = 1024 * 1024;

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
    "gen",
    ".tauri",
    "vendor",
];

const SKIPPED_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "ico", "icns", "woff", "woff2", "ttf", "otf", "wasm", "gz", "zip",
    "br", "exe", "dll", "so", "dylib", "pdf", "class", "jar", "keystore", "jks", "mp4", "webm",
    "mkv", "apk", "aab", "bin", "dat", "img",
];

/// A finding: the file, line, and rule name; never the secret itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// File path relative to the scanned root, forward-slash separated.
    pub path: String,
    /// 1-based line number.
    pub line: usize,
    /// Human-readable name of the credential pattern.
    pub rule: &'static str,
}

/// Outcome of scanning a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Files read and checked.
    pub files_scanned: usize,
    /// Findings ordered by path, line, rule.
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Copy)]
enum TailKind {
    /// Followed by at least N characters from the rule's charset.
    AtLeast(usize),
    /// Followed by exactly N characters from the rule's charset.
    Exact(usize),
}

#[derive(Debug, Clone, Copy)]
enum Charset {
    UpperAlnum,
    Alnum,
    Token,
    SlashToken,
}

struct Rule {
    name: &'static str,
    prefix: &'static str,
    /// `None` for literal matches such as PEM headers.
    tail: Option<(TailKind, Charset)>,
}

/// Prefixes are assembled with `concat!` so this source file does not contain the
/// credential prefixes it looks for and can be scanned by itself.
const RULES: &[Rule] = &[
    Rule {
        name: "private key block",
        prefix: concat!("-----BEGIN ", "PRIVATE KEY-----"),
        tail: None,
    },
    Rule {
        name: "private key block",
        prefix: concat!("-----BEGIN RSA ", "PRIVATE KEY-----"),
        tail: None,
    },
    Rule {
        name: "private key block",
        prefix: concat!("-----BEGIN EC ", "PRIVATE KEY-----"),
        tail: None,
    },
    Rule {
        name: "private key block",
        prefix: concat!("-----BEGIN OPENSSH ", "PRIVATE KEY-----"),
        tail: None,
    },
    Rule {
        name: "private key block",
        prefix: concat!("-----BEGIN ENCRYPTED ", "PRIVATE KEY-----"),
        tail: None,
    },
    Rule {
        name: "PGP private key block",
        prefix: concat!("-----BEGIN PGP ", "PRIVATE KEY BLOCK-----"),
        tail: None,
    },
    Rule {
        name: "AWS access key id",
        prefix: concat!("AK", "IA"),
        tail: Some((TailKind::Exact(16), Charset::UpperAlnum)),
    },
    Rule {
        name: "GitHub token",
        prefix: concat!("gh", "p_"),
        tail: Some((TailKind::AtLeast(20), Charset::Alnum)),
    },
    Rule {
        name: "GitHub token",
        prefix: concat!("gh", "o_"),
        tail: Some((TailKind::AtLeast(20), Charset::Alnum)),
    },
    Rule {
        name: "GitHub token",
        prefix: concat!("gh", "u_"),
        tail: Some((TailKind::AtLeast(20), Charset::Alnum)),
    },
    Rule {
        name: "GitHub token",
        prefix: concat!("gh", "s_"),
        tail: Some((TailKind::AtLeast(20), Charset::Alnum)),
    },
    Rule {
        name: "GitHub fine-grained token",
        prefix: concat!("github_", "pat_"),
        tail: Some((TailKind::AtLeast(20), Charset::Token)),
    },
    Rule {
        name: "Slack token",
        prefix: concat!("xox", "b-"),
        tail: Some((TailKind::AtLeast(10), Charset::SlashToken)),
    },
    Rule {
        name: "Slack token",
        prefix: concat!("xox", "p-"),
        tail: Some((TailKind::AtLeast(10), Charset::SlashToken)),
    },
    Rule {
        name: "Anthropic API key",
        prefix: concat!("sk-", "ant-"),
        tail: Some((TailKind::AtLeast(20), Charset::SlashToken)),
    },
    Rule {
        name: "OpenAI API key",
        prefix: concat!("sk-", "proj-"),
        tail: Some((TailKind::AtLeast(20), Charset::SlashToken)),
    },
    Rule {
        name: "Stripe live key",
        prefix: concat!("sk_", "live_"),
        tail: Some((TailKind::AtLeast(16), Charset::Alnum)),
    },
];

/// Scans `root` recursively for high-signal credential patterns.
pub fn scan_tree(root: &Path) -> io::Result<Report> {
    let mut report = Report {
        files_scanned: 0,
        findings: Vec::new(),
    };
    scan_dir(root, Path::new(""), &mut report)?;
    report.findings.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.line.cmp(&right.line))
            .then(left.rule.cmp(right.rule))
    });
    Ok(report)
}

/// Checks one file's contents.
pub fn scan_contents(relative_path: &str, contents: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (line_index, line) in contents.lines().enumerate() {
        for rule in RULES {
            if line_matches(line, rule) {
                findings.push(Finding {
                    path: relative_path.to_owned(),
                    line: line_index.saturating_add(1),
                    rule: rule.name,
                });
            }
        }
    }
    findings
}

fn line_matches(line: &str, rule: &Rule) -> bool {
    for (index, _) in line.match_indices(rule.prefix) {
        let Some((tail_kind, charset)) = rule.tail else {
            return true;
        };
        let tail_start = index.saturating_add(rule.prefix.len());
        let Some(tail) = line.get(tail_start..) else {
            continue;
        };
        // A candidate token runs to the first character outside its charset, so
        // this count is the full length of the credential tail.
        let tail_len = tail
            .chars()
            .take_while(|character| charset.contains(*character))
            .count();
        let matched = match tail_kind {
            TailKind::AtLeast(minimum) => tail_len >= minimum,
            TailKind::Exact(exact) => tail_len == exact,
        };
        if matched {
            return true;
        }
    }
    false
}

impl Charset {
    fn contains(self, character: char) -> bool {
        match self {
            Charset::UpperAlnum => character.is_ascii_uppercase() || character.is_ascii_digit(),
            Charset::Alnum => character.is_ascii_alphanumeric(),
            Charset::Token => character.is_ascii_alphanumeric() || character == '_',
            Charset::SlashToken => {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            }
        }
    }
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
        if !file_type.is_file() || has_skipped_extension(name) {
            continue;
        }
        if entry.metadata()?.len() > MAX_SCAN_BYTES {
            continue;
        }
        let Ok(contents) = fs::read_to_string(entry.path()) else {
            continue;
        };
        report.files_scanned = report.files_scanned.saturating_add(1);
        report.findings.extend(scan_contents(
            &to_forward_slashes(&child_relative),
            &contents,
        ));
    }
    Ok(())
}

fn has_skipped_extension(file_name: &str) -> bool {
    let Some(extension) = Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
    else {
        return false;
    };
    let lower = extension.to_ascii_lowercase();
    SKIPPED_EXTENSIONS.contains(&lower.as_str())
}

fn to_forward_slashes(path: &Path) -> String {
    let mut parts = Vec::new();
    for component in path.components() {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }
    parts.join("/")
}

/// Formats a report for the command line without echoing any matched value.
pub fn format_report(report: &Report) -> String {
    use std::fmt::Write as _;

    let mut output = String::new();
    for finding in &report.findings {
        let _ = writeln!(
            output,
            "{}:{}: possible {}",
            finding.path, finding.line, finding.rule
        );
    }
    if report.findings.is_empty() {
        let _ = writeln!(
            output,
            "secrets: OK ({} files scanned)",
            report.files_scanned
        );
    } else {
        let _ = writeln!(
            output,
            "secrets: FAILED ({} finding(s) in {} scanned files)",
            report.findings.len(),
            report.files_scanned
        );
    }
    output
}
