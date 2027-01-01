//! Repository policy checks for security hardening (`T9.1`).
//!
//! Enforces least-privilege Tauri capabilities, the audited CSP baseline,
//! SHA-pinned GitHub Actions with read-only top-level permissions, dependency
//! audit wiring in `just check`, and full fuzz-target coverage in the nightly
//! workflow (`AGENTS.md` §5.2, §5.3, §14).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

const CAPABILITIES_DIR: &str = "apps/app/src-tauri/capabilities";
const DEFAULT_CAPABILITY_PATH: &str = "apps/app/src-tauri/capabilities/default.json";
const ANDROID_CAPABILITY_PATH: &str = "apps/app/src-tauri/capabilities/android.json";
const TAURI_CONFIG_PATH: &str = "apps/app/src-tauri/tauri.conf.json";
const JUSTFILE_PATH: &str = "justfile";
const FUZZ_MANIFEST_PATH: &str = "fuzz/Cargo.toml";
const WORKFLOWS_DIR: &str = ".github/workflows";
const NIGHTLY_WORKFLOW_PATH: &str = ".github/workflows/nightly-fuzz.yml";

/// Fuzz targets required by `AGENTS.md` §5.3.
const REQUIRED_FUZZ_TARGETS: [&str; 9] = [
    "http_range",
    "internet_archive_response",
    "magnet_parse",
    "path_sanitize",
    "prowlarr_response",
    "subtitle_convert",
    "torrent_bencode",
    "torrents_csv_response",
    "torznab_response",
];

/// The only permissions the Android back-navigation capability may grant.
const ANDROID_PERMISSIONS: [&str; 3] = [
    "core:app:allow-exit",
    "core:app:allow-register-listener",
    "core:app:allow-remove-listener",
];

/// The exact CSP directive baseline reviewed in T9.1.
const REQUIRED_CSP: [(&str, &[&str]); 14] = [
    ("default-src", &["'self'"]),
    ("script-src", &["'self'"]),
    ("style-src", &["'self'"]),
    ("style-src-attr", &["'unsafe-inline'"]),
    ("img-src", &["'self'", "data:"]),
    ("font-src", &["'self'"]),
    ("connect-src", &["'self'", "ipc:", "http://ipc.localhost"]),
    ("media-src", &["'self'", "http://127.0.0.1:*"]),
    ("object-src", &["'none'"]),
    ("base-uri", &["'self'"]),
    ("frame-ancestors", &["'none'"]),
    ("form-action", &["'none'"]),
    ("frame-src", &["'none'"]),
    ("worker-src", &["'none'"]),
];

/// A single policy violation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// File or directory path relative to the repository root, forward slashes.
    pub path: String,
    /// Stable machine token for the violated policy.
    pub rule: &'static str,
    /// Human-readable explanation without secrets or untrusted content.
    pub detail: String,
}

/// Outcome of checking a repository tree.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    /// Number of individual policy items evaluated.
    pub checks: usize,
    /// Violations ordered by check order.
    pub violations: Vec<Violation>,
}

impl Report {
    fn record(&mut self, path: &str, rule: &'static str, detail: impl Into<String>) {
        self.violations.push(Violation {
            path: path.to_owned(),
            rule,
            detail: detail.into(),
        });
    }

    fn check(&mut self) {
        self.checks = self.checks.saturating_add(1);
    }
}

/// Runs every policy check against `root`.
pub fn check_root(root: &Path) -> io::Result<Report> {
    let mut report = Report::default();
    check_capabilities(root, &mut report)?;
    check_csp(root, &mut report)?;
    check_justfile(root, &mut report)?;
    check_workflows(root, &mut report)?;
    check_fuzz(root, &mut report)?;
    Ok(report)
}

fn has_extension(name: &str, extensions: &[&str]) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|expected| extension.eq_ignore_ascii_case(expected))
        })
}

