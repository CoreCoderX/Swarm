//! Behavioural tests for the repository policy checker (`T9.1`).

// Integration-test helpers are not classified as "test code" by Clippy's
// allow-*-in-tests options (they live outside `#[test]` functions), so the
// test-only allowances are repeated here. Production code stays strict.
#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use xtask::policy::{Report, check_root, format_report};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempTree {
    root: PathBuf,
}

impl TempTree {
    fn new() -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("swarm-xtask-policy-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create temp tree");
        Self { root }
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, contents).expect("write fixture file");
    }

    fn check(&self) -> Report {
        check_root(&self.root).expect("check temp tree")
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const VALID_DEFAULT_CAPABILITY: &str = r#"{
  "identifier": "default",
  "windows": ["main"],
  "permissions": []
}"#;

const VALID_ANDROID_CAPABILITY: &str = r#"{
  "identifier": "android-back",
  "platforms": ["android"],
  "windows": ["main"],
  "permissions": [
    "core:app:allow-exit",
    "core:app:allow-register-listener",
    "core:app:allow-remove-listener"
  ]
}"#;

const VALID_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; style-src-attr 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self' ipc: http://ipc.localhost; media-src 'self' http://127.0.0.1:*; object-src 'none'; base-uri 'self'; frame-ancestors 'none'; form-action 'none'; frame-src 'none'; worker-src 'none'";

const VALID_JUSTFILE: &str = "\
secrets:
    cargo run -p xtask -j 2 -- secrets

policy:
    cargo run -p xtask -j 2 -- policy

pnpm-audit:
    pnpm audit --audit-level high

check pkg=\"\": (lint-rust pkg) secrets policy deny audit pnpm-audit ui-test
";

const VALID_WORKFLOW: &str = "\
name: CI
on:
  push:
permissions:
  contents: read
jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
      - uses: ./.github/actions/local
";

const VALID_NIGHTLY: &str = "\
name: Nightly fuzz
on:
  schedule:
    - cron: \"41 3 * * *\"
  workflow_dispatch:
permissions:
  contents: read
jobs:
  fuzz:
    strategy:
      matrix:
        target:
          [
            http_range,
            internet_archive_response,
            magnet_parse,
            path_sanitize,
            prowlarr_response,
            subtitle_convert,
            torrent_bencode,
            torrents_csv_response,
            torznab_response,
          ]
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
      - run: cargo fuzz run ${{ matrix.target }} -- -max_total_time=3600 -rss_limit_mb=2048
";

const TARGETS: [&str; 9] = [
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

fn valid_tree() -> TempTree {
    let tree = TempTree::new();
    tree.write(
        "apps/app/src-tauri/capabilities/default.json",
        VALID_DEFAULT_CAPABILITY,
    );
    tree.write(
        "apps/app/src-tauri/capabilities/android.json",
        VALID_ANDROID_CAPABILITY,
    );
    tree.write(
        "apps/app/src-tauri/tauri.conf.json",
        &format!("{{\"app\": {{\"security\": {{\"csp\": \"{VALID_CSP}\"}}}}}}"),
    );
    tree.write("justfile", VALID_JUSTFILE);
    tree.write(".github/workflows/ci.yml", VALID_WORKFLOW);
    tree.write(".github/workflows/nightly-fuzz.yml", VALID_NIGHTLY);
    let mut manifest = String::from("[package]\nname = \"swarm-fuzz\"\n");
    for target in TARGETS {
        let _ = write!(
            manifest,
            "\n[[bin]]\nname = \"{target}\"\npath = \"fuzz_targets/{target}.rs\"\n"
        );
        tree.write(&format!("fuzz/fuzz_targets/{target}.rs"), "#![no_main]\n");
    }
    tree.write("fuzz/Cargo.toml", &manifest);
    tree
}

fn rules(report: &Report) -> Vec<&'static str> {
    report
        .violations
        .iter()
        .map(|violation| violation.rule)
        .collect()
}

