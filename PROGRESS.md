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

## 2026-12-27 15:16 — T0.2 Engine evaluation spike — Needs human verification

- Last job done: Built the throwaway, unshipped harness crate `spikes/engine`
  (own `[workspace]`, GPL-3.0-or-later, `librqbit = "=9.1.0"` with
  `default-features = false`, features `rust-tls` + `http-api-client`) with five
  scenarios (`local`, `scale`, `persist`, `public`, `seed`), ran them on the
  release binary, cross-compiled the engine for `aarch64-linux-android`, and
  recorded the verdict in `docs/adr/0002-engine-evaluation.md` (Accepted):
  **Go on librqbit 9.1.0** embedded, never enabling `http-api`; `rust-tls`
  mandatory; Android API 24; default `TcpOnly`/`TcpAndUtp` (no `UtpOnly` on
  Windows until the unreleased `librqbit-utp` PR #4 ships); public-swarm
  listeners raise `max_pending_incoming_handshake_checks` to 4096 and retry
  peers added by address with fresh injection/attempt (failed outgoing peers
  retry only on a 10 s-min ×6 exponential backoff, 24 h cap). The ADR gap
  matrix answers every "?" in TASK.md §5 with Y/N/Partial, evidence, ladder
  step and effort estimate. Also fixed `.githooks/pre-commit` to lint
  standalone-workspace crates via their own `--manifest-path` (the hook only
  knew root workspace members and failed on `engine-spike`).
- Files: `spikes/engine/{Cargo.toml,Cargo.lock,README.md,src/{main,util,local,scale,persist,public}.rs}`,
  `docs/adr/0002-engine-evaluation.md`, `.githooks/pre-commit`, `TASK.md`
  (Status Board T0.2 → `Needs human verification`).
- Verified: Windows 11, Rust 1.99.0, librqbit 9.1.0, NDK 28.2.13676358.
  - `just check` (whole workspace) → exit 0 (fmt; clippy `-D warnings`; tests;
    `hygiene: OK (46 files scanned)`; `secrets: OK (76 files scanned)`;
    `cargo deny check`; `cargo audit`; Prettier; ESLint; `svelte-check`;
    Vitest; SPA build). `cargo fmt --manifest-path spikes/engine/Cargo.toml --
    --check` → exit 0; `cargo clippy --manifest-path spikes/engine/Cargo.toml
    --all-targets --all-features -j 2 -- -D warnings` → exit 0; release rebuild
    + `local` scenario → exit 0 after the clippy cleanup; Prettier check on
    ADR-0002 and `spikes/engine/README.md` → exit 0.
  - `local` (60.8 s, exit 0): URL/magnet add and SHA-256 verification,
    pause/resume + per-torrent limit (512 KiB/s, 5,060 ms), global limit change
    256 KiB/s → 1 MiB/s, file selection (`only_files`/`update_only_files`),
    blocklist (0 peers, tracker still contacted), bind device (Windows error
    recorded), IPv6 loopback, live uTP, dead-peer uTP (`UtpOnly` fails,
    `TcpAndUtp` recovers in 876 ms), delete, piece order (45/48 common pieces
    before rare half → sequential, rarest-first false), streaming (TTFB 5 ms,
    seek 254 ms, 32 MiB window in order, tail piece last → tail priority false).
  - `scale` (9.6 s): 500 torrents — generate 563 ms, add paused 1,664 ms,
    unpause all 1,003 ms, stop 1,012 ms, restore `session_new` 1,199 ms; working
    set +24.1 MB live (48 KB/torrent), +26.5 MB restored; list calls
    0.24–1.04 ms; persisted state 171,904 B.
  - `persist` (26.4 s): fastresume restart read 493 KB in 15 ms vs 537 MB in
    619 ms with fastresume off; hard-killed leecher resumed with no re-hash
    (startup read 821 KB, 29 ops) and at most the ~10.4 MiB unflushed bitfield
    window re-downloaded; final SHA-256 matched.
  - `public` run #3 (386.8 s, exit 0): Debian 13.8.0 netinst ISO 794,820,608 B,
    SHA-256 matched; magnet preview 3,682 ms (614 peers, 157 IPv6); download
    244,104 ms at 3.26 MB/s (TCP v4 437 successes, TCP v6 86); seeding to the
    local leecher: attempt 1 timed out at 0 B (peer dead after 3 handshake
    errors), attempt 2 completed in 7,044 ms, upload delta 794,820,608 B;
    persisted 61,505 B; working set 39 MiB. Runs #1 and #2 are recorded in the
    ADR for transparency (run #1 303.6 s at 2.62 MB/s; run #2 241.5 s but seed
    timed out at 0 B with the default cap).
  - `seed` (restores the persisted public download): plain 7,031 ms; 600
    silent loopback connections with the default cap 256 → timeout at 0 B
    (peer dead, `connection_attempts: 1`); same flood with cap 4096 → 7,226 ms;
    SHA-256 matched in the two successful runs.
  - Cross-compile `--target aarch64-linux-android` (API 24, NDK clang) → exit 0
    in 427.4 s; 20,353,424 B ELF64 AArch64 PIE, SHA-256
    `b70f55b3…450ee1`. API 21 link fails (undefined `getifaddrs`,
    `freeifaddrs`, `stderr`, `pwritev`); `default-tls` fails in `openssl-sys`
    0.9.119 (no OpenSSL), `rust-tls` builds with `aws-lc-sys 0.48.0`.
  - Cleanup: deleted `spikes/engine/out/`, `spikes/engine/target/` (2,502.2 MB)
    and the root `target/` (3,982.4 MB) after the gates passed — 6,484.6 MB
    reclaimed; reports/logs were transcribed into ADR-0002 before deletion.
- Not verified: GitHub Actions CI matrix (no remote configured — human step:
  push `phase/0-foundations` and confirm green); Linux/macOS runtime; UPnP
  against a real router; live SOCKS5 proxy; LSD, PEX, watch folder, tracker
  options, v2/hybrid/web seeds (source-verified only); force-recheck workaround
  end-to-end (T1.2 test); running the engine on Android (T0.3); the failed
  first seed attempt in public run #3 is inferred, not proven, to be handshake
  starvation because pending-check counts are not exposed.
- Sources: `TASK.md` §3.4/§5/§6 T0.2; `AGENT.md` §0.2, §8, §12, §16; librqbit
  9.1.0 and sibling crate sources in the local cargo registry (citations in
  ADR-0002); `https://cdimage.debian.org/debian-cd/current/amd64/bt-cd/`
  (`debian-13.8.0-amd64-netinst.iso.torrent`, `SHA256SUMS`); GitHub
  `ikatson/rqbit` and `ikatson/librqbit-utp` PRs and issues (checked
  2026-12-27); Tauri 2 Google Play guide (Android 7.0 / API 24).
- Commit: 17c29a7 (work; this entry is committed separately).
- Next: T0.3 Tauri mobile spike (ADR-0003).
