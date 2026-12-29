# ADR-0001: Foundations, licensing, and tooling baseline

- **Status:** Accepted
- **Date:** 2026-12-27
- **Deciders:** Project owner (H1/H3/H4 decisions), engineering agent (tooling choices)
- **Related tasks:** T0.1
- **Related ADRs:** ADR-0002 … ADR-0007

## Context

Phase 0 starts from an empty repository containing only `AGENTS.md` and `TASK.md`.
T0.1 requires a Cargo workspace, a pnpm workspace, a pinned toolchain, `just`
workflows, lint policy, dependency policy, CI on Windows/macOS/Linux, and a
pre-commit hook. Several fixed decisions (D1–D11) and open questions (H1–H7)
constrain the baseline. The owner resolved three open questions on 2026-12-27:

- **H1:** license is **GPL-3.0-or-later**.
- **H3:** **iOS is not in v1**; Phase 8 stays unstarted.
- **H4:** **Prowlarr is user-run, no sidecar** in v1; T4.6 is not approved.

H2 (final name/bundle ID/icon), H5 (distribution), H6 (signing), and H7 defaults
remain open; the working codename "Swarm" and provisional bundle identifier
(`dev.swarm.client`) are centralised in `branding.toml`. The provisional ID avoids
the `.app` suffix because Tauri warns that it conflicts with the macOS bundle
extension.

## Options considered

### Rust toolchain and edition

- **Option A — pin Rust 1.99.0, edition 2024, MSRV 1.95.** 1.99.0 is the stable
  toolchain installed on the development machine. Edition 2024 is the current
  stable edition. The MSRV floor is forced by dependencies planned for T0.7:
  `specta 2.0.0-rc.29` declares `rust-version = "1.95"` and `tauri 2.13.1`
  declares `1.92`.
- **Option B — pin 1.95.0 (MSRV) as the toolchain.** Fewest surprises for MSRV,
  but misses lints and fixes in the current stable compiler and is older than the
  working environment. Rejected.

### TypeScript version

- **Option A — TypeScript 7.1.2 (current `latest`).** `typescript-eslint 8.77.0`
  declares a peer range of `>=4.8.4 <6.1.0`; `pnpm peers check` reports unmet
  peers for every `@typescript-eslint/*` package. Using it would produce peer
  warnings and an unsupported combination.
- **Option B — TypeScript 6.0.3.** Satisfies `typescript-eslint 8.77.0` with zero
  peer warnings (`pnpm peers check` → "No peer dependency issues found").
  Chosen.

### Package manager and JS runtime

- pnpm 12.17.0 with Node 22 (matching the development machine). CI uses
  `pnpm/setup@v3.2.0` (pinned by commit SHA), which installs pnpm and Node from
  `package.json`'s `packageManager`/runtime declarations and verifies checksums.

### Lint and safety policy

- Clippy: `all` + `pedantic` at warn with a small documented allowance list, and
  restriction lints at deny for `unwrap_used`, `expect_used`, `panic`, `todo`,
  `unimplemented`, `dbg_macro`, `print_stdout`, `print_stderr`,
  `indexing_slicing`, `string_slice`. `clippy.toml` enables Clippy's
  test-aware allowances so `#[cfg(test)]` and `#[test]` code stays ergonomic.
- `unsafe_code = "forbid"` and `missing_docs = "warn"` at workspace level.
- TypeScript strictness: `strict`, `noUncheckedIndexedAccess`,
  `exactOptionalPropertyTypes`, `noUnusedLocals`, `noUnusedParameters`,
  `verbatimModuleSyntax`. ESLint additionally forbids `any`, non-null assertions,
  `@ts-ignore`/`@ts-nocheck`, `console`, `eval`, and `var`.
- CI must fail on forbidden markers and ignored/skipped tests (`AGENTS.md` §0.2).
  `xtask hygiene` implements this as a zero-dependency Rust scanner so it runs
  identically on every OS; `xtask secrets` adds a high-signal secret scan for the
  pre-commit hook and CI.
- Dependency policy: `cargo-deny` with an allowlist of permissive and
  weak-copyleft licenses compatible with GPL-3.0-or-later, wildcard bans, and
  crates.io-only sources. `cargo audit` runs separately.

### License allowlist

- **Option A — allow strong copyleft dependencies.** Simplest for GPL-licensed
  helper crates but risks dragging GPL code into crates we might want to reuse.
- **Option B — permissive + weak copyleft only.** Chosen; matches GPL-3.0-or-later
  compatibility for the dependency set we expect (MIT/Apache-2.0/BSD/ISC/MPL-2.0/
  Unicode/Zlib/OpenSSL) and keeps the dependency graph simple to audit.

### `just check` on shared machines

`AGENTS.md` §16 limits local Cargo invocations to `-j 2`, one process at a time,
and narrow package selections. `just check` therefore takes an optional package
argument: `just check` (no argument) targets the whole workspace for CI, while
`just check <package>` runs fmt/clippy/tests for that package plus every
non-Rust gate. All Rust recipes pass `-j 2` explicitly rather than relying on
Cargo's default job count.

## Decision

1. Adopt GPL-3.0-or-later (`LICENSE`, `Cargo.toml`, `package.json`,
   `branding.toml`) with no sidecar Prowlarr and no iOS work in v1.
2. Pin Rust 1.99.0 via `rust-toolchain.toml`; edition 2024; MSRV 1.95 checked in
   CI with `RUSTUP_TOOLCHAIN=1.95.0`.
3. Pin TypeScript 6.0.3, Svelte 5, pnpm 12.17.0, and the ESLint/Prettier/Vitest
   toolchain recorded in `package.json` and `pnpm-lock.yaml`.