#[test]
fn valid_tree_passes_with_zero_violations() {
    let tree = valid_tree();
    let report = tree.check();
    assert!(
        report.violations.is_empty(),
        "unexpected violations: {report:?}"
    );
    assert!(report.checks > 0);
    assert_eq!(
        format_report(&report),
        format!("policy: OK ({} checks)\n", report.checks)
    );
}

#[test]
fn format_report_lists_each_violation() {
    let tree = valid_tree();
    tree.write(
        "apps/app/src-tauri/capabilities/default.json",
        r#"{"identifier":"default","windows":["main"],"permissions":["core:default"]}"#,
    );
    let report = tree.check();
    let text = format_report(&report);
    assert!(text.starts_with("policy: FAILED ("));
    assert!(text.contains("apps/app/src-tauri/capabilities/default.json: capability_permissions:"));
}

#[test]
fn default_capability_rejects_any_permission() {
    let tree = valid_tree();
    tree.write(
        "apps/app/src-tauri/capabilities/default.json",
        r#"{"identifier":"default","windows":["main"],"permissions":["core:default"]}"#,
    );
    let report = tree.check();
    assert_eq!(rules(&report), vec!["capability_permissions"]);
    assert_eq!(
        report.violations[0].path,
        "apps/app/src-tauri/capabilities/default.json"
    );
}

#[test]
fn android_capability_must_keep_exact_permission_set() {
    let tree = valid_tree();
    tree.write(
        "apps/app/src-tauri/capabilities/android.json",
        r#"{"identifier":"android-back","platforms":["android"],"windows":["main"],"permissions":["core:app:allow-exit","core:app:allow-register-listener"]}"#,
    );
    let report = tree.check();
    assert_eq!(rules(&report), vec!["capability_permissions"]);

    tree.write(
        "apps/app/src-tauri/capabilities/android.json",
        r#"{"identifier":"android-back","platforms":["android"],"windows":["main"],"permissions":["core:app:allow-exit","core:app:allow-register-listener","core:app:allow-remove-listener","core:app:default"]}"#,
    );
    let report = tree.check();
    assert_eq!(rules(&report), vec!["capability_permissions"]);
}

#[test]
fn android_capability_must_be_android_only() {
    let tree = valid_tree();
    tree.write(
        "apps/app/src-tauri/capabilities/android.json",
        r#"{"identifier":"android-back","windows":["main"],"permissions":["core:app:allow-exit","core:app:allow-register-listener","core:app:allow-remove-listener"]}"#,
    );
    let report = tree.check();
    assert_eq!(rules(&report), vec!["capability_platforms"]);
}

#[test]
fn missing_or_unexpected_capability_files_fail() {
    let tree = valid_tree();
    tree.write(
        "apps/app/src-tauri/capabilities/default.json",
        VALID_DEFAULT_CAPABILITY,
    );
    fs::remove_file(
        tree.root
            .join("apps/app/src-tauri/capabilities/android.json"),
    )
    .expect("remove android capability");
    tree.write(
        "apps/app/src-tauri/capabilities/extra.json",
        VALID_DEFAULT_CAPABILITY,
    );
    let report = tree.check();
    let found = rules(&report);
    assert!(found.contains(&"missing_capability"));
    assert!(found.contains(&"unexpected_capability"));
}

#[test]
fn capability_identifier_and_windows_are_pinned() {
    let tree = valid_tree();
    tree.write(
        "apps/app/src-tauri/capabilities/default.json",
        r#"{"identifier":"other","windows":["main","second"],"permissions":[]}"#,
    );
    let report = tree.check();
    assert_eq!(
        rules(&report),
        vec!["capability_identifier", "capability_windows"]
    );
}

#[test]
fn csp_rejects_weakened_script_source() {
    let tree = valid_tree();
    let weakened = VALID_CSP.replace("script-src 'self'", "script-src 'self' 'unsafe-inline'");
    tree.write(
        "apps/app/src-tauri/tauri.conf.json",
        &format!("{{\"app\": {{\"security\": {{\"csp\": \"{weakened}\"}}}}}}"),
    );
    let report = tree.check();
    assert_eq!(rules(&report), vec!["csp"]);
    assert!(report.violations[0].detail.contains("script-src"));
}

