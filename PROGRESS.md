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

## 2026-12-28 00:58 — T0.3 Tauri mobile spike — Needs human verification

- Last job done: Built the Tauri 2 Android hello-torrent spike and recorded
  ADR-0003. Added the workspace plugin `tauri-plugin-platform-android` (Rust
  `plugin::Builder` + Kotlin `PlatformPlugin`, `SwarmForegroundService` of type
  `dataSync`, `SwarmForegroundState` snapshot, `SwarmNotifications` channel and
  Pause/Resume/Stop actions, manifest/resources), the throwaway `hello.rs`
  engine/poller (librqbit 9.1.0 session over app-specific external storage
  `<getExternalFilesDir>/swarm/{downloads,session,hello-state.json,hello-status.json}`,
  rate limit, persisted state, launch extras) and the Svelte hello page
  (`src/lib/ipc.ts`, `+page.svelte`). Extended `spikes/engine` with the `serve`
  seeder/tracker scenario and `justfile` with `android-init`/`android`.
  Recorded the ringbuf advisory analysis (RUSTSEC-2026-0293) in `deny.toml` and
  `.cargo/audit.toml`, added `.tauri` to hygiene/secrets/gitignore and a
  version to the plugin path dependency (cargo-deny wildcard).
- Files: `plugins/platform-android/**`, `apps/app/src-tauri/src/{lib.rs,hello.rs}`,
  `apps/app/src-tauri/Cargo.toml`,
  `apps/app/ui/{package.json,src/lib/ipc.ts,src/routes/+page.svelte}`,
  `spikes/engine/{src/serve.rs,src/main.rs,src/util.rs,README.md}`,
  `docs/adr/0003-tauri-mobile-spike.md`, `justfile`, `Cargo.toml`,
  `Cargo.lock`, `pnpm-lock.yaml`, `deny.toml`, `.cargo/audit.toml`,
  `.gitignore`, `xtask/src/{hygiene.rs,secrets.rs}`, `xtask/tests/hygiene.rs`,
  `TASK.md`.
- Verified: `just check` exit 0 (fmt, clippy `-D warnings`, Rust tests
  swarm-app 4 / plugin 6 / xtask 9+7, hygiene 65 files, secrets 102 files,
  cargo deny advisories/bans/licenses/sources ok, cargo audit with one allowed
  unmaintained warning, prettier, eslint, svelte-check 0 errors/0 warnings,
  7 UI tests, SPA build). Android: debug x86_64 APK built (249.3 MB universal,
  targetSdk 37, minSdk 24) and installed on AVD `Medium_Phone_API_36.1`
  (Android 16 / API 36): cold-start HTTP torrent add + 64 MiB download with
  matching SHA-256; notification Pause/Resume/Stop via real taps; screen-off
  survival (progress 28.8 -> 38.8 MB in 10 s, `isForeground=true`,
  foregroundId 4201, `dataSync`); `kill -9` at 90.2% and cold relaunch
  restored from fastresume to seeding (SHA matched; seeder 68,583,424 B
  uploaded = 102.2%); Wi-Fi-only pause on LTE and resume on Wi-Fi; cleartext
  proof (APK rebuilt with `usesCleartextTraffic=false` still fetched
  `http://10.0.2.2` torrent/tracker and downloaded all 64 MiB; seeder
  67,108,864 B = 1.0x, announces 82). Memory PSS: 118,251 KiB UI-only stopped;
  125,920 KiB background/screen-off active download; 134,108 KiB seeding;
  170,586-179,764 KiB foreground/stalled runs. Battery window (46.1 s,
  simulated unplugged, screen off, active 1 MiB/s): emulator computed drain
  0 mAh (unusable), app UID 0.00119 mAh, CPU 5.01 s, 36 notification
  wakelocks 7.80 s, Wi-Fi 37.98 MB rx / 451 KB tx; a 62 s stalled run showed
  49 wakelocks 9.88 s. The 6 h `dataSync` timeout was not waited out.
  Cleanup after gates (reclaimed 15,401 MB): deleted `spikes/engine/out`
  (192.0 MB), `spikes/engine/target` (1,386.5 MB), root `target`
  (12,554.8 MB), gitignored `gen/android` (1,248.9 MB), plugin `.tauri` and
  `build` (0.9 MB), and temporary logs/screens/measurement directories
  (~18.1 MB); the Android emulator was killed and Gradle daemons stopped.
- Not verified: physical Android device (none attached; run the same APK and
  flow on hardware); `ACCESS_LOCAL_NETWORK` runtime grant/deny on Android 17 /
  API 37 (no system image; state normalised to `unknown` on API 36); real 6 h
  `dataSync` timeout and deep-Doze behaviour (45 s window stayed
  `mState=INACTIVE`); real battery drain; iOS (not built per H3; foreground-only
  feasibility and App Store risk documented in ADR-0003); a second download
  against the same seeder stalled at 4 MiB in one measurement run and was not
  reproduced in the clean run (re-check in T1.2 with an in-process seeder);
  Android build emits one `unused_must_use` warning from Tauri's mobile entry
  wrapper (documented in ADR-0003, T7.1 follow-up). Human: confirm the
  RUSTSEC-2026-0293 reachability-based ignore in `deny.toml`.
- Sources: ADR-0003 (Android FGS timeout/types and local-network docs, Apple
  guideline 2.5.4, background task docs, TorrentFreak 2009, librqbit /
  librqbit-utp / tauri-macros source paths); TASK.md T0.3; AGENT.md §0, §3.2,
  §12, §16.
- Commit: f352b27 (work; this entry is committed separately).
- Next: T0.4 Playback capability spike (ADR-0004).

## 2026-12-28 01:55 - T0.4 Playback capability spike - Needs human verification
- Last job done: Built the 32-clip matrix generator (`tools/make_matrix.py`;
  ffmpeg N-121583, 2 s, 160x90, 12 MP4 + 12 MKV codec rows, 2 WebM rows, 2
  multi-audio rows, 4 embedded-subtitle rows, external `en.vtt` on 3 rows;
  1,497,220 bytes), the auto-run browser harness, a standalone loopback Range
  server with token prefix/Host check/206/416 and result collection, a
  WebView2 WinForms host, a Gradle Java spike app with `WebViewActivity` and
  `Media3Activity`, and a Rust libmpv C-API probe. Recorded ADR-0004: v1 ships
  WebView Tier 1 on desktop plus libmpv as Windows Tier 2 (multi-audio,
  embedded subtitles, codec gaps; embedding check deferred to T5.4), Media3
  1.11.2 as Android's only in-app player, Tier 1 + "open externally" with no
  Tier 2 on macOS/Linux in v1, and "open externally" as the fallback per cell.
- Files: `spikes/playback/{README.md,tools/**,harness/**,server/**,
  webview2/**,android/**,libmpv/**}`, `docs/adr/0004-playback-capabilities.md`,
  `.gitignore`, `TASK.md`.
- Verified: `just check` exit 0 (fmt-check, clippy `-D warnings`, workspace
  tests, hygiene, secrets, cargo deny, cargo audit, prettier, eslint,
  svelte-check, UI tests, SPA build); standalone `server` and `libmpv` crates
  each pass `cargo fmt --check`, `cargo clippy --all-targets --all-features
  -j 2 -- -D warnings`; server `cargo test -j 2` 4/4. Server manual checks: 206
  `Content-Range: bytes 0-99/35216`, 416, 404 bad token, harness/subs 200.
  WebView2 159.0.4402.78: 32/32 played, pixel 144/144, >=5 vfc frames, decoded
  audio+video bytes > 0 (AC-3 audio 21,504 B on all 8 rows), external VTT
  cues=2 on 3 rows, embedded `textTracks` empty, `audioTracks` unsupported.
  Android 16 emulator WebView 134.0.6998.135: 32/32 video, 24/32 audio; 8 AC-3
  rows audio bytes 0; external cues=2; embedded textTracks empty; no
  audioTracks. Media3 1.11.2: 32/32 READY and played >=500 ms; 8 AC-3 rows
  audio track unsupported; MKV multi-audio switch to Opus (ja) advanced
  595->1240 ms; MP4 multi-audio switch blocked by unsupported AC-3; embedded
  MP4 `mov_text`, MKV SubRip and ASS selectable via override; WebM embedded
  WebVTT exposed no text group; external VTT selectable. libmpv
  v0.42.0-269-gafd386480 (client API 2.7, null VO/AO): 32/32 loaded and played,
  all audio/subtitle tracks enumerated with codecs/languages/titles. Playwright
  WebKit 1.66.1 (supplementary only, not WKWebView/WebKitGTK): 11/32 played
  (MP4 H.264/HEVC/VP9, MP4 multi-audio, MP4 embedded), 7 AV1 rows failed with
  MediaError 3, 14 rows timed out waiting for metadata. A first commit attempt
  was rejected by the pre-commit hook (`collapsible_if` in `libmpv`); fixed,
  reformatted and re-run clean, then committed. Cleanup: stopped server,
  emulator and Gradle, deleted `spikes/playback/out` (1.7 MB), `server/target`
  (14.3 MB), `libmpv/target` (3.1 MB), Android `build`/`.gradle` (12.9 MB),
  `webview2/bin|obj` (2.5 MB), `gen/android` (0.3 MB), root `target` (19.1 MB),
  temp `swarm-t04*` (285.4 MB) and Playwright browsers (186.0 MB): 525.2 MB
  measured; root `target` was recreated by the gates.
- Not verified: real WKWebView (macOS) and WebKitGTK (Linux): run the harness
  in a real host and record results (Playwright WebKit is not a substitute);
  physical Android device and API 37 system image (emulator used, no AC-3
  decoder and software codecs); on-screen libmpv embedding (probe used
  `vo=null`/`ao=null`) and libmpv audio/subtitle switching via properties
  (only enumeration and external `sub-add` verified); WebView2 playback on
  machines without the HEVC/VP9/AV1/Web Media Store extensions; long-GOP
  seeking, 4K/HDR, and ASS styling. Human steps are in
  `spikes/playback/README.md`; update ADR-0004 Tables A/B after runs.
- Sources: ADR-0004; TASK.md T0.4 and section 3.5; WebM container guidelines
  and FAQ, webm-discuss 2013-07-17 thread; Media3 1.11.2 Maven POM/AAR and
  `javap` signatures; crates.io `tauri-plugin-libmpv` 0.3.2; shinchiro
  mpv-winbuild-cmake 20261210 dev archive.
- Commit: 0cd9125 (work; this entry is committed separately).
- Next: T0.5 Prowlarr contract spike (ADR-0005).

## 2026-12-28 02:13 - T0.5 Prowlarr contract spike - Needs human verification
- Last job done: No Docker/Podman, WSL distro or admin rights on this host, so
  the T0.5 Docker run was replaced by the official Prowlarr 3.2.1.5871 Windows
  core build (GitHub zip 119,633,232 B, SHA-256 4C95884A...C71D9, .NET 10.0.16)
  on loopback 127.0.0.1:9696 with a fresh data dir, plus the local Torznab stub
  `spikes/prowlarr/torznab_stub.py` on 127.0.0.1:47900 (4 synthetic releases,
  healthy/failing/slow personalities, valid 299 B torrent, infohash
  e518da0db3c42d45b23fcac724077c37b2b1278b). Wrote `spikes/prowlarr/capture.py`,
  which added 3 Torznab indexers (ids 1-3) to a fresh Prowlarr and recorded 32
  requests into `fixtures/prowlarr/` (27 files: 24 JSON response bodies,
  `download.torrent`, 1 XML 429 body, `capture.json`; 6 metadata-only empty-body
  cases), scrubbing both API keys, proxy `link` values and host paths. Captured
  healthy status/indexers/search (4 results, categories, paging, empty), health,
  indexerstatus, proxy .torrent download (200 application/x-bittorrent, 299 B,
  infohash matches search, header-auth variant 200, no-key 401), 401 empty
  bodies, unknown-route 404, RFC 7807 validation 400, indexer-test 400, slow
  indexer timeout (13.97 s, 200 partial results), failing indexer swallowed
  (200 partial results), all-failing 200 [], all-blocked 400 and health error
  "All indexers are unavailable due to failures", proxy 404/500 JSON, proxy
  429 XML + Retry-After, and indexer test failure embedding the upstream URL
  with the key scrubbed. Recorded ADR-0005: hand-written minimal Prowlarr v1
  client over reqwest(rustls)+serde (no OpenAPI exists; schema is 6.5 MB of
  658 indexer definitions), `X-Api-Key` header for API and proxy download
  (apikey query stripped), `indexerIds=-2` for all torrent indexers (-1 is
  Usenet), typed model, error taxonomy (Unreachable, Unauthorized, Timeout,
  AllIndexersUnavailable, PartialIndexerFailure, IndexerBackoff,
  DownloadRejected, InvalidRequest, NotFound, UnexpectedStatus/InvalidResponse),
  timeouts/retries/cancellation rules, SSRF notes, and T4.2 wiremock/contract
  test plan. Added unverified Docker equivalent `spikes/prowlarr/compose.yaml`
  pinned to lscr.io/linuxserver/prowlarr:3.2.1.5871-ls174 (tag checked via
  Docker Hub API; image never pulled). Added `__pycache__/` and `*.pyc` to
  `.gitignore` and amended the work commit to drop stray `.pyc` files.
- Files: `docs/adr/0005-prowlarr-contract.md`, `fixtures/prowlarr/**`,
  `spikes/prowlarr/{README.md,capture.py,torznab_stub.py,compose.yaml}`,
  `.gitignore`, `TASK.md`.
- Verified: `capture.py` was run from fresh Prowlarr data dirs three times;
  the first two exposed script bugs (scrubbed `downloadUrl` reused for the real
  proxy fetch; failed indexer-test capture blocking provider 1 before the
  download captures), both fixed, and the third run exited 0. Two earlier
  exploratory probe runs also matched the recorded statuses, bodies and
  infohash. Manifest parses (25 JSON files valid), proxy torrent
  SHA-256 99742027800027648209d15f269a3460f43dd9cec35ec2f1e09cf2bf495f0ca5,
  bencode infohash equals search `infoHash`; stub upstream bytes identical;
  download with `X-Api-Key` header and no `apikey` query returned the same 299
  bytes; no raw keys (`swarm-t05-local-test-key`, `local-torznab-key`) or
  username in `fixtures/prowlarr`; pre-commit hook passed fmt, hygiene,
  secrets, prettier on work commit. Prowlarr and stub stopped, temp
  `%TEMP%/swarm-t05` deleted (418,427,521 B = 399.0 MB reclaimed).
- Not verified: Docker/compose run (no Docker on host) and live Docker test;
  repeated `categories` query keys (same ASP.NET Core List<int> binder as
  verified repeated `indexerIds`, not captured); upstream-500 proxy download
  body (seen during probing as 500 RSS XML "Download failed", not in fixtures);
  Prowlarr versions other than 3.2.1.5871; HTTPS/reverse-proxy/urlBase setups;
  T4.2 contract tests are planned, not yet written (Phase 4). Human step:
  optionally run `docker compose -f spikes/prowlarr/compose.yaml up -d` on a
  Docker host and re-run capture.py to confirm parity.
- Sources: ADR-0005; fixtures/prowlarr/capture.json; Prowlarr develop source
  (SearchController.cs, SearchResource.cs, ReleaseSearchService.cs,
  NewznabController.cs, DownloadMappingService.cs, TorznabRssParser.cs,
  NewznabCapabilitiesProvider.cs, IndexerCapabilitiesCategories.cs,
  HealthController.cs, IndexerStatusController.cs, IndexerStatusCheck.cs,
  IndexerCheck.cs); Prowlarr release page; Docker Hub tags API for
  linuxserver/prowlarr.
- Commit: 1f7e69d (work; this entry is committed separately).
- Next: T0.6 M3E feasibility spike (ADR-0006).

## 2026-12-28 02:50 - T0.6 M3E feasibility spike - Needs human verification
- Last job done: Ported the needed androidx.graphics.shapes 1.1.0 subset
  (RoundedPolygon, Rounding, measure, feature mapping, DoubleMapper, Morph,
  MaterialShapes recipes, SVG path serializer) to strict TypeScript in
  packages/ui/src/lib/shapes/ and exported it from @swarm/ui. Generated the
  golden fixture fixtures/m3e/reference.json (223,014 bytes) from the real
  Kotlin library via JDK 21 + the published AAR (classes.jar sha256
  3277C8A0...D0D2E) and committed the generator; a clean recompile reproduced
  the fixture byte-for-byte (sha256 6705406A...45CB3E). Built the Svelte 5
  prototype harness in spikes/m3e/harness (loader: SVG path, Canvas 2D, CSS
  clip-path: path(); wavy progress: SVG path + clipPath, Canvas 2D; reduced
  motion static alternatives; auto benchmark POSTing payloads to
  spikes/m3e/bench_server.py), plus spikes/m3e/cdp_bench.py for throttled
  headless Chrome and spikes/m3e/README.md. Measured 7 payloads in
  spikes/m3e/results/ (5 valid, 2 excluded exploratory emulator runs kept for
  transparency). ADR-0006 selects the TypeScript port and Canvas 2D primary
  rendering with SVG static reduced-motion paths and rejects WASM and CSS
  clip-path.
