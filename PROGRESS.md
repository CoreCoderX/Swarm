# PROGRESS.md

Append-only log of work on Swarm. Newest entries go at the bottom; never edit or
delete older entries. Format follows `AGENT.md` §0.5.

## 2026-12-27 12:36 — T0.1 Repo, tooling, CI — Needs human verification

- Last job done: Created the Cargo workspace (`xtask`, `apps/app/src-tauri`),
  pnpm workspace (`packages/ui`, `apps/app/ui`), Rust 1.99.0 toolchain pin with
  MSRV 1.95, workspace lint policy plus `clippy.toml`, `deny.toml`, `xtask`
  (`hygiene` + `secrets` scanners with 16 tests), `justfile` (20 recipes, `-j 2`
  on every Cargo build/test/run, PowerShell `windows-shell` on Windows),
  `.githooks/pre-commit`, `docs/adr/0001-foundations-and-tooling.md`,
  `docs/architecture.md`, `docs/security/threat-model.md`, Tauri 2.13.1 shell
  `swarm-app` with strict CSP and `core:default` capability, SvelteKit 3 static
  SPA, `@swarm/ui` package with 7 passing unit tests, CI workflow with a
  Windows/macOS/Ubuntu `check` matrix and an MSRV job (SHA-pinned actions,
  `contents: read`), and the repo meta files (LICENSE GPL-3.0-or-later,
  README, CONTRIBUTING, SECURITY, CHANGELOG, CODEOWNERS, PR template, ADR
  template). Recorded H1/H3/H4 decisions from the owner in `TASK.md`.
- Files: `.github/workflows/ci.yml`, `justfile`, `.githooks/pre-commit`,
  `Cargo.toml`, `deny.toml`, `clippy.toml`, `rust-toolchain.toml`, `xtask/`,
  `apps/app/src-tauri/`, `apps/app/ui/`, `packages/ui/`, `docs/`, `TASK.md`,
  root meta files.
- Verified: Windows 11, Rust 1.99.0, Node 22, pnpm 12.17.0.
  - `just check xtask` → exit 0 (cargo fmt check; clippy `-D warnings`;
    xtask 16 tests; `hygiene: OK (39 files scanned)`;
    `secrets: OK (65 files scanned)`; `cargo deny check` → advisories/bans/
    licenses/sources ok; `cargo audit` → 0 vulnerabilities, 379 crate deps;
    Prettier check; ESLint 0 warnings; `svelte-check` 0 errors/0 warnings;
    Vitest 7 passed; SvelteKit SPA build succeeded).
  - `cargo clippy -p swarm-app --all-targets --all-features -j 2 -- -D warnings`
    → exit 0.
  - `pnpm --dir apps/app exec tauri build --debug --no-bundle` → exit 0,
    built `target/debug/swarm-app.exe` with embedded UI.
  - `RUSTUP_TOOLCHAIN=1.95.0 cargo check -p xtask --all-targets --all-features -j 2`
    → exit 0. `cargo metadata` lists 379 locked packages; none declares
    `rust-version` above 1.95 (highest 1.92 for tauri/tao/libappindicator-sys).
  - Pre-commit hook (enabled via `git config core.hooksPath .githooks`): with a
    temporary `value.unwrap()` staged in `xtask/src/lib.rs`, `cargo clippy -p
    xtask ... -- -D warnings` exited 101 and `git commit` was blocked by the
    hook at `pre-commit: clippy xtask` (exit 1); temp change reverted.
  - Bad-license gate: adding `synfx-dsp = "0.5.6"` (GPL-3.0-or-later) to
    `xtask/Cargo.toml` made `cargo deny check licenses` fail with
    `error[rejected]: failed to satisfy license requirements` (`license is not
    explicitly allowed`) and `licenses FAILED` (exit 4); temp change and lockfile
    reverted. Also confirmed a compiling warning fails clippy, and an unused
    local path crate is ignored by `[licenses.private] ignore = true` (workspace
    crates are covered by the workspace license declaration, not cargo-deny).
  - `just check xtask` covers the same non-Rust gates CI runs; CI calls
    `just check` without an argument for the full workspace.
- Not verified: GitHub Actions workflows have not run (no remote configured):
  the Windows/macOS/Ubuntu `check` matrix and the Ubuntu `msrv` job need a push
  to a GitHub remote (human step: push `phase/0-foundations`, confirm all four
  jobs are green). macOS and Linux local toolchains, WebKitGTK, WKWebView, and
  signed/bundled installers were not exercised. Android build job is deferred
  to T0.3 when the Android project is initialised.
- Sources: Tauri v2 prerequisites
  (https://v2.tauri.app/start/prerequisites/), `dtolnay/rust-toolchain`
  `action.yml`, `pnpm/setup` README, `taiki-e/install-action` `TOOLS.md`,
  GitHub API release/tag metadata for pinned action SHAs, repository files.
- Commit: 9af1e36 (work; this entry is committed separately).
- Next: T0.2 engine evaluation spike.