#[test]
fn csp_requires_hardening_directives() {
    let tree = valid_tree();
    for directive in [
        "form-action 'none'",
        "frame-src 'none'",
        "worker-src 'none'",
    ] {
        let weakened = VALID_CSP.replace(&format!("; {directive}"), "");
        assert_ne!(weakened, VALID_CSP);
        tree.write(
            "apps/app/src-tauri/tauri.conf.json",
            &format!("{{\"app\": {{\"security\": {{\"csp\": \"{weakened}\"}}}}}}"),
        );
        let report = tree.check();
        assert_eq!(rules(&report), vec!["csp"], "directive: {directive}");
    }
}

#[test]
fn csp_rejects_extra_or_duplicate_directives() {
    let tree = valid_tree();
    let extra = format!("{VALID_CSP}; img-src *");
    tree.write(
        "apps/app/src-tauri/tauri.conf.json",
        &format!("{{\"app\": {{\"security\": {{\"csp\": \"{extra}\"}}}}}}"),
    );
    let report = tree.check();
    assert_eq!(rules(&report), vec!["csp"]);

    let duplicate = format!("{VALID_CSP}; default-src *");
    tree.write(
        "apps/app/src-tauri/tauri.conf.json",
        &format!("{{\"app\": {{\"security\": {{\"csp\": \"{duplicate}\"}}}}}}"),
    );
    let report = tree.check();
    assert_eq!(rules(&report), vec!["csp"]);
    assert!(report.violations[0].detail.contains("duplicate"));
}

#[test]
fn justfile_requires_pnpm_audit_recipe_and_check_wiring() {
    let tree = valid_tree();
    let missing_recipe = "\
policy:
    cargo run -p xtask -j 2 -- policy

check pkg=\"\": secrets policy pnpm-audit
";
    tree.write("justfile", missing_recipe);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["justfile_pnpm_audit"]);

    let wrong_level = VALID_JUSTFILE.replace("--audit-level high", "--audit-level low");
    tree.write("justfile", &wrong_level);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["justfile_pnpm_audit"]);

    let missing_check_wiring =
        VALID_JUSTFILE.replace("policy deny audit pnpm-audit", "policy deny audit");
    tree.write("justfile", &missing_check_wiring);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["justfile_check"]);

    let missing_policy_recipe = VALID_JUSTFILE.replace(
        "policy:\n    cargo run -p xtask -j 2 -- policy\n",
        "policy:\n    true\n",
    );
    tree.write("justfile", &missing_policy_recipe);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["justfile_policy"]);
}

#[test]
fn workflow_requires_top_level_read_only_permissions() {
    let tree = valid_tree();
    let without_permissions = VALID_WORKFLOW.replace("permissions:\n  contents: read\n", "");
    tree.write(".github/workflows/ci.yml", &without_permissions);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["workflow_permissions"]);

    let write_scope = VALID_WORKFLOW.replace("  contents: read", "  contents: write");
    tree.write(".github/workflows/ci.yml", &write_scope);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["workflow_permissions"]);

    let write_all =
        VALID_WORKFLOW.replace("permissions:\n  contents: read", "permissions: write-all");
    tree.write(".github/workflows/ci.yml", &write_all);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["workflow_permissions"]);

    let empty_permissions =
        VALID_WORKFLOW.replace("permissions:\n  contents: read", "permissions: {}");
    tree.write(".github/workflows/ci.yml", &empty_permissions);
    let report = tree.check();
    assert!(report.violations.is_empty(), "unexpected: {report:?}");
}

#[test]
fn workflow_requires_full_sha_pinned_actions() {
    let tree = valid_tree();
    let tagged = VALID_WORKFLOW.replace(
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
        "actions/checkout@v7",
    );
    tree.write(".github/workflows/ci.yml", &tagged);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["unpinned_action"]);

    let short_sha = VALID_WORKFLOW.replace(
        "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
        "actions/checkout@3d3c42e5",
    );
    tree.write(".github/workflows/ci.yml", &short_sha);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["unpinned_action"]);
}

