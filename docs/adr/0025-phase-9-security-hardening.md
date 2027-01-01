# ADR-0025: Phase 9 security hardening gates

- **Status:** Accepted
- **Date:** 2027-01-01
- **Deciders:** Engineering agent (Phase 9 T9.1 implementation)
- **Related tasks:** T9.1
- **Related ADRs:** ADR-0005, ADR-0014, ADR-0017, ADR-0021, ADR-0023

## Context

T9.1 (`AGENTS.md` §5.1-§5.4, §14) requires a security review that
re-validates the threat model end to end: least-privilege Tauri capabilities
per window, a strict CSP audit, dependency review, and `cargo-fuzz` targets
covering every parser listed in `AGENTS.md` §5.3, each run for at least one
hour in nightly CI.

The pre-T9.1 state had four gaps:

1. `apps/app/src-tauri/capabilities/default.json` granted `core:default` on
   desktop even though desktop plugins are only ever called from Rust. The
   Android capability granted only `core:app:allow-exit` and relied on
   `core:app:default` for back-listener registration/removal.
2. `apps/app/src-tauri/tauri.conf.json` did not restrict `form-action`,
   `frame-src`, or `worker-src`.
3. `fuzz/` contained only `subtitle_convert`, and CI ran a 60-second smoke job
   only for that target. No nightly workflow ran the §5.3 targets for one hour.
4. `just check` omitted `pnpm audit --audit-level high` even though
   `AGENTS.md` §5.2 #11 requires it, and no automated check prevented
   capability, CSP, workflow-pinning, or fuzz coverage drift.

Pinned versions checked for this decision: `tauri` 2.13.1,
`@tauri-apps/api` 2.13.0, `cargo-fuzz` 0.13.2, `libfuzzer-sys` 0.4.13,
`quick-xml` 0.41.0 (swarm-search; 0.42.0 also present transitively),
`serde_json` 1, and the existing vendored `librqbit` 9.1.0 sources under
`vendor/`.

## Options considered

### Option A — Tighten capabilities and CSP, enforce with an automated policy check

- Desktop capability `default.json` grants `permissions: []`. Tauri ACLs gate
  core/plugin commands; Swarm's own `#[tauri::command]` handlers are not
  ACL-gated and the UI already uses only custom commands,
  `@tauri-apps/api/core` (`Channel`, `isTauri`), and
  `@tauri-apps/api/app` (`exit`, `onBackButtonPress`).
- Android-only capability `android.json` grants exactly
  `core:app:allow-exit`, `core:app:allow-register-listener`, and
  `core:app:allow-remove-listener`.
- Add `form-action 'none'; frame-src 'none'; worker-src 'none'` to the CSP
  while retaining `style-src-attr 'unsafe-inline'` (dynamic style attributes in
  the UI), `media-src 'self' http://127.0.0.1:*` (loopback stream playback),
  and `connect-src 'self' ipc: http://ipc.localhost`.
- Add `xtask policy` (`just policy`) to `just check`, plus a `pnpm-audit`
  recipe wired into `just check`.
- Add a `fuzzing` feature to `swarm-search` and `swarm-stream` exposing pure
  parser wrappers with fixed synthetic origins, eight new `cargo-fuzz` targets
  (nine total), extensionless seed corpus files under `fuzz/corpus/`, and a
  daily `nightly-fuzz.yml` matrix running every target for 3,600 seconds.

Costs: a future UI feature that needs a stock Tauri plugin API must add the
permission and update the policy baseline/tests; fuzz wrappers add a
non-default feature to two crates; the nightly matrix uses nine job slots.

### Option B — Keep `core:default` and rely on manual review

Lower upfront effort and no risk of missing a future permission, but leaves
unused ACL surface reachable from the WebView and provides no regression gate.
Manual review already allowed the missing `pnpm audit` gate and stale threat
model claims to persist.

### Option C — Put the new fuzz targets in the root workspace

Would share one lockfile and `[patch.crates-io]`, but `cargo-fuzz` requires
nightly-only `-Z` flags that break stable workspace builds/tests, and
`fuzz/` is already an intentionally independent workspace (`AGENTS.md` §6).
Keeping the separate workspace with its own `Cargo.lock` and the same
`[patch.crates-io]` entries preserves stable builds.

## Decision

Adopt Option A.

1. **Capabilities (least privilege per window).** `default.json` has
   `permissions: []`; `android.json` is restricted to `platforms: ["android"]`
   and the three explicit `core:app` permissions. The desktop WebView can no
   longer invoke any Tauri core or plugin command through the ACL; all desktop
   plugins remain Rust-only. Android predictive back keeps working without
   `core:app:default`.
2. **CSP baseline.** Keep the existing directives and add
   `form-action 'none'`, `frame-src 'none'`, and `worker-src 'none'`. The CSP
   keeps no `unsafe-inline`/`unsafe-eval` in `script-src`, and no `unsafe-eval`
   anywhere. `style-src-attr 'unsafe-inline'` is retained because the UI sets
   dynamic inline style attributes; no `<form>` submits natively and no web
   worker exists, so the three new directives are behavior-preserving.
3. **Policy gate.** `xtask policy` validates: capability identifiers,
   windows, platforms, and exact permission sets; every required CSP directive
   and exact source list; the `pnpm-audit` recipe and `just check` wiring for
   both `pnpm-audit` and `policy`; top-level read-only `permissions:` and
   full 40-hex SHA or local-path `uses:` pins in every workflow; and the
   `fuzz/Cargo.toml` target set, target sources, nightly matrix, schedule,
   dispatch trigger, and 3,600-second run duration. `just check` runs
   `policy` and `pnpm-audit`; `just fuzz <target>` runs one target locally.