- Files: fixtures/m3e/reference.json; spikes/m3e/**;
  packages/ui/src/lib/shapes/**; packages/ui/src/lib/index.ts;
  packages/ui/tsconfig.json; pnpm-workspace.yaml; pnpm-lock.yaml;
  docs/adr/0006-m3e-shapes.md; .gitignore; .prettierignore; TASK.md.
- Verified: pnpm --filter @swarm/ui test -> 2 files, 36 tests passed
  (9 shapes + 8 morphs vs Kotlin reference; tolerance 1e-5; 1e-6 fails at
  1.11e-6 worst deviation); pnpm lint, pnpm format:check, pnpm typecheck,
  pnpm test -> all exit 0; pnpm --filter @swarm/m3e-harness build -> 82.9 kB
  JS (30.4 kB gz) + 2.5 kB CSS; Chrome 159 412x915 @2.625 software-raster
  60 Hz runs: 60.0 fps at CPU 1x and 6x for all scenarios (combined-svg
  59.76 fps at 6x, 1 interval >25 ms), 14.6-23.2 fps at CPU 20x with Canvas
  5.5-6.1 ms render avg vs SVG 9.7-10.3 ms and clip-path 8.6 ms; unthrottled
  headless Chrome 143.4-143.6 fps, render avg 0.09-0.31 ms. Android emulator
  (AVD Medium_Phone_API_36.1, Android 16, 4 vCPU, 4 GB, SwiftShader software
  GPU, WebView 134.0.6998.135, 411x914 CSS @2.625, 60 Hz, settle 5 s / warmup
  1.5 s / measure 4 s): loader-svg 56.75 fps, loader-canvas 55.02,
  loader-clip-path 55.0, wavy-svg 50.75, wavy-canvas 55.0 (no interval
  >50 ms), combined-svg 45.56; JS render avg 0.27-0.65 ms. Android mid-run
  screenshot showed the Canvas loader drawing a morphed shape. Reduced motion:
  Chrome --force-prefers-reduced-motion --dump-dom showed
  data-reduced-motion="static" and all components data-renderer="static";
  normal page showed animated svg/canvas/clip-path; screenshots of both modes
  inspected. Bench server stopped, emulator stopped, temp %TEMP%/swarm-t06 and
  repo build outputs (harness/dist, playback android build/.gradle) deleted:
  115,879,787 bytes (110.5 MiB) reclaimed.
- Not verified: sustained 60 fps (or 30 fps fallback trigger) on a physical
  low-end Android device (emulator uses SwiftShader software rendering and
  reached only 51-57 fps single-component, 45.6 fps combined); WebView2,
  WKWebView and WebKitGTK rendering; prefers-reduced-motion on Android WebView;
  determinate loading indicator prototype (engine has circle -> softBurst
  morph; Compose pre-rotates circle 18 degrees, left to T2.2); wavy progress
  geometry is a sine-band approximation, not pixel-parity with Compose. Human
  steps are in spikes/m3e/README.md and ADR-0006: build the harness, run
  bench_server.py, adb reverse tcp:47951 tcp:47951, open
  /?bench=1&label=low-end-<device>&measure=10000&warmup=2000&settle=5000 on
  the phone, accept fps >= 58 with p95 <= 17.5 ms and zero >50 ms intervals or
  apply the documented 30 fps fallback, toggle Android reduce motion and
  confirm static SoftBurst/flat bar.
- Sources: ADR-0006; spikes/m3e/README.md; fixtures/m3e/reference.json;
  androidx.graphics:graphics-shapes-android:1.1.0 AAR + sources jar
  (Google Maven), kotlin-stdlib 2.0.21, collection-jvm 1.5.0; MaterialShapes.kt
  and LoadingIndicator.kt on androidx-main (fetched 2026-12-28); TASK.md T0.6
  and section 4 research notes; results payloads listed in ADR-0006.
- Commit: 480f8e7 (work; this entry is committed separately).
- Next: T0.7 IPC contract and codegen (ADR-0007).

## 2026-12-28 03:35 - T0.7 IPC contract and codegen - Needs human verification
- Last job done: Evaluated `tauri-specta` 2.0.0-rc.30 and selected it over a
  `specta`/`ts-rs` custom build step (ADR-0007). Added the pure contract crate
  `crates/swarm-ipc` (`AppError` `{ code, message_key, details }` with sorted
  string tokens and `CODE_*`/message-key constants, `EventEnvelope<T>`
  `{ protocolVersion, seq, emittedAtMs, payload }`, `IPC_PROTOCOL_VERSION = 1`,
  sample request/response/snapshot/delta DTOs, deterministic `sample_roundtrip`
  validation). Migrated all 13 hello commands to one Tauri Specta
  `builder()` with `collect_commands!`, removed `HelloError` (typed `AppError`
  envelopes with `error.hello.*` keys and token-only details; `last_error` and
  `lifecycle_error` are `Option<AppError>`), and added the
  `ipc_sample_roundtrip` command streaming snapshot seq 1 + delta seq 2 over a
  per-call `Channel<EventEnvelope<SampleStreamEvent>>`. Added the
  `export_bindings` binary (`--write`/`--check`, temp-file byte compare) with
  `just bindings` / `just bindings-check`, both `bindings-check` inside
  `just check`. Replaced the hand-written `apps/app/ui/src/lib/ipc.ts` with
  `apps/app/ui/src/lib/ipc/`: generated `bindings.ts` (25,299 bytes, 14
  commands, committed), `errors.ts` (envelope normalization, `ipc_unavailable`
  fallback, English message catalog), `projection.ts` (snapshot replaces;
  delta only when current and `seq == lastSeq + 1`; rejections mark stale;
  fresh channel starts from the empty projection), `index.ts` (normalized
  wrappers and `runSampleRoundtrip` with one fresh-channel retry), plus Vitest
  tests. Added the "IPC contract self-test" card to the hello page and Vitest
  (`apps/app/ui/vitest.config.ts`, `src/test-setup.ts`). Excluded generated
  bindings from Prettier/ESLint and passed `--no-warn-ignored` in the
  pre-commit ESLint step so staging the generated file does not fail the hook.
- Files: `crates/swarm-ipc/**`; `apps/app/src-tauri/{Cargo.toml,src/ipc.rs,
  src/hello.rs,src/lib.rs,src/bin/export_bindings.rs,tests/ipc_roundtrip.rs}`;
  `apps/app/ui/src/lib/ipc/**`; `apps/app/ui/src/routes/+page.svelte`;
  `apps/app/ui/{package.json,tsconfig.json,vitest.config.ts,src/test-setup.ts}`;
  `plugins/platform-android/{Cargo.toml,src/model.rs}`; `Cargo.toml`;
  `Cargo.lock`; `pnpm-lock.yaml`; `justfile`; `eslint.config.js`;
  `.prettierignore`; `.githooks/pre-commit`;
  `docs/adr/0007-ipc-contract-and-codegen.md`; `docs/architecture.md`;
  `CHANGELOG.md`; `README.md`.
- Verified: `just check` (whole workspace, Rust 1.99.0) exit 0: `cargo fmt
  --check`; workspace clippy; tests (swarm-ipc 9, swarm-app 5 lib + 2
  integration `tests/ipc_roundtrip.rs`, platform-android 6, xtask hygiene 9 +
  secrets 7; 0 failed/ignored); `bindings-check`; `xtask hygiene` OK (123 files);
  `xtask secrets` OK (207 files); `cargo deny` advisories/bans/licenses/sources
  ok with only the two pre-existing allowed warnings (`field-offset` yanked,
  `chrono` unmaintained RUSTSEC-2026-0543); `cargo audit` exit 0 with the same
  two allowed warnings; Prettier check; ESLint 0 warnings; `svelte-check
  --fail-on-warnings` 0 errors/0 warnings; Vitest `@swarm/app` 2 files/16 tests
  and `@swarm/ui` 2 files/36 tests; `vite build` static SPA. `cargo +1.95.0
  check --workspace --all-targets --all-features --locked -j 2` exit 0
  (Finished in 5m 20s), confirming the pinned prerelease crates on the
  declared MSRV. Stale-binding gate verified manually: appending `// stale` to
  `bindings.ts` made `just bindings-check` exit 1 with `... is stale; run
  \`just bindings\` and commit the result`; restoring it exited 0. The
  mock-runtime test asserts typed response, snapshot/delta envelopes and order,
  and exact error JSON; UI Vitest drives the generated command via `mockIPC`
  and the real `Channel`. Pre-commit hook (fmt, hygiene, secrets, changed-package
  clippy, Prettier, ESLint) passed on the work commit.
- Not verified: the round-trip inside a live Tauri WebView (Windows WebView2,
  macOS WKWebView, Linux WebKitGTK, Android WebView); automated coverage uses
  Tauri's mock runtime, `mockIPC` and the real `Channel`, plus `vite build`.
  GitHub Actions matrix not run (no remote configured; the same `just check`
  runs locally). The 2-4 Hz stats coalescing cadence belongs to the Phase 1
  engine stream. Human steps: with the repo remote configured, run `just
  bindings-check` (or `just check`) and confirm CI passes on all three desktop
  OSes; run `just dev` (or an Android build via `just android`) and press "Run
  sample command" on the hello page; expect projection `current`, label
  `swarm`, counter `7`, last sequence `2`, attempts `1`, envelopes `2`.
- Sources: `docs/adr/0007-ipc-contract-and-codegen.md`; crates.io API metadata
  for `tauri-specta` (newest `2.0.0-rc.30`, max stable `1.0.2`, MIT); local
  cargo registry sources for `tauri-specta` 2.0.0-rc.30, `tauri-specta-macros`
  2.0.0-rc.30, `tauri-specta-pin` 0.1.1, `specta` 2.0.0-rc.29,
  `specta-typescript` 0.0.16, `specta-serde` 0.0.16; Tauri 2.13.1 mock-runtime
  and channel sources; `@tauri-apps/api` 2.13.0 `Channel` and `mocks` APIs;
  `TASK.md` T0.7, D9 and section 3.3; `AGENT.md` sections 4, 7, 9, 11, 12.
- Commit: 6888c6b (work; this entry is committed separately).
- Next: Phase 0 gate report; await human approval before Phase 1 (T1.1).

## 2026-12-28 10:50 - Phase 0 gate follow-up: remote CI green, advisory proof, RC pins, unverified register - Needs human verification
- Last job done: Added the `origin` remote
  (`https://github.com/CoreCoderX/Swarm.git`; the repository existed empty)
  and pushed `phase/0-foundations`. CI run `52226363955` (head `a0706a6`)
  passed `check (windows-latest)` and `msrv (1.95.0)` but failed
  `tests/ipc_roundtrip.rs` on `ubuntu-latest` and `macos-latest`: the mock
  request used `http://tauri.localhost`, which only matches the local origin
  on Windows/Android; Unix resolves the local origin as `tauri://localhost`,
  so Tauri's ACL rejected the command with
  `ipc_sample_roundtrip not allowed. Plugin not found`. Fixed `invoke()` in
  `apps/app/src-tauri/tests/ipc_roundtrip.rs` to select the local origin with
  `cfg!(any(windows, target_os = "android"))` (Tauri's documented test
  pattern) in `7773201`. Re-verified from source that RUSTSEC-2026-0293 is
  **unreachable** and recorded the evidence in ADR-0003 (and cross-references
  in `deny.toml` / `.cargo/audit.toml`) in `297e822`; the project owner
  accepted the exact `tauri-specta` `2.0.0-rc.30` / `specta` `2.0.0-rc.29` RC
  pins and ADR-0007 records that acceptance. Pushed both commits; CI run
  `52229604947` (head `297e822`) is **green: all four jobs passed**
  (`check` on ubuntu-latest, macos-latest, windows-latest; `msrv (1.95.0)`).
- Files: `apps/app/src-tauri/tests/ipc_roundtrip.rs`;
  `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/adr/0007-ipc-contract-and-codegen.md`; `deny.toml`;
  `.cargo/audit.toml`; `PROGRESS.md`.
- Verified: `cargo test -p swarm-app --test ipc_roundtrip -j 2` -> 2 passed
  on Windows after the origin fix; `cargo fmt --all -- --check` exit 0;
  pre-commit hook passed on `7773201` and `297e822`. GitHub Actions run
  `52229604947` (head `297e822`) -> success on all four jobs (clean clone
  `just check` on Ubuntu, macOS, Windows and Rust 1.95.0 MSRV check).
  RUSTSEC-2026-0293 source verification: advisory affects `ringbuf < 0.5.2`
  `Consumer::skip`/`clear` only when an element `Drop` panics before
  `advance_read_index`; `cargo tree -i ringbuf --locked` shows only
  `ringbuf v0.4.8 <- librqbit-utp v0.7.0 <- librqbit v9.1.0 <- swarm-app`;
  `librqbit-utp-0.7.0` only instantiates `SharedRb<Heap<u8>>`
  (`src/stream_tx.rs:129`), never calls `clear()`, and only calls `skip()`
  via `UserTx::truncate_front` (`src/stream_tx.rs:83`) from
  `stream_dispatch.rs:1000-1001`; `u8` has no `Drop` impl so the panicking
  drop cannot occur. The ignore stays with T9.1 re-checking on updates.
- Not verified (register; all remain `Needs human verification` in
  `TASK.md`):
  - **Due before Phase 0 merge / repository settings (human):** branch
    protection requiring CI and the "intentionally bad PR is blocked" check
    on GitHub (local `cargo deny` license rejection and pre-commit clippy
    rejection were verified in T0.1, but no bad PR was opened on GitHub).
  - **Due Phase 1 (T1.2):** engine runtime on Linux/macOS (CI will run the
    new T1.2 tests there; T0.2 ran on Windows only); force-recheck workaround
    end-to-end (forget keep-files + re-add); shutdown-during-download resume
    without full re-hash; second-download stall re-check with an in-process
    seeder.
  - **Due Phase 2 (T2.2 / T2.3):** live Tauri WebView IPC round-trip
    (WebView2, WKWebView, WebKitGTK, Android WebView) and the 2-4 Hz stream
    cadence in the real app; sustained 60 fps (or 30 fps fallback) on a
    physical low-end Android device, WebView2/WKWebView/WebKitGTK M3E
    rendering, Android WebView reduced motion, determinate loading
    indicator, wavy-progress pixel parity.
  - **Due Phase 3 (T3.4 / T3.6):** real-router UPnP, live SOCKS5 proxy,
    LSD/PEX/watch-folder runtime verification, v2/hybrid/web seeds,
    protocol encryption/interface-binding gaps from ADR-0002.
  - **Due Phase 4 (T4.2 / T4.4):** Prowlarr Docker/compose rerun, repeated
    `categories` query keys, upstream-500 proxy download body, Prowlarr
    versions other than 3.2.1.5871, HTTPS/reverse-proxy/`urlBase` setups.
  - **Due Phase 5 (T5.1-T5.4):** real WKWebView and WebKitGTK playback,
    physical Android device and API 37 system image, on-screen libmpv
    embedding plus audio/subtitle switching, WebView2 codecs without
    HEVC/VP9/AV1/Web Media extensions, long-GOP seeking, 4K/HDR, ASS
    styling, physical-device streaming tail-piece behavior.
  - **Due Phase 6 (T6.2-T6.4):** signed/bundled desktop installers and
    signed updates on clean Windows/macOS/Linux machines.
  - **Due Phase 7 (T7.1 / T7.3):** physical Android device run of the
    Tauri mobile spike flow (screen-off foreground service, process-kill
    resume), `ACCESS_LOCAL_NETWORK` grant/deny on Android 17/API 37, real
    6 h `dataSync` timeout, deep-Doze and battery-drain measurements, the
    Tauri mobile `unused_must_use` warning, Android Keystore `SecretStore`,
    and the **Android build job in CI** (T0.1 bullet, deferred in ADR-0001
    to T0.3 but not yet added to `.github/workflows/ci.yml`; emulator smoke
    tests are T7.3).
  - **Due Phase 9 (T9.1 / T9.2 / T9.3):** re-check RUSTSEC-2026-0293 and
    the `tauri-specta` RC pins on dependency updates, screen-reader and
    accessibility audits, and the 72-hour soak/chaos runs.
- Sources: GitHub Actions API runs `52226363955` and `52229604947` plus
  their job logs; `ringbuf-0.4.8/src/traits/consumer.rs:227-252`,
  `librqbit-utp-0.7.0/src/stream_tx.rs:82-131`,
  `librqbit-utp-0.7.0/src/stream_dispatch.rs:995-1001`; local advisory-db
  `RUSTSEC-2026-0293.md`; `cargo tree -i ringbuf --locked`; project owner
  instructions in the Phase 0 gate follow-up.
- Commit: 7773201 (test fix) and 297e822 (advisory evidence + RC pin
  acceptance); this entry is committed separately.
- Next: Phase 1 (T1.1-T1.5) on `phase/1-headless-core` branched from
  `phase/0-foundations`; librqbit is "go" per ADR-0002.

## 2026-12-28 11:16 — T1.1 Domain model — Done
- Last job done: added `crates/swarm-domain` (pure, no IO/tokio) with canonical
  `AppError` + stable codes/message keys (re-exported by `swarm-ipc`, specta
  behind the domain `specta` feature so generated bindings are unchanged),
  `InfoHash` (40-hex or 32-base32 parse, lowercase hex display/serde),
  `TorrentId` (non-zero u64), `FileIndex`, `Bytes`, `Rate`, `Percent`
  (basis points 0..=10000), `Ratio` (hundredths, integer comparisons),
  `TorrentState`, redacted `Secret<T>`, strict v1 `MagnetLink` parser
  (xt/dn/tr only, caps, no credentials/v2/unknown schemes), and pure
  `sanitize_path` / injected-probe `ensure_within_root` /
  `resolve_download_target` (absolute, drive/UNC/backslash, colons, `.`/`..`,
  NUL/control, `<>"|?*`, trailing dot/space, reserved Windows device names
  incl. extensions, 255-byte components, 32-component depth, 4096-byte total,
  symlink traversal, lexical containment).
- Files: `Cargo.toml`; `crates/swarm-domain/` (`src/{lib,error,ids,value,
  torrent,secret,magnet,path}.rs`, `proptest-regressions/magnet.txt`);
  `crates/swarm-ipc/` (error module removed, re-export from domain);
  `docs/architecture.md`; `TASK.md`; `PROGRESS.md`.
- Verified: `cargo test -p swarm-domain -p swarm-ipc -j 2` -> swarm-domain 37
  passed (proptest suites: magnet canonical round-trip, arbitrary text/NUL
  rejection, safe path components stay contained, `..` always rejected,
  arbitrary strings never panic) and swarm-ipc 6 passed;
  `cargo clippy -p swarm-domain -p swarm-ipc --all-targets --all-features
  -j 2 -- -D warnings` -> exit 0; `cargo run -p swarm-app --bin
  export_bindings -j 2 -- --check` -> exit 0 (bindings unchanged);
  pre-commit hook passed on 39364e3.
- Not verified: non-Windows runtime behavior of `resolve_download_target`
  (pure tests are platform-independent; Linux/macOS CI runs them); no live
  symlink creation test because creating symlinks on Windows needs extra
  privileges (symlink handling is covered with the injected probe).
- Sources: `TASK.md` T1.1; `AGENT.md` §3.2/§5.2; `crates/swarm-ipc/src/
  {lib,error,sample}.rs`; `url` 2.5.9 `form_urlencoded`; librqbit 9.1.0
  `librqbit-core/src/{hash_id,magnet}.rs` for wire encodings.
- Commit: 39364e3 (this docs update is committed separately).
- Next: T1.2 Engine adapter (`swarm-engine`).

## 2026-12-28 14:26 - T1.2 Engine adapter - Done

- Last job done: added `crates/swarm-engine` implementing `TorrentEngine` over
  embedded librqbit 9.1.0 (`rust-tls`, `http-api-client`; never `http-api`):
  validated `EngineConfig` (`download_root`, optional JSON persistence dir,
  listener address/mode with `TcpOnly`/`TcpAndUtp`, DHT/trackers/LSD/UPnP
  switches, raised pending-handshake cap, global rate limits), `AddOptions`
  and `FileSelection`; add from `.torrent` bytes, magnet links (list-only
  metadata preview with timeout, tracker augmentation, info-hash match, then
  normal add with seen peers), and HTTP(S) URLs (bounded streaming download,
  size cap, redirect limit, connect/total timeouts); `MetadataResolved`
  events; initial and updated file selection; idempotent pause/resume;
  remove with or without files; force recheck via delete-keep-files + re-add
  with `overwrite: true`; stats, peer snapshots, trackers, global rate limit
  updates, `open_stream` returning a public `TorrentStream`
  (`AsyncRead + AsyncSeek`), and idempotent graceful shutdown. All public
  types are domain or engine types, librqbit failures become typed
  `EngineError` values mapped to canonical `AppError` tokens, unsafe paths
  (traversal, separators, reserved device names, symlinks, invalid encodings,
  duplicate names) are rejected before files are written, embedded trackers
  are validated like caller trackers, and only this crate imports librqbit.
  Added the `testing` feature harness (loopback HTTP tracker/file server,
  in-process seeder, torrent creation and raw crafted-torrent builders,
  deterministic pattern files, SHA-256 verification, fastresume bitfield
  inspection, bounded polling helpers). Removed the T0.3 hello spike
  (`hello.rs`, 13 hello commands, hello UI page/wrappers/error keys,
  hello-specific bindings); kept `Platform::init()`, `ipc_sample_roundtrip`,
  the sample self-test card, and regenerated `bindings.ts`; shell runtime
  dependencies narrowed to Tauri/Specta/swarm-ipc/platform plugin with
  `serde_json` dev-only.
- Files: `Cargo.toml`, `Cargo.lock`, `crates/swarm-domain/src/lib.rs`,
  `crates/swarm-engine/` (`Cargo.toml`, `src/{lib,config,error,types,stream,
  engine,testing}.rs`, `tests/common/mod.rs`, `tests/{download,lifecycle,
  persistence,safety}.rs`), `apps/app/src-tauri/{Cargo.toml,src/{lib,ipc}.rs}`
  (`hello.rs` deleted), `apps/app/ui/src/lib/ipc/{bindings,errors,index,
  index.test}.ts`, `apps/app/ui/src/routes/+page.svelte`,
  `docs/architecture.md`, `docs/adr/0002-engine-evaluation.md`,
  `docs/adr/0003-tauri-mobile-spike.md`, `CHANGELOG.md`, `TASK.md`,
  `PROGRESS.md`.
- Verified (Windows 11, Rust 1.99.0, Node 22, pnpm):
  - `cargo test -p swarm-engine --all-features -j 2 --no-fail-fast` -> 20
    unit tests, 6 `download`, 4 `lifecycle`, 2 `persistence`, 3 `safety`
    passed (35 total). Coverage: loopback in-process seeder + leecher
    completes a 3-file torrent over a local tracker with metadata event,
    SHA-256 per file, announce count, trackers and duplicate rejection;
    magnet add resolves metadata and completes with SHA-256; URL add fetches
    `.torrent` over HTTP and completes with SHA-256; initial selection and
    `set_file_selection` materialize only selected files (derived from
    metadata, not assumed order) then all files; `open_stream` reads, seeks,
    rejects out-of-range file; throttled progress, stats/ratio, live TCP peer
    visibility, paused peers empty, pause/resume/pause-during-seed idempotency,
    rate-limit validation and update; add-paused; remove keep-files/re-add/
    remove-delete; missing-torrent and invalid-request typed errors;
    cancelled-after-shutdown operations; crafted malicious torrents rejected
    (traversal, reserved device names, symlink attr, invalid UTF-8, duplicate
    names) via file and URL with downloads root left empty; force recheck
    repairs a 192 KiB zeroed prefix of a 640 KiB download and verifies
    SHA-256; graceful shutdown of a throttled 48 MiB download (after `.bitv`
    flush, >= 16 pieces persisted) restores from persistence without re-add,
    reports progress >= persisted bits and completes with SHA-256.
  - `cargo test -p swarm-engine -j 2` (default features) -> 19 unit tests,
    integration targets gated by `testing` ran 0 tests; exit 0.
  - `cargo clippy -p swarm-engine --all-targets --all-features -j 2 --
    -D warnings` and the default-features variant -> exit 0.
  - `cargo test -p swarm-app --all-features -j 2` -> 2 `ipc_roundtrip`
    passed; `cargo clippy -p swarm-app --all-targets --all-features -j 2 --
    -D warnings` -> exit 0; `export_bindings --write` then `--check` -> exit 0.
  - `pnpm format:check`, `pnpm lint`, `pnpm typecheck`, `pnpm test` (apps UI
    16 passed, packages/ui 36 passed), `pnpm --dir apps/app/ui build` -> all
    exit 0.
  - `cargo run -p xtask -j 2 -- hygiene` -> OK (143 files); `secrets` -> OK
    (228 files); pre-commit hook passed on 6b60fff (fmt, scans, clippy for
    swarm-app/swarm-domain/swarm-engine, Prettier, ESLint).
- Not verified:
  - Linux/macOS execution of the loopback engine tests (CI runs the same
    suite there; local runs were Windows only).
  - No kernel read-counter measurement of the fastresume restart; the test
    proves `.bitv` persistence and restored progress >= persisted pieces and
    relies on librqbit's `validate_fastresume`
    (`torrent_state/initializing.rs:86-199`, samples <= 64 claimed pieces and
    skips `FileOps::initial_check` when valid). `Session::stop()` does not
    force-flush the bitfield (`FLUSH_BITV_EVERY_BYTES` = 16 MiB in
    `torrent_state/live/mod.rs:173`), so a graceful stop can require
    re-downloading up to 15 MiB of unflushed pieces, never a full re-hash.
  - No Android cross-compile or device run of `swarm-engine` in this task;
    librqbit feature pinning follows ADR-0002 and T7.1 covers device checks.
  - The T0.3 4 MiB stall was not reproduced: repeated and 48 MiB in-process
    seeder runs completed; recorded as a follow-up re-check in CI.
- Sources: `TASK.md` T1.2; `AGENT.md` §3.2/§4/§5.2/§12; ADR-0002;
  librqbit 9.1.0 registry source `src/{session.rs,session_persistence/json.rs,
  torrent_state/mod.rs,torrent_state/initializing.rs,torrent_state/live/mod.rs,
  api.rs,limits.rs,bitv_factory.rs}`; `librqbit-core-9.1.0/src/
  torrent_metainfo.rs`; `crates/swarm-engine/tests/*`.
- Commit: 6b60fff (this docs update is committed separately).
- Next: T1.3 Store (`swarm-store`).

## 2026-12-28 15:01 - T1.3 Store - Done
- Last job done: added `crates/swarm-store` with the async, object-safe
  `Store` repository trait and `SqliteStore` over bundled SQLite (`rusqlite`
  0.44.0, `fallible_uint`): every query runs in
  `tokio::task::spawn_blocking` over a mutex-guarded connection locked only
  inside the blocking closure, file databases use WAL, `synchronous = FULL`,
  `foreign_keys = ON`, `secure_delete = ON`, and a 5 s busy timeout, and all
  `*_ms` timestamps are caller-supplied (never the system clock). Forward-only
  migrations through `PRAGMA user_version` (schema v1: `torrents`, `settings`,
  `search_history`, `playback_positions`; v2 adds `queue_position` backfilled
  by `(added_at_ms, info_hash)`, queue index, `labels` with NOCASE unique
  names, and `torrent_labels`), each migration plus version bump in one
  transaction. Opening validates the SQLite header and `PRAGMA
  integrity_check` before migrating; corrupt databases and orphaned
  sidecars are renamed to a free `<name>.corrupt[.N]` sibling (sidecars moved
  first with rollback on failure, originals never deleted) before creating a
  fresh database, reported via `OpenReport { recovery: Option<Recovery> }` and
  logged with only a reason token; newer schemas fail with `SchemaTooNew`
  untouched. Repository semantics: torrents validated (name, absolute UTF-8
  output folder, timestamps fit i64) and appended at `MAX(queue_position)+1`;
  `set_queue_order` requires the exact stored set once (atomic otherwise,
  rule `mismatch`); labels trimmed/bounded/case-insensitive-deduped with
  canonical reuse, orphan pruning, canonical sorted return, case-insensitive
  delete, `LabelSummary` counts; settings keys lower-case dotted segments with
  alphanumeric edges and secret-like names (`secret(s)`, `password(s)`,
  `passwd`, `apikey`, `credential(s)`, `token(s)`, `api.key`, `private.key`)
  rejected as `secret_material`, values must be valid JSON <= 64 KiB; search
  history trimmed, control-free, <= 512 chars, deduped by query, capped at
  100 entries (new query always kept), deletable and clearable; playback
  positions require an existing torrent, reject `position_ms > duration_ms`
  when duration is known, cascade on torrent removal, and support per-file
  list/remove. Added `SecretStore` (store/load/delete; missing load is
  `Ok(None)`, delete is idempotent), validated `SecretKey` (`[a-z0-9._-]`,
  alphanumeric segment edges, 1..=128 chars), `validate_secret_value`
  (non-empty, <= 2,048 UTF-8 bytes, no NUL), and `DesktopSecretStore` on
  Windows/macOS/Linux wired directly to `keyring-core` plus
  `windows-native-keyring-store` (Credential Manager),
  `apple-native-keyring-store` (`keychain`), and
  `zbus-secret-service-keyring-store` 2.0.0 (Secret Service over
  `secret-service` 6.0.0 / `zbus` 6.9.0). Keychain calls run on the blocking
  pool; keyring errors map to redacted `SecretError` tokens without backend
  text. No Android implementation, stub, or plaintext fallback exists (T7.1).
  `StoreError`/`SecretError`/`SecretKeyError` carry only stable tokens, never
  raw SQLite/OS/keychain text, paths, rows, or secret values. Fixed a
  pre-existing `cargo-deny` wildcard finding by pinning `swarm-domain`'s
  version in `crates/swarm-ipc/Cargo.toml`. Recorded the schema, recovery,
  and keychain choices (including the RUSTSEC-2026-0724-driven move from the
  `keyring` 4.2 `v1` facade to `keyring-core` + zbus 6 stores) in ADR-0008.
- Files: `Cargo.toml`, `Cargo.lock`, `crates/swarm-ipc/Cargo.toml`,
  `crates/swarm-store/` (`Cargo.toml`, `src/{lib,error,model,store,migrations,
  sqlite,secret,desktop}.rs`, `tests/{store,secrets}.rs`),
  `docs/architecture.md`, `docs/adr/0008-store-schema-and-desktop-secrets.md`,
  `CHANGELOG.md`, `TASK.md`, `PROGRESS.md`.
- Verified (Windows 11, Rust 1.99.0):
  - `cargo clippy -p swarm-store --all-targets --all-features -j 2 --
    -D warnings` -> exit 0.
  - `cargo test -p swarm-store --all-features -j 2` -> 18 unit tests
    (migration contiguity, fresh migrate, forward migration from v0 and v1
    with seeded v1 rows preserved and deterministic queue backfill, newer
    schema rejected untouched, failed migration rollback, model validation,
    key validation, secret-value redaction, desktop service validation,
    keyring error redaction, invalid secret rejected before keychain access,
    Windows live keychain round-trip), 12 `store` integration tests (torrent
    CRUD and atomic queue reorder, input validation, label canonicalization
    and pruning, settings JSON/secret-key rejection, search history
    dedupe/prune/clear, playback validation and cascade, reopen persistence
    and 16 concurrent writers through `Arc<dyn Store>`, garbage-database
    recovery with sidecar quarantine and original-byte preservation, corrupt
    pages behind a valid header recovered as `IntegrityFailure`, orphaned WAL
    quarantined, newer schema byte-for-byte untouched, invalid paths), and 1
    `secrets` integration test (global tracing capture plus canary scan of
    every file in the data directory, logs, and errors; confirms secret-like
    setting keys rejected and secrets redacted) -> 31 passed, 0 failed.
  - `cargo deny check` -> exit 0 (advisories, bans, licenses, sources; only
    pre-existing duplicate/unmatched-license warnings). `cargo audit` -> exit
    0 (only the pre-existing `chrono` unmaintained and `field-offset` yanked
    warnings). The initial run flagged RUSTSEC-2026-0724 on `zbus` 5.19.1 from
    `keyring` 4.2's `v1` facade; switching to `keyring-core` + platform
    stores resolved to `zbus` 6.9.0 and `secret-service` 6.0.0 with no
    advisory ignore.
  - `cargo run -p xtask -j 2 -- hygiene` -> OK (154 files); `secrets` -> OK
    (239 files); pre-commit hook passed on 149072b (fmt check, scans, clippy
    swarm-store, Prettier).
- Not verified / Needs human verification:
  - **Due Phase 3 (T3.4):** live desktop keychain round-trip on Linux
    (requires a desktop Secret Service session; headless CI runners have
    none) and on macOS Keychain (local tests ran on Windows only, where the
    live round-trip test passed); real Prowlarr API key save/load through the
    settings UI. Linux/macOS compilation and execution of `swarm-store`
    (including the zbus 6 store wiring) is covered by the CI matrix, not by
    this local Windows run.
  - Android Keystore `SecretStore` is intentionally absent (T7.1 scope) and
    no plaintext fallback exists.
- Sources: `TASK.md` T1.3; `AGENT.md` §0.5/§3.2/§4/§5.2/§12; ADR-0008;
  `rusqlite-0.44.0/src/types/{from_sql,to_sql}.rs`; registry sources
  `keyring-4.2.0/src/v1.rs`, `keyring-core-1.1.1/src/{lib,api,error}.rs`,
  `zbus-secret-service-keyring-store-2.0.0/src/store.rs`;
  https://rustsec.org/advisories/RUSTSEC-2026-0724; crates.io API metadata for
  `keyring`, `keyring-core`, `zbus`, and `zbus-secret-service-keyring-store`;
  `crates/swarm-store/src/migrations.rs` tests; `crates/swarm-store/tests/*`.
- Commit: 149072b (this docs update is committed separately).
- Next: T1.4 Core services (`swarm-core`).

## 2026-12-28 15:37 — T1.4 Core services — Done

- Last job done: Added `crates/swarm-core` with pure rule modules and the
  `Core` actor. `queue.rs`: `QueueManager` with stable `Vec` order, separate
  download/seed slot classes, force-start exemption from limits, over-limit
  release from the highest queue position, download→seed reclassification
  without an engine pause, exact-permutation `reorder`, and invalid `reconcile`
  protection; proptest plus unit cases verify limits are never exceeded,
  order stays stable, and force-start is honored. `scheduler.rs`: validated
  weekly `DaySet` + `SpeedSchedule` local-time windows (half-open, midnight
  wrap using yesterday's selected day, `start == end` full day) and
  `SpeedSettings` selection. `clock.rs`: injected `Clock` (`now_ms`,
  `local_time`) with `SystemClock` (jiff system timezone) and `ManualClock`
  under `cfg(any(test, feature = "testing"))`. `goals.rs`: ratio (integer
  hundredths) and seeded-time goals, `SeedTimer` accumulating only while
  seeding, pause or remove actions. `actions.rs`: validated `CompletionActions`
  (`notify` on by default, `open_folder` off, optional argument-vector
  `run_program` off by default with bounds/control-character validation and no
  shell interpolation). `settings.rs`: `SettingsService` over `Store` with
  four versioned camelCase JSON sections (`settings.{queue,speed,seeding,
  completion}.v1`), validation before persistence, and per-section default
  fallback that logs only the section key on invalid stored JSON.
  `events.rs`: `TorrentSnapshot`, `TorrentStatsSnapshot`, `RemovalReason`, and
  `CoreEvent` (`TorrentAdded`, `TorrentStateChanged`, `TorrentCompleted`,
  `TorrentRemoved`, `StatsUpdated`, `SpeedLimitsChanged`). `core.rs`: `Core`
  actor with bounded mpsc commands (64) + oneshot replies, bounded broadcast
  events (64), `CoreOptions` sample interval (default 250 ms, zero rejected,
  `None` for manual `sample`), startup settings load + store/engine
  reconciliation (prune stale rows, adopt unknown engine torrents, pause
  engine-active restored torrents, resume in persisted order, apply limits),
  add with store-failure engine rollback, pause/resume/force-start/remove/
  reorder with validation, runtime seed-goal overrides, sticky failure
  recovery on explicit resume/force-start, immediate state events, coalesced
  ≤ 4 Hz stats batches suppressing unchanged snapshots, completion emitted
  once before goal-driven removal, goal removal keeping files, and idempotent
  ordered shutdown (cancel token, join sampler, persist queue order, then shut
  down engine; store errors still propagate after engine shutdown).
- Files: `Cargo.toml`, `Cargo.lock`, `crates/swarm-core/` (`Cargo.toml`,
  `src/{lib,clock,error,queue,scheduler,goals,actions,settings,events,core,
  core_tests}.rs`), `docs/architecture.md`,
  `docs/adr/0009-core-queue-actor-events-and-actions.md`, `CHANGELOG.md`,
  `TASK.md`, `PROGRESS.md`.
- Verified (Windows 11, Rust 1.99.0):
  - `cargo fmt --all -- --check` -> clean.
  - `cargo clippy -p swarm-core --all-targets --all-features -j 2 -- -D
    warnings` -> exit 0.
  - `cargo test -p swarm-core --all-features -j 2` -> 45 passed, 0 failed
    (clock, queue incl. proptest, scheduler windows and serde, goals,
    actions, settings fallback/validation/persistence, and core actor tests
    with fake engine/store + `ManualClock`: queue add/pause/resume/force-start
    limits, reorder validation/persistence/restart, completion once + ratio
    pause, seeded-time excluding paused time, goal removal keeping files and
    event order, 4 Hz coalescing with immediate transitions, background
    sampling + ordered/idempotent shutdown, zero interval/list failure
    rejection, startup prune/adopt/restore, schedule boundaries via injected
    local time, settings persistence/rollback, add rollback, stats failure
    recovery, remove slot release, shutdown failure ordering).
  - `cargo deny check` -> exit 0 (advisories, bans, licenses, sources; only
    pre-existing duplicate/unmatched-license warnings). `cargo run -p xtask -j
    2 -- hygiene` -> OK (166 files); `secrets` -> OK (252 files);
    pre-commit hook passed on d4e56b6 (fmt check, scans, clippy swarm-core,
    Prettier).
- Not verified / Needs human verification:
  - **Due Phase 1 CI (this branch push):** Linux and macOS compilation/tests
    of `swarm-core` (including jiff system timezone resolution) run in the CI
    matrix; local verification was Windows-only.
  - **Due Phase 3/6 (T3.3, T3.4, T6.1, T7.1):** native execution of completion
    actions (desktop notification, opening the file manager, spawning the
    configured argument-vector program; Android equivalents) is implemented by
    the platform shell, not in headless `swarm-core`. Persistent per-torrent
    seed-goal overrides and the settings/queue IPC wiring are T3.3/T3.4.
- Sources: `TASK.md` T1.4; `AGENT.md` §2.6/§2.7, §3, §5.2.8; ADR-0009;
  `crates/swarm-core/src/*`; `crates/swarm-engine/src/{engine,types,config}.rs`;
  `crates/swarm-store/src/{store,model}.rs`; `justfile`; `.githooks/pre-commit`.
- Commit: d4e56b6 (this docs update is committed separately).
- Next: T1.5 CLI harness (`swarm-cli`).

## 2026-12-28 15:48 — T1.5 CLI harness — Done

- Last job done: Added `crates/swarm-cli` (`swarm-cli` binary, manual
  argument parser, no clap, no `unwrap`/`expect`/`panic` in binary code) and
  registered it as a workspace member. Global `--state <DIR>` (default
  `<system temp>/swarm-cli`, relative paths resolved against the current
  directory, parent-directory components rejected) selects a state directory
  holding `swarm.sqlite3`, `downloads/`, and engine persistence in `engine/`.
  Commands: `add <path|magnet|url> [--folder <DIR>] [--force-start]`, `list`,
  `stats` (samples once), `pause <HASH>`, `resume <HASH>`, `force-start
  <HASH>`, and `limits [--max-downloads N] [--max-seeds N] [--download-bps N]
  [--upload-bps N]` (reads or updates queue limits and normal speed limits
  via `Core::set_queue_limits`/`Core::set_speed_settings`), plus `--help`/
  `-h` and exit code 2 for usage errors. Every normal command starts the core
  (restoring persisted state), executes one operation, and shuts down in core
  teardown order; startup failures after the engine starts shut the engine
  down explicitly. `scenario` is the CI acceptance scenario: RAII temp
  workspace, deterministic pattern files (`alpha.bin` 300 KiB and
  `nested/beta.bin` 420 KiB), `create_torrent_bytes`, loopback `TestServer`
  tracker with the in-process `TestSeeder`, loopback-only `LibrqbitEngine`
  (DHT/LSD/UPnP off, TCP loopback ephemeral), file-backed `SqliteStore`,
  `SystemClock`, and `Core` with background sampling; it adds the local
  torrent through `Core::add`, drives `Core::sample` with a bounded 60 s
  deadline, requires `Seeding` with `finished` and full progress plus a
  matching `CoreEvent::TorrentCompleted`, verifies both files with
  `wait_for_pattern_file` and SHA-256 digests, prints `scenario: PASS`, and
  always shuts down/joins core (engine), seeder, and test server before the
  workspace is removed. Output sanitizes control characters in torrent names;
  scenario errors map to stable stage/kind tokens rather than raw backend
  text. Added `crates/swarm-cli/tests/scenario.rs`.
- Files: `Cargo.toml`, `Cargo.lock`, `crates/swarm-cli/` (`Cargo.toml`,
  `src/main.rs`, `tests/scenario.rs`), `docs/architecture.md`, `CHANGELOG.md`,
  `TASK.md`, `PROGRESS.md`.
- Verified (Windows 11, Rust 1.99.0):
  - `cargo fmt --all -- --check` -> clean.
  - `cargo clippy -p swarm-cli --all-targets --all-features -j 2 -- -D
    warnings` -> exit 0.
  - `cargo test -p swarm-cli --all-features -j 2` -> 8 passed, 0 failed:
    5 unit tests (help/usage parsing, add source/option parsing, hash and
    limits parsing, control-character sanitization, parent-directory path
    rejection) and 3 integration tests running the compiled binary
    (`scenario` completes the loopback torrent and verifies both files and
    `scenario: PASS`; `--help` and unknown-command exit code 2; `limits`
    updates persist across separate `swarm-cli --state` invocations and
    `list` reports empty). Manual `target/debug/swarm-cli.exe scenario` ->
    exit 0 with `scenario: PASS`, both verified SHA-256 lines, and no
    leftover `swarm-cli-*` temp directory.
  - Pre-commit hook passed on 4dc0f5c (fmt check, repository scans:
    `hygiene: OK (169 files scanned)`, `secrets: OK (256 files scanned)`,
    clippy `swarm-cli`, Prettier).
- Not verified / Needs human verification:
  - **Due Phase 1 CI (this branch push):** Linux and macOS execution of the
    CLI scenario and commands runs in the CI matrix; local verification was
    Windows-only.
  - Interactive use against public swarms/magnets/URLs and manual terminal
    exploration of `add`/`pause`/`resume`/`force-start`/`stats` beyond the
    local `limits`/`list` smoke checks are for human verification; `scenario`
    covers the full local add → download → complete → verify path.
- Sources: `TASK.md` T1.5; `AGENT.md` §2/§3/§5; `docs/architecture.md`;
  `crates/swarm-cli/src/main.rs`; `crates/swarm-cli/tests/scenario.rs`;
  `crates/swarm-engine/src/testing.rs`; `crates/swarm-engine/tests/download.rs`;
  `crates/swarm-core/src/core.rs`.
- Commit: 4dc0f5c (this docs update is committed separately).
- Next: Full `just check` on the workspace, push `phase/1-headless-core`, and
  monitor the remote CI matrix.

## 2026-12-28 17:57 — Phase 1 gate report: full local `just check`, CI fixes, remote matrix green — Done

- Last job done: Ran the full workspace `just check` on Windows at `f2ce684`
  (Phase 1 through T1.5) -> exit 0. Pushed `phase/1-headless-core`; GitHub
  Actions run `52275649301` (head `f2ce684`) passed macOS and MSRV 1.95.0 but
  failed Ubuntu Clippy (unused keychain-test imports) and Windows
  `graceful_shutdown_resumes_download_from_fastresume` (the midpoint helper
  sampled initial verification progress). Fixed both in `3d26a5b`:
  `crates/swarm-store/src/desktop.rs` gates `AtomicU64`, `Ordering`,
  `SystemTime`, and `UNIX_EPOCH` test imports to Windows/macOS;
  `crates/swarm-engine/src/testing.rs` makes `wait_for_progress` ignore
  `TorrentState::Checking` snapshots (except `Failed`) so first-check bytes are
  not treated as download progress. Pushed `3d26a5b`; run `52278090462`
  (head `3d26a5b`) is green on all four jobs.
- Files: `PROGRESS.md`, `crates/swarm-store/src/desktop.rs`,
  `crates/swarm-engine/src/testing.rs`.
- Verified:
  - Local full gate (`just check`, Windows 11, Rust 1.99.0, `f2ce684`) ->
    exit 0: fmt; workspace Clippy `-D warnings`; 187 Rust tests passed, 0
    failed/ignored (swarm-app 2, swarm-cli 8, swarm-core 45, swarm-domain 37,
    swarm-engine 36, swarm-ipc 6, swarm-store 31, platform-android 6, xtask 16);
    `bindings-check`; `hygiene: OK (169 files scanned)`; `secrets: OK (256
    files scanned)`; `cargo deny check` advisories/bans/licenses/sources ok
    with the pre-existing duplicate/unmatched-license and yanked warnings;
    `cargo audit` scanned 609 dependencies with 2 allowed warnings
    (`chrono` RUSTSEC-2026-0543 unmaintained, `field-offset` yanked); Prettier;
    ESLint 0 warnings; svelte-check 0 errors/0 warnings; Vitest 16 (app) + 36
    (ui) passed; Vite static SPA build succeeded.
  - Narrow re-verification after the CI fixes (`3d26a5b`):
    `cargo clippy -p swarm-store -p swarm-engine --all-targets --all-features
    -j 2 -- -D warnings` -> exit 0; `cargo test -p swarm-store -p swarm-engine
    --all-features -j 2` -> 67 passed, 0 failed (store 31, engine 36);
    focused `persistence` target -> 3 passed; pre-commit hook passed on
    `3d26a5b` (fmt, hygiene 169, secrets 256, Clippy both crates, Prettier).
  - Remote CI: run
    `https://github.com/CoreCoderX/Swarm/actions/runs/52275649301` (head
    `f2ce684`) -> `check (macos-latest)` and `msrv (1.95.0)` success,
    `check (ubuntu-latest)` and `check (windows-latest)` failure (fixed by
    `3d26a5b`). Final run
    `https://github.com/CoreCoderX/Swarm/actions/runs/52278090462` (head
    `3d26a5b`) -> **all four jobs success**: `check (ubuntu-latest)`,
    `check (macos-latest)`, `check (windows-latest)` (all ran the full
    `just check`), and `msrv (1.95.0)`.
  - Note: the local full `just check` was run at `f2ce684`; `3d26a5b` changed
    only the two CI-failing test/helper sites and was re-verified narrowly
    locally plus by the full remote matrix on all four jobs. This docs-only
    gate entry is committed after `3d26a5b`.
- Not verified / Needs human verification:
  - **Due Phase 1 gate (human):** review and approve Phase 1; branch
    `phase/1-headless-core` is not merged into `main`.
  - **Due Phase 3 (T3.4):** live Linux Secret Service round-trip needs a
    desktop Secret Service session; Windows and macOS live keychain tests
    passed (macOS in the CI matrix). Android Keystore is T7.1.
  - **Due Phase 3 (T3.4/T3.6):** interactive CLI use against public
    swarms/magnets/URLs and manual terminal exploration of
    `add`/`pause`/`resume`/`force-start`/`stats`; the loopback `scenario`
    covers full completion and verification automatically.
  - **Manual engine follow-ups (non-blocking for T1.2 loopback acceptance):**
    force-recheck workaround end-to-end, direct kernel read-counter proof that
    a graceful restart avoids a full re-hash (test verifies `.bitv` persistence
    and restored progress), and re-checking the T0.3 second-download stall with
    the in-process seeder.
- Sources: `TASK.md` T1.1-T1.5/§9; `AGENT.md` §0.3/§0.5/§12; GitHub Actions
  API runs `52275649301` and `52278090462` and job logs; local
  `%TEMP%\swarm-full-check.log`; `justfile`; `.github/workflows/ci.yml`;
  `crates/swarm-store/src/desktop.rs`; `crates/swarm-engine/src/testing.rs`.
- Commit: `3d26a5b` (final code/CI-fix commit; local full gate at `f2ce684`;
  this entry is committed separately).
- Next: Human approval of the Phase 1 gate; do not merge into `main` before
  approval. After approval, start Phase 2 at T2.1.

## 2026-12-28 19:39 — Phase 1 gate follow-up: Android CI build job added and verified — Done
- Last job done: The owner asked for evidence of the missing Android build job
  before approving Phase 1. `.github/workflows/ci.yml` was the only workflow,
  had no path filters, and defined only the desktop `check` matrix and `msrv`
  job; there was no Android reference anywhere in workflows even though T0.1
  requires an Android build job and the T0.3/T7.1 follow-up was recorded as
  deferred/unverified. Added an `android (x86_64 debug APK)` job on
  `ubuntu-latest`: JDK 21 Temurin (`actions/setup-java` v6.3.0),
  `android-actions/setup-android` v4.0.4 installing `platform-tools`,
  `platforms;android-37.0`, `build-tools;36.1.0`, and `ndk;28.2.13676358`,
  `NDK_HOME`/`ANDROID_NDK_HOME` exported, Rust 1.99.0 with target
  `x86_64-linux-android`, pnpm/Node 22, `just` 1.60.0, then `just android-init`,
  `just android x86_64`, and a non-empty check of the emitted debug APK
  `apps/app/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`
  (the Tauri CLI emits the universal debug APK even with `--target x86_64`; it
  contains only the requested x86_64 library). Updated
  `docs/architecture.md` and ADR-0001 to describe the job accurately. Work
  commit `2562f37`.
- Files: `.github/workflows/ci.yml`, `docs/architecture.md`,
  `docs/adr/0001-foundations-and-tooling.md`, `TASK.md`, `PROGRESS.md`.
- Verified:
  - Local Android init: `just android-init` ran with `ANDROID_HOME` /
    `ANDROID_SDK_ROOT`, `NDK_HOME`, `ANDROID_NDK_HOME` and
    `JAVA_HOME=C:\Users\sivap\.jdks\ms-21.0.11`; generated the gitignored
    Android project under `apps/app/src-tauri/gen/android`.
  - Local Android build: `just android x86_64` produced a 152,636,664-byte
    debug APK at `apps/app/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`
    (log ended with `Finished 1 APK at:`); the background wrapper process did
    not exit after the APK was written and was terminated, so the local
    recipe's exit status is not claimed. The clean remote CI job is the full
    exit-status verification.
  - Remote CI run `52310499423`
    (`https://github.com/CoreCoderX/Swarm/actions/runs/52310499423`, head
    `2562f37`) -> **success on all five jobs**: `android (x86_64 debug APK)`
    (job `161779596841`; clean checkout ran `just android-init`,
    `just android x86_64`, and the APK check), `check (ubuntu-latest)`,
    `check (macos-latest)`, `check (windows-latest)`, and `msrv (1.95.0)`.
  - Prettier check on the three changed markdown/workflow files -> clean;
    pre-commit hook (fmt, hygiene, secrets, prettier) passed on `2562f37`.
  - Local verification includes the existing Phase 1 gate results: full
    Windows `just check` at `f2ce684` (187 Rust tests; bindings; hygiene 169;
    secrets 256; deny/audit allowed warnings only; UI Prettier/ESLint/
    svelte-check/Vitest 16+36/SPA build) and green CI runs `52278090462`
    (head `3d26a5b`) and `52302158839` (head `ff211ec`).
- Not verified / Needs human verification:
  - Android emulator/device install, launch, and smoke tests remain T7.3;
    release signing remains T7.4. The new job proves a clean APK build only.
  - The remaining Phase 1 `Needs human verification` items remain open in the
    prior register (live Linux Secret Service round-trip in T3.4; interactive
    public-swarm CLI use; T1.2 manual force-recheck/no-full-rehash/second-
    download follow-ups; broader Phase 0 human items).
- Sources: `.github/workflows/ci.yml`; `justfile`; `docs/adr/0001-foundations-and-tooling.md`;
  `docs/adr/0003-tauri-mobile-spike.md`; `docs/architecture.md`; `TASK.md`
  T0.1/T7.3; `AGENT.md` §0.3/§0.5/§12/§14; GitHub Actions run
  `52310499423` and job `161779596841`; local `%TEMP%\swarm-android-local.log`;
  local generated `apps/app/src-tauri/gen/android/app/build/outputs/apk/universal/debug/output-metadata.json`.
- Commit: `2562f37` (CI job); docs/status-board update committed separately.
- Next: Push the docs commit, open a pull request from `phase/1-headless-core`
  into `main`, confirm all PR checks are green, merge, then create the Phase 2
  branch and start T2.1.
## 2026-12-28 19:56 — Phase 2 start: Phase 1 merged through PR #1 — Done
- Last job done: Recorded remote branch cleanup and merged Phase 1 into `main`
  through a pull request as required. `origin` had no `main` branch
  (default was `phase/0-foundations`); pushed local `main` at `e9a90d7`,
  set the repository default branch to `main`, then opened PR #1
  (`https://github.com/CoreCoderX/Swarm/pull/1`) from `phase/1-headless-core`
  (head `9d060c3`). All five PR checks in run `52312460591` passed
  (`android (x86_64 debug APK)` job `161786205722`,
  `check (ubuntu-latest)` job `161786206240`, `check (macos-latest)` job
  `161786206317`, `check (windows-latest)` job `161786206082`,
  `msrv (1.95.0)` job `161786206349`; push run `52312266611` also green).
  Merged with a merge commit `b1ea757` (no direct push to `main`), fast-forwarded
  local `main`, and created `phase/2-ui-shell-and-design-system` from it.
  Started T2.1.
- Files: `PROGRESS.md`, `TASK.md`.
- Verified: PR #1 merge API returned `merged=True` with
  `sha=b1ea757279cf4a387ff69381de61481e4743be38`; `git log` on local
  `main` fast-forwarded to `b1ea757`; new branch created from that commit.
  GitHub check-runs for `9d060c3`: 10/10 completed success (push + PR runs).
- Not verified: nothing new; prior Phase 0/1 human-verification items remain as
  recorded in earlier entries.
- Sources: GitHub REST pulls/1, merge endpoint, actions runs `52312460591`
  and `52312266611`; `TASK.md` §0.1/§0.7; `AGENT.md` §7.
- Commit: `b1ea757` (merge commit on `main`); this entry committed on the
  Phase 2 branch.
- Next: T2.1 `@swarm/ui` foundations.
## 2026-12-28 20:24 — T2.1 @swarm/ui foundations (theme, motion, icons, gallery scaffold) — In progress
- Last job done: Generated M3 Expressive design tokens for `@swarm/ui`
  from one jade seed (`#006c4c`) with `@material/material-color-utilities`
  `SchemeExpressive` (light/dark/AMOLED color roles, M3 type scale with
  self-hosted `@fontsource-variable/roboto-flex`, shape scale, elevation,
  state layers, density tokens) and spring motion tokens sampled from
  `ExpressiveMotionTokens` specs to CSS `linear()` + settle durations
  (`packages/ui/scripts/generate-tokens.mjs`, checked by `tokens:check`).
  Added self-hosted Material Symbols Rounded subset (35 icons,
  `Icon.svelte`), base styles/focus rings/reduced-motion safety net,
  `MorphPathBuilder`, root ESLint rules `swarm/no-hardcoded-design-values`
  and the `@tauri-apps/*` import boundary, and a `/gallery` foundations
  scaffold with i18n catalog, Playwright + axe suite, committed visual
  baselines and a production bundle check (`scripts/check-production-bundle.mjs`).
  Added ADR-0008, architecture/CHANGELOG notes, `ui-tokens-check` and
  `ui-e2e` recipes and a `gallery` CI job.
- Files: `packages/ui/**`, `apps/app/ui/src/lib/{tokens,motion,icons,styles,i18n,gallery}`,
  `apps/app/ui/src/routes/gallery`, `apps/app/ui/e2e`, `eslint.config.js`,
  `justfile`, `.github/workflows/ci.yml`, `docs/adr/0008-m3e-design-system-foundations.md`.
- Verified: `pnpm --filter @swarm/ui test` 4 files / 54 tests passed;
  `pnpm --filter @swarm/ui typecheck` 0 errors; `pnpm --filter @swarm/app
  typecheck` 0 errors; `pnpm exec eslint . --max-warnings=0` passed;
  `tokens:check` OK; `pnpm --filter @swarm/app build` passed with
  `production-bundle: OK (16 files checked)`; Playwright gallery suite
  6/6 passed with bundled Chromium (axe 3 combos + 3 visual baselines
  committed under `apps/app/ui/e2e/gallery.spec.ts-snapshots`).
- Not verified: remote CI for this branch not run yet; Windows-rendered
  visual baselines may need regeneration on `ubuntu-latest` CI; component
  specimens arrive in T2.2.
- Sources: `packages/ui/scripts/generate-tokens.mjs`;
  `node_modules/@material/material-color-utilities` API; ADR-0006; ADR-0008;
  AGENT.md §4/§10/§11.
- Commit: this entry committed with the T2.1 foundation slice.
- Next: T2.1 gallery foundations complete; start T2.2 core components and add
  every component specimen to the gallery.
## 2026-12-28 22:58 - T2.2 Core components - Done
- Last job done: Implemented the full M3 Expressive component set in
  `@swarm/ui` (37 Svelte components) with shared modal/roving-toolbar
  attachments, SVG-only flat/wavy linear and circular progress, morphing
  loading indicator with 60->30 fps `FramePacer`, generic virtualized ARIA
  `DataTable`, carousel, adaptive navigation, and controlled inputs. Built the
  six gallery sections (`Foundations`, `Actions`, `Inputs`, `Overlays`,
  `Layout`, `Data`) with legal sample data (1,000 Linux ISO rows, Blender open
  movies) and i18n copy. Fixed issues found by verification: disabled
  supporting/list text contrast (`TextField`, `ListItem` now dim only control
  boxes/icons), decorative radio circle intercepting pointer clicks, wavy
  circular progress band fill, interactive `Card` nested-control guard and
  accessible name, unique search landmark labels, single-select filter
  expectations, and a wide grid for desktop navigation specimens. Added
  ADR-0010, architecture/CHANGELOG notes, and Playwright artefact upload to
  the `gallery` CI job. Also corrected T2.1 status to Done on the board.
- Files: `packages/ui/src/lib/components/**`,
  `packages/ui/src/lib/internal/**`, `packages/ui/src/lib/progress/**`,
  `packages/ui/src/lib/index.ts`, `apps/app/ui/src/lib/gallery/**`,
  `apps/app/ui/src/routes/gallery/+page.svelte`,
  `apps/app/ui/src/lib/i18n/messages.ts`, `apps/app/ui/e2e/gallery.spec.ts`
  and its win32 snapshots, `.github/workflows/ci.yml`,
  `docs/adr/0010-m3e-component-architecture-and-gallery.md`,
  `docs/architecture.md`, `CHANGELOG.md`, `TASK.md`.
- Verified: `pnpm --filter @swarm/ui test` 13 files / 162 tests passed (85
  component tests); `pnpm --filter @swarm/app test` 2 files / 16 tests passed;
  `pnpm typecheck` 0 errors/0 warnings in `@swarm/ui` and `@swarm/app`;
  `pnpm lint` exit 0; `pnpm format:check` passed; `tokens:check` OK;
  `pnpm --dir apps/app/ui exec playwright test` 21/21 passed locally on
  Windows Chromium (4 axe combinations, 8 visual baselines, 9 interaction
  flows); 8 win32 baselines regenerated after visual fixes.
- Not verified: remote CI for this branch has not run (branch not yet pushed);
  Linux visual baselines (`*-linux.png`) must be harvested from the `gallery`
  CI job artefact and committed; manual screen-reader/keyboard-only passes and
  the T0.6 physical low-end 60 fps check remain human verification items.
- Sources: `TASK.md` T2.2; `AGENT.md` A0.2, A10, A11; ADR-0006, ADR-0008;
  axe-core color-contrast rule source; Svelte 5 runes/attachments docs.
- Commit: this entry committed with the T2.2 slice.
- Next: T2.3 app shell and IPC client.

## 2026-12-28 23:35 - T2.3 App shell and IPC client - Done
- Last job done: Implemented routing and adaptive shell in `(app)`
  (`Navigation` bar/rail/drawer from window size classes, `AppBar`, persisted
  appearance `SideSheet`, `ErrorToastHost`), Home and Diagnostics screens, and
  the `/gallery` back link inheriting shell appearance. Added the single `ipc`
  runtime resolver with dev/`--mode mock` dynamic mock (mirrors Rust sample
  validation, typed error envelope, snapshot+delta channel delivery) and a
  production `unavailable` branch; verified production folds the mock import
  away while `build:mock` keeps it. Added `SampleStore` projection store,
  `ErrorToastStore` keyed by error code, i18n error catalog, and the shell
  Playwright suite. Fixed axe duplicate-banner landmarks by switching
  `SideSheet`/`Dialog`/`BottomSheet` header wrappers to `<div>` and regenerated
  the two win32 page baselines for the gallery back link.
- Files: `apps/app/ui/src/routes/{+layout.ts,(app)/**}`, deleted
  `apps/app/ui/src/routes/+page.svelte`, `apps/app/ui/src/lib/features/**`,
  `apps/app/ui/src/lib/state/**`, `apps/app/ui/src/lib/layout/**`,
  `apps/app/ui/src/lib/ipc/{index,errors,mock}.ts` + tests,
  `apps/app/ui/src/lib/i18n/{messages.ts,index.test.ts}`,
  `apps/app/ui/src/lib/gallery/{appearance.ts,appearance.test.ts}`,
  `apps/app/ui/src/routes/gallery/+page.svelte`, `apps/app/ui/vitest.config.ts`,
  `apps/app/ui/e2e/shell.spec.ts`, win32 page snapshots,
  `packages/ui/src/lib/components/{SideSheet,Dialog,BottomSheet}.svelte`,
  `docs/adr/0011-app-shell-ipc-client-and-i18n.md`, `docs/architecture.md`,
  `CHANGELOG.md`, `TASK.md`, `.github/workflows/ci.yml`, `justfile`.
- Verified: `just check` exit 0 (fmt/clippy/workspace tests, bindings check,
  `hygiene: OK (269 files)`, `secrets: OK (362 files)`, cargo-deny ok,
  cargo-audit ok, `tokens: OK`, typecheck 0 errors/0 warnings in all 3
  workspaces, lint/format clean, `@swarm/ui` 13 files/162 tests, `@swarm/app`
  10 files/65 tests, `production-bundle: OK (24 files checked, no mock IPC
  markers)`). `pnpm --filter @swarm/app build:mock` contains mock markers.
  `pnpm exec playwright test` 28/28 passed on Windows Chromium (21 gallery + 7
  shell: adaptive nav, diagnostics mock round-trip/error dedupe/dismiss,
  appearance persistence/reset, gallery inheritance/back link, 3 axe checks).
- Not verified: branch not pushed and remote CI not run yet (Linux baselines
  `*-linux.png` still to harvest from the gallery CI artifact); real Tauri
  WebView smoke with the Rust command not launched locally (generated
  bindings/Rust contract tests cover it); prior Phase 0/1 human-verification
  items remain open and are listed in the phase report.
- Sources: `TASK.md` T2.3; `AGENT.md` section 0.2/0.5/4; ADR-0007, ADR-0010;
  `crates/swarm-ipc/src/sample.rs`; SvelteKit 3 `$app/paths` `resolve` types;
  `@tauri-apps/api/mocks` `mockIPC`; axe duplicate-banner rules.
- Commit: this entry committed with the T2.3 slice.
- Next: push `phase/2-ui-shell-and-design-system`, monitor CI, harvest Linux
  visual baselines, then Phase 2 gate report (do not start Phase 3).

## 2026-12-29 00:10 - Phase 2 stop: awaiting human approval - Stopped
- Last job done: Pushed `phase/2-ui-shell-and-design-system` through
  `52feda5` (T2.3) and `34ee69f` (Linux gallery baselines). First push run
  `52356364286` passed android, windows, ubuntu, and msrv; `gallery` failed
  only because the 8 Linux visual snapshots did not exist (the other 20 tests,
  including all axe checks, passed), and the existing `swarm-cli scenario`
  test timed out on the macos runner (passed in earlier CI run `52312460591`).
  Harvested the 8 actual PNGs from artifact `gallery-playwright-results`
  (id `18075697814`) into `e2e/gallery.spec.ts-snapshots/*-chromium-linux.png`.
  Re-push run `52360056608` on `34ee69f` is fully green: android
  (`161949387218`), check macos (`161949387718`), check ubuntu
  (`161949387814`), gallery (`161949387851`, "28 passed"), msrv
  (`161949387891`), check windows (`161949388110`).
- Files: `apps/app/ui/e2e/gallery.spec.ts-snapshots/*-chromium-linux.png`
  (8 files), `PROGRESS.md`.
- Verified: local `just check` exit 0 on the T2.3 tree (fmt, clippy,
  workspace Rust tests, bindings check, hygiene 269 files, secrets 362 files,
  cargo-deny, cargo-audit, ui-format, tokens check, ESLint, typecheck 0
  errors/0 warnings, `@swarm/ui` 13 files/162 tests, `@swarm/app` 10 files/65
  tests, production build with no mock IPC markers); local Windows Playwright
  28/28 passed; remote CI run `52360056608` all 6 jobs green including Linux
  gallery 28/28 and macOS/windows/ubuntu/msrv/android.
- Not verified (human): live Tauri WebView smoke with the Rust
  `ipc_sample_roundtrip` command; real screen-reader and keyboard-only manual
  passes; T3.4 live Secret Service; interactive CLI; T1.2 manual force-recheck,
  no-full-rehash, and second-download checks; T0.1 bad-PR and branch-protection
  settings; T7.3 Android emulator/device smoke; T7.4 release signing; T0.6
  physical low-end 60fps; OS-specific visual baseline differences are handled
  by separate win32 and linux snapshots.
- Sources: `TASK.md` Phase 2 gate; `AGENT.md` sections 0.1, 0.5, 12;
  GitHub Actions runs `52356364286` and `52360056608`; artifacts API.
- Commit: baseline commit `34ee69f`; this stop entry committed separately.
- Next: Phase 2 gate review by human. Do not start Phase 3 or merge to `main`
  before approval.

## 2026-12-29 03:45 - Phase 2 independent real-desktop verification and fixes - In progress
- Last job done: Re-verified Phase 2 in the real Tauri WebView2 app via CDP
  and fixed every defect found. UI: Switch rebuilt with M3E density tokens
  (52x32/48x28, 16/24/28 handles, check icon, 40px state layer, logical
  offsets, disabled tokens); TextField label/input/trailing overlap and
  outlined notch background fixed; wavy linear/circular progress rebuilt as
  stroked round-capped centre lines (`linearWavePath`/`circularWavePath` plus
  length helpers) with progress tokens, gap, stop indicator, determinate
  flattening and static reduced-motion rendering; `color-mix()` opacities
  now `calc(token * 100%)`; RadioGroup visible label; ButtonGroup single-row
  scroll with inset focus ring; AMOLED filled Card outline; Snackbar inverse
  dismiss colour; SearchBar disabled styling; SearchView wavy loading
  progress and empty icon; RTL `unicode-bidi: plaintext` block resolution
  with mirrored alignment and `normal` form controls; Menu anchored through
  a mount-time attachment (fixed positioning, flip/clamp inside fixed
  containing blocks, RTL start/end mirroring, 48px items, 4px radius,
  synchronous focus of checked/first item, focus restore, no `visibility`
  toggle so reduced-motion focus works). Shell: Tauri CSP adds
  `style-src-attr 'unsafe-inline'` for Svelte `style:` attributes (scripts
  remain `'self'`); desktop crate sets `default-run = "swarm-app"`;
  Diagnostics shows a visible slider label; gallery overlays mount the menu
  persistently. Engine: fixed librqbit 9.1.0 resume-during-initialization
  race (ADR-0012) by deferring `session.unpause` until the initial check
  settles with a per-torrent cancellation token bumped by pause/remove/
  recheck, plus deterministic lifecycle regression test.
- Files: `packages/ui/src/lib/{components,progress,styles,tokens}`,
  `packages/ui/scripts/generate-tokens.mjs`,
  `apps/app/ui/src/{lib/gallery,lib/features/diagnostics,lib/i18n,routes/gallery}`,
  `apps/app/ui/e2e/{shell.spec.ts,gallery.spec.ts-snapshots/*-win32.png}`,
  `apps/app/src-tauri/{Cargo.toml,tauri.conf.json}`,
  `crates/swarm-engine/{src/engine.rs,tests/lifecycle.rs}`,
  `docs/adr/{0010,0012}-*.md`, `docs/architecture.md`, `CHANGELOG.md`,
  `docs/reviews/phase-2/**` (18 shell/gallery theme x size PNGs, audit/motion
  logs, supporting crops/states, README).
- Verified: engine regression test fails before fix
  (`state=Paused progress=0/8388608`) and passes after; `just check` Rust
  portion exit 0 (fmt, clippy -D warnings, workspace tests including
  `swarm-engine` lifecycle 5/5 and persistence 3/3, bindings check, hygiene
  OK 270 files, secrets OK 367 files, cargo-deny ok, cargo-audit 2 allowed
  warnings); UI portion after formatting the audit JSON: `prettier --check`
  clean, tokens OK (3 files), ESLint clean, svelte-check 0 errors/0 warnings,
  `@swarm/ui` 13 files/167 tests, `@swarm/app` 10 files/65 tests,
  `production-bundle: OK (24 files checked, no mock IPC markers)`; Playwright
  28/28 on Windows Chromium (win32 baselines regenerated); real-app CDP:
  `isTauri=true`, `hasMock=false`, `ipc_sample_roundtrip` real Rust command
  with `real-tauri`/7 reached Current, error envelope toast + Stale +
  recovery, 3x3 light/dark/AMOLED x compact/medium/expanded shell/gallery
  captures reviewed with `PROBLEMS: (none)`, keyboard-only audit 124 gallery
  stops with no focus-visible gaps and focus restore on every overlay,
  motion/reduced-motion checks (normal animations and spring vs static
  reduced rendering) recorded in `docs/reviews/phase-2/logs/`.
- Not verified: macOS/Linux real desktop (CI macOS scenario covers the
  engine race; Linux gallery baselines from CI artifact); manual
  screen-reader pass; human visual approval; prior human-verification
  carryovers (T0.1 bad-PR/branch protection, T0.6 physical low-end 60fps,
  T1.2 manual recheck/no-full-rehash/second download, T3.4 live Secret
  Service, interactive CLI, T7.3 Android device, T7.4 signing).
- Sources: librqbit 9.1.0 `session.rs:1624`, `torrent_state/mod.rs:338`,
  `torrent_state/initializing.rs:76`; `crates/swarm-core/src/core.rs`
  (`handle_add`, `reconcile_queue`); M3E reference
  `https://github.com/floor/material` (visual comparison only); M3 switch and
  progress dimensions from the Material 3 Expressive specs embodied in that
  reference; `AGENT.md` sections 0.3, 0.4, 6, 12; ADR-0002, ADR-0008,
  ADR-0011.
- Commit: this entry committed with the Phase 2 verification fixes.
- Next: push `phase/2-ui-shell-and-design-system`, wait for the 6 CI jobs,
  harvest Linux `*-linux.png` baselines if they differ, then produce the
  Phase 2 gate report and merge to `main` per the user's conditional
  approval.

## 2026-12-29 03:59 — Phase 2 gate report: real-desktop review fixes verified, all six CI jobs green — Done

- Last job done: Completed the independent real-desktop verification of
  Phase 2, fixed every visual/behavior defect found against the M3 Expressive
  reference (`https://github.com/floor/material`, visual comparison only),
  root-caused the macOS `swarm-cli wait_completion` timeout to the librqbit
  9.1.0 resume-during-initialization race (ADR-0012) and fixed it in the
  engine, then drove the branch through CI: run `52396955982` (head
  `e1c7873`) passed Android, MSRV, and the three desktop `check` jobs and
  failed only `gallery` because the Linux Chromium visual baselines were
  stale; refreshed the five changed `*-chromium-linux.png` baselines from the
  run's `gallery-playwright-results` artifact (`6870d25`). Run
  `52397634313` (head `6870d25`) is **green on all six jobs**: `gallery (axe
  + visual)` (21 gallery + 7 shell Playwright tests, 28/28), `android
  (x86_64 debug APK)`, `msrv (1.95.0)`, and `check (windows-latest)`,
  `check (ubuntu-latest)`, `check (macos-latest)`.
- Files: `docs/reviews/phase-2/**` (README, 18 shell/gallery PNG captures,
  keyboard audit, motion/reduced-motion logs, states, crops),
  `packages/ui/src/lib/{components,progress,styles,tokens}`,
  `apps/app/ui/src/{lib,lib/features,lib/gallery,lib/i18n,routes}`,
  `apps/app/ui/e2e/{shell.spec.ts,gallery.spec.ts-snapshots}`
  (5 Linux baselines in `6870d25`, win32 baselines in `e1c7873`),
  `crates/swarm-engine/{src/engine.rs,tests/lifecycle.rs}`,
  `docs/adr/0012-librqbit-resume-during-initialization.md`,
  `docs/adr/0010-*.md`, `docs/architecture.md`, `CHANGELOG.md`,
  `apps/app/src-tauri/{Cargo.toml,tauri.conf.json}`, `PROGRESS.md`,
  `TASK.md`.
- Verified:
  - Rust (local, Windows 11, `e1c7873`): `just check` Rust portion exit 0 —
    `cargo fmt --check`; workspace Clippy `-D warnings`; workspace tests
    including the new `swarm-engine` lifecycle regression test (fails before
    the fix with `state=Paused progress=0/8388608`, passes after);
    bindings check; `hygiene: OK (270 files scanned)`; `secrets: OK (367
    files scanned)`; `cargo deny` ok; `cargo audit` 2 allowed warnings.
  - UI (local, `e1c7873`): Prettier clean; token check OK; ESLint 0
    warnings; svelte-check 0 errors / 0 warnings; `@swarm/ui` 13 files /
    167 tests; `@swarm/app` 10 files / 65 tests; `production-bundle: OK (24
    files checked, no mock IPC markers)`; Playwright 28/28 on Windows
    Chromium.
  - Real Tauri desktop (Windows 11, WebView2 via CDP + Playwright, debug
    build, real Rust core): `isTauri=true`, `hasMock=false`,
    `ipc_sample_roundtrip` executed by the real Rust command
    (`real-tauri`, 7 events, projection `Current`), error envelope toast +
    `Stale` + recovery; 3x3 captures light/dark/AMOLED x
    compact/medium/expanded of shell and gallery reviewed with
    `PROBLEMS: (none)` recorded in `docs/reviews/phase-2/logs/`; keyboard-only
    audit 124 gallery stops with no focus-visible gaps and focus restore on
    every overlay; motion and reduced-motion checks recorded (normal spring
    motion vs static reduced rendering; menu focus works under
    `prefers-reduced-motion`).
  - Remote CI: run
    `https://github.com/CoreCoderX/Swarm/actions/runs/52397634313` (head
    `6870d25`) → all six jobs success (gallery, android, msrv, check
    windows/ubuntu/macos). Earlier run `52396955982` (head `e1c7873`) →
    android, msrv, check windows/ubuntu/macos success, gallery failure
    solely from the five stale Linux baseline images.
  - This docs-only gate entry is committed after `6870d25`; the code state
    verified locally and by CI is `6870d25`.
- Not verified / Needs human verification:
  - **Manual screen-reader pass** (NVDA/VoiceOver/TalkBack) and **human
    visual approval** of the Phase 2 screens: the agent's capture review is
    evidence, not user approval.
  - Real desktop smoke on macOS and Linux (CI runs the full workspace checks
    and Linux gallery baselines; Windows real-desktop CDP was run locally).
  - **ADR-0012** (librqbit resume-during-initialization workaround) is
    flagged for explicit human approval per `AGENT.md` §0.4 at this gate;
    the owner's conditional approval was to fix all defects, re-verify, and
    merge once green, which has been satisfied, so the workaround is
    recorded as implemented and awaiting explicit sign-off.
  - Phase 0/1 carryovers unchanged (T0.1 bad-PR/branch protection, T0.6
    physical low-end 60 fps, T1.2 manual recheck/no-full-rehash/second
    download, T3.4 live Linux Secret Service, interactive public-swarm CLI,
    T7.3 Android device, T7.4 signing).
- Sources: `docs/reviews/phase-2/README.md` and `logs/`; GitHub Actions runs
  `52396955982` and `52397634313` (jobs and artifacts API);
  `crates/swarm-engine/tests/lifecycle.rs`;
  `docs/adr/0012-librqbit-resume-during-initialization.md`; `TASK.md`
  T2.1-T2.3/§9; `AGENT.md` §0.2, §0.4, §0.5, §12; M3E reference
  `https://github.com/floor/material`.
- Commit: `6870d25` (last code/baseline commit; this gate entry is committed
  separately).
- Next: merge `phase/2-ui-shell-and-design-system` to `main` through a pull
  request per the owner's conditional approval, then create the Phase 3
  branch from `main` and start T3.1.

## 2026-12-29 10:11 - T3.1-T3.6 Phase 3 torrent management - Needs human verification

- Last job done: implemented and verified Phase 3 (T3.1–T3.6) on
  `phase/3-torrent-management` (branched from `main` at `b77edc5`). Torrents
  screen replaces Home at `/` (virtualized queue list with search/state/label
  filters, single-row selection, pause/resume/force-start/force-recheck,
  remove keep/delete, move up/down, drag-drop/clipboard intake, Add dialog
  for file/magnet/URL with metadata preview, file selection, save path,
  Create Torrent and label dialogs); details sheet with General, Files,
  Peers, Trackers add/remove/edit, Pieces, and Speed tabs plus per-torrent
  limits and seed-goal overrides; `/settings` with Connection, BitTorrent,
  Speed limits/schedule, Queue, Seeding goals, On completion, Paths and watch
  folder, Appearance, Advanced, and Labels sections validated in Rust with
  localized inline errors; core/engine gap closures per ADR-0002/ADR-0013
  (preview, create_torrent, have-bitfield piece map, tracker edit by bencode
  rewrite + tracker-preserving re-add with info hash preserved, runtime
  per-torrent limits via re-add, upload-byte banking across pause/readd/
  recheck, SOCKS5 proxy validation with DHT forced off, Linux/macOS interface
  binding with Windows `platform_unsupported`, watch-folder polling every
  2 s, 120-sample 1 s speed history, labels, queue reorder, 35 new commands
  with regenerated bindings); desktop `AppState` wiring (`swarm.sqlite3`,
  settings-driven engine start, `SWARM_DATA_DIR` override, graceful core
  shutdown on exit, `dragDropEnabled: false`); ADR-0013, ADR-0002 follow-up,
  `docs/architecture.md` §12, `CHANGELOG.md`, and
  `docs/reviews/phase-3/README.md` with real-desktop evidence.
- Files: `crates/swarm-engine/src/{engine.rs,config.rs,tracker_edit.rs,
  error.rs,types.rs,lib.rs}`, `crates/swarm-engine/tests/management.rs`,
  `crates/swarm-core/src/{core.rs,settings.rs,events.rs,lib.rs}`,
  `crates/swarm-core/tests/phase3_e2e.rs`,
  `crates/swarm-ipc/src/{torrent.rs,lib.rs}`, `crates/swarm-ipc/Cargo.toml`,
  `apps/app/src-tauri/src/{state.rs,ipc.rs,lib.rs}`,
  `apps/app/src-tauri/{Cargo.toml,tauri.conf.json,tests/ipc_roundtrip.rs}`,
  `apps/app/ui/src/lib/features/{torrents,settings}/**`,
  `apps/app/ui/src/lib/state/{torrents.svelte.ts,settings.svelte.ts,
  uiAppearance.ts,appearance.svelte.ts}`,
  `apps/app/ui/src/lib/ipc/{torrentProjection.ts,errors.ts,index.ts,mock.ts,
  bindings.ts}`, `apps/app/ui/src/lib/format.ts`,
  `apps/app/ui/src/routes/(app)/{+layout.svelte,+page.svelte,settings/+page.svelte}`,
  `apps/app/ui/src/lib/features/home/HomeScreen.svelte` (deleted),
  `apps/app/ui/e2e/{phase3.spec.ts,performance.spec.ts,shell.spec.ts}`,
  `apps/app/ui/playwright.config.ts`, `apps/app/ui/package.json`,
  `packages/ui/src/lib/components/{DataTable.svelte,TextField.svelte,
  datatable.test.ts}`, `docs/adr/{0013-phase3-engine-gap-closures.md,
  0002-engine-evaluation.md}`, `docs/architecture.md`, `CHANGELOG.md`,
  `docs/reviews/phase-3/**` (26 PNGs, launch evidence/settings logs, README),
  `TASK.md`.
- Verified:
  - UI: `pnpm --dir apps/app/ui typecheck` exit 0; `pnpm --dir apps/app/ui
    test` 17 files / 115 tests passed; root `pnpm typecheck` exit 0; root
    `pnpm test` `@swarm/ui` 13 files / 169 tests + `@swarm/app` 17 files /
    115 tests passed; `pnpm exec eslint . --max-warnings=0` exit 0;
    `pnpm --dir apps/app/ui build` exit 0 (no mock IPC markers);
    `PLAYWRIGHT_CHANNEL=chrome pnpm --dir apps/app/ui test:e2e` 37 passed
    (gallery + shell + `phase3.spec.ts` 8 incl. axe) and 2 performance tests
    passed (2,000-row scroll avg ~12.4 ms, p95 ~20.9 ms).
  - Rust: engine/core/ipc/tauri test suites passed on the Phase 3 code,
    including `crates/swarm-engine/tests/management.rs` (create/preview/piece
    map/tracker rewrite/limits round-trip and validation-before-network) and
    `crates/swarm-core/tests/phase3_e2e.rs` (real `Core`: add, download,
    pause, resume, seed to ratio goal, restart with fresh store/engine/core,
    remove with data); `cargo fmt --all -- --check`, workspace clippy
    `-D warnings`, bindings check, `xtask hygiene`, `xtask secrets` clean.
  - Real desktop (Windows 11, real Tauri debug `swarm-app.exe`, WebView2 CDP
    + Playwright, isolated `SWARM_DATA_DIR` and WebView2 profile, viewport
    1440x1000 DPR 1, graceful `CloseMainWindow`): launch 1 34/34 checks
    (fresh profile, settings validation + persistence, 0 console entries);
    launch 2 74/74 checks (create torrent, real file/URL/magnet/drag-drop/
    clipboard adds, Sintel magnet download under 256 KiB/s limit with real
    peers, details tabs, tracker rewrite, per-torrent limits/goals, labels,
    queue reorder, watch-folder add, force recheck; 84 Tauri callback reload
    warnings only, 0 errors/CSP violations); launch 3 31/31 checks (restart
    restored 5 torrents/config/proxy/partial progress, remove cancel/keep/
    delete flows, only Sample Album left seeding; 4 reload warnings, 0
    errors/CSP violations). Evidence in `docs/reviews/phase-3/`.
- Not verified: macOS and Linux real-desktop smoke (CI runs workspace tests
  incl. `phase3_e2e` and Linux Playwright incl. 2,000-row performance project;
  remote CI status recorded in the Phase 3 gate report); manual screen-reader
  pass (NVDA/VoiceOver/Orca); human visual approval of Phase 3 screens;
  explicit human sign-off for ADR-0013 (engine-gap workarounds/limitations)
  and ADR-0012 (resume-during-init workaround); earlier Phase 0/1/2
  carryovers. Deferred engine gaps per ADR-0013 remain absent and are not
  claimed: per-file priority tiers, tracker announce status, per-peer flags/
  progress, per-peer piece availability, create-torrent private flag,
  interface-drop kill switch, UDP-tracker proxying, Windows interface
  binding, session-only upload counter.
- Sources: `docs/reviews/phase-3/README.md` and `logs/`; ADR-0002, ADR-0012,
  ADR-0013; `TASK.md` §6 Phase 3; librqbit 9.1.0 vendored sources and
  upstream PRs #750/#744/#762/#643/#574/#633/#748/#739; `AGENT.md` §0.2–0.5,
  §12.
- Commit: this entry is committed with the Phase 3 implementation.
- Next: push `phase/3-torrent-management`, open PR, wait for green CI on all
  jobs, then append the Phase 3 gate report and stop for human approval.

## 2026-12-29 10:27 - Phase 3 gate report: real-desktop verified, CI green on all six jobs - Needs human verification

- Last job done: completed Phase 3 (T3.1–T3.6) on
  `phase/3-torrent-management` (PR #3, https://github.com/CoreCoderX/Swarm/pull/3,
  head `822c46f`, mergeable clean) and drove CI to green on every job. Pushed
  `822c46f` and opened PR #3; the push run and the pull-request run both
  passed. Stopped at the Phase 3 gate for human approval; no Phase 4 work
  started.
- Files: `crates/swarm-engine/{src/{engine.rs,config.rs,tracker_edit.rs,
  error.rs,types.rs,lib.rs},tests/management.rs}`,
  `crates/swarm-core/{src/{core.rs,settings.rs,events.rs,lib.rs},
  tests/phase3_e2e.rs}`, `crates/swarm-ipc/{src/{torrent.rs,lib.rs},
  Cargo.toml}`, `crates/swarm-ipc/src/lib.rs`,
  `apps/app/src-tauri/{src/{state.rs,ipc.rs,lib.rs},Cargo.toml,
  tauri.conf.json,tests/ipc_roundtrip.rs}`,
  `apps/app/ui/{e2e/{phase3.spec.ts,performance.spec.ts,shell.spec.ts},
  playwright.config.ts,package.json}`,
  `apps/app/ui/src/{lib/features/{torrents,settings}/*,lib/state/{torrents,
  settings,uiAppearance,appearance}*,lib/ipc/{torrentProjection,errors,index,
  mock,bindings}*,lib/format.ts,lib/i18n/messages.ts,routes/(app)/+layout.svelte,
  routes/(app)/+page.svelte,routes/(app)/settings/+page.svelte}`,
  `packages/ui/src/lib/components/{DataTable.svelte,TextField.svelte,
  datatable.test.ts}`, `docs/adr/{0002-engine-evaluation.md,
  0013-phase3-engine-gap-closures.md}`, `docs/architecture.md`,
  `CHANGELOG.md`, `docs/reviews/phase-3/**` (README, 26 screenshots, launch
  evidence/settings JSON and raw logs), `TASK.md`, `PROGRESS.md`.
- Verified:
  - **Real desktop (Windows 11, real Tauri debug `swarm-app.exe`, WebView2
    CDP + Playwright, isolated `SWARM_DATA_DIR`/WebView2 profile, viewport
    1440x1000 DPR 1, graceful close):** `docs/reviews/phase-3/`. Launch 1
    fresh profile + settings validation/persistence: **34/34**, 0 console
    entries. Launch 2 full real-engine torrent flows (create torrent, file/
    URL/magnet/drag-drop/clipboard add with preview, real Sintel magnet
    download under 256 KiB/s limit with real peers, pause/resume/force-start,
    details General/Files/Peers/Trackers/Pieces/Speed, tracker edit via real
    readd/bencode rewrite, per-torrent limits and seed goal, labels and
    deletion propagation, queue reorder, force recheck, watch-folder add):
    **74/74**, 0 errors or CSP violations (84 `[TAURI] Couldn't find callback
    id` warnings caused only by the verification reload). Launch 3 restart and
    removal flows (5 torrents/config/proxy/partial progress restored, remove
    cancel/keep/delete with data, Sintel's 11 partial files deleted, only
    Sample Album left seeding): **31/31**, 0 errors or CSP violations (4 reload
    warnings). Total 139/139 real-desktop checks.
  - **Playwright (local Windows, Chrome, final tree):**
    `PLAYWRIGHT_CHANNEL=chrome pnpm --dir apps/app/ui test:e2e` → 37 passed in
    the functional `chromium` project (gallery + shell + `phase3.spec.ts` 8
    incl. 2 axe checks) and 2 passed in the `performance` project (2,000
    synthetic torrents: virtualized rows in DOM < 40, scroll frame average
    ~12.4 ms under the 17.5 ms cap and p95 ~20.9 ms under the 21 ms cap;
    search/filter/selection accuracy and timing).
  - **UI unit/type/lint/build (local, final tree):** `pnpm --dir apps/app/ui
    typecheck` exit 0; `pnpm --dir apps/app/ui test` 17 files / 115 tests
    passed; root `pnpm typecheck` exit 0; root `pnpm test` `@swarm/ui` 13
    files / 169 tests and `@swarm/app` 17 files / 115 tests passed;
    `pnpm exec eslint . --max-warnings=0` exit 0; `pnpm --dir apps/app/ui
    build` exit 0 with no mock IPC markers; Prettier check clean.
  - **Rust (local, final tree/pre-commit):** `cargo fmt --all -- --check`
    clean; pre-commit Clippy `-D warnings` passed for `swarm-app`,
    `swarm-core`, `swarm-engine`, `swarm-ipc`; `xtask hygiene` OK (315 files);
    `xtask secrets` OK (417 files); bindings check exit 0; targeted final-tree
    reruns `cargo test -p swarm-core --all-features --test phase3_e2e -j 2`
    (1/1, real `Core` add→download→pause→resume→seed-to-goal ratio→restart
    with fresh store/engine/core→remove with data) and `cargo test -p
    swarm-engine --all-features --test management -j 2` (2/2, create/preview/
    piece map/tracker rewrite/limits round-trip, validation before network)
    passed.
  - **Remote CI (head `822c46f`):** run
    `https://github.com/CoreCoderX/Swarm/actions/runs/52451394628`
    (pull_request, PR #3) and push run
    `https://github.com/CoreCoderX/Swarm/actions/runs/52451371824` are both
    **green on all six jobs**: `gallery (axe + visual)` (Linux Playwright
    `test:e2e` incl. Phase 3 functional/axe and the 2,000-row performance
    project), `check (windows-latest)`, `check (ubuntu-latest)`,
    `check (macos-latest)` (fmt, Clippy, full workspace tests incl.
    `phase3_e2e` and `management`, bindings, hygiene, secrets, cargo-deny,
    cargo-audit, Prettier, tokens, ESLint, typecheck, UI tests, SPA build),
    `android (x86_64 debug APK)`, and `msrv (1.95.0)`. This establishes the
    cross-OS core end-to-end acceptance test (add/download/pause/resume/
    restart/seed-to-ratio/remove-with-data) on all three desktop OSes and the
    2,000-torrent 60 fps budget on Linux CI plus Windows local.
- Not verified / Needs human verification:
  - **Manual screen-reader pass** (NVDA/VoiceOver/Orca) on Torrents, Add/
    Create/Label dialogs, the details sheet, and Settings; programmatic axe
    checks and keyboard behavior pass, but only a human can verify speech
    output.
  - **Human visual approval** of the Phase 3 screens (the agent's 26
    screenshots under `docs/reviews/phase-3/` are verification evidence, not
    user approval).
  - **Real-desktop smoke on macOS and Linux** (the real WebView2 CDP run was
    Windows-only locally; CI covers workspace tests, loopback core e2e, and
    Linux Chromium Playwright incl. the 2,000-row performance project).
  - **Explicit human approval of ADR-0013** (Phase 3 engine-gap workarounds and
    remaining limitations in librqbit 9.1.0) per `AGENT.md` §0.4, and
    **explicit sign-off on ADR-0012** (librqbit resume-during-initialization
    workaround, flagged at the Phase 2 gate and still awaiting explicit
    sign-off).
  - Deferred engine gaps documented in ADR-0013 (not implemented, not claimed):
    per-file priority tiers, tracker announce status/errors, per-peer flags/
    progress/rates, per-peer piece availability, create-torrent private flag,
    interface-drop kill switch, UDP-tracker proxying (DHT forced off when
    proxied), Windows interface binding, session-scoped upload counter.
  - Earlier Phase 0/1/2 carryovers unchanged (T0.1 bad-PR/branch protection,
    T0.6 physical low-end 60 fps, T1.2 manual recheck/no-full-rehash/second
    download, live Linux Secret Service, interactive public-swarm CLI, T7.3
    Android device, T7.4 signing).
- Sources: `docs/reviews/phase-3/README.md` and `logs/` (retained as required
  review evidence; transient helper workspace removed); GitHub Actions runs
  `52451394628` and `52451371824` (jobs API); PR #3; ADR-0002, ADR-0012,
  ADR-0013; `TASK.md` §6 Phase 3/§9; `AGENT.md` §0.2–0.5, §12; librqbit 9.1.0
  vendored sources and upstream PRs #750/#744/#762/#643/#574/#633/#748/#739.
- Commit: `822c46f` (implementation, docs, and review evidence; this gate
  entry is committed separately as docs-only).
- Next: await explicit human approval of the Phase 3 gate (including ADR-0013
  and ADR-0012 sign-off); after approval merge PR #3 to `main`, then start
  Phase 4 (T4.1).

## 2026-12-29 14:50 - T3.6 Phase 3 gap closures and fail-closed proxy - In progress (verification complete; remote CI pending)

- Last job done: closed every previously deferred Phase 3 engine gap and
  enforced fail-closed proxy behavior on `phase/3-torrent-management`, then
  re-verified the final tree with workspace tests, UI/Playwright gates, and
  four real-desktop Windows launches.
  - **Vendored patches (ADR-0013, pinned releases through `[patch.crates-io]`):**
    `librqbit` 9.1.0 (11 source files, +452/-81) rejects proxy + listener/DHT/LSD,
    makes the UDP tracker client `None` under a proxy, dials peers through a
    SOCKS5 stream built on the bind-device socket (`socks5h://` remote DNS;
    `socks5://` local DNS by definition), adds priority tiers and session
    persistence, tracker status plumbing, peer flags/bitfields, piece
    availability, the create-torrent private flag, and the trailing-piece fix.
    `librqbit-tracker-comms` 9.1.0 (+224/-41) adds a per-torrent tracker status
    store, registers UDP trackers as `Disabled`/`disabled_for_proxy` before DNS
    or socket work, and sanitizes error messages to bounded tokens.
    `librqbit-dualstack-sockets` 0.7.0 (+240/-10 `bind_device.rs`, +1/-1
    `lib.rs`, +9 `Cargo.toml`) adds Windows `BindDevice` (`IP_UNICAST_IF` /
    `IPV6_UNICAST_IF`), a primary-IP accessor, and the
    `interface_operational` probe. Workspace `unsafe_code = "forbid"` stays in
    force; the only new `unsafe` FFI is in the vendored Windows binding.
    Hygiene, secrets, Prettier, ESLint, and pre-commit Clippy skip `vendor/`;
    `Cargo.lock` loses the checksums for the three patched crates and adds
    `windows` 0.62.2 and `network-interface` 2.0.5.
  - **Core/adapter/store/UI:** proxy mode forces `listen: None` (no TCP/uTP/
    incoming/UPnP listener), `dht: None`, LSD off, and keeps HTTP(S) tracker/
    metadata traffic on proxied `reqwest` clients (adapter client enables
    `reqwest` feature `socks`); file priority tiers (`Skip`/`Low`/`Normal`/
    `High`) validate and persist across initial add, runtime updates, tracker
    edits, rechecks, and restarts; tracker status tokens surface in the
    Trackers tab; per-peer direction/seeder/progress/interest-choke flags and
    derived rates (250 ms minimum interval, counter decrease resets, stale
    peers pruned) surface in Peers; per-piece peer availability (bit-rounded
    bitfield fix) surfaces in Pieces; create-torrent private flag (BEP 27)
    flows from the UI checkbox through IPC; the kill switch requires an
    interface, immediately finalizes on save, pauses active torrents while the
    interface is down/unknown/error, suppresses queue/goal reconciliation, and
    resumes previously active torrents when the interface returns (pause failure
    marks the torrent failed); Windows binding resolves the named interface and
    primary IP, passes it to vendored librqbit, pins HTTP clients to the
    primary address (`local_address`), and fails engine startup closed when
    missing; SQLite migration V3 adds cumulative `uploaded_bytes`/
    `downloaded_bytes` (non-negative), the adapter banks live-session counters,
    the core restores/persists them on finalize and shutdown, and ratio, seed
    goals, and global stats use cumulative downloaded bytes. Selected progress
    is recomputed per selected file from the have-piece bitfield so a skipped
    file sharing a boundary piece cannot push progress past 100% (cumulative
    downloaded bytes may legitimately exceed the selected total by that
    skipped tail).
  - **Docs:** `docs/adr/0013-phase3-engine-gap-closures.md` (decision, delta
    table, rebase/upstream plan, risk assessment), `docs/adr/0012-librqbit-resume-during-initialization.md`
    (re-reviewed; still no accepted privacy/security/data-loss risk),
    `docs/adr/0002-engine-evaluation.md`, `docs/architecture.md`,
    `CHANGELOG.md`, and regenerated `docs/reviews/phase-3/` (README, 22
    screenshots, 4 launch evidence JSONs, 4 run logs).
- Files: `Cargo.toml`, `Cargo.lock`, `.githooks/pre-commit`, `.prettierignore`,
  `eslint.config.js`, `xtask/src/{hygiene.rs,secrets.rs}`, `vendor/**`,
  `crates/swarm-engine/{Cargo.toml,src/{config.rs,engine.rs,error.rs,lib.rs,types.rs,testing.rs},tests/{management.rs,phase3_gaps.rs,proxy.rs}}`,
  `crates/swarm-core/src/{core.rs,core_tests.rs,events.rs,goals.rs,lib.rs,settings.rs}`,
  `crates/swarm-store/src/{migrations.rs,model.rs,sqlite.rs,store.rs}`,
  `crates/swarm-ipc/src/torrent.rs`,
  `apps/app/src-tauri/{src/ipc.rs,tests/ipc_roundtrip.rs}`,
  `apps/app/ui/{e2e/phase3.spec.ts,src/lib/features/{settings,torrents}/*,src/lib/i18n/messages.ts,src/lib/ipc/{bindings,errors,index,mock}.ts,src/lib/ipc/*.test.ts}`,
  `docs/**`, `TASK.md`, `PROGRESS.md`.
- Verified:
  - **Rust (final tree):** `cargo fmt --all -- --check` exit 0; `cargo clippy
    --workspace --all-targets --all-features -j 2 -- -D warnings` exit 0;
    `cargo test --workspace --all-features -j 2` exit 0 (all workspace tests
    incl. `swarm-engine` `phase3_gaps` 5 tests, `proxy` 3 tests, `management`
    2, lifecycle 3, safety 3, download 6, persistence 2; `swarm-core` unit
    tests plus `phase3_e2e`; `swarm-store` V3 migration tests; IPC/Tauri
    roundtrip; `xtask` hygiene 9 and secrets 7); `cargo run -p swarm-app --bin
    export_bindings -j 2 -- --check` exit 0; `cargo run -p xtask -j 2 --
    hygiene` OK (315 files); `cargo run -p xtask -j 2 -- secrets` OK (418
    files); `cargo deny check bans licenses sources` exit 0; `cargo audit
    --no-fetch` exit 0 with the 2 allowed warnings. `cargo deny check
    advisories` could not fetch the RustSec DB in this sandbox (GitHub fetch
    through the environment proxy returned HTTP 502); online CI runs full
    `cargo deny check` and `cargo audit`. `cargo +1.95.0 check --workspace
    --all-targets --all-features --locked -j 2` exit 0 (MSRV).
  - **UI (final tree):** `pnpm exec eslint . --max-warnings=0` exit 0;
    `pnpm format:check` clean; `pnpm typecheck` exit 0 (0 errors/0 warnings);
    `pnpm test` `@swarm/ui` 13 files / 169 tests + `@swarm/app` 17 files / 117
    tests passed; `PLAYWRIGHT_CHANNEL=chrome pnpm --dir apps/app/ui test:e2e`
    38 functional tests and 2 performance tests passed (2,000-row scroll
    average 14.0 ms under the 17.5 ms cap, p95 20.9 ms under the 21 ms cap).
    `pnpm --dir apps/app/ui build` (run by the Tauri build) passed with no
    mock IPC markers.
  - **Real desktop (Windows 11, debug `swarm-app.exe` rebuilt with `pnpm --dir
    apps/app exec tauri build --debug --no-bundle` after all Cargo checks,
    WebView2 CDP + Playwright at 1440x1000 DPR 1, isolated profile,
    `CloseMainWindow` graceful shutdown):** `docs/reviews/phase-3/`. Launch 1
    **38/38** checks: fresh profile, settings validation/persistence (port
    51414, Windows interface Wi-Fi, proxy cleared, kill switch requires an
    interface; validation toast dismissible), private vs public create (BEP 27
    `private=1` and different hashes), add with high/low/skip priority tiers,
    runtime low→normal tier update, tracker Working, peer flags/pieces
    `97 / 97 (100%)`/rates, piece availability `97 of 97` from 1 peer,
    download completion at Seeding with selected progress clamped to 3 MiB
    while cumulative downloaded/uploaded are `3153920` each and ratio `1.00`
    after the helper leecher upload, no error toast. Launch 2 **16/16**:
    restart with persisted Windows Wi-Fi binding, settings/speed/paths, torrent
    total counters `3153920/3153920` ratio `1.00`, priority tiers
    high/normal/skip, proxy saved for launch 3. Launch 3 **16/16**: proxy
    persisted, DHT off with hint, port 51414 not listening, HTTP tracker
    Working through SOCKS, UDP tracker Disabled with exact message, proxy log
    shows `domain:verify-tracker.swarm.test:18081` (remote DNS) and peer
    `198.51.100.10` tunneled, UDP trap 0 datagrams, proxied 2 MiB download
    completed in Seeding, saving kill switch on disconnected Ethernet paused
    the active torrent at runtime. Launch 4 **5/5**: boots with persisted
    Ethernet binding while disconnected, kill switch persisted, restored
    torrent Paused (`state=paused`), details shows Paused. Total **75/75**,
    0 console entries, 0 page errors.
- Not verified / Needs human verification: manual screen-reader pass
  (NVDA/VoiceOver/Orca) on the Phase 3 screens and dialogs; human visual
  approval of the Phase 3 screens; real-desktop smoke on macOS and Linux
  (CI runs workspace tests incl. `phase3_e2e`, `phase3_gaps`, `proxy` and
  Linux Playwright/performance); earlier Phase 0/1/2 carryovers (T0.1 branch
  protection/bad PR, T0.6 physical low-end 60 fps, T1.2 manual recheck/live
  Linux Secret Service/interactive public-swarm CLI, real-router UPnP).
  Kill-switch resume after the interface physically returns and pause-failure
  handling are covered by `swarm-core` tests, not a physical adapter reconnect
  in the desktop run. Proxy mode disables UDP trackers fail-closed rather than
  implementing SOCKS5 UDP ASSOCIATE; `socks5://` uses local DNS by protocol
  definition while `socks5h://` is recommended and verified.
- Sources: `docs/reviews/phase-3/README.md` and `logs/`; ADR-0012, ADR-0013,
  ADR-0002; vendored sources under `vendor/`; `docs/adr/0013` upstream links;
  `TASK.md` §3.4/§6 Phase 3/§9; `AGENT.md` §0.2–0.5, §12.
- Commit: this entry is committed with the Phase 3 gap-closure implementation.
- Next: push to PR #3, wait for green CI on all six jobs, then record the
  Phase 3 gate decision in `TASK.md` / `PROGRESS.md`.

## 2026-12-29 15:40 - Phase 3 gate report: all gaps closed, fail-closed proxy, CI green on all six jobs - Done

- Last job done: completed the Phase 3 gate on
  `phase/3-torrent-management` (PR #3,
  https://github.com/CoreCoderX/Swarm/pull/3, final code head `ebe2bf0`).
  Every previously deferred engine gap is implemented or proven impossible
  and documented in ADR-0013; proxy mode is fail-closed with no
  UDP/DHT/uTP/LSD/incoming/UPnP leaks; all six remote CI jobs are green on
  the final head; and the Phase 3 gate is approved. ADR-0012 and ADR-0013
  are accepted with **no accepted privacy, security, or data-loss risk**, so
  the gate rule includes approval of both ADRs. T3.1–T3.6 are `Done` on the
  status board; manual screen-reader testing remains `Needs human
  verification`.
- Files: `docs/reviews/phase-3/**` (README, 22 screenshots, 4 launch evidence
  JSONs, 4 run logs), `docs/adr/0012-librqbit-resume-during-initialization.md`,
  `docs/adr/0013-phase3-engine-gap-closures.md`, `vendor/**`,
  `Cargo.toml`, `Cargo.lock`, `crates/swarm-engine/tests/phase3_gaps.rs`,
  `TASK.md`, `PROGRESS.md`.
- Final-head fixes since the gap-closure commit `03c4048`: `283c81a` gates
  the Windows-only HTTP client binding return type for non-Windows builds
  (`bind_http_client`); `1a45e90` and `ebe2bf0` make the skipped
  boundary-piece test independent of file walk order so every file can be
  the skipped one in any metadata position.
- Verified:
  - **Remote CI (final code head `ebe2bf0`):** PR run
    `https://github.com/CoreCoderX/Swarm/actions/runs/52496841471` is
    **green on all six jobs**: `gallery (axe + visual)`,
    `android (x86_64 debug APK)`, `msrv (1.95.0)`, and
    `check (windows-latest)`, `check (ubuntu-latest)`,
    `check (macos-latest)` (fmt, clippy, full workspace tests including
    `phase3_e2e`, `phase3_gaps`, `proxy`, bindings, hygiene, secrets,
    online `cargo deny check` and `cargo audit`, UI lint/typecheck/tests,
    SPA build, Linux Playwright functional/performance). The push run
    `https://github.com/CoreCoderX/Swarm/actions/runs/52496834465` covers the
    same head.
  - **Rust (local, final head `ebe2bf0`):** `cargo test --workspace
    --all-features -j 2` exit 0; `cargo fmt --all -- --check` exit 0;
    `cargo +1.95.0 check --workspace --all-targets --all-features --locked
    -j 2` exit 0 (MSRV); Clippy `-D warnings` exit 0; `cargo deny check bans
    licenses sources` exit 0; `cargo audit --no-fetch` exit 0 with the two
    allowed warnings; `xtask hygiene` / `xtask secrets` clean. Online
    advisory/audit checks run in CI.
  - **UI (local, final UI source):** ESLint, Prettier, typecheck, unit tests
    (`@swarm/ui` 169, `@swarm/app` 117) pass; Playwright 38 functional tests
    and 2 performance tests pass (2,000-row scroll average 13.9979 ms under
    the 17.5 ms cap, p95 20.9 ms under the 21 ms cap).
  - **Real Tauri desktop (Windows 11, WebView2 CDP + Playwright, isolated
    profile, graceful close, debug `swarm-app.exe` rebuilt from the final
    application source):** four launches, **75/75** checks (38 + 16 + 16 +
    5), 0 console entries, 0 page errors. Covers fresh-profile settings
    validation/persistence, private torrent creation, priority tiers,
    tracker status, peer flags/rates, piece availability, selected-progress
    clamping, cumulative totals/ratio, restart restoration, Windows
    interface binding, SOCKS5 fail-closed proxy (HTTP tracker Working, UDP
    tracker Disabled, UDP trap 0 datagrams, no listener, remote DNS and peer
    proxied), and kill switch pausing an active torrent on a disconnected
    interface and pausing a restored torrent at boot. Evidence in
    `docs/reviews/phase-3/`.
- Not verified / Needs human verification:
  - Manual screen-reader pass (NVDA/VoiceOver/Orca) on the Phase 3 screens
    and dialogs remains **Needs human verification**; programmatic axe and
    keyboard checks pass.
  - Human visual approval of the Phase 3 screens; real-desktop smoke on
    macOS and Linux (CI runs workspace tests, loopback core e2e, and Linux
    Playwright/performance); physical adapter reconnect for kill-switch
    resume and pause-failure (covered by `swarm-core` tests, not a physical
    reconnect in the desktop run); earlier Phase 0/1/2 carryovers (T0.1
    branch protection/bad PR, T0.6 physical low-end 60 fps, T1.2 manual
    recheck/live Linux Secret Service/interactive public-swarm CLI,
    real-router UPnP, T7.3 Android device, T7.4 signing).
  - Accepted technical limits (not accepted privacy/security/data-loss
    risks): `socks5://` resolves names locally by protocol definition while
    `socks5h://` is recommended and verified; UDP trackers are disabled
    fail-closed under proxy instead of implementing SOCKS5 UDP ASSOCIATE;
    network/proxy/interface/advanced settings apply on next app start;
    vendored patches must be rebased at each librqbit upgrade (ADR-0013).
- Sources: `docs/reviews/phase-3/README.md`, `docs/reviews/phase-3/logs/`,
  ADR-0002, ADR-0012, ADR-0013, vendored sources under `vendor/`,
  `TASK.md` §3.4/§6 Phase 3/§9, `AGENT.md` §0.2–0.5/§12, GitHub Actions runs
  `52496841471` and `52496834465`.
- Commit: gate documentation and evidence committed after `ebe2bf0`.
- Next: merge PR #3 to `main`, create `phase/4-search`, then start Phase 4
  (T4.1–T4.5) after obtaining the Prowlarr URL and local API-key setup.

## 2026-12-29 16:30 — Housekeeping (AGENTS.md rename, Svelte-only rule, remove unused upstream webui) — In progress
- Last job done: PR #3 merged to `main` (`063e56c`); Phase 3 verified on main
  (CI run `52499864636` all six jobs success). Renamed `AGENT.md` to
  `AGENTS.md` with `git mv` and updated live references across docs, configs,
  comments, and CI; left historical `PROGRESS.md` entries untouched. Added the
  Svelte 5-only/no-React and Rust-heavy-work rules to `AGENTS.md` §4. Verified
  `vendor/librqbit/webui` is unused (`git grep webui`, `cargo tree --workspace
  -e features -i librqbit` shows only `http-api-client` and `rust-tls`) and
  removed it (83 files, ~377 KB), with the removal recorded in
  `vendor/librqbit/README.md` and ADR-0013.
- Files: `AGENTS.md` (renamed from `AGENT.md`), live doc/config references,
  `vendor/librqbit/README.md`, `docs/adr/0013-phase3-engine-gap-closures.md`,
  removed `vendor/librqbit/webui/`.
- Verified: `cargo test --workspace --all-features -j 2 --locked` exit 0;
  `cargo fmt --all -- --check` exit 0; `xtask hygiene` (315 files) and `xtask
  secrets` (418 files) clean; Prettier check on edited ADR passed; Phase 3
  main CI run `52499864636` success.
- Not verified: PR CI for this housekeeping branch (pending push); macOS/Linux
  clean builds are covered by that CI.
- Sources: `AGENTS.md` §4/§5.4, ADR-0013, `vendor/librqbit/Cargo.toml`,
  `vendor/librqbit/build.rs`; GitHub Actions run `52499864636`.
- Commit: this housekeeping commit.
- Next: push the separate housekeeping PR, merge only after all checks and CI
  are green, then start the revised Phase 4.

## 2026-12-29 18:10 - Post-merge push CI on 36fe0f5 - Done
- Last job done: GitHub Actions push run 52508304740 on 36fe0f579dc635bff6f6cf1cfbc704dc6389bdee completed with all six jobs success (check (windows-latest), check (macos-latest), check (ubuntu-latest), msrv (1.95.0), android (x86_64 debug APK), gallery (axe + visual)).
- Files: PROGRESS.md.
- Verified: Actions API run 52508304740 status=completed conclusion=success, every job success; watcher log confirms all six jobs completed/success.
- Not verified: nothing outstanding for PR #4.
- Sources: GitHub Actions run 52508304740.
- Commit: documentation entry appended after 36fe0f5.
- Next: Phase 4 revised search plan ADR-0014/ADR-0015 and TASK.md/AGENTS.md updates.

## 2026-12-29 18:30 - Phase 4 revised search plan recorded - Done
- Last job done: wrote ADR-0014 (built-in keyless Torrents-CSV and Internet Archive providers plus optional Prowlarr/Torznab, provider terms/limit findings, fail-closed HTTP/SSRF policy, SecretStore keys, IPC/UI scope) and ADR-0015 (minimal BEP 19 web-seed port from unmerged rqbit PR #739 into vendored librqbit/librqbit-core with strict proxy/interface and SSRF policy). Updated TASK.md (D5, non-goals, section 5.2/5.4, Phase 4 T4.1-T4.6, cross-cutting privacy/untrusted input, MVP) and AGENTS.md section 5.2/5.3/5.4/6 before coding.
- Files: docs/adr/0014-phase4-search-providers.md, docs/adr/0015-web-seed-downloads.md, TASK.md, AGENTS.md, PROGRESS.md.
- Verified: Prettier check on both ADRs; pre-commit fmt/hygiene/secrets/prettier pass.
- Not verified: no Phase 4 code yet; live Prowlarr and manual screen-reader testing remain Needs human verification.
- Sources: ADR-0014/ADR-0015 research probes and findings recorded in the ADRs; AGENTS.md, TASK.md.
- Commit: this docs commit.
- Next: T4.1 provider trait/network policy/Prowlarr client, then T4.2 built-in providers; T4.3 web seeds.

## 2026-12-29 20:10 - T4.3 Internet Archive web-seed downloads - Done
- Last job done: vendored librqbit-core 9.1.0 with the BEP 19 metadata delta from upstream rqbit PR #739 (url-list, ws=, name.utf-8/path.utf-8, URL validation rejecting credentials) and ported the minimal web-seed worker/session/live-state machinery into vendored librqbit (at most 4 active seeds, bounded piece runs, Retry-After backoff, hash-failure disable, pause cancellation). Added fail-closed web-seed and torrent-fetch HTTP clients in swarm-engine (no_proxy, explicit SOCKS5 only, interface binding, public-address DNS resolver, 5-hop redirect revalidation, content-type check, test-only loopback seam). Shared public-IP/URL predicates live in swarm-domain::net.
- Files: vendor/librqbit-core, vendor/librqbit, crates/swarm-domain/src/net.rs, crates/swarm-engine/src/net.rs, crates/swarm-engine/src/engine.rs, crates/swarm-engine/tests/web_seeds.rs, Cargo.toml, Cargo.lock, docs/adr/0013, vendor READMEs.
- Verified: cargo test -p swarm-engine --all-features -j 2 (all suites, including 4 new web-seed tests: single/multi-file web-seed-only downloads, private seed never contacted, malformed/unsafe url-list ignored); cargo clippy -p swarm-domain -p swarm-engine --all-targets --all-features -- -D warnings; cargo fmt --all.
- Not verified: live Archive.org download remains Needs human verification and is recorded in docs/reviews/phase-4; vendored crate unit tests are excluded from the workspace and run only through swarm-engine integration tests.
- Sources: ADR-0015, upstream rqbit PR #739, vendored librqbit 9.1.0, reqwest 0.13.5 source.
- Commit: 34b8ad6.
- Next: T4.1/T4.2 swarm-search crate (provider trait, hardened transport, Prowlarr, Torrents-CSV, Internet Archive).
## 2026-12-29 21:40 - T4.1/T4.2/T4.5 search crate, providers and tests - Done
- Last job done: added workspace crate `swarm-search` with the `SearchProvider` seam, validated result/error model and stable IPC error tokens; shared fail-closed HTTP transport (explicit SOCKS5 proxy only via `no_proxy()`, interface binding through `swarm_engine::bind_device_primary_ip`, filtered DNS/public-address SSRF policy, same-origin or public URL policies, redirect revalidation, response-size/content-type caps, timeouts, cancellation, bounded retries); Prowlarr v1 client (status, indexers, health, indexerstatus, search, same-origin `X-Api-Key` header download with `apikey` stripped, degraded-indexer and all-blocked detection, redaction, bounded retries, 429 never retried); keyless Torrents-CSV (query normalization, `size=100`, `after` pagination, infohash-derived magnets) and Internet Archive (Lucene escaping, identifier validation, string-or-array titles, constructed `_archive.torrent` URL, single in-flight gate, 429 + `Retry-After`) providers; generic Torznab XML provider with `quick-xml` under depth/item/attr caps (DTD/DOCTYPE rejection, entities/CData, `torznab:attr` local-name parsing, magnet or same-origin enclosure/link, stored-secret rejection, `t=caps` connection test). Added fixtures/`fixtures/search/README.md` and the manual `live_search_check` binary behind the non-default `live-check` feature. Added `swarm-engine::bind_device_primary_ip` helper.
- Files: crates/swarm-search/**, fixtures/search/**, crates/swarm-engine/src/lib.rs, Cargo.toml, Cargo.lock, docs/reviews/phase-4/README.md, TASK.md, PROGRESS.md; folded in pending T4.3 doc touch-ups (vendor/librqbit-core/README.md, docs/adr/0013 section, T4.3 PROGRESS entry).
- Verified: cargo test -p swarm-search --all-features -j 2 (35 tests pass, hermetic loopback stubs/fixtures only); cargo clippy -p swarm-search --all-targets --all-features -j 2 -- -D warnings clean; cargo test -p swarm-engine -j 2 and clippy clean after the helper; cargo fmt --all; manual live check via `cargo run -p swarm-search --features live-check --bin live_search_check` returned internet_archive ok (5 releases) + torrent download ok (2614 bytes, infohash f5beeb638734f8225971ea087f394067a65fecf9) and torrents_csv ok (5 releases), prowlarr/torznab skipped (no live configuration); recorded in docs/reviews/phase-4/README.md.
- Not verified: live Prowlarr and live Torznab server (Needs human verification; fixtures + local stub cover the contract); full live Archive.org web-seed content download (Needs human verification; loopback web-seed tests cover the data path).
- Sources: ADR-0014, ADR-0005, ADR-0015, fixtures/prowlarr/ (captured 2026-12-27), live provider probes documented in ADR-0014.
- Commit: this commit (T4.4 settings/secrets/orchestration/IPC/UI remains next).
- Next: T4.4 SearchSettings, SecretStore keys, core orchestration, IPC DTOs/commands/bindings, Svelte Search screen and Settings Search section, tests and gate evidence.

## 2026-12-29 20:50 - T4.4 Search settings, secrets, orchestration, IPC and UI - Done
- Last job done: completed the T4.4 slice: `SearchSettings` persisted as
  `settings.search.v1` (Internet Archive on by default; Torrents-CSV, Prowlarr
  and generic Torznab off by default; validated optional Prowlarr/Torznab URLs);
  Prowlarr/Torznab API keys stored only through `SecretStore` under
  `prowlarr.api_key`/`torznab.api_key` with write-only set/clear IPC and
  boolean-only `keyConfigured` status; core search orchestration (concurrent
  providers, supersede/cancel generations, per-provider status/degraded
  indexers, infohash dedupe with highest seeders winning and merged
  provider/source labels, 50 per-provider / 200 aggregate caps, opaque
  `(provider, result_id)` download resolution with torrent byte validation,
  connection tests); 11 typed IPC commands and regenerated bindings; Search
  screen (300 ms debounce, cancel, provider/category filters, seeders/size/age
  sort, defensive dedupe, health badges, partial-failure banner, all states,
  one-tap Download, plain-text hostile titles) and Settings Search section
  (toggles, Torrents-CSV notice, optional URLs, write-only key fields, Test
  connection); mock IPC triggers and i18n/error catalog updates.
  Session fixes after the first Playwright run: `SearchStore` records
  `responseReceivedAtMs` for relative publication ages (new Vitest test),
  result titles are `h2` for heading order, and the "Newest" sort expectation
  matches the core winner-timestamp merge rule.
- Files: apps/app/src-tauri/src/{ipc.rs,state.rs}, apps/app/src-tauri/tests/ipc_roundtrip.rs, crates/swarm-core/src/{core.rs,core/search.rs,core_tests.rs,error.rs,lib.rs,settings.rs}, crates/swarm-core/Cargo.toml, crates/swarm-ipc/src/{search.rs,lib.rs,torrent.rs}, crates/swarm-ipc/Cargo.toml, crates/swarm-search/src/model.rs, Cargo.lock, apps/app/ui/src/lib/features/search/**, apps/app/ui/src/lib/features/settings/{SearchSection.svelte,SettingsScreen.svelte,settingsForm.ts,settingsStore.test.ts}, apps/app/ui/src/lib/ipc/{bindings.ts,index.ts,mock.ts,mock.test.ts,errors.ts,errors.test.ts}, apps/app/ui/src/lib/i18n/messages.ts, apps/app/ui/src/lib/state/settings.svelte.ts, apps/app/ui/src/routes/(app)/+layout.svelte, apps/app/ui/src/routes/(app)/search/+page.svelte, apps/app/ui/e2e/phase4.spec.ts, docs/architecture.md, docs/reviews/phase-4/README.md, docs/security/threat-model.md, TASK.md, CHANGELOG.md, PROGRESS.md.
- Verified (Windows 11, in this session, on final code):
  - `cargo fmt --all -- --check` → exit 0.
  - `cargo clippy -p swarm-core -p swarm-ipc -p swarm-search -p swarm-app --all-targets --all-features -j 2 -- -D warnings` → exit 0.
  - `cargo test -p swarm-search -p swarm-core -p swarm-ipc -p swarm-app --all-features -j 2` → exit 0: `swarm-search` 35 passed; `swarm-core` 70 unit tests + `phase3_e2e` 1 passed; `swarm-ipc` 18 unit tests; `swarm-app` 5 `ipc_roundtrip` tests; 0 ignored.
  - `cargo run -p swarm-app --bin export_bindings -j 2 -- --check` → exit 0 (bindings current).
  - `cargo run -p xtask -j 2 -- hygiene` → `hygiene: OK (341 files scanned)`; `cargo run -p xtask -j 2 -- secrets` → `secrets: OK (451 files scanned)`.
  - `cargo deny check` → `advisories ok, bans ok, licenses ok, sources ok`; `cargo audit` → exit 0, 0 vulnerabilities (2 configured allowed warnings: chrono unmaintained, field-offset yanked).
  - `pnpm lint` → exit 0; `pnpm format:check` → exit 0; `pnpm typecheck` → 0 errors / 0 warnings; `pnpm test` → `@swarm/ui` 13 files / 169 passed, `@swarm/app` 19 files / 150 passed; `pnpm --dir apps/app/ui build` → exit 0 with `production-bundle: OK (29 files checked, no mock IPC markers)`.
  - `pnpm --filter @swarm/app exec playwright test --project=chromium e2e/phase4.spec.ts` → 7 passed; full `playwright test --project=chromium` → 45 passed; `playwright test --project=performance` → 2 passed.
- Not verified: live Prowlarr (no configured endpoint/credentials), live generic Torznab server, full live Archive.org web-seed content download, and manual screen-reader testing of Search/Settings — all recorded as Needs human verification in `docs/reviews/phase-4/README.md`; branch push/PR and GitHub Actions CI results to be recorded in the next entry.
- Sources: ADR-0014, ADR-0015, ADR-0005, `docs/reviews/phase-4/README.md`, `docs/architecture.md`, `TASK.md` T4.1–T4.5, `AGENTS.md` §§0.5/4/5/12/16.
- Commit: this commit (docs and gate evidence folded in).
- Next: push `phase/4-search`, open PR to `main`, verify all six CI jobs, append CI evidence, clean temporary files and large build cache, then stop at the Phase 4 gate awaiting human approval.

## 2026-12-29 21:26 - Phase 4 search Android build fix, PR #5 and CI - Done

- Last job done: fixed the Android CI build break from T4.4:
  `apps/app/src-tauri/src/state.rs` now cfg-gates
  `swarm_store::DesktopSecretStore` to Windows/macOS/Linux and passes
  `None: Option<Arc<dyn SecretStore>>` on Android (no Android Keystore until
  T7.1; fail closed so keyed providers report `secret_unavailable`, no
  plaintext fallback). Opened PR #5 for `phase/4-search` -> `main`
  (https://github.com/CoreCoderX/Swarm/pull/5).
- Files: apps/app/src-tauri/src/state.rs, PROGRESS.md.
- Verified:
  - `cargo fmt --all -- --check` -> exit 0.
  - `cargo clippy -p swarm-app --all-targets --all-features -j 2 -- -D warnings`
    -> exit 0.
  - `cargo test -p swarm-app --all-features -j 2` -> exit 0: 5
    `ipc_roundtrip` tests passed.
  - `cargo check -p swarm-app --target x86_64-linux-android --features
    tauri/custom-protocol --lib -j 2` with local NDK 28.2.13676358 -> exit 0
    (one pre-existing `unused_must_use` warning on the `mobile_entry_point`
    macro; Android CI builds without `-D warnings`).
  - Pre-commit hook on `5c1d668`: fmt, xtask hygiene (341 files), secrets (451
    files), clippy swarm-app, prettier all passed.
  - GitHub Actions on `5c1d66832dbf3e4a55d3d10d359e8779058895ae`: PR run
    `52554467974` completed success (all 6 jobs: android, gallery, msrv, check
    ubuntu/macos/windows); push run `52554459073` completed success (all 6
    jobs).
- Not verified: live Prowlarr/Torznab, full live Archive.org web-seed content
  download, and manual screen-reader/design review remain Needs human
  verification (`docs/reviews/phase-4/README.md`).
- Sources: CI Android log for run 52551071441 (job 162593258717),
  `crates/swarm-store/src/lib.rs`, `apps/app/src-tauri/src/state.rs`, GitHub
  Actions API runs 52554467974/52554459073.
- Commit: 5c1d668 (fix); this PROGRESS update in the following docs commit.
- Next: clean temporary files and `target/` build caches, report reclaimed
  space, then stop at the Phase 4 gate awaiting human approval.

## 2026-12-30 00:05 — Phase 4 real-desktop verification, web-seed telemetry and design review — Done (agent verification)

- Last job done: completed the Phase 4 gate evidence on top of `d61e4b7`.
  - Web-seed telemetry end to end: engine snapshot (states + verified bytes),
    core forwarding, `TorrentDetailsDto.webSeeds` / `WebSeedDto`, generated
    bindings, mock IPC, and Torrent details General tab rendering with i18n
    state labels and byte counts; unit/integration/IPC/UI tests added.
  - Real Tauri Windows 11 desktop (WebView2 via CDP, isolated `SWARM_DATA_DIR`
    and `WEBVIEW2_USER_DATA_FOLDER`, rebuilt debug binary on the final tree):
    two stateful launches; search `nasa_techdoc_19930072988` on Internet
    Archive, add via one-tap Download, peerless web-seed download to
    Seeding/100%. All three `url-list` seeds reported in the DOM; the HTTPS
    seed delivered all 2,760,700 bytes; 6/6 SHA-1 piece hashes recomputed from
    disk matched; all 17 files exact sizes; Peers empty. `run-final2` passed
    31/31 checks with no page/console errors and graceful exit code 0.
    Evidence committed under `docs/reviews/phase-4/real-desktop/`. An earlier
    run (`run-final`) failed once at add with localized
    `search_download_failed`; the error was surfaced cleanly, a direct probe
    returned 302/200, and an immediate fresh rerun passed with no code change.
    Recorded honestly in the review README as a transient Archive.org fetch
    failure.
  - Design review of Search and Settings → Search: 30 inspected screenshots
    committed under `docs/reviews/phase-4/design-review/` (light/dark/AMOLED,
    compact/expanded, RTL, hostile long titles, empty/loading/cancelled/error/
    validation/partial-failure/needs-setup, 200% text). Fixed compact grid and
    `RadioGroup` overflow, `TextField` long-value widening, filtered-results
    ICU summary spacing, and raw unknown failure tokens at shared/root
    components. Added compact Search/Settings and 200% text-scale Playwright
    regression tests.
  - Updated `docs/reviews/phase-4/README.md`, `docs/architecture.md`, and
    `CHANGELOG.md` with the final evidence, screenshots, fixes, and counts.
- Files: `crates/swarm-engine/src/{engine,error,lib,types}.rs`,
  `crates/swarm-engine/tests/web_seeds.rs`, `crates/swarm-core/src/{core,core_tests}.rs`,
  `crates/swarm-ipc/src/{lib,torrent}.rs`, `apps/app/src-tauri/src/ipc.rs`,
  `apps/app/ui/src/lib/{ipc,features/search,features/settings,features/torrents,i18n}`,
  `packages/ui/src/lib/components/{RadioGroup,TextField}.svelte`,
  `apps/app/ui/e2e/phase4.spec.ts`, `docs/reviews/phase-4/`,
  `docs/architecture.md`, `CHANGELOG.md`, `PROGRESS.md`.
- Verified:
  - `cargo fmt --all -- --check` -> exit 0.
  - `cargo clippy --workspace --all-targets --all-features -j 2 -- -D warnings`
    -> exit 0.
  - `cargo test --workspace --all-features -j 2` -> exit 0, 0 failed/ignored;
    `swarm-core` 70 + `phase3_e2e` 1, `swarm-domain` 40, `swarm-engine` 33 +
    download 6 + lifecycle 5 + management 2 + persistence 3 + phase3_gaps 5 +
    proxy 3 + safety 3 + web_seeds 4, `swarm-ipc` 19, `swarm-search` 35,
    `swarm-store` 18 + secrets 1 + store 12, `swarm-app` ipc_roundtrip 5,
    `swarm-cli` 5 + scenario 3, platform-android 6, xtask hygiene 9 + secrets 7.
  - `cargo run -j 2 -p swarm-app --bin export_bindings -- --check` -> exit 0.
  - `cargo run -j 2 -p xtask -- hygiene` -> OK (342 files); `... -- secrets` ->
    OK (453 files).
  - `cargo deny check` -> advisories/bans/licenses/sources ok, exit 0.
  - `cargo audit` -> exit 0, 2 configured allowed warnings (chrono
    unmaintained, field-offset yanked).
  - `cargo +1.95.0 check --workspace --all-targets --all-features --locked -j 2`
    -> exit 0 (MSRV).
  - UI: `pnpm format:check` exit 0, `pnpm lint` 0 warnings, `pnpm typecheck`
    0 errors/0 warnings, `pnpm test` `@swarm/ui` 13 files/169 tests and
    `@swarm/app` 19 files/150 tests passed, production bundle check OK
    (29 files, no mock IPC markers).
  - Playwright: `e2e/phase4.spec.ts` 10 passed; full chromium 48 passed;
    performance project 2 passed (scroll avg 14.2 ms, p95 21 ms).
  - Real desktop: rebuilt debug binary; `run-final2` 31/31 passed, 0 failures.
- Not verified: live Prowlarr and live generic Torznab servers; manual
  screen-reader/keyboard pass on real desktop; human visual sign-off; macOS/
  Linux real-desktop smoke. All recorded as Needs human verification in
  `docs/reviews/phase-4/README.md` with steps.
- Sources: `TASK.md` Phase 4/T4.x, `AGENTS.md` §10.3/§12, `docs/adr/0014-*`,
  `docs/adr/0015-*`, `docs/reviews/phase-4/real-desktop/logs/evidence-phase4.json`,
  `docs/reviews/phase-4/README.md`, cargo/xtask/deny/audit/MSRV/pnpm/Playwright
  logs from this session.
- Commit: this commit; next docs commit records CI run IDs and Phase 4 gate.
- Next: push `phase/4-search`, wait for all six CI jobs green, update
  `TASK.md` gate/status and PROGRESS with CI results, merge PR #5, then start
  Phase 5 on `phase/5-streaming`.

## 2026-12-30 00:14 — Phase 4 gate approval and CI — Done

- Last job done: pushed `28ada6c` (`fix(search): complete Phase 4
  verification and design review`) to `phase/4-search`. Both GitHub Actions CI
  runs completed success on all six jobs: push run `52587242087` and PR run
  `52587252782` (android x86_64 debug APK, gallery axe+visual, msrv 1.95.0,
  check ubuntu/macos/windows). Updated `TASK.md` Phase 4 gate to Approved per
  the owner's conditional approval (real-desktop evidence + design review +
  green CI); live Prowlarr/Torznab and manual screen-reader testing remain
  Needs human verification, T4.6 not started.
- Files: `TASK.md`, `PROGRESS.md`.
- Verified: GitHub Actions API jobs for runs `52587242087` and `52587252782`
  -> all 6 jobs success on each run; pushed `28ada6cebb4887c08cbb27c07799afd070c4fc26`.
- Not verified: live Prowlarr/Torznab servers, manual screen-reader/keyboard
  pass, macOS/Linux real-desktop smoke.
- Sources: GitHub Actions API runs `52587242087`, `52587252782`;
  `docs/reviews/phase-4/README.md`.
- Commit: 28ada6c (implementation/evidence); this docs commit records gate.
- Next: merge PR #5 (squash), sync `main`, create `phase/5-streaming`, and
  implement T5.1–T5.6.

## 2026-12-30 10:56 — T5.1 Loopback stream server — Done
- Last job done: added `crates/swarm-stream` loopback Range server
  (`127.0.0.1:0`, 64-hex per-session tokens, strict
  `Host`/`Origin`/`Sec-Fetch-*` validation, no CORS, 200/206/416/HEAD, 64 KiB
  bounded body with disconnect cancellation), extended vendored librqbit
  `StreamOptions` with read-ahead and tail-index prioritization, and made
  engine `open_stream` request the tail window for
  `.mp4/.m4v/.mov/.mkv/.webm`.
- Files: `crates/swarm-stream/src/{server.rs,lib.rs}`,
  `crates/swarm-stream/tests/server.rs`,
  `crates/swarm-engine/src/{engine.rs,testing.rs}`,
  `crates/swarm-engine/tests/download.rs`,
  `vendor/librqbit/src/{api.rs,lib.rs,torrent_state/mod.rs,torrent_state/streaming.rs}`,
  `Cargo.toml`, `Cargo.lock`,
  `docs/adr/0016-loopback-stream-server-and-players.md`, `TASK.md`.
- Verified: `cargo fmt --all -- --check` -> exit 0;
  `cargo clippy -p swarm-stream --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0;
  `cargo clippy -p swarm-engine --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0; `cargo test -p swarm-stream -j 2` -> 4 lib + 5 server integration
  passed; `cargo test -p swarm-engine --features testing -j 2 --no-fail-fast`
  -> 34 lib + all integration suites passed, including
  `mp4_stream_reads_tail_index_ahead_of_read_ahead_on_slow_swarm` and
  `seek_heavy_streaming_stays_responsive_on_slow_swarm` (download suite 8
  passed).
- Not verified: macOS/Linux runtime listeners (Windows run only); long-duration
  seek soak against remote peers.
- Sources: `TASK.md` T5.1, `AGENTS.md` §5.2/§6,
  `docs/adr/0016-loopback-stream-server-and-players.md`, vendored librqbit
  streaming source.
- Commit: this commit.
- Next: T5.2 subtitle pipeline.

## 2026-12-30 10:58 — T5.2 Subtitle pipeline — Needs human verification
- Last job done: added `swarm_stream::subtitle` with sidecar discovery
  (`.srt`/`.vtt`/`.ass`, language suffixes, 16-track cap), bounded decoding
  (BOM, strict UTF-8, `chardetng`/`encoding_rs` fallback, binary rejection),
  capped SRT/ASS to WebVTT conversion with markup escaping and ASS override
  stripping, VTT validation, proptest properties, fixed regression tests, and
  the `cargo-fuzz` target `fuzz/fuzz_targets/subtitle_convert.rs`.
- Files: `crates/swarm-stream/src/{subtitle.rs,lib.rs}`,
  `crates/swarm-stream/Cargo.toml`, `Cargo.lock`,
  `docs/adr/0017-subtitle-pipeline.md`, `fuzz/Cargo.toml`,
  `fuzz/fuzz_targets/subtitle_convert.rs`, `TASK.md`.
- Verified: `cargo fmt --all -- --check` -> exit 0;
  `cargo clippy -p swarm-stream --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0; `cargo test -p swarm-stream -j 2 --no-fail-fast` -> 12 lib tests
  (including proptest subtitle properties) + 5 server integration tests passed.
- Not verified: `cargo fuzz run subtitle_convert` was not run because
  `cargo-fuzz` and a nightly toolchain are not installed locally. To verify:
  install `cargo-fuzz` and nightly, then run `cargo +nightly fuzz run
  subtitle_convert -- -max_total_time=60` from the repo root and record the
  result under `docs/reviews/phase-5/`.
- Sources: `TASK.md` T5.2, `AGENTS.md` §5.3/§6,
  `docs/adr/0017-subtitle-pipeline.md`, `chardetng` 1.0.0 and `encoding_rs`
  0.8.44 docs via pinned sources.
- Commit: this commit.
- Next: T5.3-T5.6 playback orchestration, UI, Android plugin, and external
  handoff; list the unrun cargo-fuzz check as a Phase 5 residual risk.

## 2026-12-30 15:53 — T5.3 Tier 1 player UI — Needs human verification
- Last job done: added the `swarm-core::PlaybackManager` session lifecycle
  (lazy loopback server, one active session, Tier 1 open/report/control,
  throttled resume and watched persistence, sidecar subtitle registration,
  availability from the piece map, autoplay-next), `swarm-ipc::playback` DTOs
  and validation, the 8 playback Tauri commands and playback stream
  subscription (kept off the torrent delta channel), the playback projection
  store (`state/playback.svelte.ts`), pure view helpers (`playerView.ts`), the
  custom M3E `PlaybackOverlay.svelte` over `<video>` with piece-aware "waiting
  for pieces" buffering and "Open externally" fallback, localized messages,
  and the mock IPC playback mirror. ADR-0016 records the session ownership and
  UI data flow.
- Files: `crates/swarm-core/src/{playback.rs,core.rs,core_tests.rs}`,
  `crates/swarm-ipc/src/playback.rs`, `apps/app/src-tauri/src/{ipc.rs,lib.rs,state.rs}`,
  `apps/app/ui/src/lib/features/player/`,
  `apps/app/ui/src/lib/state/playback.svelte.ts`,
  `apps/app/ui/src/lib/ipc/{index.ts,mock.ts,bindings.ts,errors.ts}`,
  `apps/app/ui/src/lib/i18n/messages.ts`,
  `apps/app/ui/src/lib/format.ts`,
  `apps/app/ui/src/lib/features/torrents/TorrentDetailsSheet.svelte`,
  `apps/app/ui/src/routes/(app)/+layout.svelte`.
- Verified: `cargo fmt --all -- --check` exit 0; clippy exit 0 for
  `swarm-core`, `swarm-ipc`, `swarm-app`; `cargo test -p swarm-core
  --all-features -j 2` 87 lib + `phase3_e2e` passed; `swarm-ipc` 29 passed;
  `swarm-app` 8 `ipc_roundtrip` passed on final code; `just bindings-check`
  exit 0; `pnpm test` app 23 files / 220 tests and `@swarm/ui` 13 files / 169
  tests passed; `pnpm lint` exit 0; app typecheck 0 errors and 0 warnings;
  production build `check-production-bundle` `OK (30 files checked, no mock
  IPC markers)`.
- Not verified: real-desktop Windows/macOS/Linux WebView2 playback of a legal
  test video while downloading, track switching in the real WebView, and the
  manual visual/accessibility design review. Steps are in
  `docs/reviews/phase-5/README.md`.
- Sources: `TASK.md` T5.3, `AGENTS.md` §5/§10, `docs/adr/0016-loopback-stream-server-and-players.md`,
  generated bindings and contract tests.
- Commit: 3ff8df5 (Rust core/IPC/shell) + 6fa9f89 (UI); evidence in the docs
  commit that follows.
- Next: T5.4 tier 2 player backends.

## 2026-12-30 15:53 — T5.4 Tier 2 backends — Needs human verification
- Last job done: added the `swarm-stream::player` `PlayerBackend` seam and
  `plugins/player-android`, a Media3 Tauri mobile plugin with typed
  load/control/track/error snapshots, label sanitization, host-side diff/state
  tests, and no JavaScript command surface. Wired the optional backend into
  `swarm-core` and `AppState`; Windows libmpv is deferred by ADR-0018 and the
  Android plugin is recorded in ADR-0019. The UI renders backend-reported
  status/availability/tracks for non-Tier 1 sessions through the shared control
  bar.
- Files: `crates/swarm-stream/src/player.rs`,
  `plugins/player-android/{Cargo.toml,build.rs,src/lib.rs,android/}`,
  `crates/swarm-core/src/playback.rs`, `apps/app/src-tauri/src/state.rs`,
  `docs/adr/0018-windows-libmpv-deferred.md`,
  `docs/adr/0019-android-media3-player-plugin.md`.
- Verified: clippy exit 0 for `swarm-stream`, `swarm-core`, and
  `tauri-plugin-player-android`; `cargo test -p tauri-plugin-player-android
  --all-features -j 2` 5 host tests passed; `cargo test -p swarm-stream
  --all-features -j 2` 19 lib + 5 server tests passed.
- Not verified: Android Gradle/Kotlin compilation
  (`just android-init && just android x86_64`) and emulator/device playback;
  Windows libmpv intentionally deferred pending a local embedding spike.
- Sources: `TASK.md` T5.4, `docs/adr/0004-playback-capabilities.md`,
  `docs/adr/0018-windows-libmpv-deferred.md`,
  `docs/adr/0019-android-media3-player-plugin.md`, Media3/Tauri plugin
  sources consulted during implementation.
- Commit: 3ff8df5 (Rust/plugin) + 6fa9f89 (UI).
- Next: T5.5 playback state and playlists.

## 2026-12-30 15:53 — T5.5 Playback state and playlists — Done
- Last job done: implemented natural-sort episode playlist construction in
  `swarm-stream::playlist` (case/number-aware ordering, media filtering,
  duplicate handling by file index), resume-position clamping and watched
  (≥ 90%) rules, core persistence of playback positions through the existing
  store methods with throttling (5 s, 1 s delta, or structural change),
  playlist snapshots with selected/tracked entries, and autoplay-next on
  `ended` with a single ended state on the last entry. Added hermetic core and
  stream tests plus mock IPC parity.
- Files: `crates/swarm-stream/src/{playlist.rs,lib.rs}`,
  `crates/swarm-core/src/{playback.rs,core_tests.rs}`, `crates/swarm-ipc/src/playback.rs`,
  `apps/app/ui/src/lib/features/player/playerView.ts`,
  `apps/app/ui/src/lib/ipc/mock.ts`, `apps/app/ui/src/lib/ipc/playbackMock.test.ts`.
- Verified: `cargo test -p swarm-stream --all-features -j 2` 19 lib + 5 server
  tests passed; `cargo test -p swarm-core --all-features -j 2` 87 lib +
  `phase3_e2e` passed; clippy clean for `swarm-stream`, `swarm-core`,
  `swarm-ipc`, `swarm-app`; UI Vitest 220 app tests passed; `pnpm lint`,
  typecheck, and `just bindings-check` exit 0.
- Not verified: real-desktop resume/autoplay across process restart; steps are
  in `docs/reviews/phase-5/README.md`.
- Sources: `TASK.md` T5.5, `docs/adr/0016-loopback-stream-server-and-players.md`,
  existing `Store` playback-position schema in `crates/swarm-store`.
- Commit: 3ff8df5 + 6fa9f89.
- Next: T5.6 external-player handoff.

## 2026-12-30 15:53 — T5.6 External-player handoff — Needs human verification
- Last job done: added `swarm-stream::external` validated per-platform command
  construction (`explorer.exe`, `open`, `xdg-open`) using direct `Command`
  argument arrays with no shell interpolation, rejecting control characters,
  leading dashes, relative paths, non-media targets, and paths outside the
  output root. `swarm-core::external` validates an active loopback stream URL
  or a complete local file before launch and does not close the active session;
  `playback_external` returns only a typed handoff DTO (no local path or URL);
  the overlay shows an "opened externally" status when fallback succeeds.
  Tests cover command construction, local-target rules, IPC validation
  ordering (no OS launch on rejection), and the UI fallback path.
- Files: `crates/swarm-stream/src/{external.rs,lib.rs}`,
  `crates/swarm-core/src/playback.rs`,
  `crates/swarm-ipc/src/playback.rs`,
  `apps/app/src-tauri/src/{ipc.rs,tests/ipc_roundtrip.rs}`,
  `apps/app/ui/src/lib/features/player/PlaybackOverlay.svelte`,
  `apps/app/ui/src/lib/state/playback.svelte.ts`.
- Verified: clippy exit 0 for `swarm-stream`, `swarm-core`, `swarm-ipc`,
  `swarm-app`; `swarm-stream` 19 lib + 5 server tests passed; `swarm-core` 87
  lib + `phase3_e2e` passed; `swarm-ipc` 29 passed; `swarm-app` 8
  `ipc_roundtrip` passed on final code; UI 220 app tests passed; `just hygiene`
  `OK (366 files scanned)`; `just secrets` `OK (485 files scanned)`.
- Not verified: real OS launch of a local file and loopback stream via
  Explorer/`open`/`xdg-open`; only rejection paths were exercised in tests so
  no external process was spawned.
- Sources: `TASK.md` T5.6, `AGENTS.md` §5.2, `docs/adr/0016-loopback-stream-server-and-players.md`.
- Commit: 3ff8df5 + 6fa9f89.
- Next: update architecture/threat model/changelog/Phase 5 review, clean build
  caches (~42.2 GB reclaimed: `target/debug`, `target/tmp`, `fuzz/target`,
  `fuzz/Cargo.lock`), and stop at the Phase 5 gate.

## 2026-12-30 19:10 — T5.4 Windows libmpv backend + Phase 5 follow-ups — In progress
- Last job done: implemented `plugins/player-windows` (runtime-loaded
  `libmpv-2.dll`, owned hit-test-transparent `SwarmLibmpvSurface` popup,
  `PlayerBackend` with play/pause/seek, audio/embedded/sidecar switching,
  track ids, error mapping, snapshot diffing, 10 unit tests), added
  `playback_surface` (9 playback commands / 57 total), `just libmpv` +
  `scripts/fetch-libmpv.ps1`, ADR-0020 superseding ADR-0018 and amending
  ADR-0004; real Windows desktop verification passed (`tier1` 14/14,
  `libmpv` 33/33, `streaming` 12/12; evidence copied to
  `docs/reviews/phase-5/real-desktop/`); fixed WebView2 `<track>` loading with
  exact-origin CORS echo + `<video crossorigin="anonymous">` (ADR-0016
  amendment); fixed per-torrent rate-limit re-add tearing down streams by
  moving vendored librqbit `Limits` into `ManagedTorrentShared` with
  `set_ratelimits` (ADR-0013 Phase 5 amendment, new engine test); Android
  emulator Media3 verified 24/24 on `Medium_Phone_API_36.1`
  (`docs/reviews/phase-5/android/`): added loopback network security config,
  sidecar exclusion/selection, `setZOrderOnTop(true)` surface fix, `FileProvider`
  and removed temporary debug code; added 21 design-review screenshots and
  fixed the compact Dialog long-title overflow (2-line clamp + title tooltip,
  new `overlays.test.ts` case, 16 tests); added `e2e/phase5.spec.ts` (2
  scenarios with axe) and synthetic fixture `tiny.webm`; added
  `fuzz/Cargo.lock`, `fuzz/fuzz_targets/subtitle_convert.rs`, and a bounded CI
  fuzz job (nightly-2026-12-01, cargo-fuzz 0.13.2, `cargo fetch --locked`);
  rewrote `docs/reviews/phase-5/README.md`; updated architecture, threat
  model, changelog, ADRs, and TASK.md statuses. Deleted the temporary
  `crates/swarm-cli/examples/android-seed.rs`.
- Files: `plugins/player-windows/`, `plugins/player-android/`,
  `crates/swarm-stream/src/server.rs`, `crates/swarm-ipc/src/playback.rs`,
  `apps/app/src-tauri/src/{ipc,lib,state}.rs`, `crates/swarm-engine/src/engine.rs`,
  `vendor/librqbit/`, `apps/app/ui/`, `packages/ui/src/lib/components/Dialog.svelte`,
  `fuzz/`, `.github/workflows/ci.yml`, `scripts/fetch-libmpv.ps1`, `justfile`,
  `docs/`, `TASK.md`, `CHANGELOG.md`.
- Verified: real-desktop `verify5.mjs` scenarios tier1 14/14, libmpv 33/33,
  streaming 12/12; Android harness 24/24; Playwright `e2e/phase5.spec.ts` 2/2;
  `PlaybackOverlay.test.ts` 25/25; `overlays.test.ts` 16/16;
  `tauri-plugin-player-windows` 10/10; Gradle `:app:assembleUniversalDebug`
  compiled the final Kotlin plugin; final full `just check` pending.
- Not verified: local `cargo-fuzz`/nightly run (CI job pending); macOS/Linux
  Tier 1 playback; physical Android device/non-x86_64 ABI/external intents/
  on-screen subtitle cues (no `SubtitleView`); macOS/Linux/Android external
  launch; direct popup input pass-through and window move/DPI; release
  installer bundling/signing with GPLv3 libmpv notices/source offer; manual
  screen-reader pass.
- Sources: `TASK.md` T5.1–T5.6, `AGENTS.md` §5/§6/§10, `docs/adr/0004`, `0013`,
  `0016`, `0017`, `0018`, `0019`, `0020`; libmpv client API headers; Win32
  docs for `WS_EX_NOACTIVATE`/`WM_NCHITTEST`/`SetWindowPos`; Media3 1.11.2 jars
  via `javap`; pinned shinchiro archive metadata.
- Commit: this commit.
- Next: run final `just check`, clean build caches/processes, commit and push
  `phase/5-streaming`, monitor PR #6 CI (including the new fuzz job), update
  gate record, and stop at the Phase 5 gate.

## 2026-12-30 21:45 — Phase 5 CI verification and gate record — Needs human verification
- Last job done: fixed the ESLint unused `_rect` in `mock.ts` (`void rect;`);
  final full `just check` exited 0 (fmt, workspace clippy `-D warnings`,
  workspace tests 370 passed / 0 failed / 0 ignored across 45 binaries,
  bindings-check, hygiene 379 files, secrets 505 files, cargo deny, cargo audit
  with the 2 pre-existing allowed warnings, Prettier, tokens check, ESLint,
  typecheck, vitest 395 tests (`@swarm/ui` 13 files/170, `@swarm/app` 23
  files/225), production build `production-bundle: OK (30 files checked, no
  mock IPC markers)`); updated `docs/reviews/phase-5/README.md` with exact
  counts/CI results; stopped emulator/adb/Vite/seeder processes; deleted
  `target/debug`, `target/x86_64-linux-android`, `target/tmp`,
  `apps/app/src-tauri/gen`, plugin Android `build/` dirs, and Phase 5 temp
  artefacts (`phase5-verify`, `installed-base.apk`, `mpv`, `media3inspect`,
  `libmpv-crate`, `swarm-t51`, logs; ~21.3 GB reclaimed); committed and pushed
  `bbe86c5` on `phase/5-streaming`; updated PR #6 body; monitored GitHub
  Actions to completion and updated TASK.md (T5.2 → Done; Phase 5 gate record).
- Files: `apps/app/ui/src/lib/ipc/mock.ts`,
  `docs/reviews/phase-5/README.md`, `TASK.md`, `PROGRESS.md`.
- Verified: `just check` -> EXIT=0 on final code; `pnpm --dir apps/app/ui
  test:e2e` Playwright Phase 5 2/2 with axe; GitHub Actions on commit
  `bbe86c5`: push run `52786782059` and pull_request run `52786790752` both
  completed `success`, all jobs green (`check (windows-latest)`,
  `check (macos-latest)`, `check (ubuntu-latest)`, `msrv (1.95.0)`,
  `gallery (axe + visual)`, `android (x86_64 debug APK)`,
  `fuzz (subtitle_convert)` — the fuzz job ran nightly-2026-12-01 +
  cargo-fuzz 0.13.2 `subtitle_convert` for 60 s and passed).
- Not verified: local `cargo-fuzz`/nightly run (no local install; covered by
  CI); macOS/Linux Tier 1 playback; physical Android device/non-x86_64
  ABI/external intents/on-screen subtitle cues (no `SubtitleView`);
  macOS/Linux/Android external handoff; direct libmpv popup input pass-through
  and moving the window across monitors/DPI; release installer bundling,
  signing, and GPLv3 notices/source offer for `libmpv-2.dll`; manual
  screen-reader/keyboard pass; Phase 4 carry-over live Prowlarr/Torznab and
  screen-reader checks. Exact human steps are in
  `docs/reviews/phase-5/README.md` and
  `docs/reviews/phase-4/README.md`.
- Sources: `TASK.md` T5.1–T5.6, `AGENTS.md` §5/§6/§10/§12/§16,
  `docs/reviews/phase-5/README.md`, GitHub Actions REST API for PR #6 runs.
- Commit: this commit (follow-up docs/status commit after `bbe86c5`).
- Next: stop at the Phase 5 gate and await explicit human approval; Phase 6 is
  not started.

## 2026-12-30 21:59 — Phase 5 post-push Playwright correction — Needs human verification
- Last job done: corrected the Phase 5 review's Playwright claim after
  re-running `pnpm --dir apps/app/ui test:e2e` on final code: Chromium project
  50/50 passed (including `phase5.spec.ts` 2/2 with axe), but the local
  `performance` project's 2,000-row 60 fps scroll test failed on this shared
  Windows host (20.37 ms avg full run; 18.50 ms avg isolated rerun vs 17.5 ms
  budget). The CI `gallery (axe + visual)` job runs the same command and passed
  on Ubuntu on `bbe86c5` (run 52786790752) and `0dd51ba` (run 52789684172);
  threshold unchanged. Also recorded follow-up CI runs on `0dd51ba` (push
  52789677093, pull_request 52789684172, all seven jobs green) and cleaned the
  final 2.6 GB `target/debug` (total Phase 5 cleanup ~23.9 GB).
- Files: `docs/reviews/phase-5/README.md`, `PROGRESS.md`.
- Verified: `pnpm --dir apps/app/ui test:e2e` -> Chromium 50 passed,
  performance scroll test failed locally (metrics above); CI runs
  `52789677093`/`52789684172` success on all jobs.
- Not verified: same remaining human items as the 21:45 entry; local
  performance threshold variance remains an environment observation (CI green).
- Sources: local Playwright output, GitHub Actions REST API for
  `0dd51ba`, `apps/app/ui/e2e/performance.spec.ts`.
- Commit: this commit.
- Next: stop at the Phase 5 gate and await explicit human approval; Phase 6 is
  not started.

## 2026-12-30 22:10 — Phase 5 approval and T7.2 acceptance update — In progress
- Last job done: recorded explicit human approval of Phase 5 (including ADR-0020
  GPL-3.0-or-later + libmpv notices + source offer; exact pinned `libmpv-2.dll`
  build obligations to verify before packaging). Added on-screen Android
  subtitle rendering to T7.2 acceptance criteria in `TASK.md`; noted here that
  it is NOT implemented yet (no `SubtitleView`/cue overlay exists in
  `plugins/player-android` or the UI; Android subtitle selection currently
  relies on Media3 track selection without on-screen cue rendering).
- Files: `TASK.md`, `PROGRESS.md`.
- Verified: documentation-only edit (no code changed).
- Not verified: on-screen Android subtitle rendering remains unimplemented and
  belongs to T7.2 (Phase 7, not started).
- Sources: human approval message; `TASK.md` T7.2; `plugins/player-android`.
- Commit: this commit.
- Next: merge PR #6 through GitHub, update local `main`, create Phase 6 branch
  and begin T6.1.

## 2026-12-31 03:17 — T6.1 native desktop integration — Needs human verification
- Last job done: implemented T6.1 on `phase/6-desktop-polish`: desktop shell
  seams in `apps/app/src-tauri/src/desktop.rs` with plugin wiring isolated in
  `desktop/platform.rs`; pinned desktop-only plugins
  `tauri-plugin-autostart` 2.7.0, `tauri-plugin-deep-link` 2.6.3,
  `tauri-plugin-notification` 2.8.1, `tauri-plugin-single-instance` 2.5.5,
  `tauri-plugin-window-state` 2.5.1; tray/menu bar built from UI-localized
  labels, start-on-login reconciliation with rollback, single-instance argument
  forwarding, `magnet:`/`.torrent` external-source validation and bounded
  stream into the Add Torrent dialog, completion notifications and completion
  actions, window-state persistence excluding `VISIBLE`, desktop settings
  parity with an explicit Android platform note. Added `DesktopSettings` to
  core persistence, `swarm-ipc::desktop` DTOs/validators/notification renderer,
  four new IPC commands (`settings_set_desktop`, `app_platform`,
  `desktop_set_labels`, `external_sources_subscribe`; 61 total), regenerated
  bindings, UI projection/store/settings/desktop-label integration plus mock
  parity and tests, and fixed `MagnetLink::to_uri()` to emit the canonical
  percent-encoded form. Docs: ADR-0021, `docs/architecture.md` §15,
  `docs/security/threat-model.md`, `CHANGELOG.md`, `README.md`, `TASK.md`.
- Files: `apps/app/src-tauri/src/{desktop.rs,desktop/platform.rs,state.rs,lib.rs,ipc.rs}`,
  `apps/app/src-tauri/{Cargo.toml,tauri.conf.json,tests/ipc_roundtrip.rs}`,
  `crates/swarm-core/src/{core.rs,core_tests.rs,lib.rs,settings.rs}`,
  `crates/swarm-ipc/src/{desktop.rs,lib.rs,torrent.rs}`,
  `crates/swarm-domain/src/magnet.rs`,
  `apps/app/ui/src/lib/{features/settings,features/torrents,i18n,ipc,state}/`,
  `apps/app/ui/src/routes/(app)/+layout.svelte`,
  `docs/adr/0021-desktop-integration-plugins.md`.
- Verified: `cargo fmt --check` clean; `cargo clippy -p swarm-domain -p
  swarm-core -p swarm-ipc -p swarm-app --all-targets -j 2 -- -D warnings`
  clean; `cargo test -p swarm-domain -p swarm-ipc -p swarm-core --lib -j 2`
  (40 + 38 + 88 passed); `cargo test -p swarm-app --lib -j 2` (14 passed);
  `cargo test -p swarm-app --test ipc_roundtrip -j 2` (13 passed);
  `cargo run -p swarm-app --bin export_bindings -j 2 -- --check` clean;
  `cargo run -p xtask -j 2 -- hygiene` OK (390 files); `cargo run -p xtask -j 2
  -- secrets` OK (517 files); `pnpm --filter @swarm/app typecheck` 0 errors/0
  warnings; `pnpm exec eslint . --max-warnings=0` clean; `pnpm --filter
  @swarm/app test` 27 files / 252 tests passed; `pnpm --filter @swarm/app
  build` succeeded (`production-bundle: OK (30 files checked, no mock IPC
  markers)`); Prettier clean on changed UI/JSON/docs.
- Not verified: real-desktop tray/menu interaction, OS notification display,
  login-item registration, single-instance forwarding, `magnet:`/`.torrent`
  registration/open, window-state restore, and completion actions on
  Windows/macOS/Linux (headless session). Android notification/tray/association
  parity belongs to T7.1/T7.2. Tracked as **Needs human verification**.
- Sources: `TASK.md` T6.1; `AGENTS.md` §0.1/§2/§5/§11; pinned plugin sources
  in the local cargo registry (`tauri-plugin-*` Cargo.toml/src) and extracted
  copies under `%LOCALAPPDATA%\Temp\opencode\phase6-crates\`; ADR-0021.
- Commit: this commit.
- Next: T6.2 installers, reproducible-build notes, SBOM and third-party
  license report including libmpv GPLv3 source-offer verification.

## 2026-12-31 05:20 — T6.2 packaging, license report, and SBOM — Needs human verification
- Last job done: added platform installer configs (Windows MSI/NSIS with fixed
  WiX upgrade code, macOS app+DMG hardened runtime, Linux deb/rpm/AppImage
  with AppStream metainfo), local Flatpak manifest, GPL license file and
  generated third-party notices mapped as explicit bundle resources with
  `libmpv-2.dll` excluded; added `third_party_notices` IPC and Settings About
  dialog; generated `docs/licenses/THIRD-PARTY-NOTICES.txt` via `cargo-about`
  + `pnpm licenses list` with `just licenses-check` in `just check`/CI;
  deterministic CycloneDX 1.6 SBOM generator (`just sbom-check`); Flatpak
  platform detection via `FLATPAK_ID` (`app_platform` returns `flatpak`),
  disabled start-on-login with localized note and `flatpak` autostart rule;
  gated the dev-only `export_bindings` binary behind the opt-in `bindings`
  feature so `tauri build` installers contain only `swarm-app`; added
  `scripts/tauri-build.mjs`, `just build`/`just release-dry-run`, manual/
  scheduled CI package matrix job, ADR-0022, release and reproducible-build
  runbooks, and updated README/CHANGELOG/architecture/threat model.
- Files: `crates/swarm-ipc/src/{about.rs,desktop.rs,lib.rs}`,
  `apps/app/src-tauri/{Cargo.toml,tauri*.conf.json,src/ipc.rs,src/desktop/platform.rs,tests/ipc_roundtrip.rs}`,
  `apps/app/ui/src/lib/features/settings/{AboutSection.svelte,AboutSection.test.ts,DesktopSection.svelte,DesktopSection.test.ts,SettingsScreen.svelte}`,
  `apps/app/ui/src/lib/{i18n/messages.ts,ipc/{bindings.ts,errors.ts,errors.test.ts,index.ts,mock.ts}}`,
  `apps/app/ui/src/routes/(app)/+layout.svelte`,
  `about.toml`, `about.hbs`, `scripts/{generate-licenses.mjs,generate-sbom.mjs,tauri-build.mjs}`,
  `docs/licenses/THIRD-PARTY-NOTICES.txt`, `packaging/`, `justfile`,
  `.github/workflows/ci.yml`, `.prettierignore`, `docs/adr/0022-packaging-licensing-and-sbom.md`,
  `docs/runbooks/{release.md,reproducible-builds.md}`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `README.md`, `CHANGELOG.md`, `TASK.md`.
- Verified: `just licenses-check` → OK (6 JavaScript production packages,
  report 519329 bytes); `just sbom-check` → deterministic (735622 bytes);
  `just build` → MSI 10,817,536 bytes and NSIS 7,775,374 bytes, MSI extraction
  and NSIS script contain only `swarm-app.exe`, `licenses/LICENSE`,
  `licenses/THIRD-PARTY-NOTICES.txt` (no `export_bindings.exe`, no
  `libmpv-2.dll`); `cargo test -p swarm-ipc -j 2` → 40 passed; `cargo clippy -p
  swarm-ipc --all-targets --all-features -j 2 -- -D warnings` passed; `cargo
  test -p swarm-app --lib -j 2` → 14 passed; `cargo test -p swarm-app --test
  ipc_roundtrip -j 2` → 14 passed; `cargo clippy -p swarm-app --all-targets
  --all-features -j 2 -- -D warnings` passed; `cargo fmt --all -- --check`
  passed; `just bindings-check` passed; `just hygiene` → OK (401 files);
  `just secrets` → OK (534 files); `pnpm typecheck` → 0 errors/warnings; `pnpm
  lint` passed; `pnpm test` → `@swarm/ui` 13 files/170 tests and
  `@swarm/app/ui` 28 files/255 tests passed; `pnpm --dir apps/app/ui build` →
  production-bundle OK (30 files); `pnpm format:check` all matched files use
  Prettier style. Windows host only.
- Not verified: macOS app/DMG, Linux deb/rpm/AppImage, Flatpak build,
  `flatpak-builder-lint`/`appstreamcli` validation, and Flatpak runtime
  behavior need macOS/Linux/CI/manual runs; installers and auto-update stay
  unsigned until H6 signing credentials exist; byte-reproducibility of
  installer binaries across builds/toolchains is not claimed; real
  installation/launch and About dialog visual review remain manual.
- Sources: TASK.md T6.2; AGENTS.md §5.2/§8/§9/§12/§16; `@tauri-apps/cli`
  2.13.1 config schema (`node_modules/.pnpm/@tauri-apps+cli@2.13.1/.../config.schema.json`)
  and CLI source (`%TEMP%\opencode\bundler-src`, `interface_rust.rs` `get_binaries`/
  required-features); Flatpak docs (FLATPAK_ID, `flatpak-builder` options);
  `cargo-about` 0.9.3 and `cargo-cyclonedx` 0.5.10; ADR-0022.
- Commit: this commit.
- Next: T6.3 signed, channel-aware, user-switchable updater and rollback
  guidance; then T6.4 performance pass against AGENTS.md §9.

## 2026-12-31 12:10 — T6.3 signed channels/updater — Needs human verification
- Last job done: implemented the signed, user-switchable, channel-aware updater
  with rollback guidance (ADR-0023). Added desktop-only `tauri-plugin-updater`
  2.14.1 registration from Rust (no JS updater permissions), fail-closed
  compile-time provisioning (`SWARM_UPDATER_PUBKEY`,
  `SWARM_UPDATER_STABLE_ENDPOINT`, `SWARM_UPDATER_BETA_ENDPOINT`; trimmed
  validation with `*_missing`/`*_invalid` tokens only), `UpdateBackend` seam
  and single-owner update controller (bounded channels, 512 MiB cap, minisign
  verify after download and before install, 250 ms progress coalescing,
  cancellation semantics, explicit SOCKS5 proxy/no system fallback, Unix
  interface binding and Windows fail-closed `interface_unsupported`,
  HTTPS-only, bounded timeouts/redirects, `requireSignedVersion: true`, no
  downgrades). Added persisted `settings.update.v1` (`enabled` default false,
  `channel` stable/beta, no channel fallback), six IPC commands (68 total),
  update DTOs/error codes/rule tokens, typed bindings, strict UI update
  projection + store, Settings -> Update section (optimistic save/revert,
  phase/status, Check/Download and install/Cancel, progress with bytes,
  plain-text version/date/notes, manual rollback guidance), dev mock parity,
  and updater ADR/runbook/reproducible-build notes. Regenerated
  `docs/licenses/THIRD-PARTY-NOTICES.txt` (577,424 bytes).
- Files: `apps/app/src-tauri/src/{update.rs,desktop/updater.rs,ipc.rs,state.rs,lib.rs,desktop.rs}`,
  `apps/app/src-tauri/{Cargo.toml,tauri.conf.json,tests/ipc_roundtrip.rs}`,
  `crates/swarm-core/src/{settings.rs,core.rs,core_tests.rs,lib.rs}`,
  `crates/swarm-ipc/src/{update.rs,torrent.rs,lib.rs}`,
  `apps/app/ui/src/lib/{ipc/{index.ts,updateProjection.ts,mock.ts,errors.ts,bindings.ts,*.test.ts},state/{update.svelte.ts,settings.svelte.ts,*.test.ts},features/settings/{UpdateSection.svelte,SettingsScreen.svelte,*.test.ts},i18n/messages.ts}`,
  `docs/adr/0023-signed-updater.md`, `docs/runbooks/{release.md,reproducible-builds.md}`,
  `docs/architecture.md`, `docs/security/threat-model.md`, `CHANGELOG.md`,
  `docs/licenses/THIRD-PARTY-NOTICES.txt`, `TASK.md`.
- Verified: `cargo fmt --all`; `cargo clippy -p swarm-core -p swarm-ipc -p swarm-app --all-targets --all-features -j 2 -- -D warnings` passed;
  `cargo test -p swarm-core -p swarm-ipc -j 2` -> 89 core + 1 phase3_e2e + 44 ipc passed, 0 failed;
  `cargo test -p swarm-app --lib -j 2` -> 34 passed;
  `cargo test -p swarm-app --test ipc_roundtrip -j 2` -> 16 passed;
  `just bindings-check` passed; `cargo run -p xtask -j 2 -- hygiene` -> OK (410 files);
  `cargo run -p xtask -j 2 -- secrets` -> OK (544 files);
  `just licenses-check` -> licenses: OK (6 JS production packages, report 577424 bytes);
  `just sbom-check` -> sbom: deterministic (744374 bytes);
  `pnpm lint` passed; `pnpm typecheck` -> 0 errors/warnings;
  `pnpm --dir apps/app/ui test` -> 31 files, 280 tests passed;
  `pnpm --dir apps/app/ui build` -> production-bundle OK (30 files, no mock IPC markers);
  `pnpm exec prettier --check` on changed docs passed (after `--write`).
- Not verified: real signed update check/download/install, signature-tamper
  rejection, restart/exit into installer, channel manifest hosting,
  proxy/interface behavior on live endpoints, and rollback via previous
  release require H5/H6 signing-key/endpoint provisioning and real release
  builds; the updater plugin is never exercised against a live signed release
  here. macOS/Linux updater behavior untested; Windows host only.
- Sources: TASK.md T6.3; AGENTS.md §5/§8/§9/§12/§16; `tauri-plugin-updater`
  2.14.1 source in cargo registry (`updater.rs`, `config.rs`); `reqwest` 0.13.5
  source; Tauri CLI 2.13.1 help/signer commands and config schema; ADR-0023;
  `docs/runbooks/release.md`.
- Commit: this commit.
- Next: T6.4 performance pass against AGENTS.md §9 budgets with profiles
  attached; then Phase 6 gate/report.

## 2026-12-31 11:11 — T6.4 performance pass — Needs human verification
- Last job done: implemented viewport-scoped statistics deltas and the
  Phase 6 performance pass (ADR-0024). Core `StatsUpdated` now shares an
  `Arc<[TorrentStatsSnapshot]>` and structural mutations emit
  `TorrentsChanged`; IPC `apply_torrent_stats` preserves structural fields;
  `core_set_viewport` (69 registered commands total) validates at most 256
  hashes and dedupes them for a watch-based viewport. Per-subscription
  `core_stream.rs` caches authoritative rows plus last-sent baselines, sends
  statistics-only deltas for viewport rows (catching hidden rows up on
  scroll), broadcasts structural changes for all rows, and chunks batches at
  64 KiB preserving order; forwarder coalesces flushes at 250 ms and refreshes
  from `core.list()` on lag or failed apply. UI `DataTable` reports visible
  ranges, `TorrentsScreen` adds selected/overlay rows, `TorrentsStore`
  throttles/states viewport reporting, and `applyTorrentEnvelope` takes an
  in-place statistics fast path; dev mock mirrors viewport/structural/chunking
  semantics. Added Playwright performance specs (2000-row scroll, stats
  frames, search) and fixed the Phase 5 pause spec race by polling telemetry.
  Updated ADR-0024, architecture §4/§8/§18, threat model, CHANGELOG, TASK.md,
  and `docs/reviews/phase-6/README.md`. Temporary measurement helper/scripts
  and fixtures were deleted before final checks/commit.
- Files: `apps/app/src-tauri/src/{core_stream.rs,ipc.rs,lib.rs,state.rs}`,
  `apps/app/src-tauri/tests/ipc_roundtrip.rs`,
  `apps/app/ui/e2e/{performance.spec.ts,phase5.spec.ts}`,
  `apps/app/ui/src/lib/{features/torrents/TorrentsScreen.svelte,ipc/{bindings.ts,index.ts,mock.ts,mock.test.ts,torrentProjection.ts,torrentProjection.test.ts},state/{torrents.svelte.ts,torrents.test.ts}}`,
  `crates/swarm-core/src/{core.rs,core_tests.rs,events.rs}`,
  `crates/swarm-ipc/src/torrent.rs`,
  `packages/ui/src/lib/components/{DataTable.svelte,datatable.test.ts}`,
  `docs/adr/0024-viewport-scoped-stats-delta.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `docs/reviews/phase-6/README.md`,
  `CHANGELOG.md`, `TASK.md`.
- Verified: `cargo fmt --all -- --check` exit 0; `cargo clippy -p swarm-core
  -p swarm-ipc -p swarm-app --all-targets --all-features -j 2 -- -D warnings`
  exit 0 (23.11 s); `cargo test -p swarm-core -p swarm-ipc --all-features -j 2`
  -> 90 core + 1 integration + 45 IPC passed; `cargo test -p swarm-app
  --all-features -j 2` -> 43 lib + 17 `ipc_roundtrip` passed; bindings check
  exit 0 (`coreSetViewport`); `hygiene: OK (412 files scanned)`; `secrets: OK
  (547 files scanned)`; `pnpm lint` exit 0; `pnpm typecheck` 0 errors/0
  warnings; `pnpm format:check` exit 0; `pnpm test` -> `@swarm/ui` 13 files/172
  tests and `@swarm/app/ui` 32 files/292 tests (464 total) passed; full
  `pnpm --dir apps/app/ui test:e2e` exit 0 (50 Chromium + 3 performance passed;
  scroll avg 16.666 ms/p95 16.8/max 16.8 samples 121 rows 18; stats avg
  16.666 ms/p95 16.7/max 16.8 samples 253 updates 4 rows 13; search 35.6 ms);
  `pnpm --dir apps/app/ui build` -> production-bundle OK (30 files, no mock IPC
  markers); `just build` exit 0 -> release exe 30,612,480 bytes (+5.76% vs
  T6.2 28,945,408), MSI 11,481,088 (+6.13%), NSIS 8,127,003 (+4.52%), all
  <10%. Real-app Windows release measurements: 200-torrent startup wall
  1.102-1.772 s with CDP attached (median 1.227 s), page-to-ready 0.637-0.879
  s; 100/100 paused idle (detached CDP, ~11 s) app 40,349,696 bytes working
  set / 11,776,000 private, total tree incl 6 WebView2 463,319,040 /
  242,388,992 bytes, total CPU 0.991% of one core (app 0.14%, WebView2 0.85%;
  attached-CDP reference 4.24%). Shell chain exit codes: 0.
- Not verified: mid-range-laptop/uninstrumented cold start and idle CPU/RAM,
  real WebView2/WebKitGTK frame profiling and byte-level IPC wire capture,
  final-code warm-swarm stream ≤5 s and downloaded-range seek ≤2 s benchmarks,
  macOS/Linux behavior, Android battery/wake-lock limits (Phase 7), and all
  prior T6.1-T6.3 NHV items (OS tray/login/association/notifications, macOS/
  Linux/Flatpak installers, GPLv3 libmpv source-offer approval, H2/H5/H6
  signing/endpoints/live signed updater). Full workspace `just check` and
  deny/audit/licenses/SBOM checks were not rerun on this slice (shared-machine
  narrow selections; no dependency or lockfile changes since T6.3). Windows 11
  host only.
- Sources: TASK.md T6.4; AGENTS.md §0/§3/§4/§5/§9/§12/§16; ADR-0024;
  `docs/reviews/phase-6/README.md`; `tauri-plugin-updater`/Tauri configs
  unchanged from T6.3; `packages/ui/DataTable` and Playwright performance
  project; `cargo`/`pnpm` final command output logs captured locally.
- Commit: this commit.
- Next: Phase 6 gate report and human approval; open H2/H5/H6 and GPLv3
  corresponding-source decisions remain blockers for signed/noticed releases.

## 2026-12-31 14:35 — Phase 6 gate: Windows desktop suite, NSIS uninstall, final local gates — Done
- Last job done: rebuilt final-HEAD (`98ef9e3`) NSIS/MSI with
  `CARGO_BUILD_JOBS=2` (NSIS `Swarm_0.1.0_x64-setup.exe` 8,126,299 bytes, MSI
  11,481,088 bytes, installed `swarm-app.exe` 30,612,480 bytes); ran Windows 11
  real-desktop suites against the installed NSIS build and cleaned up.
  Verified synthetic `p6-fixture` (`772daf43b4b0af1d93be433117052f62b1904f8b`,
  921,600 bytes) added via UI reached Checking 100% -> Seeding 100%, download
  SHA-256 `5C0008AED5740E1813C62B5DAD74A6BA6A86EBAF2579FE6E19E1C0B87F6BDFEE`
  matched seed, and Windows notification platform recorded the completion
  toast in `wpndatabase.db` (`dev.swarm.client`, payload `Download complete` /
  `p6-fixture finished downloading.`). Verified start-on-login registry on/off,
  close-to-tray persistence/`WM_CLOSE` hide, single instance (silent second
  launch restores hidden window, one process; magnet second launch exits 0 and
  leaves first alive), tray left-click Show, native `#32768` context menu
  `Show Swarm`/`Quit Swarm` with graceful exit 0, and `.window-state.json`
  exact rect restore (160,120,1160,780; client 982x613). Verified `.torrent`
  ShellExecute opens Add dialog prefilled (`p6-handoff.torrent (486 B)`), and
  magnet command-line handoff opens Add dialog with canonical magnet prefilled.
  Association evidence: `.torrent` effective handler resolved to Swarm
  (`swarm-app.exe "%1"`, friendly `Swarm`, ProgID `BitTorrent metainfo`);
  `magnet` effective handler remained qBittorrent (`qBittorrent.Url.Magnet`)
  because qBittorrent is already registered/selected; Windows keeps protocol
  default choice user-controlled while Swarm's HKCU `magnet` class/registered
  command is present. Silent NSIS uninstall exited 0 and removed install dir,
  Start Menu shortcut, uninstall entry, Swarm `magnet`/`BitTorrent metainfo`
  classes, restored `.torrent` backup/default, left no Swarm Run value;
  restored pre-install `.torrent` backup, removed test appdata
  `%APPDATA%\dev.swarm.client` (kept `%LOCALAPPDATA%\dev.swarm.client\EBWebView`),
  and confirmed effective `.torrent` reverted to pre-install `OpenWith.exe`.
  Deleted temporary seeder example `crates/swarm-cli/examples/p6_seed.rs`
  (its presence broke workspace clippy; rerun clean). Ran final local gates on
  final code: `just check` exit 0 (fmt, workspace clippy `-D warnings`,
  workspace tests, bindings check, hygiene 413 files, secrets 549 files,
  licenses 577,424 bytes, SBOM deterministic 744,374 bytes, deny,
  audit 5 allowed warnings, Prettier, tokens, ESLint, typecheck,
  `@swarm/ui` 172 tests, app UI 292 tests, production bundle 30 files);
  explicit `cargo deny check`, `cargo audit` (5 allowed warnings),
  `just licenses-check`, `just sbom-check` all exit 0. Updated
  `docs/reviews/phase-6/README.md`, ADR-0021, ADR-0022, and PROGRESS.md.
- Files: `docs/reviews/phase-6/README.md`, `docs/adr/0021-desktop-integration-plugins.md`,
  `docs/adr/0022-packaging-licensing-and-sbom.md`, `PROGRESS.md` (temporary
  test artifacts outside repo removed).
- Verified: `node scripts/tauri-build.mjs` with `CARGO_BUILD_JOBS=2` ->
  installers built; Windows suite1/suite3/handoff/uninstall -> passed as
  detailed above; `just check` -> exit 0; `cargo deny check` -> exit 0
  (`advisories ok, bans ok, licenses ok, sources ok`); `cargo audit` -> exit 0
  (5 allowed unmaintained/yanked warnings); `just licenses-check` -> `OK
  (6 JavaScript production packages, report 577424 bytes)`; `just sbom-check`
  -> `sbom: deterministic (744374 bytes)`.
- Not verified: visual Windows toast banner/click/actions; manual selection of
  Swarm as default `magnet:` handler when qBittorrent is already chosen; MSI
  install/uninstall; macOS/Linux desktop runtime, installers, Flatpak
  lint/build and AppStream validation; on-device Android (Phase 7), Android
  battery/wake locks; manual screen readers/keyboard on all platforms;
  signed updater live testing (H5/H6 keys/endpoints); GPLv3 corresponding
  source offer and OS signing/notarization. These are recorded as v0.1 release
  blockers in `docs/reviews/phase-6/README.md`.
- Sources: `TASK.md` T6.1-T6.4; `AGENTS.md` §0/§3/§5/§9/§12/§16;
  `docs/reviews/phase-6/README.md`; ADR-0021/0022; `justfile`;
  `apps/app/src-tauri/src/desktop/platform.rs`; generated
  `target/release/nsis/x64/installer.nsi`/`FileAssociation.nsh`; Windows 11
  notification DB and registry/AssocQueryString evidence captured locally.
- Commit: this commit.
- Next: push docs update, verify final CI green on the new HEAD, update Phase 6
  status board with run IDs, merge PR #7 through GitHub, then start Phase 7 on
  a new branch and stop at its gate.

## 2026-12-31 14:54 — Phase 6 gate approval recorded — Done
- Last job done: committed the Phase 6 evidence/ADR/PROGRESS doc updates on
  `phase/6-desktop-polish` (`ab43a9a`); GitHub Actions CI for that SHA is fully
  green on all 10 jobs for both push run 52936849556 and pull-request run
  52936855626, including `check` on macOS/Ubuntu/Windows, `package` on
  macOS/Ubuntu/Windows, Android x86_64 debug APK, fuzz, gallery, and MSRV.
  Updated TASK.md Status Board Phase 6 to Approved with the run IDs and
  residual NHV blockers. Phase 6 gate conditions (CI fully green and Windows
  NSIS/real-desktop tests passing) are met per the owner's instruction.
- Files: `TASK.md`, `PROGRESS.md`.
- Verified: read GitHub Actions run/job results via API for
  `ab43a9ac6b1544f83071b7d9a10c3e6e8c3e2c57`: both runs `completed/success`,
  all 10 jobs each `completed/success`; `git push` pre-commit checks passed.
- Not verified: nothing new; residual Phase 6 NHV items are listed in
  `docs/reviews/phase-6/README.md` and TASK.md.
- Sources: GitHub Actions API for CoreCoderX/Swarm runs 52936849556 and
  52936855626; `docs/reviews/phase-6/README.md`; `TASK.md` §9.
- Commit: this commit.
- Next: wait for CI green on this status commit, update PR #7 and merge it
  through GitHub, then create the Phase 7 branch and start T7.1.

## 2026-12-31 20:06 — T7.1 Android platform plugin — Needs human verification
- Last job done: implemented T7.1 across `swarm-core`, `swarm-ipc`,
  `tauri-plugin-platform-android`, `swarm-app`, and the Settings UI: mobile
  transfer gate persisted as `settings.mobile.v1` (Wi-Fi-only, battery-aware,
  256 MiB low-storage floor; fail-closed defaults), structured localized
  foreground-service notifications with Pause/Resume/Stop actions and 5 s
  speed-update throttling, 1 s controller tick with 2 s condition / 5 s
  permission refresh, `NetworkCallback` network facts, conditional partial
  wake and Wi-Fi locks, Android Keystore AES-256-GCM `SecretStore` with no
  plaintext fallback, external-to-internal storage fallback, runtime
  permission aliases and serialized requests, deferred Android bootstrap with
  logcat token-only error reporting, and the user-initiated job evaluation
  (rejected for transfer work in v0.2). Added `settings_set_mobile`,
  `mobile_status`, and `mobile_request_permission` (72 commands total),
  regenerated bindings, Settings -> Mobile UI with live status/blockers and
  permission prompts, desktop unsupported/mock parity, tests, and docs.
- Files: `crates/swarm-core/src/{mobile.rs,core.rs,settings.rs,lib.rs}`,
  `crates/swarm-ipc/src/{mobile.rs,lib.rs,torrent.rs}`,
  `plugins/platform-android/{Cargo.toml,src/lib.rs,src/model.rs,android/...}`,
  `apps/app/src-tauri/src/{mobile.rs,state.rs,ipc.rs,lib.rs,desktop/platform.rs,update.rs}`,
  `apps/app/ui/src/lib/features/settings/MobileSection.svelte`,
  `apps/app/ui/src/lib/ipc/{index.ts,mock.ts,errors.ts,bindings.ts}`,
  `apps/app/ui/src/lib/state/settings.svelte.ts`,
  `apps/app/ui/src/lib/i18n/messages.ts`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `CHANGELOG.md`, `TASK.md`.
- Verified: `cargo fmt --all -- --check` exit 0; targeted `cargo clippy -p
  swarm-core -p swarm-ipc -p tauri-plugin-platform-android -p swarm-app
  --all-targets --all-features -j 2 -- -D warnings` exit 0; `cargo test -p
  swarm-core -p swarm-ipc -p tauri-plugin-platform-android --all-features -j 2`
  exit 0 (`swarm-core` 102 unit + 1 `phase3_e2e`, `swarm-ipc` 52,
  `tauri-plugin-platform-android` 14); `cargo test -p swarm-app
  --all-features -j 2` exit 0 (61 lib + 18 `ipc_roundtrip`); `just
  bindings-check` exit 0; `just hygiene` OK (421 files); `just secrets` OK
  (557 files); `just licenses-check` OK (6 JS packages, report 577424 bytes);
  `just sbom-check` deterministic (744493 bytes); `just deny` exit 0
  (advisories/bans/licenses/sources ok); `just audit` exit 0 (5 allowed
  warnings); UI on final UI files: `pnpm typecheck` 0 errors/warnings,
  `pnpm test` 33 files / 303 passed, `pnpm lint` exit 0, Prettier check OK,
  production UI build OK (30 files, no mock IPC markers); `tauri android build
  --debug --target x86_64 --apk` exit 0 producing `app-universal-debug.apk`
  (799,849,716 bytes).
- Not verified: on-device/emulator runtime of the T7.1 features — foreground
  service lifecycle and notification actions, runtime permission prompts and
  API 37 `ACCESS_LOCAL_NETWORK`, Keystore encrypt/decrypt, wake/Wi-Fi lock
  hold/release and battery drain, storage fallback, 6 h service timeout, and
  mobile transfer gating in a live engine; physical Android devices; on-device
  API 37 behavior (no API 37 system image installed). Residual earlier NHV
  items (macOS/Linux runtime/installers/Flatpak, MSI, live signed updater
  H5/H6, OS signing, manual screen readers, visual toast, magnet default user
  choice, GPLv3 source offer) remain open. T7.2–T7.4 are not started; the
  Phase 7 gate remains pending.
- Sources: `TASK.md` T7.1; `AGENTS.md` §0/§3/§5/§6/§12/§16;
  `docs/adr/0003-tauri-mobile-spike.md`; `docs/architecture.md`; local Kotlin
  and Rust sources listed above; `justfile`.
- Commit: this commit.
- Next: T7.2 mobile UX (compact layouts, bottom navigation, sheets, predictive
  back, share-sheet and `magnet:` intent handling, edge-to-edge, dynamic color,
  on-screen Android subtitle cues over Media3).

## 2026-12-31 22:06 - T7.2 mobile UX slice (a): edge-to-edge safe areas and adaptive surfaces - In progress
- Last job done: implemented T7.2 slice (a) across the platform plugin,
  `swarm-ipc`, `swarm-app`, `@swarm/ui`, and the app UI. Added the
  `SafeAreaInsets` bridge (`PlatformPlugin.getSafeAreaInsets` reading
  `systemBars() or displayCutout()` in CSS pixels; Rust `SafeAreaInsets`
  clamping to `[0, 200]`; `mobile_safe_area_insets` produce command, 73 total),
  `--swarm-safe-*` tokens combining `env()` with native insets, safe-area
  padding on `AppBar`, navigation bar/rail/drawer, `.shell__main`, `Dialog`,
  `BottomSheet` (plus footer `actions`, `role`, non-dismissible support),
  and `SideSheet`; a coalescing `watchSafeAreaInsets` root-layout watcher; a
  shared reactive `viewport` store replacing the shell's local width;
  `AdaptiveDialog`/`AdaptiveSheet` wrappers (bottom sheet on compact,
  dialog/side sheet otherwise) wired into the shell appearance sheet,
  add/create/label dialogs, torrent details sheet, remove confirmation, and
  About dialog; compact torrent layout (Name/Status/Progress columns, compact
  Pause/Resume/Details buttons, "More actions" overflow `Menu` for Force start,
  Force recheck, Labels, Move up, Move down, Remove) with shared
  enablement/menu helpers in `torrentView.ts`; mock/desktop fallbacks, unit
  tests, compact e2e coverage, and documentation updates.
- Files: `plugins/platform-android/android/src/main/java/dev/swarm/platform/PlatformPlugin.kt`,
  `plugins/platform-android/src/{model.rs,lib.rs}`, `crates/swarm-ipc/src/{mobile.rs,lib.rs}`,
  `apps/app/src-tauri/src/{mobile.rs,ipc.rs}`, `apps/app/src-tauri/tests/ipc_roundtrip.rs`,
  `apps/app/ui/src/app.html`, `apps/app/ui/src/routes/+layout.svelte`,
  `apps/app/ui/src/routes/(app)/+layout.svelte`,
  `apps/app/ui/src/lib/layout/{safeArea.ts,safeArea.test.ts,viewport.svelte.ts,viewport.svelte.test.ts}`,
  `apps/app/ui/src/lib/components/{AdaptiveDialog.svelte,AdaptiveSheet.svelte,adaptive.test.ts}`,
  `apps/app/ui/src/lib/ipc/{index.ts,index.test.ts,mock.ts,mock.test.ts,bindings.ts}`,
  `apps/app/ui/src/lib/features/torrents/{TorrentsScreen.svelte,torrentView.ts,torrentView.test.ts,AddTorrentDialog.svelte,CreateTorrentDialog.svelte,LabelDialog.svelte,TorrentDetailsSheet.svelte}`,
  `apps/app/ui/src/lib/features/settings/AboutSection.svelte`,
  `apps/app/ui/src/lib/i18n/messages.ts`, `apps/app/ui/e2e/shell.spec.ts`,
  `packages/ui/src/lib/styles/base.css`,
  `packages/ui/src/lib/components/{AppBar.svelte,NavigationBar.svelte,NavigationRail.svelte,NavigationDrawer.svelte,BottomSheet.svelte,Dialog.svelte,SideSheet.svelte,overlays.test.ts}`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `CHANGELOG.md`, `TASK.md`.
- Verified: `cargo fmt --all -- --check` exit 0; targeted `cargo clippy -p
  swarm-ipc -p tauri-plugin-platform-android -p swarm-app --all-targets
  --all-features -j 2 -- -D warnings` exit 0; `cargo test -p
  tauri-plugin-platform-android -p swarm-ipc -p swarm-app --all-features -j 2`
  exit 0 (`swarm-app` 62 lib + 18 `ipc_roundtrip`, `swarm-ipc` 52,
  `tauri-plugin-platform-android` 16); Gradle
  `:tauri-plugin-platform-android:compileDebugKotlin --offline --no-daemon`
  BUILD SUCCESSFUL; `just bindings-check` exit 0; `just hygiene` OK; `just
  secrets` OK; `just ui-tokens-check` OK; Prettier check OK; ESLint
  (`apps/app/ui`, `packages/ui`, `--max-warnings=0`) exit 0;
  `pnpm --dir packages/ui run typecheck` 0 errors/warnings; `pnpm --dir
  apps/app/ui run typecheck` 0 errors/warnings; Vitest `packages/ui` 13 files
  / 173 passed and `apps/app/ui` 36 files / 322 passed; production UI build OK
  (32 files, no mock IPC markers); Playwright Chromium `shell.spec.ts` 9
  passed (new compact bottom-sheet/column/overflow-menu test plus axe) and
  `phase3.spec.ts` + `phase4.spec.ts` + `phase5.spec.ts` + `gallery.spec.ts`
  42 passed.
- Not verified: on-device rendering of native window insets and safe-area
  padding (gesture/3-button navigation, landscape cutouts) remains **Needs
  human verification**; no full `tauri android build` APK was rerun for this
  slice (only the Kotlin plugin module compiled via Gradle). T7.2 slices
  (b) predictive back, (c) intents/share/magnet, (d) dynamic color, and
  (e) Media3 on-screen subtitle cues are not started; T7.3-T7.4 are not
  started; the Phase 7 gate remains pending.
- Sources: `TASK.md` T7.2; `AGENTS.md` 0/4/10/12/16; `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/architecture.md`; local Kotlin/Rust/TS/Svelte sources listed above;
  `justfile`.
- Commit: this commit.
- Next: T7.2 slice (b) predictive back (manifest opt-in, overlay-first back
  stack, Android back listener in the UI root layout, tests).

## 2026-12-31 22:18 - T7.2 mobile UX slice (b): predictive back - In progress
- Last job done: implemented T7.2 slice (b) across the Android plugin
  manifest, Tauri capabilities, `@swarm/ui`, and the app UI. Added
  `android:enableOnBackInvokedCallback="true"` to the plugin manifest
  `<application>` (confirmed in the Gradle-merged debug manifest) and an
  Android-only capability `android-back` (`capabilities/android.json`) granting
  only `core:app:allow-exit`; added a shared ordered overlay stack in
  `@swarm/ui` (`dismissTopOverlay`, `dismissibleOverlay`) used by
  `modal()` surfaces (Dialogs, sheets, SearchView) and `Menu`, with one
  keydown capture listener routing Escape and Tab trapping to the topmost
  entry only; added `layout/back.ts` pure routing (overlay, then non-home
  route to torrents, then exit from `/` only) with normalized subscription
  lifecycle and sync/async error reporting; wrapped `onBackButtonPress` and
  `exit(0)` in `ipc/index.ts` (the only `@tauri-apps/api/app` import); and
  wired the listener in the root layout after `getAppPlatform()` reports
  `android` so `/gallery` and shell routes share one controller, cleaning up
  on teardown. Updated ADR-0003, architecture, threat model, changelog, and
  progress docs.
- Files: `plugins/platform-android/android/src/main/AndroidManifest.xml`,
  `apps/app/src-tauri/capabilities/android.json`,
  `apps/app/ui/src/routes/+layout.svelte`,
  `apps/app/ui/src/lib/layout/{back.ts,back.test.ts}`,
  `apps/app/ui/src/lib/ipc/{index.ts,index.test.ts}`,
  `packages/ui/src/lib/internal/attachments.ts`,
  `packages/ui/src/lib/components/{Menu.svelte,overlays.test.ts}`,
  `packages/ui/src/lib/index.ts`, `docs/adr/0003-tauri-mobile-spike.md`,
  `docs/architecture.md`, `docs/security/threat-model.md`, `CHANGELOG.md`.
- Verified: `cargo fmt --all -- --check` exit 0; narrow `cargo check -p
  swarm-app -j 2` exit 0 (validates capability/permission configuration);
  `just bindings-check` exit 0; `just hygiene` OK (431 files); `just secrets`
  OK (570 files); `just ui-tokens-check` OK (3 generated files up to date);
  `pnpm format:check` OK; `pnpm lint` exit 0 (0 warnings); `pnpm --dir
  packages/ui run typecheck` 0 errors/0 warnings; `pnpm --dir apps/app/ui run
  typecheck` 0 errors/0 warnings; Vitest `packages/ui` 13 files / 178 passed
  (5 new overlay-stack tests) and `apps/app/ui` 37 files / 334 passed (11 new
  back-controller tests, 1 new app-plugin IPC test); production UI build OK
  (30 files checked, no mock IPC markers); Playwright Chromium full suite 51
  passed (shell, gallery, phase3-phase5, axe); Gradle
  `:app:processUniversalDebugMainManifest --offline --no-daemon` BUILD
  SUCCESSFUL and the merged manifest contains
  `android:enableOnBackInvokedCallback="true"`. No untracked `.gradle/`
  caches were left under the plugin android directories.
- Not verified: on-device Android 13+ predictive-back gesture handling,
  prediction visuals, `finishAffinity` activity exit, and physical-device
  back behavior remain **Needs human verification** (no emulator/device run
  for this slice; emulator smoke tests are T7.3). No full `tauri android
  build` APK was rerun for this slice. TASK.md T7.2 remains In progress; T7.2
  slices (c) share-sheet and `magnet:` intent handling, (d) dynamic system
  color, and (e) Media3 on-screen subtitle cues are not started; T7.3-T7.4
  are not started; the Phase 7 gate remains pending.
- Sources: `TASK.md` T7.2; `AGENTS.md` 0/4/10/12/16; `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/architecture.md`; `docs/security/threat-model.md`; local Kotlin/Rust/TS/Svelte
  sources listed above; `justfile`.
- Commit: this commit.
- Next: T7.2 slice (c) Android share-sheet and `magnet:` intent handling
  (bounded Kotlin intent queue for cold start and `onNewIntent`, validation
  and limits, typed bridge into the existing `ExternalHub`, manifest intent
  filters, UI external-source startup on Android, tests).

## 2026-12-31 23:10 - T7.2 mobile UX slice (c): share-sheet and magnet intents - In progress
- Last job done: implemented T7.2 slice (c) across the Android plugin, the
  shell, the mobile controller, and the UI. Added bounded native intake
  `SwarmExternalIntents.kt` (8 in-flight/ready entries, 4 MiB stream-read cap,
  16,384 magnet chars, 8 MiB queued payload chars, single daemon executor,
  `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY` skipped, stable rejection tokens only)
  wired from `PlatformPlugin.load()`/`onNewIntent()` and drained through the
  Rust-only `takeExternalIntents` command. The plugin build script now injects
  `VIEW` `magnet` and `SEND` `text/plain` filters into the generated activity
  next to Tauri's `.torrent` file associations. Added `ExternalIntent`/
  `ExternalIntents` models and `Platform::take_external_intents` with strict
  canonical padded Base64 decoding (16 MiB cap, `too_large`/`empty`/
  `invalid_base64`); `ShellDesktop::ingest_external_intents` validates intent
  shape and rules and publishes normalized sources to the existing bounded
  `ExternalHub`. Added the `take_external_intents` platform seam and
  `MobileExternalSink` (implemented by `ShellDesktop`, passed from
  `bootstrap_android`); the mobile actor drains at startup, on every tick, and
  on `Resumed`, logging platform errors through `platform_error_rule` and
  continuing. The UI starts the external-source subscription on Android via
  `supportsExternalSources`. Updated ADR-0003, architecture 20.3, threat model,
  changelog, and progress docs.
- Files: `plugins/platform-android/android/src/main/java/dev/swarm/platform/
  {SwarmExternalIntents.kt,PlatformPlugin.kt}`,
  `plugins/platform-android/{Cargo.toml,build.rs,src/model.rs,src/lib.rs}`,
  `apps/app/src-tauri/src/{desktop.rs,mobile.rs,state.rs}`, `Cargo.lock`,
  `apps/app/ui/src/lib/state/{externalSources.svelte.ts,externalSources.test.ts}`,
  `apps/app/ui/src/routes/(app)/+layout.svelte`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `CHANGELOG.md`.
- Verified: `cargo fmt --all -- --check` exit 0; narrow `cargo clippy -p
  tauri-plugin-platform-android -p swarm-app --all-targets --all-features -j 2
  -- -D warnings` exit 0; `tauri-plugin-platform-android` tests 19 passed (3
  new model tests); `swarm-app` lib tests 67 passed (2 new controller drain
  tests, 3 new shell intent tests) and `ipc_roundtrip` 18 passed; `apps/app/ui`
  Vitest 37 files / 335 passed (1 new test); app UI typecheck 0 errors / 0
  warnings; root `pnpm lint` exit 0; `pnpm format:check` clean; production UI
  build OK (30 files checked, no mock IPC markers); `just bindings-check` OK
  (no exported binding changes); `just hygiene` OK (432 files); `just secrets`
  OK (571 files); `just ui-tokens-check` OK (3 generated files up to date);
  manifest injection verified in the generated manifest; Gradle
  `:tauri-plugin-platform-android:compileDebugKotlin
  :app:processUniversalDebugMainManifest --offline --no-daemon` BUILD
  SUCCESSFUL and the merged universalDebug manifest carries both
  `tauri-file-associations` and `SWARM EXTERNAL INTENTS` filters. No
  untracked `.gradle/` caches under the plugin android directories.
- Not verified: real-device share-sheet and `magnet:` delivery, cold/warm
  activity lifecycle, recents relaunch flag behavior, content-provider stream
  reads, and the on-device Add Torrent flow remain **Needs human
  verification**. No full `tauri android build` APK was rerun for this slice
  (emulator smoke tests are T7.3). TASK.md T7.2 remains In progress; slices
  (d) dynamic system color and (e) Media3 on-screen subtitle cues are not
  started; T7.3-T7.4 are not started; the Phase 7 gate remains pending.
- Sources: `TASK.md` T7.2; `AGENTS.md` 0/4/10/12/16;
  `docs/adr/0003-tauri-mobile-spike.md`; `docs/architecture.md`;
  `docs/security/threat-model.md`; local Kotlin/Rust/TS/Svelte sources listed
  above; `justfile`.
- Commit: this commit.
- Next: T7.2 slice (d) system dynamic color (system palette bridge on API 31+,
  sanitized Rust/TS mapping, UI CSS variable overrides with theme/AMOLED
  fallbacks, tests, docs).

## 2027-01-01 00:18 - T7.2 mobile UX slice (d): system dynamic color - In progress
- Last job done: implemented T7.2 slice (d) across the Android plugin, the
  shell, the mobile controller, and the UI. Added `SwarmDynamicColor.kt`,
  which reads Android 14+ (API 34) `android.R.color.system_*_light`/`*_dark`
  role resources (31 roles on API 34-36), derives the six roles missing from
  that resource set (`inverseSurface`, `inverseOnSurface`, `inversePrimary`,
  `surfaceTint`, `shadow`, `scrim`), logs only `system_color_unavailable` on
  lookup failure, and reports unavailable below API 34 where only raw tone
  palettes exist. `PlatformPlugin.getDynamicColor` is a Rust-only Tauri
  command. Added `DynamicColor`/`DynamicColorScheme` bridge models whose
  `sanitized()` requires `available: true` plus complete `#rrggbb` values for
  all 37 roles in both schemes, normalizes to lowercase, and discards the
  whole palette on any gap; `Platform::dynamic_color` returns the unavailable
  default off Android. Added `DynamicColorDto`/`DynamicColorSchemeDto`,
  `MobilePlatform::dynamic_color`, `MobileCommand::DynamicColor`,
  `MobileController::dynamic_color()`, and the `mobile_dynamic_color` IPC
  command (command 74, 74 registered total); platform errors are logged via
  `platform_error_rule` and fall back to unavailable. Regenerated the
  TypeScript bindings (`just bindings`) and added `getDynamicColor()` plus
  an unavailable mock response. Added `theme/dynamicColor.ts` and
  `dynamicColor.test.ts`: validates every `COLOR_ROLES` role, maps camelCase
  roles to `--md-sys-color-*`, selects light/dark/AMOLED schemes (AMOLED
  forces the eight surface-family roles to `THEME_COLORS.amoled` values),
  applies or removes only owned properties on `document.documentElement`,
  and watches mount/`visibilitychange` with coalesced refreshes, failure
  retention, and late-response suppression. Added `DynamicColorStore` and
  wired `(app)/+layout.svelte` (`onMount` watcher, `$effect` keyed on
  `appearance.current.theme`, teardown cleanup). Updated ADR-0003,
  architecture 20.4, threat model, changelog, and progress docs.
- Files: `plugins/platform-android/android/src/main/java/dev/swarm/platform/
  {SwarmDynamicColor.kt,PlatformPlugin.kt}`,
  `plugins/platform-android/src/{model.rs,lib.rs}`,
  `crates/swarm-ipc/src/{mobile.rs,lib.rs}`,
  `apps/app/src-tauri/src/{mobile.rs,ipc.rs}`,
  `apps/app/src-tauri/tests/ipc_roundtrip.rs`,
  `apps/app/ui/src/lib/theme/{dynamicColor.ts,dynamicColor.test.ts}`,
  `apps/app/ui/src/lib/state/dynamicColor.svelte.ts`,
  `apps/app/ui/src/lib/ipc/{index.ts,index.test.ts,mock.ts,mock.test.ts,bindings.ts}`,
  `apps/app/ui/src/routes/(app)/+layout.svelte`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `CHANGELOG.md`.
- Verified: `cargo fmt --all -- --check` exit 0; narrow `cargo clippy -p
  tauri-plugin-platform-android -p swarm-ipc -p swarm-app --all-targets
  --all-features -j 2 -- -D warnings` exit 0; `tauri-plugin-platform-android`
  tests 22 passed (3 new model tests); `swarm-ipc` tests 53 passed (1 new DTO
  test); `swarm-app` lib tests 68 passed (1 new controller test covering
  sanitization, malformed payload, platform failure fallback, recovery, and
  shutdown) and `ipc_roundtrip` 18 passed (desktop fallback asserts
  `mobile_dynamic_color` returns the unavailable DTO); `apps/app/ui` Vitest
  38 files / 345 passed (10 new `dynamicColor.test.ts` tests plus IPC
  command/mock coverage); root `pnpm typecheck` 0 errors / 0 warnings; root
  `pnpm lint` exit 0; `pnpm format:check` clean; production UI build OK (31
  files checked, no mock IPC markers); `just bindings-check` OK (230 binding
  lines added); `just hygiene` OK (436 files); `just secrets` OK (575 files);
  `just ui-tokens-check` OK (3 generated files up to date); Gradle
  `:tauri-plugin-platform-android:compileDebugKotlin --offline --no-daemon`
  BUILD SUCCESSFUL. No untracked `.gradle/` caches under the plugin android
  directories.
- Not verified: real-device Material You palettes, wallpaper-driven palette
  changes, API 34-36 derived secondary roles, and the Android 12-13 (API
  31-33) seed-palette fallback remain **Needs human verification** (no
  emulator/device run for this slice; emulator smoke tests are T7.3). No full
  `tauri android build` APK was rerun for this slice. TASK.md T7.2 remains In
  progress; slice (e) Media3 on-screen subtitle cues is not started;
  T7.3-T7.4 are not started; the Phase 7 gate remains pending.
- Sources: `TASK.md` T7.2; `AGENTS.md` 0/4/10/12/16;
  `docs/adr/0003-tauri-mobile-spike.md`; `docs/architecture.md`;
  `docs/security/threat-model.md`; local Kotlin/Rust/TS/Svelte sources
  listed above; SDK `android.jar` role resources (API 33-37); `justfile`.
- Commit: this commit.
- Next: T7.2 slice (e) Media3 on-screen subtitle cues (render sanitized,
  bounded plain-text cues over the Android player surface, clear on stop,
  tests, docs).

## 2027-01-01 00:55 - T7.2 mobile UX slice (e): on-screen Media3 subtitle cues - Needs human verification
- Last job done: implemented T7.2 slice (e) in the Android Media3 player
  plugin. `Media3Plugin` now adds a top-aligned `FrameLayout` stage (45% of
  display height) holding a `TextureView` (`setVideoTextureView`) with a
  caption `TextView` layered above it, replacing the previous top-z-ordered
  `SurfaceView` so cues composite over video inside the normal view hierarchy
  above the WebView; the caption view is neither clickable nor focusable. A
  `Player.Listener.onCues(CueGroup)` handler passes `Cue.text` values to the
  new pure `SwarmSubtitleText` sanitizer, which renders plain text only,
  strips ISO control characters and bidi override/isolate marks, normalizes
  tabs and line endings, collapses blank lines, trims lines, and bounds
  output to 8 cues, 4 lines, and 512 characters after inspecting at most
  2,048 input characters per cue. Empty cues hide the overlay; `selectSubtitle`
  (both branches), `load`, and `stop` clear it; `load` removes any previous
  stage, and `stop` releases the player and removes the stage. Added
  `SwarmSubtitleTextTest` (6 JUnit 4.13.2 tests) and `testImplementation`
  `junit:junit:4.13.2` in the plugin's Gradle module. Updated ADR-0003 slice
  (e), ADR-0019 amendment, architecture 20.5 and the Media3 bullet, threat
  model (table row + slice e status), changelog, TASK.md (T7.2 ->
  Needs human verification), and progress docs.
- Files: `plugins/player-android/android/build.gradle.kts`,
  `plugins/player-android/android/src/main/java/dev/swarm/player/
  {Media3Plugin.kt,SwarmSubtitleText.kt}`,
  `plugins/player-android/android/src/test/java/dev/swarm/player/
  SwarmSubtitleTextTest.kt`, `docs/adr/0003-tauri-mobile-spike.md`,
  `docs/adr/0019-android-media3-player-plugin.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `CHANGELOG.md`, `TASK.md`.
- Verified: first online Gradle run
  `:tauri-plugin-player-android:testDebugUnitTest --no-daemon` resolved the
  previously uncached AndroidX unit-test runtime artifacts and compiled the
  plugin and tests cleanly; 5/6 tests passed on that first run and the one
  wrong expectation (a U+2028 separator correctly became a newline) was fixed,
  then `:tauri-plugin-player-android:testDebugUnitTest --offline
  --no-daemon` BUILD SUCCESSFUL with all 6 `SwarmSubtitleTextTest` tests
  passing (XML report: 6 tests, 0 failures, 0 errors) and no Kotlin warnings
  in the plugin compile. `just bindings-check` OK (no Rust/IPC changes);
  `just hygiene` OK (438 files); `just secrets` OK (577 files); Prettier
  formatting applied and docs checks clean; no untracked `.gradle/` caches
  under the plugin android directories.
- Not verified: on-device rendering of overlaid subtitle cues (embedded and
  sidecar tracks, texture compositing above the WebView, cue timing with
  edge-to-edge insets) remains **Needs human verification**; no emulator or
  device run and no full `tauri android build` APK was performed for this
  slice (emulator smoke tests are T7.3). No Rust or UI tests were rerun for
  this slice because no Rust or UI sources changed. T7.3 and T7.4 are not
  started; the Phase 7 gate remains pending.
- Sources: `TASK.md` T7.2; `AGENTS.md` 0/4/10/12/16;
  `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/adr/0019-android-media3-player-plugin.md`; `docs/architecture.md`;
  `docs/security/threat-model.md`; Media3 1.11.2
  `Cue`/`CueGroup`/`Player.Listener`/`Player.setVideoTextureView` inspected
  with `javap`; local Kotlin/Gradle sources listed above; `justfile`.
- Commit: this commit.
- Next: T7.3 mobile hardening (process-death recovery, low-storage handling,
  Doze behavior, emulator smoke tests in CI, APK/AAB size budget) per
  `TASK.md`, then stop before T7.4 release work until the user confirms
  `Swarm / dev.swarm.client / 0.1.0`.

## 2027-01-01 01:32 - T7.3 mobile hardening slice (a): process-death recovery - In progress

- Last job done: started T7.3 with the process-death recovery slice in the
  Android platform plugin. Added `SwarmLaunchState` which consumes a boolean
  sentinel from the activity's `SavedStateRegistry` under
  `dev.swarm.platform.launch` and registers a provider that writes it on the
  next save; `PlatformPlugin.load` passes the result to
  `SwarmExternalIntents.captureCold(intent, restoredFromSavedState)`. The new
  pure `SwarmExternalIntents.shouldCaptureColdIntent` allows capture only for a
  fresh launch not yet captured, so a recreated activity replayed from saved
  state after process death no longer resubmits an old `magnet:` link or shared
  `.torrent`; the replay is still marked consumed for the process. Saved-state
  failures are caught and treated as a fresh launch. Declared
  `androidx.savedstate:savedstate:1.2.1` and test-only
  `junit:junit:4.13.2` in the platform plugin's Gradle module. Updated
  ADR-0003 (T7.3 resolution and slice a), architecture 21.1, threat model
  (T7.3 slice a status), changelog, TASK.md (T7.3 -> In progress), and this
  log.
- Files: `plugins/platform-android/android/build.gradle.kts`,
  `plugins/platform-android/android/src/main/java/dev/swarm/platform/
  {PlatformPlugin.kt,SwarmExternalIntents.kt,SwarmLaunchState.kt}`,
  `plugins/platform-android/android/src/test/java/dev/swarm/platform/
  SwarmExternalIntentsTest.kt`, `docs/adr/0003-tauri-mobile-spike.md`,
  `docs/architecture.md`, `docs/security/threat-model.md`, `CHANGELOG.md`,
  `TASK.md`.
- Verified: `:tauri-plugin-platform-android:testDebugUnitTest --offline
  --no-daemon` BUILD SUCCESSFUL (XML report: 4 tests, 0 failures, 0 errors) and
  `:tauri-plugin-platform-android:compileDebugKotlin` succeeded from the
  offline Gradle cache (only the pre-existing `Bundle.get` deprecation warnings).
  No Rust or UI sources changed. Real process death and task recreation on an
  emulator/device were not run yet (T7.3 slice d emulator smoke tests and final
  on-device verification).
- Not verified: physical-device process-death recreation behavior; slices
  (b)-(e) of T7.3 and T7.4 remain to do; Phase 7 gate remains pending.
- Sources: `TASK.md` T7.3; `AGENTS.md` 0/4/12/16;
  `docs/adr/0003-tauri-mobile-spike.md`; `docs/architecture.md`;
  `docs/security/threat-model.md`; generated `WryActivity.kt`/`TauriActivity.kt`;
  AndroidX `SavedStateRegistry` 1.2.1 API inspected with `javap`.
- Commit: this commit.
- Next: T7.3 slice (b) Doze behavior.

## 2027-01-01 01:40 - T7.3 mobile hardening slice (b): Doze behavior - In progress

- Last job done: implemented Doze handling end to end. The Android platform
  plugin's `getBatteryStatus` now reports `PowerManager.isDeviceIdleMode` as
  `deviceIdle` (`BatteryStatus.device_idle` in the plugin model, default
  false). `MobileConditions.device_idle` (default false, unrestricted false)
  feeds a new always-on `TransferBlocker::DeviceIdle` (`"device_idle"`,
  ordered after `LowStorage`) that pauses active transfers regardless of
  mobile toggles while Doze defers traffic; existing controller refresh and
  `SwarmTransferLocks.sync` release wake/Wi-Fi locks via the non-empty
  waiting reason. Added `MobileBlockerDto::DeviceIdle`,
  `MobileBatteryDto.device_idle`, controller/status mapping, the
  `"device_idle"` notification waiting reason through the new pure
  `SwarmNotifications.waitingTextRes` helper and
  `notification_waiting_device_idle` string ("Waiting for device to wake"),
  settings status labels ("Device idle (Doze)" / "Device idle"), message
  keys, and regenerated TypeScript bindings. Updated ADR-0003 (slice b),
  architecture 21.2, threat model, changelog, and this log.
- Files: `plugins/platform-android/android/src/main/java/dev/swarm/platform/
  {PlatformPlugin.kt,SwarmNotifications.kt}`,
  `plugins/platform-android/android/src/main/res/values/strings.xml`,
  `plugins/platform-android/android/src/test/java/dev/swarm/platform/
  SwarmNotificationsTest.kt`, `plugins/platform-android/src/model.rs`,
  `crates/swarm-core/src/{mobile.rs,core_tests.rs}`,
  `crates/swarm-ipc/src/mobile.rs`, `apps/app/src-tauri/src/mobile.rs`,
  `apps/app/ui/src/lib/features/settings/MobileSection.{svelte,test.ts}`,
  `apps/app/ui/src/lib/i18n/messages.ts`,
  `apps/app/ui/src/lib/ipc/bindings.ts`,
  `apps/app/ui/src/lib/ipc/mock.ts`, `apps/app/ui/src/lib/ipc/mock.test.ts`,
  `apps/app/ui/src/lib/features/settings/settingsStore.test.ts`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `CHANGELOG.md`.
- Verified: `cargo test -p swarm-core --lib -j 2 mobile` 11 passed;
  `cargo test -p tauri-plugin-platform-android --lib -j 2` 22 passed;
  `cargo test -p swarm-ipc --lib -j 2 mobile` 8 passed;
  `cargo test -p swarm-app --lib -j 2 mobile` 23 passed (including new
  `device_idle_blocks_transfers_and_clears_when_device_wakes`);
  `cargo clippy -p swarm-core -p swarm-ipc -p tauri-plugin-platform-android
  -p swarm-app --all-targets -j 2 -- -D warnings` clean;
  `:tauri-plugin-platform-android:testDebugUnitTest --offline --no-daemon`
  BUILD SUCCESSFUL (XML reports: 10 tests across
  `SwarmExternalIntentsTest` 4 and `SwarmNotificationsTest` 6, 0 failures);
  `just bindings` regenerated `bindings.ts`; `svelte-check` 0 errors/0
  warnings; vitest 41 passed across `MobileSection`, `settingsStore`, and
  `ipc/mock` tests. All Cargo commands used `-j 2`/`CARGO_BUILD_JOBS=2`.
- Not verified: real-device Doze transitions; emulator `deviceidle force-idle`
  coverage is planned in slice (d). Slices (c)-(e) and T7.4 still pending;
  Phase 7 gate remains pending.
- Sources: `TASK.md` T7.3; `AGENTS.md` 0/4/12/16; Android `PowerManager`
  API; `docs/adr/0003-tauri-mobile-spike.md`; `docs/architecture.md`;
  `docs/security/threat-model.md`.
- Commit: this commit.
- Next: T7.3 slice (c) low-storage handling.

## 2027-01-01 01:46 - T7.3 mobile hardening slice (c): low-storage handling - In progress

- Last job done: made unknown free storage fail closed. `transfer_blockers`
  now emits `TransferBlocker::LowStorage` when `available_storage_bytes` is
  `None` or below `LOW_STORAGE_THRESHOLD_BYTES`;
  `MobileConditions::unrestricted()` sets `Some(u64::MAX)` so desktop never
  blocks, while the default keeps unknown storage and now engages the gate at
  Android startup before the controller supplies platform facts. A
  `getStorageInfo` failure falls back to `StorageInfo::default()` (unknown)
  and blocks. `MobileStorageDto.low` is now
  `available.is_none_or(|bytes| bytes < threshold)` (doc updated, bindings
  comment regenerated) and the settings screen already renders unknown space
  with the low-storage suffix. Updated core unit tests and the core test
  harness baseline (known ample storage for non-mobile tests), added the
  restart test
  `startup_with_unknown_storage_keeps_restored_active_torrents_paused_until_facts_arrive`,
  added the controller test
  `storage_failure_fails_closed_with_low_storage_until_storage_recovers`,
  and added the UI test `shows unknown storage as an active low-storage
  guard`. Updated ADR-0003 (slice c), architecture 21.3, threat model,
  changelog, and this log.
- Files: `crates/swarm-core/src/{mobile.rs,core_tests.rs}`,
  `crates/swarm-ipc/src/mobile.rs`, `apps/app/src-tauri/src/mobile.rs`,
  `apps/app/ui/src/lib/features/settings/MobileSection.test.ts`,
  `apps/app/ui/src/lib/ipc/bindings.ts`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `CHANGELOG.md`.
- Verified: `cargo test -p swarm-core --lib -j 2` 105 passed (including new
  startup test); `cargo test -p swarm-core --lib -j 2 mobile` 12 passed;
  `cargo test -p swarm-ipc --lib -j 2 mobile` 8 passed;
  `cargo test -p swarm-app --lib -j 2 mobile` 24 passed (including new
  storage-failure test); `cargo clippy -p swarm-core -p swarm-ipc
  -p tauri-plugin-platform-android -p swarm-app --all-targets -j 2 -- -D
  warnings` clean; `just bindings` regenerated `bindings.ts` (doc comment
  update only); `MobileSection` vitest 7 passed; `svelte-check` 0 errors/0
  warnings; ESLint clean. All Cargo commands used `-j 2`/`CARGO_BUILD_JOBS=2`.
- Not verified: real-device low-storage/disk-full behavior; no emulator or
  device run for this slice. Slices (d) and (e) and T7.4 remain pending;
  Phase 7 gate remains pending.
- Sources: `TASK.md` T7.3; `AGENTS.md` 0/4/12/16; `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/architecture.md`; `docs/security/threat-model.md`.
- Commit: this commit.
- Next: T7.3 slice (d) emulator smoke tests in CI.

## 2027-01-01 05:04 - T7.3 mobile hardening slice (d): emulator smoke tests in CI - In progress

- Last job done: added `scripts/android-smoke.mjs` (adb-only, no new
  dependencies) and `just android-smoke` to install the debug APK on a booted
  emulator/device and run cold start, warm and cold `magnet:` intents,
  process-death activity restoration (`HOME`, `run-as dev.swarm.client kill -9`,
  launcher relaunch must restore the same task id in a new pid), and a forced
  deep-Doze cycle (`dumpsys battery unplug`, `cmd deviceidle force-idle deep`,
  `get deep == IDLE`, wait, `unforce`, `dumpsys battery reset`) while checking
  a resumed activity, live process, and crash-free logcat. Wired the `android`
  CI job to install `emulator` and `system-images;android-36;google_apis;x86_64`,
  enable KVM, create a `pixel_5` `swarm-smoke` AVD, boot it headless, run the
  script, and upload logcat plus the emulator log on failure. Rebuilt the
  x86_64 debug APK and ran the smoke test locally headless on
  `Medium_Phone_API_36.1` (Android 16/API 36) through `just android-smoke`:
  all checks passed (79 s) and battery/Doze state was restored. Updated
  ADR-0003 (slice d), architecture 21.4, threat model, changelog, and this log.
- Files: `scripts/android-smoke.mjs`, `justfile`, `.github/workflows/ci.yml`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`, `CHANGELOG.md`.
- Verified: `node scripts/android-smoke.mjs --help`; ESLint clean on the new
  script; Prettier check clean on CI, script, and docs; workflow YAML parsed
  (15 android steps); `just --dry-run android-smoke`; `just android x86_64`
  rebuilt the debug APK (exit 0) with `-j 2`/`CARGO_BUILD_JOBS=2`;
  `just android-smoke` passed install, cold start, warm and cold magnet
  intents, process-death restore (same task t37, new pid 4391), and Doze
  force/release.
- Not verified: GitHub Actions execution of the new emulator steps (KVM,
  system image download, headless boot) and physical-device behavior remain
  pending; slice (e) and T7.4 remain; Phase 7 gate pending.
- Sources: `TASK.md` T7.3; `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/architecture.md`; `docs/security/threat-model.md`; local AVD run.
- Commit: this commit.
- Next: T7.3 slice (e) APK/AAB size budget.

## 2027-01-01 05:22 - T7.3 mobile hardening slice (e): APK/AAB size budget - Needs human verification

- Last job done: measured the unsigned x86_64 release artifacts and added a
  CI-enforced size budget. `pnpm --dir apps/app exec tauri android build
  --target x86_64 --apk --aab` (release profile: thin LTO, codegen-units 1,
  strip symbols; `CARGO_BUILD_JOBS=2`) produced
  `app-universal-release-unsigned.apk` at 26,711,302 bytes (25.47 MiB) and
  `app-universal-release.aab` at 13,795,397 bytes (13.16 MiB), both single-ABI
  x86_64 and unsigned. Added `scripts/android-size-budget.mjs` recording these
  baselines and enforcing baseline + 10% (APK <= 29,382,433 bytes / 28.02 MiB,
  AAB <= 15,174,937 bytes / 14.47 MiB), a `just android-size` recipe running
  the script with `--build`, an `android-size` CI job that builds the unsigned
  release artifacts and runs the check (existing pinned actions only, no keys,
  no uploads), an AGENTS.md section 9 budget row, and updated ADR-0003 (slice
  e), architecture 21.5 (plus status summary), threat model, changelog, and
  TASK.md (T7.3 -> Needs human verification).
- Files: `scripts/android-size-budget.mjs`, `justfile`,
  `.github/workflows/ci.yml`, `AGENTS.md`, `TASK.md`, `CHANGELOG.md`,
  `docs/adr/0003-tauri-mobile-spike.md`, `docs/architecture.md`,
  `docs/security/threat-model.md`.
- Verified: release build exit 0; `node scripts/android-size-budget.mjs`
  reported both artifacts within budget and exited 0; a 30.00 MiB dummy APK
  and a missing AAB path both exited 1 with clear messages; `--help`;
  ESLint/Prettier clean on the script and workflow; workflow YAML parsed
  (`android-size` job 10 steps, actions all pinned); `just --dry-run
  android-size`. All Cargo/Tauri builds used `-j 2`/`CARGO_BUILD_JOBS=2`.
- Not verified: green GitHub Actions run of the `android` smoke and
  `android-size` jobs; physical-device low-storage, Doze, permission, and
  Media3 behavior; signed AAB/APK and full multi-ABI release sizes (T7.4,
  blocked on H5 distribution and H6 signing decisions). Phase 7 gate remains
  pending T7.4 and owner confirmation.
- Sources: `TASK.md` T7.3; `AGENTS.md` 9/16; `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/architecture.md`; `docs/security/threat-model.md`; local release
  build measurement.
- Commit: this commit.
- Next: run remaining feasible Phase 7 gate checks and clean build caches;
  ask the owner to confirm `Swarm / dev.swarm.client / 0.1.0` and H5/H6 before
  any T7.4 release work.

## 2027-01-01 05:29 - Phase 7 T7.3 gate checks and build-cache cleanup (T7.3 Needs human verification)

- Last job done: ran the feasible T7.3 gate checks on the committed branch
  (`4e8873c`) and cleaned build caches/artifacts. `cargo fmt --check` clean;
  `cargo test -p swarm-core --lib -j 2` (105 passed), `swarm-ipc` (53),
  `tauri-plugin-platform-android` (22), and `swarm-app` (70) all passed;
  `cargo clippy -p swarm-core -p swarm-ipc -p tauri-plugin-platform-android -p
  swarm-app --all-targets -j 2 -- -D warnings` clean; `just bindings-check`,
  `just hygiene`, `just secrets`, `just licenses-check`, `just sbom-check`,
  `cargo deny check`, and `cargo audit` (exit 0, 5 allowed warnings) passed;
  `just ui-format-check`, `ui-tokens-check`, `ui-lint`, `ui-typecheck`, and
  `ui-test` (346 tests) passed; Gradle
  `:tauri-plugin-platform-android:testDebugUnitTest --offline --no-daemon`
  reported BUILD SUCCESSFUL (up-to-date).
- Cleanup: removed `target/` (61.91 GiB: debug 51.44, release 2.84,
  x86_64-linux-android 7.63), `gen/android` app/build and other Gradle, UI,
  and SBOM build directories (64.05 GiB total removed; volume free space rose
  from 77.50 GiB to 133.14 GiB, +55.64 GiB); stopped leftover Gradle/Kotlin
  daemons and the adb server; preserved `%LOCALAPPDATA%\dev.swarm.client\EBWebView`.
- Not verified / blocked: physical-device low-storage, Doze, process-death,
  permission, and Media3 behavior; green GitHub Actions runs for the new
  `android` smoke steps and `android-size` job; full multi-ABI signed AAB/APK
  sizes and T7.4 release work pending H5/H6 decisions and owner confirmation of
  `Swarm / dev.swarm.client / 0.1.0`. T7.3 is **Needs human verification**;
  T7.4 remains Not started; Phase 7 gate is pending.
- Sources: `TASK.md` T7.3; `AGENTS.md` 9/12/16; `docs/adr/0003-tauri-mobile-spike.md`;
  `docs/architecture.md` 21; `docs/security/threat-model.md`.
- Commit: this commit.
- Next: await owner confirmation of the app identity and H5/H6 decisions
  before any T7.4 work.

## 2027-01-01 10:34 - T7.4 marked Blocked by user - Blocked by user

- Last job done: recorded the owner decision that the application name is
  unconfirmed and T7.4 release work is blocked by the user with reason
  "User need UI refinement after completion of project"; keep version 0.1.0
  and application ID `dev.swarm.client`, do not release or create tags. Updated
  the TASK.md status board (T7.4 -> Blocked), the T7.4 task text and blocker
  note, and the architecture status summary.
- Files: `TASK.md`, `docs/architecture.md`, `PROGRESS.md`.
- Verified: documentation-only change; no code, tests, builds, releases, or
  tags were created.
- Not verified: not applicable. Phase 7 gate remains pending; T7.1-T7.3 remain
  Needs human verification.
- Sources: owner answer in this session; `TASK.md` 0.3/9; architecture status.
- Commit: this commit.
- Next: wait for the owner; no further Phase 7 or T7.4 work until the user
  lifts the block.

## 2027-01-01 10:58 - Phase 7 CI stabilization: CLI mobile gate and emulator smoke race

- Last job done: triaged PR #8 CI run `53092773401` on `5fd798a`. All three
  `check` jobs failed only `swarm-cli` scenario: after T7.3 slice (c) made the
  core fail closed on unknown storage, the CLI never set known mobile
  conditions, so the scenario torrent stayed paused and hit its 60 s timeout.
  The `android` job built the APK but failed the smoke process-death step:
  `kill -9` removed the pid while ActivityManager was still cleaning up the old
  activity, and the immediate launcher intent started a process that was left
  frozen with no resumed activity. The `android-size` job and the other jobs
  passed.
- Fix: `crates/swarm-cli/src/main.rs` now calls
  `set_transfer_conditions(MobileConditions::unrestricted())` after
  `Core::start` in both `open_core` and `scenario_with_seeder` (desktop CLI
  harness has no mobile restrictions). `scripts/android-smoke.mjs` now waits
  for the `dev.swarm.client` `ProcessRecord` to disappear from `dumpsys
  activity processes` after `pidof` is empty (shared by force-stop and the
  process-death `kill -9`) before launching again. Updated architecture 21.4
  and changelog.
- Files: `crates/swarm-cli/src/main.rs`, `scripts/android-smoke.mjs`,
  `docs/architecture.md`, `CHANGELOG.md`, `PROGRESS.md`.
- Verified: `cargo fmt --all -- --check`; `cargo test -p swarm-cli --test
  scenario -j 2` (3 passed, including the local scenario completion);
  `node --check`, `node scripts/android-smoke.mjs --help`, Prettier and ESLint
  on the smoke script.
- Not verified: GitHub Actions re-run on the pushed commit (CI pending at
  commit time); local Android rebuild/smoke re-run.
- Sources: CI run `53092773401` logs and `android-smoke-diagnostics` artifact;
  `crates/swarm-cli/src/main.rs`; `scripts/android-smoke.mjs`.
- Commit: this commit.
- Next: push to `phase/7-android`, wait for all PR #8 CI jobs to pass, then
  record the Phase 7 gate decision.

## 2027-01-01 11:40 - Phase 7 CI stabilization follow-up: core E2E gate and smoke saved-state race

- Last job done: triaged PR #8 CI run `53094838121` on `48210cb`. The three
  `check` jobs now reached `swarm-core` `phase3_e2e` and timed out waiting for
  download completion because the test never set mobile conditions, so the
  fail-closed unknown-storage default held the torrent paused. The `android`
  job passed the earlier cleanup wait but failed process-death recovery with
  `expected restored task t10, found task t11`; logcat showed ActivityManager
  force-removed the activity record as `app died, no saved state` because the
  process was killed while the HOME transition was still stopping it. The
  `android-size`, `package` (all three), `fuzz`, `gallery`, and `msrv` jobs
  passed.
- Fix: `crates/swarm-core/tests/phase3_e2e.rs` sets
  `MobileConditions::unrestricted()` after the initial and restarted
  `Core::start` (the test models a non-mobile loopback core).
  `scripts/android-smoke.mjs` now parses the `MainActivity` `ActivityRecord`
  from `dumpsys activity activities` and, after HOME, waits for
  `haveState=true`, a non-null `icicle` bundle and `state=STOPPED` before
  `kill -9`, so the task survives process death; `waitForStopped` still waits
  for the `ProcessRecord` removal before relaunching. Updated architecture
  21.3/21.4 and changelog.
- Files: `crates/swarm-core/tests/phase3_e2e.rs`, `scripts/android-smoke.mjs`,
  `docs/architecture.md`, `CHANGELOG.md`, `PROGRESS.md`.
- Verified: `cargo fmt --all -- --check`; `cargo test -p swarm-core --test
  phase3_e2e -j 2` (1 passed, 4.32 s); Prettier, ESLint, and `node --check` on
  the smoke script. Rebuilt the debug APK locally (`just android x86_64`,
  `CARGO_BUILD_JOBS=2`) and ran `node scripts/android-smoke.mjs` twice on the
  `Medium_Phone_API_36.1` headless AVD: both runs passed cold start, warm and
  cold magnet intents, process-death restoration of the same task in a new
  pid, and the Doze cycle. Stopped the emulator and adb server after the runs.
- Not verified: GitHub Actions re-run on the pushed follow-up commit (pending
  at commit time); no full `just check` run locally. The rebuilt Android debug
  APK and `target/` remain to be cleaned in the final gate cleanup.
- Sources: CI run `53094838121` logs and `android-smoke-diagnostics` artifact;
  local headless emulator runs; `crates/swarm-core/tests/phase3_e2e.rs`;
  `scripts/android-smoke.mjs`.
- Commit: this commit.
- Next: push to `phase/7-android`, wait for all PR #8 CI jobs to pass, then
  record the Phase 7 gate decision.

## 2027-01-01 11:56 - Phase 7 CI stabilization: zbus advisory and reduced-motion transition flake

- Last job done: triaged CI run `53097870092` (pull_request) / `53097866431`
  (push) on `e3329c0`. `android` (smoke), `android-size`, `package` (all
  three), `fuzz`, and `msrv` passed. All three `check` jobs failed only
  `cargo deny check` advisories on new RUSTSEC-2026-0752 (zbus deadlock in
  D-Bus services, issued 2027-01-01; patched in 5.19.3 and 6.12.0). `gallery`
  passed on pull_request (with one unrelated phase 5 retry) but failed on push:
  both attempts of `keeps search and settings within the viewport at 200% text
  scale` received `16px` instead of `32px`.
- Root cause (gallery): the global `@media (prefers-reduced-motion: reduce)`
  rule in `packages/ui/src/lib/styles/base.css` set
  `transition-duration: 0.01ms !important` on `*`. Because
  `transition-property` initially defaults to `all`, that started real 0.01ms
  transitions on every property of every element, including inherited
  `font-size`; the test read `getComputedStyle(document.body).fontSize` after
  setting inline typescale custom properties on `<html>`, before the next
  frame, and got the pre-transition 16px. Reproduced locally with a cold Vite
  cache: 20 of 30 parallel page runs returned 16px; the trace showed the inline
  variables were 32px on `<html>` and `document.getAnimations()` listed a
  running `font-size` transition on `BODY`. Fixed by disabling transitions in
  the reduced-motion rule with `transition: none !important` (animations still
  collapse to 0.01ms).
- Fix (deps): `cargo update -p zbus@5.19.2 --precise 5.19.3` and
  `cargo update -p zbus@6.11.0 --precise 6.12.0`, which also updated
  `zbus_macros` to 5.19.3/6.12.0 and `zbus_utils` to 6.3.0; `cargo update` also
  re-resolved `cssparser-macros` from `syn 3.0.10` to `syn 2.0.119`.
- Files: `Cargo.lock`, `packages/ui/src/lib/styles/base.css`,
  `docs/architecture.md`, `CHANGELOG.md`, `PROGRESS.md`.
- Verified: `cargo deny check` (`advisories ok, bans ok, licenses ok, sources
  ok`); `cargo audit` exit 0 with 5 allowed warnings; after the CSS fix 50
  fresh-cache Playwright page runs (10x3 and 4x5) returned 32px with 0 failures
  (20/30 failed before); full Chromium Playwright project 51/51 passed with
  `CI=1` against a fresh Vite cache. The local `performance` project failed the
  scroll FPS threshold on this Windows host (average 17.5-17.9ms and p95 33.3ms
  vs 17.5/21ms limits) on both attempts; it does not depend on this change and
  was green in CI. No full `just check` locally.
- Not verified: GitHub Actions rerun on the pushed follow-up commit; Android
  emulator smoke was unchanged this round and passed in run `53097870092`.
  Local `target/`, `.vite`, and Playwright `test-results` caches remain for
  final gate cleanup.
- Sources: CI runs `53097870092`/`53097866431` logs and
  `gallery-playwright-results` artifact; RUSTSEC-2026-0752 /
  GHSA-jpqc-cvpm-8cx4; local Playwright stress repro.
- Commit: this commit.
- Next: push to `phase/7-android`, wait for all PR #8 CI jobs to pass, then
  record the Phase 7 gate decision.

## 2027-01-01 12:09 - Phase 7 CI stabilization: regenerate third-party notices

- Last job done: triaged CI run `53100563820` / `53100557603` on `87eb418`.
  `android` (smoke), `android-size`, `fuzz`, `gallery` (including the 200%
  text-scale test that previously flaked), and `msrv` passed. All three
  `check` jobs and all three `package` jobs failed only at `licenses-check`:
  `docs/licenses/THIRD-PARTY-NOTICES.txt` was stale because the zbus lock
  update changed `zbus` 5.19.2/6.11.0, `zbus_macros`, and `zbus_utils` to
  5.19.3/6.12.0/6.3.0.
- Fix: ran `just licenses` to regenerate `docs/licenses/THIRD-PARTY-NOTICES.txt`
  (five version lines changed in the zbus MIT block).
- Files: `docs/licenses/THIRD-PARTY-NOTICES.txt`, `CHANGELOG.md`,
  `PROGRESS.md`.
- Verified: `just licenses-check` OK (6 JavaScript production packages, report
  577424 bytes); `just sbom-check` deterministic (744529 bytes).
- Not verified: GitHub Actions rerun on the pushed follow-up commit.
- Sources: CI run `53100563820` logs (`check`, `package` jobs).
- Commit: this commit.
- Next: push to `phase/7-android`, wait for all PR #8 CI jobs to pass, then
  record the Phase 7 gate decision.

## 2027-01-01 12:30 - Phase 7 gate approval and T7.5 UI refinement dependency - Needs human verification

- Last job done: recorded Phase 7 approval with T7.4 excluded after CI runs
  `53101916900` (pull_request) and `53101909796` (push) both completed
  `success` on all 11 jobs at commit
  `63c1bb664a67f41834d3176166b06c474d709e53` (`check` x3, `package` x3,
  `android` smoke, `android-size`, `gallery`, `fuzz`, `msrv`); PR #8 is
  mergeable (`mergeable_state: clean`) on that head. Added T7.5 UI refinement
  to `TASK.md`, marked Blocked by user ("User need UI refinement after
  completion of project"; scope not yet defined), with T7.4, T9.2, and T9.4
  depending on it and Blocked. Listed T7.1-T7.3 physical-device checks as
  v0.1 blockers. Kept version 0.1.0, application ID `dev.swarm.client`, and
  made no release, tag, signing-key, or app-name change.
- Files: `TASK.md`, `docs/architecture.md`, `PROGRESS.md`.
- Verified: GitHub API run/job results for runs `53101916900` and
  `53101909796` (all 11 jobs `success` on both); PR #8 API check
  (`mergeable_state: clean`, head `63c1bb6`). No code changed in this commit.
- Not verified: physical Android device behavior for T7.1-T7.3 (remains
  **Needs human verification** and a v0.1 blocker); T7.4 release work and
  T7.5 UI refinement scope (Blocked); T9.2/T9.4 (Blocked). CI on this
  documentation-only commit is pending at commit time.
- Sources: GitHub Actions runs `53101916900` / `53101909796`; PR #8 metadata;
  `TASK.md`; `docs/architecture.md` section 21.6.
- Commit: this commit.
- Next: push to `phase/7-android`, wait for CI green on the final head, merge
  PR #8 through GitHub, then create a new branch from updated `main` and work
  only on T9.1 and T9.3.

## 2027-01-01 13:35 - Phase 9 T9.1 security review - Needs human verification

- Last job done: implemented T9.1 on `phase/9-hardening` (ADR-0025). Tightened
  `apps/app/src-tauri/capabilities/default.json` to `permissions: []` and
  restricted `android.json` (`android-back`, `platforms: ["android"]`) to
  exactly `core:app:allow-exit`, `core:app:allow-register-listener`, and
  `core:app:allow-remove-listener`; added `form-action 'none'`, `frame-src
  'none'`, and `worker-src 'none'` to the CSP in `tauri.conf.json`
  (`style-src-attr 'unsafe-inline'`, `media-src http://127.0.0.1:*`, and
  `connect-src ipc: http://ipc.localhost` retained after auditing UI forms,
  styles, and absence of web workers). Extracted pure parser helpers in
  `swarm-search` (`parse_search_body`, `validate_release`, `validate_item`,
  `validate_doc`, `archive_torrent_url`, `decode_page`, `collect_page`) and
  exposed `fuzzing` features (`swarm-search`, `swarm-stream`) with fixed
  synthetic-origin wrappers and release/Range invariants. Added eight fuzz
  targets (`magnet_parse`, `torrent_bencode`, `path_sanitize`,
  `prowlarr_response`, `torznab_response`, `torrents_csv_response`,
  `internet_archive_response`, `http_range`) alongside existing
  `subtitle_convert`, extensionless seeds under `fuzz/corpus/`, mirror of
  root vendored librqbit patches in `fuzz/Cargo.toml`, and regenerated
  `fuzz/Cargo.lock`. Added `.github/workflows/nightly-fuzz.yml` (daily cron +
  dispatch, `contents: read`, pinned SHAs, `fail-fast: false`, 9-target matrix,
  `-max_total_time=3600 -rss_limit_mb=2048 -timeout=10`, artifact upload on
  failure; existing 60 s PR `subtitle_convert` smoke unchanged). Added
  `xtask policy` (`policy.rs` + 18 integration tests), `just policy`,
  `just pnpm-audit`, `just fuzz <target>`, and wired `policy` and `pnpm-audit`
  into `just check`. Added per-provider malformed/oversized-response/field
  negative tests and fuzz-wrapper unit tests. Updated
  `docs/security/threat-model.md` (replaced stale `core:default` claims and
  added Phase 9 status), added ADR-0025, and updated `docs/architecture.md`
  and `CHANGELOG.md`.
- Files: `apps/app/src-tauri/capabilities/{default,android}.json`,
  `apps/app/src-tauri/tauri.conf.json`,
  `crates/swarm-search/{Cargo.toml,src/{lib,fuzzing,prowlarr,torznab,torrents_csv,internet_archive}.rs}`,
  `crates/swarm-stream/{Cargo.toml,src/{lib,fuzzing,server}.rs}`,
  `fuzz/{Cargo.toml,Cargo.lock,fuzz_targets/*.rs,corpus/}`,
  `.github/workflows/nightly-fuzz.yml`, `justfile`,
  `xtask/{Cargo.toml,src/{lib,main,policy}.rs,tests/policy.rs}`, `Cargo.lock`,
  `docs/security/threat-model.md`, `docs/adr/0025-phase-9-security-hardening.md`,
  `docs/architecture.md`, `CHANGELOG.md`, `TASK.md`, `PROGRESS.md`.
- Verified: `cargo test -p xtask -j 2` (9 unit + 18 policy + 7 secrets pass);
  `cargo test -p swarm-search --features fuzzing -p swarm-stream --features
  fuzzing -j 2` (42 + 21 tests pass; `swarm-domain` 6 pass);
  `cargo clippy -p swarm-search -p swarm-stream -p swarm-domain -p xtask
  --all-targets --all-features -j 2 -- -D warnings`; `cargo check -p
  swarm-search -p swarm-stream --all-targets -j 2`; `cargo check
  --manifest-path fuzz/Cargo.toml --all-targets -j 2` (all nine targets
  compile on stable 1.99.0; root `Cargo.lock` untouched by fuzz work);
  `cargo check -p swarm-app --lib -j 2` (Tauri build script accepts tightened
  capabilities); `cargo fmt --all -- --check`; `cargo run -p xtask -j 2 --
  policy` (47 checks OK); `hygiene` (456 files) and `secrets` (603 files) OK;
  `cargo deny check` (advisories/bans/licenses/sources ok); `cargo audit`
  (no vulnerabilities; 5 allowed warnings: chrono, zbus_names, zvariant,
  zvariant_derive unmaintained, field-offset yanked); `pnpm audit
  --audit-level high` (no known vulnerabilities); `scripts/generate-licenses.mjs
  --check`; `scripts/generate-sbom.mjs --check`.
- Not verified: actually executing any `cargo-fuzz` target for 1 h (nightly
  Rust + `cargo-fuzz` not installed locally; first `nightly-fuzz.yml` run
  requires GitHub Actions) and CI on the T9.1 commit � **Needs human
  verification**. T9.2/T9.4 remain Blocked by T7.5; Phase 9 gate Pending.
- Sources: Tauri 2.13.1 `src/ipc/authority.rs`, `src/webview/mod.rs`, generated
  schemas, `@tauri-apps/api` 2.13.0 `app.js`/`core.js`; UI grep for
  `@tauri-apps` imports, `<form>`, and workers; ADR-0025 evidence list.
- Commit: this commit.
- Next: implement T9.3 soak/chaos harness (ADR-0026) and document full-run
  command/pass criteria.

## 2027-01-01 14:15 - Phase 9 T9.3 soak and chaos harness - Needs human verification

- Last job done: implemented T9.3 on `phase/9-hardening` (ADR-0026). Added
  `swarm-cli soak` (defaults 259,200 s / 120 torrents; `--duration` 10-604,800,
  `--torrents` 1-500, optional empty `--workspace` preserved for inspection)
  and internal `swarm-cli soak-worker`. The supervisor generates N deterministic
  two-file torrents (`data.bin` 96 KiB, `nested/extra.bin` 32 KiB, 8 KiB
  pieces), writes `manifest.txt`/`torrents/<hex>.torrent`, runs a loopback
  `TestServer` tracker plus one `TestSeeder::start_many` session with upload
  capped at `clamp(total_bytes*3/duration, 64 KiB/s, 4 MiB/s)`, spawns the
  worker child, kills it via `Child::kill` (SIGKILL on Unix,
  `TerminateProcess` on Windows), flaps the swarm by stopping the seeder and
  clearing tracker peers before restoring a fresh seeder, writes `drain`, then
  requires exit success, `phase=done`, `managed=complete=N`, SHA-256 equality
  for every downloaded file, expected kill/flap counts, and every worker counter
  >= 1 before printing `soak: stats ...` and `soak: PASS`. The worker drives the
  real loopback-only `LibrqbitEngine`, `SqliteStore`, and `Core`; injects
  `StorageFull` piece-write faults through the new test-only `WriteFault` and
  faulting storage factory; rotates `Core` clock offsets (`+37 min`, `-11 h`,
  `+26 h`, `-45 min`, `-2 days`, `+5 min`, `0`); alternates pause/resume and
  completed-torrent remove/re-add churn; and drains by clearing faults,
  resetting the clock, and resuming paused/failed torrents. Added test-only
  `EngineConfig::force_tracker_interval` (librqbit `AddTorrentOptions`) and
  `TestSeeder::start_many`. Fixed two recovery defects found by the harness:
  engine pause is now a no-op for backend `Error` torrents so the core can
  release their slot, and `Core::resume`/`force_start`/`resume_all`
  re-initialize engine-failed torrents before queue reconciliation. Added
  `just soak` (short 15 s / 4 torrent default; `just soak 259200 120` for the
  full run), unit tests (plan scaling, clock shifts, manifest/status
  round-trip/rejection), engine `soak_faults` tests, and a 15 s / 4 torrent
  integration test asserting exact `kills=1`/`flaps=3`, all counters > 0,
  verified 4 torrents / 8 files, and `soak: PASS`. Documented the full 72 h
  command, pass criteria, and simulation boundaries in
  `docs/runbooks/soak.md`; updated ADR-0026, architecture section 23, and
  CHANGELOG.
- Files: `crates/swarm-cli/src/{soak.rs,main.rs}`,
  `crates/swarm-cli/tests/{soak.rs,scenario.rs}`,
  `crates/swarm-engine/src/{testing.rs,config.rs,engine.rs}`,
  `crates/swarm-engine/tests/soak_faults.rs`,
  `crates/swarm-engine/Cargo.toml`,
  `crates/swarm-core/src/{core.rs,core_tests.rs}`, `Cargo.lock`, `justfile`,
  `TASK.md`, `CHANGELOG.md`, `PROGRESS.md`,
  `docs/adr/0026-soak-chaos-harness.md`, `docs/runbooks/soak.md`,
  `docs/architecture.md`.
- Verified: `cargo test -p swarm-cli -j 2` (10 unit + 3 scenario + 1 short-soak
  integration test pass; soak test 18.67 s); manual
  `cargo run -p swarm-cli -j 2 -- soak --duration 15 --torrents 4 --workspace
  <empty>` printed `soak: verified torrents=4 files=8 mismatches=0`,
  `soak: stats kills=1 restarts=1 flaps=3 disk_faults=2 disk_failures=6
  disk_recoveries=4 clock_jumps=5 pauses=7 resumes=6 churn_cycles=3`, and
  `soak: PASS`; `cargo test -p swarm-core --lib -j 2` (105 pass);
  `cargo test -p swarm-engine --all-features -j 2` (70 pass across 10 suites,
  including `soak_faults` 2/2); `cargo clippy -p swarm-cli --all-targets
  --all-features -j 2 -- -D warnings`; same for `swarm-core`; `swarm-engine`
  with all targets/all features and with default features; `cargo check -p
  swarm-app --lib -j 2`; `cargo fmt --all -- --check`; `pnpm exec prettier
  --check .`; `cargo test -p xtask -j 2`; `cargo run -p xtask -j 2 -- policy`
  (47 checks OK); `hygiene` (459 files) and `secrets` (608 files) OK; `just
  --dry-run soak` and `just --dry-run soak 259200 120` expand to the expected
  commands; `cargo deny check` (advisories/bans/licenses/sources ok); `node
  scripts/generate-licenses.mjs --check` OK; `node
  scripts/generate-sbom.mjs --check` deterministic (744565 bytes).
- Not verified: the full 72-hour / 120-torrent soak (expected 35 kills and 35
  flaps; run `cargo run --release -p swarm-cli -j 2 -- soak --duration 259200
  --torrents 120 --workspace <empty absolute dir>` or `just soak 259200 120`,
  pass criteria in `docs/runbooks/soak.md`) was not executed and remains
  **Needs human verification**; CI on the T9.3 commit is pending; T9.1 nightly
  1 h/target fuzz runs remain **Needs human verification**; physical Android
  device checks for T7.1-T7.3 remain **Needs human verification** and v0.1
  blockers; T7.4/T7.5 are Blocked by user and T9.2/T9.4 remain Blocked on T7.5;
  Phase 9 gate remains Pending. Disk-full, network flap, clock changes, and
  process kill are boundary-level simulations as documented in ADR-0026.
- Sources: T9.3 requirements in `TASK.md`; ADR-0026; `docs/runbooks/soak.md`;
  `crates/swarm-cli/src/soak.rs`; vendored `librqbit` session/torrent-state and
  tracker-comms sources for pause/unpause, `force_tracker_interval`, and
  tracker backoff behavior; local test and short-soak command output.
- Commit: this commit.
- Next: human-run the full 72 h / 120 torrent soak and push for CI checks;
  record the results, then evaluate the Phase 9 gate. Do not start T7.4, T7.5,
  T9.2, or T9.4 while Blocked.

## 2027-01-01 15:55 - Phase 9 CI stabilization: magnet_parse fuzz assertion and Android smoke transport retry

- Last job done: after PR #9 merged as `a6eca92`, post-merge CI run
  `53117912722` failed `android (x86_64 debug APK)` and
  `check (windows-latest)`, and nightly fuzz run `53117924206` failed only
  `magnet_parse`. The Android smoke test failed at the process-death relaunch
  with a transient `adb: device offline`; the uploaded logcat/emulator artifact
  shows adbd reconnecting (`host-17` connection ended, `host-18` connected) and
  the emulator never crashed or shut down until cleanup. The Windows job ended
  with a GitHub-hosted runner communication failure (`The hosted runner lost
  communication with the server`) and no job log, after passing the same tree
  in the PR run; no repository trace was produced. The nightly fuzz failure
  happened as soon as the seed corpus ran: `magnet_parse` asserted
  `canonical.starts_with("magnet:?xt=urn:btih:")`, but
  `MagnetLink::to_uri()` intentionally percent-encodes the `xt` colons
  (`magnet:?xt=urn%3Abtih%3A...`, as asserted by the existing
  `swarm-domain` test); the other eight fuzz targets completed their 3,600 s
  runs successfully.
- Changes: corrected the `magnet_parse` canonical-prefix assertion to
  `magnet:?xt=urn%3Abtih%3A`, and added bounded transport-level retry plus a
  `get-state`/`sys.boot_completed` reconnect wait to `scripts/android-smoke.mjs`
  so transient adb offline/not-found/closed errors and silent exit 255 logcat
  aborts retry the idempotent smoke step while real command failures stay
  unchanged.
- Files: `fuzz/fuzz_targets/magnet_parse.rs`, `scripts/android-smoke.mjs`,
  `PROGRESS.md`.
- Verified locally: `node --check scripts/android-smoke.mjs`,
  `pnpm exec prettier --check scripts/android-smoke.mjs`,
  `pnpm exec eslint scripts/android-smoke.mjs --max-warnings=0`, and
  `cargo check --manifest-path fuzz/Cargo.toml --all-targets --locked -j 2`.
- Not verified yet: PR CI for this fix branch, the post-merge Windows runner
  check, and a fresh nightly one-hour-per-target fuzz run on the fixed main.
  T9.1 and T9.3 remain **Needs human verification**; Phase 9 gate remains
  Pending.
- Sources: GitHub Actions jobs/artifacts for CI run `53117912722` (job
  `164486314697` log, diagnostics artifact `18393720818`) and nightly fuzz run
  `53117924206` (job `164486354303` log, artifact `18392689086`);
  `crates/swarm-domain/src/magnet.rs` canonical URI test; `scripts/android-smoke.mjs`.
- Commit: this commit.
- Next: push `fix/phase-9-ci`, open a PR, get all CI jobs green, merge, then
  rerun the nightly fuzz workflow and record the results.

## 2027-01-01 16:53 - Android smoke: retry partial-output exit 255 adb transport aborts

- Last job done: PR #10 passed all 11 CI jobs on `d9c19e7` and was
  squash-merged to `main` as `6d010ee`; nightly fuzz run `53129144210` was
  dispatched on `main`. The post-merge CI run `53129130512` then passed 10/11
  jobs, including `check (windows-latest)` and all package/gallery/msrv/fuzz
  jobs, but `android (x86_64 debug APK)` failed again. This time the smoke
  test got through cold start, warm/cold magnet intents, process-death
  recovery, and into the Doze cycle; `settleAndCheck` after Doze hit a
  transient `adb: device offline`, the new transport retry recovered after
  one attempt, and the immediately following `adb logcat -d -v brief` call
  exited 255 with only the `--------- beginning of main` header. The uploaded
  logcat/emulator artifact confirms another adbd host connection reset
  (`host-17` terminated, `host-18` connected) with the emulator healthy.
- Changes: treat any adb exit code 255 (empty or partial output) as a
  transport failure eligible for the bounded recreate/reconnect retry, keep
  remote shell failures untouched, broaden host-error patterns, and log the
  exit code plus single-line truncated output when retrying.
- Files: `scripts/android-smoke.mjs`, `PROGRESS.md`.
- Verified locally: `node --check scripts/android-smoke.mjs`,
  `pnpm exec prettier --check scripts/android-smoke.mjs`,
  `pnpm exec eslint scripts/android-smoke.mjs --max-warnings=0`.
- Not verified yet: CI for this fix branch, post-merge main CI, and the
  nightly fuzz run `53129144210` still running. T9.1 and T9.3 remain **Needs
  human verification**; Phase 9 gate remains Pending.
- Sources: GitHub Actions CI run `53129130512` (job `164521370511` log,
  diagnostics artifact `18397572133`), PR #10 CI run `53127783375`.
- Commit: this commit.
- Next: push this branch, open a PR, get all 11 CI jobs green, merge, verify
  post-merge main CI is green, and record the nightly fuzz results.

## 2027-01-01 17:40 - Magnet tracker normalization cap fix found by nightly fuzz

- Last job done: PR #11 passed all 11 CI jobs and was squash-merged to `main`
  as `0318513`; post-merge main CI run `53133233222` passed all 11 jobs. The
  rerun nightly fuzz run `53129144210` (on `6d010ee`, whose only later delta
  from `main` was the Android smoke script and PROGRESS) passed 8/9 targets
  for 3,600 s each; `magnet_parse` failed after about 7.5 minutes (~1.98M
  executions) on the new reparse assertion
  `MagnetLink::parse(&canonical).expect("canonical magnet must reparse")` with
  `InvalidTracker`. The failing artifact decoded to a 1,350-byte `tr` value
  whose `Url` normalization expanded to 3,180 bytes (spaces decoded from `+`
  became `%20`), exceeding `MAX_TRACKER_URL_BYTES` (2,048); the first parse had
  checked only the pre-normalization length, so the stored tracker violated
  the cap and reparsing the canonical magnet URI rejected it.
- Changes: `validate_tracker` now checks the normalized `Url::to_string()`
  length against `MAX_TRACKER_URL_BYTES` before storing it, and added
  `rejects_tracker_whose_normalized_url_exceeds_cap` regression test. Updated
  `CHANGELOG.md` with the fix and the earlier CI stabilization entries.
- Files: `crates/swarm-domain/src/magnet.rs`, `CHANGELOG.md`, `PROGRESS.md`.
- Verified locally: `cargo fmt --all -- --check`, `cargo test -p swarm-domain
  -j 2` (41 passed).
- Not verified yet: CI for this fix branch, post-merge main CI, and a fresh
  full nightly fuzz run after merging. T9.1 and T9.3 remain **Needs human
  verification**; Phase 9 gate remains Pending.
- Sources: GitHub Actions nightly run `53129144210` (`fuzz (magnet_parse)` job
  `164521419203` log and artifact `18396709000`), main CI run `53133233222`,
  `crates/swarm-domain/src/magnet.rs`.
- Commit: this commit.
- Next: push `fix/magnet-normalized-tracker-cap`, open PR, get 11/11 CI jobs
  green, merge, verify main CI green, then dispatch a fresh nightly fuzz run
  and wait for all nine targets to complete 3,600 s.

## 2027-01-01 19:06 - Nightly fuzz passed 9/9 for 3,600 s each; T9.1 Done

- Last job done: PR #12 passed all 11 CI jobs on `02c940a` and was
  squash-merged to `main` as `ee88698`. Post-merge main CI run `53138411806`
  passed all 11 jobs on `ee88698` (including Android smoke, `check` x3,
  `package` x3, `gallery`, `msrv`, `fuzz` subtitle smoke, `android-size`).
  Fresh nightly fuzz run `53138423579` on `ee88698` passed all 9/9 targets:
  every job succeeded in 3,773-3,889 s, i.e. 3,600 s fuzzing plus build/setup,
  with no failure artifacts; `magnet_parse` logged 11,551,230 runs in 3,601 s.
  Earlier nightly runs `53117924206` (wrong `magnet_parse` canonical-prefix
  assertion, fixed in `6d010ee`) and `53129144210` (found the tracker
  normalized-length bug, fixed in `ee88698`) are recorded above.
- Changes: recorded actual CI and fuzz results in `TASK.md`,
  `docs/architecture.md` (top status, module table, §22.3/§22.4, §23.4),
  `docs/adr/0025-phase-9-security-hardening.md`,
  `docs/security/threat-model.md`, and `CHANGELOG.md`. T9.1 moved to Done
  because its acceptance criteria now pass (nine 1 h nightly fuzz targets in
  CI plus green post-merge CI). The Phase 9 gate remains Pending; T9.3 remains
  **Needs human verification** until the full 72 h / 120 torrent soak is run.
  T7.4/T7.5, T9.2, T9.4 remain Blocked; no release/tag/version/app-ID changes.
- Files: `TASK.md`, `PROGRESS.md`, `CHANGELOG.md`, `docs/architecture.md`,
  `docs/adr/0025-phase-9-security-hardening.md`,
  `docs/security/threat-model.md`.
- Verified locally: documentation-only change; `cargo fmt --all -- --check`
  and Prettier check on changed docs/CHANGELOG (run at commit time); code
  verification is main CI run `53138411806` and nightly fuzz run
  `53138423579`.
- Not verified: full 72 h / 120 torrent soak (T9.3, Needs human verification),
  physical Android devices and other carried-over human checks, Phase 9 gate
  approval.
- Sources: GitHub Actions CI run `53138411806`; nightly fuzz run
  `53138423579` (jobs `164550480196` torrent_bencode, `164550480399`
  prowlarr_response, `164550480417` torznab_response, `164550480433`
  subtitle_convert, `164550480445` path_sanitize, `164550480451` http_range,
  `164550480465` torrents_csv_response, `164550480469`
  internet_archive_response, `164550480556` magnet_parse); `TASK.md`;
  `docs/runbooks/soak.md`.
- Commit: this commit.
- Next: push this docs branch, open PR, get all 11 CI jobs green, merge, verify
  post-merge main CI green, then report; human must run the full soak per
  `docs/runbooks/soak.md` and decide the Phase 9 gate. Do not start T9.2/T9.4
  or T7.4/T7.5 while Blocked.