fn read_required(root: &Path, relative: &str, report: &mut Report) -> io::Result<Option<String>> {
    match fs::read_to_string(root.join(relative)) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            report.record(relative, "missing_file", "required policy input is missing");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn check_capabilities(root: &Path, report: &mut Report) -> io::Result<()> {
    report.check();
    let mut seen = BTreeSet::new();
    match fs::read_dir(root.join(CAPABILITIES_DIR)) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if has_extension(&name, &["json"]) {
                    seen.insert(name);
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    for expected in ["default.json", "android.json"] {
        if !seen.contains(expected) {
            report.record(
                CAPABILITIES_DIR,
                "missing_capability",
                format!("required capability `{expected}` is missing"),
            );
        }
    }
    for name in &seen {
        if name != "default.json" && name != "android.json" {
            report.record(
                &format!("{CAPABILITIES_DIR}/{name}"),
                "unexpected_capability",
                "review least-privilege capabilities and update the xtask policy before adding a capability file",
            );
        }
    }
    if let Some(text) = read_required(root, DEFAULT_CAPABILITY_PATH, report)? {
        check_capability_json(&text, DEFAULT_CAPABILITY_PATH, "default", &[], &[], report);
    }
    if let Some(text) = read_required(root, ANDROID_CAPABILITY_PATH, report)? {
        check_capability_json(
            &text,
            ANDROID_CAPABILITY_PATH,
            "android-back",
            &["android"],
            &ANDROID_PERMISSIONS,
            report,
        );
    }
    Ok(())
}

fn check_capability_json(
    text: &str,
    path: &str,
    expected_id: &str,
    expected_platforms: &[&str],
    expected_permissions: &[&str],
    report: &mut Report,
) {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        report.record(path, "invalid_json", "capability must be valid JSON");
        return;
    };
    if value.get("identifier").and_then(Value::as_str) != Some(expected_id) {
        report.record(
            path,
            "capability_identifier",
            format!("identifier must be `{expected_id}`"),
        );
    }
    let windows: Vec<&str> = value
        .get("windows")
        .and_then(Value::as_array)
        .map(|array| array.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if windows.as_slice() != ["main"] {
        report.record(
            path,
            "capability_windows",
            "windows must be exactly [\"main\"]",
        );
    }
    let platforms: Vec<&str> = value
        .get("platforms")
        .and_then(Value::as_array)
        .map(|array| array.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if platforms.as_slice() != expected_platforms {
        report.record(
            path,
            "capability_platforms",
            format!("platforms must be exactly {expected_platforms:?}"),
        );
    }
    let Some(permissions) = value.get("permissions").and_then(Value::as_array) else {
        report.record(
            path,
            "capability_permissions",
            "permissions must be an array",
        );
        return;
    };
    let mut actual = BTreeSet::new();
    for permission in permissions {
        let Value::String(permission) = permission else {
            report.record(
                path,
                "capability_permissions",
                "every permission entry must be a string",
            );
            return;
        };
        actual.insert(permission.as_str());
    }
    let expected: BTreeSet<&str> = expected_permissions.iter().copied().collect();
    if actual != expected {
        report.record(
            path,
            "capability_permissions",
            format!("permissions must be exactly {expected:?}, found {actual:?}"),
        );
    }
}

fn check_csp(root: &Path, report: &mut Report) -> io::Result<()> {
    report.check();
    let Some(text) = read_required(root, TAURI_CONFIG_PATH, report)? else {
        return Ok(());
    };
    let Ok(config) = serde_json::from_str::<Value>(&text) else {
        report.record(
            TAURI_CONFIG_PATH,
            "invalid_json",
            "Tauri configuration must be valid JSON",
        );
        return Ok(());
    };
    let Some(csp) = config.pointer("/app/security/csp").and_then(Value::as_str) else {
        report.record(
            TAURI_CONFIG_PATH,
            "csp",
            "app.security.csp must be a non-empty string",
        );
        return Ok(());
    };
    let Some(directives) = parse_csp(csp) else {
        report.record(
            TAURI_CONFIG_PATH,
            "csp",
            "CSP contains a malformed or duplicate directive",
        );
        return Ok(());
    };
    let expected: BTreeMap<&str, BTreeSet<&str>> = REQUIRED_CSP
        .iter()
        .map(|(name, sources)| (*name, sources.iter().copied().collect()))
        .collect();
    if directives != expected {
        let mut problems = Vec::new();
        for (name, sources) in &expected {
            match directives.get(name) {
                None => problems.push(format!("missing `{name}`")),
                Some(actual) if actual != sources => {
                    let joined = sources.iter().copied().collect::<Vec<_>>().join(" ");
                    problems.push(format!("`{name}` must be `{joined}`"));
                }
                Some(_) => {}
            }
        }
        for name in directives.keys() {
            if !expected.contains_key(name) {
                problems.push(format!("unexpected directive `{name}`"));
            }
        }
        problems.sort();
        report.record(TAURI_CONFIG_PATH, "csp", problems.join("; "));
    }
    Ok(())
}

fn parse_csp(csp: &str) -> Option<BTreeMap<&str, BTreeSet<&str>>> {
    let mut directives = BTreeMap::new();
    for raw in csp.split(';') {
        let directive = raw.trim();
        if directive.is_empty() {
            continue;
        }
        let mut tokens = directive.split_whitespace();
        let name = tokens.next()?;
        let sources: BTreeSet<&str> = tokens.collect();
        if sources.is_empty() || directives.insert(name, sources).is_some() {
            return None;
        }
    }
    if directives.is_empty() {
        None
    } else {
        Some(directives)
    }
}

fn check_justfile(root: &Path, report: &mut Report) -> io::Result<()> {
    report.check();
    let Some(text) = read_required(root, JUSTFILE_PATH, report)? else {
        return Ok(());
    };
    let lines: Vec<&str> = text.lines().collect();
    let pnpm_audit_ok = recipe_body(&lines, "pnpm-audit").is_some_and(|body| {
        body.iter()
            .any(|line| line.trim() == "pnpm audit --audit-level high")
    });
    if !pnpm_audit_ok {
        report.record(
            JUSTFILE_PATH,
            "justfile_pnpm_audit",
            "`pnpm-audit` recipe must run `pnpm audit --audit-level high`",
        );
    }
    let Some(check_line) = lines
        .iter()
        .find(|line| line.starts_with("check ") || line.starts_with("check:"))
    else {
        report.record(JUSTFILE_PATH, "justfile_check", "`check` recipe is missing");
        return Ok(());
    };
    if !recipe_has_dependency(check_line, "pnpm-audit") {
        report.record(
            JUSTFILE_PATH,
            "justfile_check",
            "`check` must include `pnpm-audit`",
        );
    }
    if !recipe_has_dependency(check_line, "policy") {
        report.record(
            JUSTFILE_PATH,
            "justfile_check",
            "`check` must include `policy`",
        );
    }
    let policy_ok = recipe_body(&lines, "policy").is_some_and(|body| {
        body.iter()
            .any(|line| line.contains("xtask") && line.contains("-- policy"))
    });
    if !policy_ok {
        report.record(
            JUSTFILE_PATH,
            "justfile_policy",
            "`policy` recipe must run the xtask policy command",
        );
    }
    Ok(())
}

fn recipe_body<'a>(lines: &[&'a str], name: &str) -> Option<Vec<&'a str>> {
    let start = lines.iter().position(|line| is_recipe_header(line, name))?;
    let mut body = Vec::new();
    for line in lines.iter().skip(start.saturating_add(1)) {
        if line.trim().is_empty() {
            continue;
        }
        if line.chars().next().is_some_and(char::is_whitespace) {
            body.push(*line);
        } else {
            break;
        }
    }
    Some(body)
}

