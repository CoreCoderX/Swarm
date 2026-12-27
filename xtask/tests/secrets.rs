//! Behavioural tests for the high-signal secret scanner.

// See the comment in tests/hygiene.rs: integration-test helpers need the
// test-only allowances repeated because Clippy does not classify them as tests.
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::assert_is_empty)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use xtask::secrets::{format_report, scan_contents, scan_tree};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempTree {
    root: PathBuf,
}

impl TempTree {
    fn new() -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("swarm-xtask-secrets-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create temp tree");
        Self { root }
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, contents).expect("write fixture");
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn rules_in(contents: &str) -> Vec<&'static str> {
    scan_contents("fixture.txt", contents)
        .into_iter()
        .map(|finding| finding.rule)
        .collect()
}

#[test]
fn clean_text_has_no_findings() {
    let contents = "The quick brown fox jumps over the lazy dog.\napi key: not-a-key\nAKIA123\n";
    assert!(rules_in(contents).is_empty());
}

#[test]
fn detects_private_key_blocks() {
    let contents = concat!("-----BEGIN ", "PRIVATE KEY-----\nMIIabc\n");
    let rules = rules_in(contents);
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0], "private key block");
}

#[test]
fn detects_aws_access_key_ids_with_exact_length_boundary() {
    let aws = concat!("AK", "IAIOSFODNN7EXAMPLE");
    assert_eq!(
        rules_in(&format!("key = {aws}\n")),
        vec!["AWS access key id"]
    );
    let too_short = concat!("AK", "IA123");
    assert!(rules_in(&format!("{too_short}\n")).is_empty());
    let too_long = concat!("AK", "IAIOSFODNN7EXAMPLEEXTRA");
    assert!(rules_in(&format!("{too_long}\n")).is_empty());
}

#[test]
fn detects_github_and_provider_tokens() {
    let github = concat!("gh", "p_0123456789abcdefghij0123456789");
    let anthropic = concat!("sk-", "ant-api03-0123456789abcdefghij");
    let stripe = concat!("sk_", "live_0123456789abcdef");
    let rules = rules_in(&format!("{github}\n{anthropic}\n{stripe}\n"));
    assert_eq!(rules.len(), 3);
    assert!(rules.contains(&"GitHub token"));
    assert!(rules.contains(&"Anthropic API key"));
    assert!(rules.contains(&"Stripe live key"));
}

#[test]
fn skips_dependency_and_build_directories() {
    let tree = TempTree::new();
    let secret = concat!("gh", "p_0123456789abcdefghij0123456789");
    tree.write("node_modules/pkg/index.js", secret);
    tree.write(".git/config", secret);
    tree.write("target/debug/out.txt", secret);
    tree.write("src/main.rs", "pub fn main() {}\n");
    let report = scan_tree(&tree.root).expect("scan");
    assert_eq!(report.files_scanned, 1);
    assert!(report.findings.is_empty());
}

#[test]
fn report_never_echoes_the_secret_value() {
    let tree = TempTree::new();
    let secret = concat!("gh", "p_0123456789abcdefghij0123456789");
    tree.write("config.txt", &format!("token = {secret}\n"));
    let report = scan_tree(&tree.root).expect("scan");
    assert_eq!(report.findings.len(), 1);
    let text = format_report(&report);
    assert!(!text.contains(secret));
    assert!(text.contains("config.txt:1: possible GitHub token"));
}

#[test]
fn repository_itself_is_clean() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let report = scan_tree(root).expect("scan repository");
    assert!(
        report.findings.is_empty(),
        "secret findings: {:?}",
        report.findings
    );
}