4. Enforce code quality with the workspace lints, `clippy.toml`, ESLint flat
   config, and TypeScript compiler options above.
5. Implement repository gates in `xtask` (`hygiene`, `secrets`) and wire them into
   `just check` and CI; dependency checks use `cargo-deny` and `cargo-audit`.
6. CI (`.github/workflows/ci.yml`, SHA-pinned actions, `contents: read`) runs a
   `check` job on `ubuntu-latest`, `macos-latest`, and `windows-latest` that
   installs the Linux WebKit/GTK dependencies, Rust 1.99.0, Node 22 + pnpm
   12.17.0, `just` 1.60.0, `cargo-deny` 0.22.3, `cargo-audit` 0.23.0, and then
   runs `just check` (fmt, clippy, tests, hygiene, secrets, deny, audit, UI
   format/lint/typecheck/tests/build). A separate `msrv` job runs the same Linux
   dependencies and
   `RUSTUP_TOOLCHAIN=1.95.0 cargo check --workspace --all-targets --all-features --locked`.
   A weekly schedule triggers the same workflow for dependency/advisory drift.
   The Android build job is added in T0.3, when the Android project is
   initialised.
7. `main` is untouched after the initial import; Phase 0 work lands on
   `phase/0-foundations` and is merged only after human approval of the gate.
8. `tauri.conf.json` hooks run with the configuration directory (`src-tauri`) as
   their working directory, so `beforeDevCommand`/`beforeBuildCommand` use
   `pnpm --dir ../ui dev|build` (verified by a failing `ui` path, then a successful
   `tauri build --debug --no-bundle`). `just dev`/`just build` invoke the Tauri CLI
   from `apps/app`.
9. The `justfile` sets `windows-shell := ["powershell.exe", "-NoLogo", "-Command"]`
   because `just` otherwise tries `sh`, which is not on PATH on a stock Windows
   install (`just check xtask` failed with "could not find the shell `sh`" until
   the override was added). Linux and macOS keep the default `sh`.

## Consequences

- **Positive:** every check is reproducible locally; the forbidden-marker gate is
  fast and OS-independent; no lint enforcement depends on IDE configuration;
  licensing is settled for contributions.
- **Negative / costs:** TypeScript is held at 6.0.3 until `typescript-eslint`
  supports 7.x; Clippy `indexing_slicing`/`string_slice` require `.get()`-style
  code in production paths (intentional); integration-test helper functions need
  a file-level test-only allowance because Clippy's `allow-*-in-tests` options do
  not classify them as test code.
- **Not verified locally:** GitHub Actions workflows cannot run without a remote;
  macOS and Linux runs and the MSRV job are marked `Needs human verification`.
- **Follow-ups:** T0.3/T0.7 extend the CI workflow with Android build and binding
  freshness jobs; H2/H5/H6/H7 remain open.

## Evidence and sources

- `TASK.md` §2.1, §2.2, §6 (Phase 0); `AGENTS.md` §3.1, §4, §0.2, §16.
- crates.io API: `tauri 2.13.1` (`rust-version = 1.92`), `specta 2.0.0-rc.29`
  (`rust-version = 1.95`), `librqbit 9.1.0` (`Apache-2.0`).
- npm registry + `pnpm peers check`: `typescript-eslint@8.77.0` peer range
  `typescript >=4.8.4 <6.1.0`; resolved with `typescript@6.0.3`.
- `cargo-deny 0.22.3` configuration template generated by `cargo deny init`.
- `https://www.gnu.org/licenses/gpl-3.0.txt` for `LICENSE`.
- GitHub API tags: `actions/checkout v7.0.1`, `pnpm/setup v3.2.0`,
  `taiki-e/install-action v2.91.10`, `dtolnay/rust-toolchain v1`,
  `Swatinem/rust-cache v2.9.3`.
- `pnpm/setup` README (`runtime`, `cache`, `require-lockfile` inputs);
  `taiki-e/install-action` `TOOLS.md` (prebuilt `just`, `cargo-deny`,
  `cargo-audit`); `dtolnay/rust-toolchain` `action.yml` (`toolchain` input is
  required, it does not read `rust-toolchain.toml` itself).
- Tauri 2 prerequisites (Debian packages): `libwebkit2gtk-4.1-dev`,
  `build-essential`, `curl`, `wget`, `file`, `libxdo-dev`, `libssl-dev`,
  `libayatana-appindicator3-dev`, `librsvg2-dev`.
- `cargo metadata --all-features`: 379 locked packages, none declare a
  `rust-version` above 1.95 (highest: `tauri`, `tao`, `libappindicator-sys` at
  1.92); `RUSTUP_TOOLCHAIN=1.95.0 cargo check -p xtask --all-targets
--all-features -j 2` passed on Windows.

## Gate follow-up: Android CI build

- During Phase 1 gate review on 2026-12-28 the owner found that the deferred
  Android build job had never been added: `.github/workflows/ci.yml` was the
  only workflow, had no path filters, and defined only the desktop `check`
  matrix and `msrv` job. The `android` job now runs on `ubuntu-latest` with
  `actions/setup-java` v6.3.0 (Temurin 21),
  `android-actions/setup-android` v4.0.4 installing platform 37.0, build-tools
  36.1.0, and NDK 28.2.13676358, `dtolnay/rust-toolchain` with
  `x86_64-linux-android`, and runs `just android-init` plus
  `just android x86_64`; it asserts the debug APK emitted by the Tauri CLI
  (`app-universal-debug.apk`, which packages only the requested `x86_64`
  library) exists and is non-empty. Emulator smoke tests and release signing
  stay in T7.3/T7.4.
