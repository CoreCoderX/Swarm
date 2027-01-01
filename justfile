# Developer workflows for Swarm. Run `just --list` for an overview.
# Every Cargo command that builds or runs code passes `-j 2` (AGENTS.md §16).
# `just check` with no argument targets the whole workspace (CI); pass a package
# name locally, e.g. `just check xtask`, to keep builds narrow.

# Windows runners have PowerShell but not a POSIX sh on PATH; use PowerShell for
# recipes on Windows and the default sh everywhere else.
set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

# Install JavaScript dependencies from the lockfile and enable the git hooks.
setup:
    pnpm install --frozen-lockfile
    git config core.hooksPath .githooks

# Check Rust formatting without modifying files.
fmt-check:
    cargo fmt --all -- --check

# Format Rust code.
fmt:
    cargo fmt --all

# Run Clippy with warnings denied for one package (default: whole workspace).
lint-rust pkg="":
    cargo clippy {{ if pkg == "" { "--workspace" } else { "-p " + pkg } }} --all-targets --all-features -j 2 -- -D warnings

# Run Rust tests for one package (default: whole workspace).
test-rust pkg="":
    cargo test {{ if pkg == "" { "--workspace" } else { "-p " + pkg } }} --all-features -j 2

# Fail on forbidden markers, stubs, and ignored/skipped tests.
hygiene:
    cargo run -p xtask -j 2 -- hygiene

# Fail on high-signal credential patterns.
secrets:
    cargo run -p xtask -j 2 -- secrets

# Fail on policy drift: Tauri capabilities, CSP, pinned CI actions, and fuzz coverage.
policy:
    cargo run -p xtask -j 2 -- policy

# Run one fuzz target locally (requires nightly Rust + `cargo install cargo-fuzz`).
fuzz target:
    cargo fuzz run {{ target }}

# Run the soak/chaos harness (defaults: short 15 s / 4 torrent verification).
# Use `just soak 259200 120` for the full 72 h / 120 torrent run.
soak duration="15" torrents="4":
    cargo run -p swarm-cli -j 2 -- soak --duration {{ duration }} --torrents {{ torrents }}

# Regenerate the TypeScript IPC bindings from the Rust command/type contract.
bindings:
    cargo run -p swarm-app --features bindings --bin export_bindings -j 2 -- --write

# Fail when the committed TypeScript IPC bindings are stale.
bindings-check:
    cargo run -p swarm-app --features bindings --bin export_bindings -j 2 -- --check

# Check dependency licenses, bans, advisories, and sources.
deny:
    cargo deny check

# Check RustSec advisories against Cargo.lock.
audit:
    cargo audit

# Fail on high or critical advisories in the JavaScript dependency tree.
pnpm-audit:
    pnpm audit --audit-level high

# Check formatting of the JS/TS/Svelte/docs tree without writing files.
ui-format-check:
    pnpm format:check

# Format the JS/TS/Svelte/docs tree.
ui-format:
    pnpm format

# Fail when generated design tokens/motion curves are stale.
ui-tokens-check:
    pnpm --filter @swarm/ui tokens:check

# Run ESLint with zero warnings allowed.
ui-lint:
    pnpm lint

# Run the Playwright UI axe + visual-regression suite (gallery + shell; needs Chromium).
ui-e2e:
    pnpm --dir apps/app/ui test:e2e

# Type-check the TypeScript and Svelte workspaces.
ui-typecheck:
    pnpm typecheck

# Run UI unit tests.
ui-test:
    pnpm test

# Build the static SPA embedded by the Tauri shell.
ui-build:
    pnpm --dir apps/app/ui build

# Run the desktop app with UI hot reload (Tauri dev).
dev:
    pnpm --dir apps/app exec tauri dev

# Generate the third-party license report (docs/licenses/THIRD-PARTY-NOTICES.txt).
licenses:
    node scripts/generate-licenses.mjs

# Fail when the committed third-party license report is stale.
licenses-check:
    node scripts/generate-licenses.mjs --check

# Generate the release CycloneDX SBOM (dist/sbom/swarm-<version>.cdx.json).
sbom:
    node scripts/generate-sbom.mjs

# Fail when SBOM generation is not byte-for-byte deterministic.
sbom-check:
    node scripts/generate-sbom.mjs --check

# Build the desktop app and its installers (capped at two Cargo jobs).
build:
    node scripts/tauri-build.mjs

# Dry-run the release pipeline: license freshness, SBOM, and installers.
release-dry-run: licenses-check sbom build

# Fetch and verify the pinned libmpv-2.dll into apps/app/src-tauri/resources (Windows).
libmpv:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1

# Regenerate the gitignored Android project under apps/app/src-tauri/gen/android.
# Run this once after a clean clone (requires ANDROID_HOME, NDK_HOME and JAVA_HOME).
android-init:
    pnpm --dir apps/app exec tauri android init --ci

# Build an Android APK for one ABI (default: x86_64 emulator, debug).
# Pass debug="false" for a release build; see docs/adr/0003 for signing notes.
android target="x86_64" debug="true":
    pnpm --dir apps/app exec tauri android build{{ if debug == "true" { " --debug" } else { "" } }} --target {{ target }} --apk

# Run the adb-driven Android smoke test (cold start, magnet intents, process
# death, Doze) against a booted emulator or test device. Destructive: installs
# the debug APK, clears app data, and toggles Doze/battery state.
android-smoke:
    node scripts/android-smoke.mjs

# Build the unsigned x86_64 release APK and AAB and enforce the T7.3 Android
# size budget (AGENTS.md section 9).
android-size:
    node scripts/android-size-budget.mjs --build

# Run Rust tests for one package (default: whole workspace) plus UI tests.
test pkg="": (test-rust pkg) ui-test

# Run every quality gate. Pass a package name locally (`just check xtask`) to
# keep Cargo builds narrow; with no argument the whole workspace is checked, as
# CI does on each OS.
check pkg="": (fmt-check) (lint-rust pkg) (test-rust pkg) bindings-check hygiene secrets policy licenses-check sbom-check deny audit pnpm-audit ui-format-check ui-tokens-check ui-lint ui-typecheck ui-test ui-build