fn is_recipe_header(line: &str, name: &str) -> bool {
    let Some(rest) = line.strip_prefix(name) else {
        return false;
    };
    rest.starts_with(':') || rest.starts_with(' ') || rest.starts_with('\t')
}

fn recipe_has_dependency(line: &str, dependency: &str) -> bool {
    let Some((_, deps)) = line.split_once(':') else {
        return false;
    };
    deps.split_whitespace()
        .any(|token| token.trim_matches(|character| matches!(character, '(' | ')')) == dependency)
}

fn check_workflows(root: &Path, report: &mut Report) -> io::Result<()> {
    report.check();
    let mut files = Vec::new();
    match fs::read_dir(root.join(WORKFLOWS_DIR)) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if has_extension(&name, &["yml", "yaml"]) {
                    files.push(name);
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            report.record(
                WORKFLOWS_DIR,
                "missing_workflows",
                "workflow directory is missing",
            );
            return Ok(());
        }
        Err(error) => return Err(error),
    }
    files.sort();
    if files.is_empty() {
        report.record(
            WORKFLOWS_DIR,
            "missing_workflows",
            "no workflow files found",
        );
    }
    for name in &files {
        let relative = format!("{WORKFLOWS_DIR}/{name}");
        let Some(text) = read_required(root, &relative, report)? else {
            continue;
        };
        report.check();
        check_workflow_text(&relative, &text, report);
    }
    Ok(())
}