#[test]
fn fuzz_manifest_must_cover_required_targets() {
    let tree = valid_tree();
    let without_range = VALID_NIGHTLY.replace("            http_range,\n", "");
    tree.write(".github/workflows/nightly-fuzz.yml", &without_range);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["nightly_matrix"]);

    let manifest = fs::read_to_string(tree.root.join("fuzz/Cargo.toml")).expect("read manifest");
    let without_magnet = manifest.replace(
        "[[bin]]\nname = \"magnet_parse\"\npath = \"fuzz_targets/magnet_parse.rs\"\n",
        "",
    );
    tree.write("fuzz/Cargo.toml", &without_magnet);
    let report = tree.check();
    assert!(rules(&report).contains(&"fuzz_targets"));
    assert!(rules(&report).contains(&"nightly_matrix"));
}

#[test]
fn fuzz_target_source_must_exist() {
    let tree = valid_tree();
    fs::remove_file(tree.root.join("fuzz/fuzz_targets/http_range.rs"))
        .expect("remove target source");
    let report = tree.check();
    assert_eq!(rules(&report), vec!["missing_fuzz_source"]);
    assert_eq!(report.violations[0].path, "fuzz/fuzz_targets/http_range.rs");
}

#[test]
fn nightly_workflow_requires_schedule_dispatch_and_duration() {
    let tree = valid_tree();
    let without_cron = VALID_NIGHTLY.replace("    - cron: \"41 3 * * *\"\n", "");
    tree.write(".github/workflows/nightly-fuzz.yml", &without_cron);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["nightly_schedule"]);

    let without_dispatch = VALID_NIGHTLY.replace("  workflow_dispatch:\n", "");
    tree.write(".github/workflows/nightly-fuzz.yml", &without_dispatch);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["nightly_dispatch"]);

    let short_run = VALID_NIGHTLY.replace("-max_total_time=3600", "-max_total_time=60");
    tree.write(".github/workflows/nightly-fuzz.yml", &short_run);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["nightly_duration"]);

    let wrong_command = VALID_NIGHTLY.replace("cargo fuzz run ${{ matrix.target }}", "true");
    tree.write(".github/workflows/nightly-fuzz.yml", &wrong_command);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["nightly_command"]);
}

#[test]
fn nightly_matrix_accepts_block_sequences_and_rejects_partial_lists() {
    let tree = valid_tree();
    let block = VALID_NIGHTLY.replace(
        "        target:\n          [\n            http_range,\n            internet_archive_response,\n            magnet_parse,\n            path_sanitize,\n            prowlarr_response,\n            subtitle_convert,\n            torrent_bencode,\n            torrents_csv_response,\n            torznab_response,\n          ]",
        "        target:\n          - http_range\n          - internet_archive_response\n          - magnet_parse\n          - path_sanitize\n          - prowlarr_response\n          - subtitle_convert\n          - torrent_bencode\n          - torrents_csv_response\n          - torznab_response",
    );
    assert_ne!(block, VALID_NIGHTLY);
    tree.write(".github/workflows/nightly-fuzz.yml", &block);
    let report = tree.check();
    assert!(report.violations.is_empty(), "unexpected: {report:?}");

    let missing = VALID_NIGHTLY
        .replace("            torznab_response,\n", "")
        .replace("            torrent_bencode,\n", "");
    tree.write(".github/workflows/nightly-fuzz.yml", &missing);
    let report = tree.check();
    assert_eq!(rules(&report), vec!["nightly_matrix"]);
}

#[test]
fn missing_required_files_are_reported() {
    let tree = TempTree::new();
    let report = tree.check();
    let found = rules(&report);
    assert!(found.contains(&"missing_file"));
    assert!(found.contains(&"missing_capability"));
    assert!(found.contains(&"missing_workflows"));
}
