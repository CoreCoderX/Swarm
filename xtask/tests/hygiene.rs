//! Behavioural tests for the forbidden-marker hygiene scanner.

// Integration-test helpers are not classified as "test code" by Clippy's
// allow-*-in-tests options (they live outside `#[test]` functions), so the
// test-only allowances are repeated here. Production code stays strict.
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::assert_is_empty)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use xtask::hygiene::{Report, scan_contents, scan_tree};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempTree {
    root: PathBuf,
}

impl TempTree {
    fn new() -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("swarm-xtask-hygiene-{}-{id}", std::process::id()));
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

    fn scan(&self) -> Report {
        scan_tree(&self.root).expect("scan temp tree")
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn markers_in(path: &str, contents: &str) -> Vec<&'static str> {
    scan_contents(path, contents)
        .into_iter()
        .map(|violation| violation.marker)
        .collect()
}

#[test]
fn clean_tree_passes_with_zero_violations() {
    let tree = TempTree::new();
    tree.write(
        "crates/demo/src/lib.rs",
        "pub fn add(a: u32, b: u32) -> u32 { a + b }\n",
    );
    tree.write("package.json", "{\"name\": \"demo\"}\n");
    let report = tree.scan();
    assert_eq!(report.files_scanned, 2);
    assert!(report.violations.is_empty());
}

#[test]
fn detects_identifier_markers_in_rust_and_config() {
    let tree = TempTree::new();
    tree.write(
        "crates/demo/src/lib.rs",
        "// TO\x44O: finish this\nfn x() {}\n",
    );
    tree.write("justfile", "# FI\x58ME later\n");
    let report = tree.scan();
    assert_eq!(report.violations.len(), 2);
    assert_eq!(report.violations[0].path, "crates/demo/src/lib.rs");
    assert_eq!(report.violations[0].line, 1);
}

#[test]
fn detects_rust_stub_macros_and_ignored_tests() {
    let contents =
        "fn a() { to\x64o!() }\nfn b() { unimplemented\x21() }\n#[ig\x6eore]\nfn c() {}\n";
    let found = markers_in("crates/demo/tests/it.rs", contents);
    assert_eq!(found.len(), 3);
    assert!(found.iter().any(|marker| marker.contains("todo")));
    assert!(found.iter().any(|marker| marker.contains("unimplemented")));
    assert!(found.iter().any(|marker| marker.contains("ignore")));
}

#[test]
fn detects_skipped_focused_and_ts_suppressed_tests() {
    let contents = "it.sk\x69p('a', () => {});\n  test.on\x6cy('b', () => {});\n// @ts-ig\x6eore\n// @ts-no\x63heck\nxit('c', () => {});\n";
    let found = markers_in("packages/ui/src/demo.test.ts", contents);
    assert_eq!(found.len(), 5);
}

#[test]
fn does_not_flag_tokens_inside_identifiers() {
    let contents = "// TODOS are fine here\nconst profit = exit(1);\nconst fitt = 1;\n";
    assert!(markers_in("packages/ui/src/demo.ts", contents).is_empty());
}

#[test]
fn rust_only_rules_ignore_typescript_files() {
    let contents = "const text = 'todo\x21()';\n";
    assert!(markers_in("packages/ui/src/demo.ts", contents).is_empty());
}

#[test]
fn skips_dependencies_build_output_docs_and_fixtures() {
    let tree = TempTree::new();
    let marker = "TO\x44O";
    tree.write("node_modules/pkg/index.js", &format!("// {marker}\n"));
    tree.write("target/debug/gen.rs", &format!("// {marker}\n"));
    tree.write("docs/adr/0001.md", &format!("{marker} in docs is fine\n"));
    tree.write("AGENTS.md", &format!("{marker}\n"));
    tree.write(
        "crates/demo/tests/fixtures/sample.json",
        &format!("{{\"q\":\"{marker}\"}}\n"),
    );
    tree.write(
        "plugins/demo/android/.tauri/tauri-api/Plugin.kt",
        &format!("// {marker}\n"),
    );
    tree.write("crates/demo/src/lib.rs", "pub fn ok() {}\n");
    let report = tree.scan();
    assert_eq!(report.files_scanned, 1);
    assert!(report.violations.is_empty());
}

#[test]
fn reports_line_numbers_and_forward_slash_paths() {
    let tree = TempTree::new();
    tree.write("crates/demo/src/lib.rs", "fn a() {}\n\n// FI\x58ME\n");
    let report = tree.scan();
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].path, "crates/demo/src/lib.rs");
    assert_eq!(report.violations[0].line, 3);
}

#[test]
fn repository_itself_is_clean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let report = scan_tree(root).expect("scan repository");
    assert!(
        report.violations.is_empty(),
        "hygiene violations: {:?}",
        report.violations
    );
}