fn check_workflow_text(path: &str, text: &str, report: &mut Report) {
    let lines: Vec<&str> = text.lines().collect();
    let mut has_permissions = false;
    for (index, line) in lines.iter().enumerate() {
        if let Some(rest) = line.strip_prefix("permissions:") {
            has_permissions = true;
            report.check();
            check_permissions_block(path, rest, &lines, index, report);
        }
        let trimmed = line.trim_start();
        let entry = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        if let Some(rest) = entry.strip_prefix("uses:") {
            report.check();
            let value = strip_yaml_comment(rest).trim();
            if !is_pinned_uses(value) {
                report.record(
                    path,
                    "unpinned_action",
                    format!(
                        "workflow action `{value}` must be pinned to a full 40-character commit SHA or a local path"
                    ),
                );
            }
        }
    }
    if !has_permissions {
        report.record(
            path,
            "workflow_permissions",
            "workflow must declare top-level least-privilege `permissions:`",
        );
    }
}

fn is_pinned_uses(value: &str) -> bool {
    if value.starts_with("./") {
        return true;
    }
    let Some((_, reference)) = value.split_once('@') else {
        return false;
    };
    reference.len() == 40 && reference.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn strip_yaml_comment(value: &str) -> &str {
    value.split_once('#').map_or(value, |(before, _)| before)
}

fn check_permissions_block(
    path: &str,
    inline_rest: &str,
    lines: &[&str],
    index: usize,
    report: &mut Report,
) {
    let rest = strip_yaml_comment(inline_rest).trim();
    if rest == "{}" {
        return;
    }
    if rest == "write-all" || rest == "read-all" {
        report.record(
            path,
            "workflow_permissions",
            format!(
                "top-level `permissions: {rest}` is forbidden; list least-privilege read-only scopes"
            ),
        );
        return;
    }
    let entries: Vec<&str> = if rest.is_empty() {
        let mut collected = Vec::new();
        for line in lines.iter().skip(index.saturating_add(1)) {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            if !line.chars().next().is_some_and(char::is_whitespace) {
                break;
            }
            let trimmed = strip_yaml_comment(line).trim();
            if !trimmed.is_empty() {
                collected.push(trimmed);
            }
        }
        collected
    } else {
        vec![rest]
    };
    if entries.is_empty() {
        report.record(
            path,
            "workflow_permissions",
            "top-level permissions must declare scopes or `{}`",
        );
        return;
    }
    for entry in entries {
        let Some((_, value)) = entry.split_once(':') else {
            report.record(
                path,
                "workflow_permissions",
                format!("malformed permission entry `{entry}`"),
            );
            continue;
        };
        let value = value.trim();
        if !matches!(value, "read" | "none") {
            report.record(
                path,
                "workflow_permissions",
                format!("permission `{entry}` must be read-only (`read` or `none`)"),
            );
        }
    }
}

fn check_fuzz(root: &Path, report: &mut Report) -> io::Result<()> {
    report.check();
    let Some(manifest) = read_required(root, FUZZ_MANIFEST_PATH, report)? else {
        return Ok(());
    };
    let targets = parse_fuzz_targets(&manifest);
    let required: BTreeSet<String> = REQUIRED_FUZZ_TARGETS
        .iter()
        .map(|target| (*target).to_owned())
        .collect();
    if targets != required {
        let missing: Vec<&str> = required
            .iter()
            .filter(|target| !targets.contains(target.as_str()))
            .map(String::as_str)
            .collect();
        let unexpected: Vec<&str> = targets
            .iter()
            .filter(|target| !required.contains(target.as_str()))
            .map(String::as_str)
            .collect();
        report.record(
            FUZZ_MANIFEST_PATH,
            "fuzz_targets",
            format!(
                "fuzz targets must match AGENTS.md section 5.3 coverage; missing {missing:?}, unexpected {unexpected:?}"
            ),
        );
    }
    for target in &targets {
        let relative = format!("fuzz/fuzz_targets/{target}.rs");
        if !root.join(&relative).is_file() {
            report.record(
                &relative,
                "missing_fuzz_source",
                "fuzz binary declared in fuzz/Cargo.toml has no source file",
            );
        }
    }
    check_nightly_workflow(root, &targets, report)
}

fn parse_fuzz_targets(manifest: &str) -> BTreeSet<String> {
    let mut targets = BTreeSet::new();
    let mut in_bin = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_bin = trimmed == "[[bin]]";
            continue;
        }
        if !in_bin {
            continue;
        }
        let Some(value) = trimmed.strip_prefix("name") else {
            continue;
        };
        let Some((_, rest)) = value.split_once('=') else {
            continue;
        };
        let rest = rest.trim();
        if let Some(name) = rest.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            targets.insert(name.to_owned());
        }
    }
    targets
}