4. **Fuzz coverage.** Nine targets cover every `AGENTS.md` §5.3 parser:
   `magnet_parse`, `torrent_bencode`, `path_sanitize`, `subtitle_convert`,
   `prowlarr_response`, `torznab_response`, `torrents_csv_response`,
   `internet_archive_response`, and `http_range`. Pure production helpers were
   extracted in `swarm-search` (`parse_search_body` for Prowlarr, Torznab,
   Torrents-CSV, and Internet Archive; `validate_release`; `validate_item`;
   `validate_doc`; `archive_torrent_url`) and `swarm-stream`
   (`parse_range`) so fuzz targets exercise the same validation code as
   production without network or config seams. Fuzz wrappers assert
   provider-independent and provider-specific release invariants, bencode
   determinism and expected-hash behavior, magnet round-trip stability within
   `MAX_MAGNET_BYTES`, path sanitizer output invariants, and HTTP Range bounds.
   Fixture-derived and minimal seeds live in `fuzz/corpus/<target>/`.
   `.github/workflows/nightly-fuzz.yml` runs daily (and on dispatch) with
   `fail-fast: false`, a 90-minute job timeout, `-max_total_time=3600
-rss_limit_mb=2048 -timeout=10` per matrix target, and artifact upload on
   failure. The existing 60-second PR smoke job remains for
   `subtitle_convert`; all workflow actions are pinned by full SHA and the
   workflow has read-only `contents` permission.
5. **Dependency review.** Run `cargo deny check`, `cargo audit`,
   `pnpm audit --audit-level high`, license freshness, and SBOM determinism;
   record the results in the threat model and `PROGRESS.md`. `cargo audit` has
   five allowed warnings (`chrono`, `zbus_names`, `zvariant`,
   `zvariant_derive` unmaintained; `field-offset` yanked) inherited through
   Tauri/keyring transitive dependencies and tracked in `deny.toml`; no
   vulnerability advisories.

The threat model (`docs/security/threat-model.md`) is updated to replace stale
`core:default` claims, document the new controls, and record T9.1 status.

## Consequences

- **Positive:** desktop WebView has zero ACL permissions; Android has the
  minimum stock plugin permissions for predictive back; CSP closes form,
  frame, and worker vectors; capability/CSP/workflow/fuzz drift fails `just
check`; every §5.3 parser has a fuzz target and seed corpus; Node dependency
  advisories are gated at high severity.
- **Negative / costs:** any future JS-facing plugin command requires an
  explicit capability addition and a policy baseline update; the nightly fuzz
  matrix runs nine parallel jobs for up to ~90 minutes nightly; the fuzz
  workspace lockfile is independent from the root lockfile and must be
  regenerated when root dependencies change.
- **Verified by CI (2027-01-01):** nightly fuzz run `53138423579` on `main`
  commit `ee88698` passed all nine targets for 3,600 s each (job durations
  3,773-3,889 s; `magnet_parse` 11,551,230 runs in 3,601 s) with no failure
  artifacts, and post-merge main CI run `53138411806` passed all 11 jobs.
  Earlier nightly runs exposed a wrong canonical-prefix assertion in the
  `magnet_parse` target (fixed in `6d010ee`) and a real tracker
  normalized-length bug in `MagnetLink` (fixed in `ee88698`); see
  `PROGRESS.md`. Local Windows libFuzzer execution was not possible because
  MSVC lacks the ASAN runtime, so execution verification is from GitHub
  Actions Linux runners.
- **Follow-ups:** T9.3 soak/chaos harness (separate ADR-0026); T9.2/T9.4 remain
  Blocked on T7.5 UI refinement.

## Evidence and sources

- `tauri` 2.13.1 sources: `src/ipc/authority.rs` (ACL resolution),
  `src/webview/mod.rs` (invoke ACL check), and `gen/schemas` permission
  definitions; `@tauri-apps/api` 2.13.0 `app.js`/`core.js`
  (`plugin:app|exit`, `plugin:app|register_listener`, `addPluginListener`).
- `apps/app/src-tauri/capabilities/{default,android}.json`,
  `apps/app/src-tauri/tauri.conf.json`.
- UI audit (`grep` for `@tauri-apps` imports, `<form>`, `Worker`): only
  custom commands, `@tauri-apps/api/core`, and `@tauri-apps/api/app` are used;
  no web workers; forms are JS-handled.
- `xtask/src/policy.rs`, `xtask/tests/policy.rs` (18 policy tests),
  `justfile`, `.github/workflows/nightly-fuzz.yml`.
- `fuzz/Cargo.toml`, `fuzz/Cargo.lock`, `fuzz/fuzz_targets/*.rs`,
  `fuzz/corpus/`; `crates/swarm-search/src/fuzzing.rs`,
  `crates/swarm-stream/src/fuzzing.rs`.
- Commands run locally (2027-01-01): `cargo test -p xtask -j 2`;
  `cargo test -p swarm-search --features fuzzing -p swarm-stream --features
fuzzing -j 2`; `cargo clippy -p swarm-search -p swarm-stream -p swarm-domain
-p xtask --all-targets --all-features -j 2 -- -D warnings`; `cargo check
--manifest-path fuzz/Cargo.toml --all-targets -j 2`; `cargo check -p
swarm-app --lib -j 2` (Tauri build script validates tightened capabilities);
  `cargo run -p xtask -j 2 -- policy`; `cargo deny check`; `cargo audit`;
  `pnpm audit --audit-level high`; `node scripts/generate-licenses.mjs
--check`; `node scripts/generate-sbom.mjs --check`.