fn workflow_matrix_targets(text: &str) -> Option<BTreeSet<String>> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.trim().starts_with("target:"))?;
    let mut rest = strip_yaml_comment(lines.get(start)?.trim().strip_prefix("target:")?).trim();
    let mut flow_after = start.saturating_add(1);
    if rest.is_empty() {
        for (offset, line) in lines.iter().enumerate().skip(start.saturating_add(1)) {
            let trimmed = strip_yaml_comment(line).trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with('[') {
                rest = trimmed;
                flow_after = offset.saturating_add(1);
            }
            break;
        }
    }
    if rest.starts_with('[') {
        // Parse a flow sequence, including Prettier's wrapped multi-line form:
        //   target:
        //     [
        //       a,
        //       b,
        //     ]
        let mut flow = String::from(rest);
        let mut closed = flow.contains(']');
        for line in lines.iter().skip(flow_after) {
            if closed {
                break;
            }
            flow.push_str(strip_yaml_comment(line).trim());
            if flow.contains(']') {
                closed = true;
            }
        }
        let inner = flow.strip_prefix('[')?.strip_suffix(']')?;
        let mut targets = BTreeSet::new();
        for item in inner.split(',') {
            let item = item.trim().trim_matches(|c| c == '"' || c == '\'');
            if !item.is_empty() {
                targets.insert(item.to_owned());
            }
        }
        return Some(targets);
    }
    if !rest.is_empty() {
        return None;
    }
    // Block sequence:
    //   target:
    //     - name
    let mut targets = BTreeSet::new();
    for line in lines.iter().skip(start.saturating_add(1)) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(item) = trimmed.strip_prefix("- ") else {
            break;
        };
        let item = strip_yaml_comment(item)
            .trim()
            .trim_matches(|c| c == '"' || c == '\'');
        if !item.is_empty() {
            targets.insert(item.to_owned());
        }
    }
    if targets.is_empty() {
        None
    } else {
        Some(targets)
    }
}

fn check_nightly_workflow(
    root: &Path,
    targets: &BTreeSet<String>,
    report: &mut Report,
) -> io::Result<()> {
    let Some(text) = read_required(root, NIGHTLY_WORKFLOW_PATH, report)? else {
        return Ok(());
    };
    report.check();
    for (needle, rule, detail) in [
        (
            "cron:",
            "nightly_schedule",
            "nightly fuzz workflow must declare a cron schedule",
        ),
        (
            "workflow_dispatch:",
            "nightly_dispatch",
            "nightly fuzz workflow must allow workflow_dispatch",
        ),
        (
            "-max_total_time=3600",
            "nightly_duration",
            "nightly fuzz targets must run for at least 3600 seconds each",
        ),
        (
            "cargo fuzz run ${{ matrix.target }}",
            "nightly_command",
            "nightly fuzz job must run the matrix target with cargo fuzz run",
        ),
    ] {
        if !text.contains(needle) {
            report.record(NIGHTLY_WORKFLOW_PATH, rule, detail);
        }
    }
    match workflow_matrix_targets(&text) {
        None => report.record(
            NIGHTLY_WORKFLOW_PATH,
            "nightly_matrix",
            "nightly fuzz workflow must define a `target:` matrix list",
        ),
        Some(matrix) if &matrix != targets => {
            let missing: Vec<&str> = targets
                .iter()
                .filter(|target| !matrix.contains(target.as_str()))
                .map(String::as_str)
                .collect();
            let unexpected: Vec<&str> = matrix
                .iter()
                .filter(|target| !targets.contains(target.as_str()))
                .map(String::as_str)
                .collect();
            report.record(
                NIGHTLY_WORKFLOW_PATH,
                "nightly_matrix",
                format!(
                    "matrix must match fuzz/Cargo.toml targets; missing {missing:?}, unexpected {unexpected:?}"
                ),
            );
        }
        Some(_) => {}
    }
    Ok(())
}

/// Formats a policy report for command-line output.
pub fn format_report(report: &Report) -> String {
    let mut output = String::new();
    if report.violations.is_empty() {
        let _ = writeln!(output, "policy: OK ({} checks)", report.checks);
        return output;
    }
    let _ = writeln!(
        output,
        "policy: FAILED ({} violation(s))",
        report.violations.len()
    );
    for violation in &report.violations {
        let _ = writeln!(
            output,
            "{}: {}: {}",
            violation.path, violation.rule, violation.detail
        );
    }
    output
}
