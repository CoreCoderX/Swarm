# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Soak and chaos harness (Phase 9, T9.3, ADR-0026): added `swarm-cli soak`
  (default 72 h, 120 torrents; `--duration`, `--torrents`, optional
  `--workspace`) and internal `swarm-cli soak-worker`, driving the real core,
  engine, SQLite store, loopback tracker, and multi-torrent seeder. The
  supervisor kills the worker process (`Child::kill`: SIGKILL on Unix,
  `TerminateProcess` on Windows), stops and restores the seeder while clearing
  tracker peers, drains the final downloads, and verifies every file by
  SHA-256; the worker injects `StorageFull` write faults through a test-only
  faulting storage factory, rotates `Core` clock offsets (`+37 min`, `-11 h`,
  `+26 h`, `-45 min`, `-2 days`, `+5 min`, `0`), and runs pause/resume and
  remove/re-add churn. Added test-only `EngineConfig::force_tracker_interval`,
  `LibrqbitEngine::start_with_write_fault`, `WriteFault`, and
  `TestSeeder::start_many`. Fixed failed-torrent recovery: engine pause is now
  a no-op for backend `Error` torrents, and core resume/force-start/resume-all
  re-initialize engine-failed torrents. Added `just soak` (short 15 s / 4
  torrent default; `just soak 259200 120` for the full run),
  `docs/runbooks/soak.md`, unit tests for plan scaling, clock shifts, and
  manifest/status parsing, engine `soak_faults` tests, and a 15 s / 4 torrent
  integration test asserting every fault class and exact kill/flap counts.
  The short run, package/core/engine tests, and clippy passed locally on
  Windows; the full 72-hour / 120-torrent run (expected 35 kills and 35 flaps)
  has not been executed and remains **Needs human verification**.
- Security hardening (Phase 9, T9.1 - security review, ADR-0025): tightened
  Tauri least privilege to zero desktop ACL permissions (`default.json`
  `permissions: []`) and an Android-only `android-back` capability granting
  exactly `core:app:allow-exit`, `core:app:allow-register-listener`, and
  `core:app:allow-remove-listener`; extended the CSP with `form-action 'none'`,
  `frame-src 'none'`, and `worker-src 'none'`; added eight new `cargo-fuzz`
  targets (nine total) covering every `AGENTS.md` §5.3 parser with fixture and
  minimal seeds, pure `fuzzing`-feature parser wrappers, per-provider
  malformed/oversized negative tests, and a daily `nightly-fuzz.yml` matrix
  running each target for 3,600 seconds; added `xtask policy` (capabilities,
  CSP, SHA-pinned read-only workflows, `pnpm-audit`/policy wiring, fuzz
  coverage) and `pnpm-audit` to `just check`; added a `just fuzz <target>`
  recipe; updated the threat model; reviewed dependencies (`cargo deny check`
  clean, `cargo audit` five allowed warnings, `pnpm audit --audit-level high`
  clean). Local tests, clippy, policy, and stable compilation of all fuzz
  targets passed; the first nightly one-hour-per-target fuzz run, GitHub
  Actions CI, and the Phase 9 gate remain pending.
- Android mobile hardening (Phase 7, T7.3 slice e - APK/AAB size budget):
  measured the unsigned x86_64 release artifacts (APK 25.47 MiB, AAB 13.16
  MiB) and added `scripts/android-size-budget.mjs` plus `just android-size` to
  report and enforce each artifact at its baseline + 10% (APK <= 28.02 MiB,
  AAB <= 14.47 MiB; AGENTS.md section 9). A dedicated `android-size` CI job
  builds the unsigned release artifacts and runs the budget check without
  signing keys or publishing artifacts. Local checks and failure paths passed;
  a green CI run, multi-ABI release measurements, and signed T7.4 artifacts
  remain pending.
- Android mobile hardening (Phase 7, T7.3 slice d - emulator smoke tests in
  CI): added `scripts/android-smoke.mjs` and `just android-smoke`, an
  adb-only Node script that installs the debug APK on a booted emulator,
  exercises cold start, warm and cold `magnet:` intents, process-death
  activity recreation in the same task, and a forced deep-Doze cycle while
  asserting a resumed activity, a live process, and crash-free logcat. The CI
  `android` job installs the API 36 x86_64 Google APIs system image and
  emulator, enables KVM, boots a headless `swarm-smoke` AVD, runs the script,
  and uploads failure diagnostics. Local headless emulator runs passed;
  real-device verification and a green GitHub Actions run remain pending.
- Android mobile hardening (Phase 7, T7.3 slice c - low-storage handling):
  unknown free storage now fails closed as an active `low_storage` transfer
  blocker instead of bypassing the guard, while desktop conditions report
  ample storage so desktop transfers are unaffected. On Android this keeps
  restored active torrents paused at startup until the platform reports real
  storage facts and causes a failed storage-info query to block rather than
  allow writes; the mobile status marks unknown storage as low and the
  settings screen shows the unknown-space and low-storage labels. Core policy,
  startup/restart recovery, controller failure, and UI tests cover the new
  behavior. Real-device low-storage verification remains pending.
- Android mobile hardening (Phase 7, T7.3 slice b - Doze behavior): Android's
  `PowerManager.isDeviceIdleMode` is now reported as `deviceIdle` through the
  battery status bridge and mapped to a new always-on `device_idle` transfer
  blocker that pauses active torrents and releases transfer wake/Wi-Fi locks
  while the device is in Doze, then resumes wanted torrents after it wakes.
  The status DTO, notification waiting text ("Waiting for device to wake"),
  settings status labels, and TypeScript bindings include the new field and
  blocker; tests cover core policy and ordering, plugin deserialization, IPC
  mapping, controller flow, Kotlin notification text, and UI rendering. Real
  device Doze transitions remain to be verified on hardware.
- Android mobile hardening (Phase 7, T7.3 slice a - process-death recovery):
  the platform plugin now records a saved-state sentinel through
  `SwarmLaunchState` and suppresses the replayed cold launch intent when
  Android recreates the activity after killing the background process, so an
  old `magnet:` link or shared `.torrent` is not reopened merely because the
  user returned to the app. The pure
  `SwarmExternalIntents.shouldCaptureColdIntent` decision is covered by four
  new JUnit tests; saved-state failures fall back to treating the intent as a
  fresh launch. Emulator/device process-death verification remains part of
  T7.3 and the final Android gate.
- Android mobile UX (Phase 7, T7.2 slice e - on-screen Media3 subtitle cues):
  the native player stage now uses a `TextureView` with a plain-text caption
  `TextView` layered above the video instead of a top-z-ordered `SurfaceView`,
  so selected Media3 subtitle cues render over the player while the WebView
  below stays interactive. `SwarmSubtitleText` sanitizes untrusted cue text as
  plain text (never `Spanned`/HTML), strips ISO control characters and bidi
  override/isolate marks, normalizes tabs and line endings, trims lines, and
  bounds output to 8 cues, 4 lines, and 512 characters with at most 2,048
  input characters inspected per cue. The overlay hides on empty cues and
  clears on subtitle selection changes, load, and stop (stop also removes the
  stage and releases the player); cue placement, styling, and bitmap cues are
  not reproduced. Six new JUnit tests cover the sanitizer and bounds. No new
  dependency, command, or JavaScript surface was added. On-device rendering
  remains **Needs human verification**.
- Android mobile UX (Phase 7, T7.2 slice d - system dynamic color): Android
  14+ Material You system role colors (`android.R.color.system_*_light` and
  `*_dark`, with six secondary roles derived deterministically) are read
  through the Rust-only `getDynamicColor` plugin command; platforms below
  API 34 report unavailable so the seed palette remains. The `DynamicColor` /
  `DynamicColorScheme` bridge models and `dynamicColor` platform method
  require `available: true` and complete valid `#rrggbb` values for all 37
  roles in both schemes, lowercasing hex values and discarding partial or
  malformed palettes. The new `mobile_dynamic_color` IPC command (command 74)
  returns the unavailable DTO on desktop, when the controller is absent, on
  Android below 14, or on failure. The UI re-validates every design-system
  role, applies `--md-sys-color-*` overrides on the document root for the
  selected theme (light uses the light scheme, dark the dark scheme, AMOLED
  the dark scheme with the eight surface-family roles kept at the generated
  AMOLED black values), refreshes the read on visibility changes with
  coalesced requests, and clears its overrides when unavailable or torn
  down. Real-device Material You palettes, wallpaper changes, and the
  Android 12-13 fallback remain **Needs human verification**.
- Android mobile UX (Phase 7, T7.2 slice c - share-sheet and `magnet:` intent
  handling): the platform plugin's bounded native intake
  (`SwarmExternalIntents`) captures the cold launch intent once per process and
  warm `onNewIntent` deliveries, skips history relaunches, parses on a private
  background thread, and drains ready `magnet` links, shared magnet text, and
  shared `.torrent` files through a Rust-only `takeExternalIntents` command
  (8-entry bound, 4 MiB stream-read cap, 16,384-char magnet cap, stable
  rejection tokens only, never user text). The plugin build script adds `VIEW`
  `magnet` and `SEND` `text/plain` filters to the generated activity alongside
  Tauri's `.torrent` file associations. Rust validates kind and payload shape,
  enforces a 16 MiB cap and strict canonical padded Base64, and maps failures
  to stable rule tokens before feeding the existing bounded external hub. The
  mobile controller drains at startup, on each one-second tick, and on resume
  through a `MobileExternalSink` implemented by `ShellDesktop`, and the UI
  starts the external-source subscription on Android so cold and warm intents
  reach the Add Torrent dialog. On-device share-sheet delivery and activity
  lifecycle remain **Needs human verification**.
- Android mobile UX (Phase 7, T7.2 slice b — predictive back): opted into
  Android predictive back (`android:enableOnBackInvokedCallback="true"` on the
  plugin manifest application, verified in the merged manifest) and added an
  Android-only capability (`android-back`, `core:app:allow-exit` only) for the
  stock Tauri app plugin. The UI root layout registers a back-button listener
  after `app_platform` reports Android and unregisters on teardown; back
  dismisses the topmost overlay (shared overlay stack for `Dialog`,
  `BottomSheet`, `SideSheet`, `SearchView`, and `Menu`, with topmost-only
  Escape/Tab focus trapping), otherwise returns non-home routes (including
  `/gallery`) to torrents, and exits only from `/` with no overlay. Desktop and
  browser mock runs never call the app plugin; on-device gesture animation,
  activity finish, and physical-device back behavior remain **Needs human
  verification**.
- Android mobile UX (Phase 7, T7.2 slice a — edge-to-edge safe areas and
  adaptive surfaces): `viewport-fit=cover` with a `--swarm-safe-*` safe-area
  contract (`max(env(safe-area-inset-*), var(--swarm-native-inset-*))`) applied
  to `AppBar`, navigation bar/rail/drawer, the main shell region, dialogs,
  bottom sheets, and side sheets; the `mobile_safe_area_insets` IPC command
  (73 total) backed by `WindowInsetsCompat` system-bar/cutout insets on
  Android, clamped in Rust and TypeScript and returning zeros on desktop or
  platform failure, watched by the UI root layout on mount, resize, rotation,
  and visibility changes; a shared reactive `viewport` store;
  `AdaptiveDialog`/`AdaptiveSheet` wrappers that render bottom sheets on compact
  windows (with footer actions, `alertdialog`, and non-dismissible support) and
  dialogs/side sheets on medium/expanded windows; and a compact torrent queue
  (Name/Status/Progress columns, Pause/Resume/Details plus a "More actions"
  menu for Force start, Force recheck, Labels, Move up, Move down, and Remove)
  sharing enablement rules with the full desktop toolbar. Verified by host
  Rust/UI tests and Chromium e2e (compact flow, desktop suites, axe); on-device
  inset rendering remains **Needs human verification**.
- Android platform foundation (Phase 7, T7.1; ADR-0003 follow-up resolution): a
  `dataSync` foreground service with the 6 h/24 h budget (`onTimeout` pauses
  transfers and releases locks), low-importance `swarm_downloads` notification
  with localized structured text, Pause/Resume/Stop service actions, and 5 s
  throttling for speed-only updates; a `ConnectivityManager.NetworkCallback`
  cache feeding the fail-closed Wi-Fi-only policy; partial wake and Wi-Fi locks
  held only while work is active, unpaused, and unrestricted; an Android
  Keystore `SecretStore` implementation (AES-256-GCM, key name as AAD,
  app-private preferences, no plaintext fallback); app-specific external
  storage with fallback to app-private internal storage; runtime permission
  aliases and serialized `POST_NOTIFICATIONS`/`ACCESS_LOCAL_NETWORK` requests;
  deferred Android bootstrap with logcat error reporting (stable tokens, never
  secrets or paths); and the `swarm-core` mobile transfer gate persisted as
  `settings.mobile.v1` (Wi-Fi-only and battery-aware toggles default off;
  battery blocker below 20%/saver/unknown unless charging; 256 MiB low-storage
  floor always enforced). Adds three IPC commands (`settings_set_mobile`,
  `mobile_status`, `mobile_request_permission`; 72 total), Settings -> Mobile
  with live status, blockers, and permission prompts, desktop unsupported
  status/mock parity, and core/IPC/controller/UI tests. User-initiated
  `JobScheduler` jobs were evaluated and rejected for transfer work in v0.2
  (no ongoing foreground notification/actions and no continuous seeding).
  Verified by host Rust/UI checks and an x86_64 debug APK build; on-device
  foreground service, permissions, locks, Keystore, storage fallback, and 6 h
  timeout remain **Needs human verification** (emulator smoke tests in T7.3;
  MediaStore/SAF export remains a follow-up before mobile public release).
- Signed, user-switchable updates (Phase 6, T6.3; ADR-0023): Settings -> Update
  with an off-by-default enable switch, stable/beta release channels (no
  channel fallback), Check for updates, Download and install, Cancel, progress
  with byte counts, plain-text release notes/date, localized errors, and manual
  rollback guidance. Added six IPC commands (`settings_set_update`,
  `update_status`, `update_subscribe`, `update_check`,
  `update_download_and_install`, `update_cancel`; 68 total) and persisted
  `settings.update.v1` settings. Update checks are user-initiated only, send no
  user or install identifiers, honor the configured SOCKS5 proxy and Unix
  interface binding (Windows interface binding fails closed), enforce HTTPS,
  bound timeouts/redirects, cap downloads at 512 MiB, and verify minisign
  signatures before install with `requireSignedVersion` and no downgrades.
  Provisioning (`SWARM_UPDATER_PUBKEY`, `SWARM_UPDATER_STABLE_ENDPOINT`,
  `SWARM_UPDATER_BETA_ENDPOINT`) is compile-time, validated fail-closed, and
  absent in current builds, so the UI truthfully reports Unconfigured; the
  updater plugin is invoked only from Rust with no JavaScript updater
  permissions. Real signed release verification requires key/endpoint
  provisioning (H5/H6) and remains **Needs human verification**.
- Packaging, licensing, and release metadata (Phase 6, T6.2; ADR-0022):
  platform installer configuration for Windows MSI/NSIS (`allowDowngrades =
false`, fixed WiX upgrade code, per-user NSIS), macOS app + DMG (minimum
  10.13, hardened runtime), Linux deb/rpm/AppImage with AppStream metainfo, and
  a local Flatpak manifest; every official installer maps `licenses/LICENSE`
  and `licenses/THIRD-PARTY-NOTICES.txt` as bundle resources and excludes
  `libmpv-2.dll` (Windows falls back to Tier 1 until the GPLv3
  corresponding-source offer is approved). Generated
  `docs/licenses/THIRD-PARTY-NOTICES.txt` from the committed Cargo/pnpm
  lockfiles via `cargo-about` and `pnpm licenses list`, with `just
licenses-check` in `just check`/CI; added the in-app Settings -> About
  license notices dialog (`third_party_notices` IPC, 62 commands total). Added
  a deterministic CycloneDX 1.6 SBOM generator (Rust + production JavaScript,
  normalized paths, content-derived serial, `swarm:libmpv:bundled=false`,
  `just sbom-check`), `scripts/tauri-build.mjs` (`just build`,
  `just release-dry-run`) with artifact/resource verification, and a manual/
  scheduled CI packaging dry-run job. Flatpak is detected through `FLATPAK_ID`
  (`app_platform` returns `flatpak`): start-on-login is disabled with a
  dedicated Settings note and the autostart seam rejects it with rule
  `flatpak`; external-player sandbox limits are documented. Release runbook,
  reproducible-build notes, and CI installation of `cargo-about` 0.9.3 and
  `cargo-cyclonedx` 0.5.10 added. Windows installers were built and verified
  on this host; macOS/Linux/Flatpak packaging and installer signing remain
  **Needs human verification** (and unsigned installers are expected until
  H6).
- Desktop integration (Phase 6, T6.1; ADR-0021): a tray/menu-bar icon with
  localized Show/Quit entries and hide-to-tray-on-close behavior, start-on-login
  reconciliation with rollback, single-instance forwarding, `magnet:` and
  `.torrent` file-association handoff into the Add Torrent dialog, completion
  notifications localized from the UI catalog with validated labels, window
  state persistence (excluding visibility), and native completion actions
  (open folder / validated program launch with argument arrays). Adds four IPC
  commands (`settings_set_desktop`, `app_platform`, `desktop_set_labels`,
  `external_sources_subscribe`; 61 total), a Desktop integration settings
  section with an explicit Android platform note, dev mock parity, and
  unit/roundtrip/UI tests. Desktop plugin behavior on Windows/macOS/Linux still
  needs real-desktop verification.
- Streaming and playback (Phase 5, T5.1–T5.6; ADR-0016–ADR-0020): a
  loopback-only HTTP Range stream server with per-session unguessable tokens,
  strict `Host`/`Origin`/`Sec-Fetch-*` validation, exact-origin CORS echo for
  validated application origins on media/track fetches, backpressure, and
  disconnect cancellation; engine piece prioritization with read-ahead and a
  tail-index window for MP4/MOV/MKV/WebM containers, plus in-place per-torrent
  rate-limit changes on live streams; sidecar subtitle detection
  (`.srt`/`.vtt`/`.ass`) with encoding detection, bounded SRT/ASS to WebVTT
  conversion, and a `subtitle_convert` `cargo-fuzz` target (bounded CI smoke
  job; lockfile committed); a custom M3E Tier 1 player overlay over `<video>`
  with piece-aware "waiting for pieces" buffering, audio/embedded/sidecar
  track menus, and unsupported-error fallback to "Open externally"; the
  `PlayerBackend` seam with an Android Media3 plugin and a Windows libmpv Tier
  2 plugin (ADR-0020 supersedes ADR-0018: runtime-loaded `libmpv-2.dll` in a
  hit-test-transparent popup surface, in-app audio/embedded/sidecar track
  switching, automatic Tier 1 fallback when the DLL is absent or incompatible);
  playback state with resume position, watched flag, natural-sort episode
  playlists, and autoplay-next; validated per-platform external-player handoff
  using direct argument arrays with no shell interpolation; and new playback
  IPC commands (9, 57 total, including `playback_surface` for native surface
  geometry), DTO validation, mock IPC, and unit/roundtrip tests.
  Agent verification: real Windows desktop Tier 1 14/14, libmpv 33/33,
  streaming 12/12 checks; Android emulator Media3 24/24 checks; Playwright
  Phase 5 2/2; 21 design-review screenshots. macOS/Linux Tier 1, physical
  Android devices, local/CI fuzz results, and release installer GPLv3
  bundling remain Needs human verification (`docs/reviews/phase-5/README.md`).
- Search (Phase 4, T4.1–T4.5; ADR-0014, ADR-0015): the Search screen
  (`/search`) searches enabled providers with a debounced query, in-flight
  cancellation, provider/category filters, seeders/size/age sorting,
  infohash deduplication, provider health badges and per-provider failure
  reporting, loading/empty/error/needs-setup states, and one-tap Download into
  Torrents; hostile titles are rendered as plain text. Internet Archive is
  enabled by default, Torrents-CSV is disabled by default behind an explicit
  third-party notice, and optional user-configured Prowlarr and generic
  Torznab providers are disabled by default with write-only API-key fields and
  "Test connection" in Settings. Provider, torrent-fetch, and web-seed requests
  honor the configured explicit SOCKS5 proxy and interface binding fail-closed
  with no implicit system/environment proxy fallback. BEP 19 web-seed
  downloads are supported through a minimal vendored librqbit patch. The
  torrent details General tab shows each web seed's localized state and
  verified downloaded bytes through new engine, core, and IPC telemetry.
- Torrent management (Phase 3, T3.1–T3.6; ADR-0013): the Torrents screen
  replaces the Home placeholder at `/` with a virtualized queue list (search,
  state and label filters, single-row selection, move up/down, pause/resume/
  force-start/force-recheck, remove with or without data, drag-and-drop and
  clipboard intake), an Add dialog for file/magnet/URL sources with metadata
  preview, per-file selection and priority tiers, save path, and labels, a
  Create Torrent dialog with a BEP 27 private-torrent option, and a label
  assignment dialog. A torrent details sheet exposes General (including
  cumulative downloaded bytes), Files (select/skip and skip/low/normal/high
  priorities), Peers (flags, pieces, rates), Trackers (add/remove/edit and
  per-tracker announce status/errors), Pieces (have-map with per-piece peer
  availability shading, summary and legend), and Speed (history graphs) tabs
  plus per-torrent rate limits and seed-goal overrides.
- Settings screen (`/settings`) with Connection, BitTorrent, Speed limits
  (weekly alternate-speed schedule), Queue, Seeding goals, On completion,
  Paths and watch folder, Appearance, Advanced, and Labels sections. Every
  setting is validated in Rust before persistence and returned as
  `details.field` + `details.rule` for localized inline errors; persisted keys
  cover `settings.queue.v1`, `settings.speed.v1`, `settings.seeding.v1`,
  `settings.completion.v1`, `settings.network.v1`, `settings.paths.v1`,
  `settings.advanced.v1`, `settings.ui.v1`, and `settings.watch.v1`, plus
  versioned per-torrent seed-goal and limit override maps. Appearance is now
  persisted in the core with a one-time migration from the Phase 2
  `localStorage` preference.
- Engine and core management capabilities: metadata/URL preview, torrent
  creation (validated name, trackers, piece length 16 KiB–16 MiB, and BEP 27
  private flag), have-bitfield piece maps with per-piece peer availability,
  tracker editing through a top-level bencode rewrite and tracker-preserving
  re-add (info hash byte-identical), per-torrent rate limits applied in place on
  the live torrent without re-adding, per-file priority tiers (`skip`/`low`/`normal`/`high`) at add
  and runtime with session persistence, tracker announce status/errors
  (`disabled`/`announcing`/`working`/`error` with sanitized tokens), peer
  flags/pieces/derived per-peer rates, cumulative upload/download banking
  persisted across restarts in SQLite schema V3 (ratios, global stats and
  seed goals use cumulative downloaded bytes; selected progress is counted per
  selected file so skipped boundary-piece bytes never push it past 100%),
  SOCKS5 proxy configuration
  (no credentials) that fails closed — incoming listener/uTP/UPnP, DHT, LSD,
  and UDP trackers are disabled, while peer connections, HTTP(S) trackers and
  metadata fetches use the proxy — interface binding on Linux, macOS and
  Windows, an interface-drop kill switch that pauses active torrents while the
  bound interface is unavailable and resumes them after it returns, core-side
  watch folder polling (every 2 s, 16 files per scan, 16 MiB cap), 120-sample
  speed history per torrent and globally at 1 s, label management, and queue
  reorder. Engine-internal gaps use small vendored patches to librqbit 9.1.0,
  librqbit-tracker-comms 9.1.0, and librqbit-dualstack-sockets 0.7.0 with an
  ADR and rebase plan (ADR-0013).
- Desktop wiring: `AppState` opens `swarm.sqlite3`, starts the engine from
  persisted settings and the core actor under the app data folder
  (`SWARM_DATA_DIR` override for isolated verification), shuts the engine down
  on core startup failure and shuts the core down on `RunEvent::Exit`;
  `dragDropEnabled: false` lets HTML5 file drops reach the webview. Core
  commands (including `torrent_set_file_priorities`) with regenerated
  TypeScript bindings and a torrent snapshot+delta projection store.
- Phase 3 test coverage: UI unit tests for formatting, error mapping,
  torrent/settings projections and appearance migration; Playwright
  `phase3.spec.ts` (mock IPC flows plus axe checks) and a separate
  `performance` project asserting the 2,000-row virtualized list stays within
  a 60 fps scroll budget and filters/selects deep rows quickly; Rust
  `phase3_e2e` add → download → pause → resume → restart → seed-to-ratio →
  remove-with-data over loopback with the real `Core`;
  `swarm-engine/tests/management.rs` create/preview/piece-map/tracker-rewrite/
  limit round-trip and validation-before-network;
  `swarm-engine/tests/phase3_gaps.rs` (private flag, priority tiers, skipped
  boundary-piece progress, peer stats/availability, tracker status) and
  `proxy.rs` (proxy fail-closed with a live loopback SOCKS5 proxy);
  real-desktop Windows evidence under
  `docs/reviews/phase-3/`.
- Phase 2 design system foundations in `@swarm/ui`: HCT color roles generated
  from one seed via Material Color Utilities (light, dark, AMOLED), M3
  Expressive type scale with self-hosted Roboto Flex, shape scale and T0.6
  morph library, elevation/state-layer tokens, spring-based spatial/effects
  motion tokens sampled to CSS `linear()`, self-hosted Material Symbols Rounded
  subset, and a `tokens:check` staleness gate.
- M3 Expressive component library in `@swarm/ui` (37 Svelte components):
  buttons, button groups, split buttons, FAB/FAB menu, icon buttons, chips,
  switch, checkbox, radio group, slider, text fields, search bar/view, menus,
  dialogs, bottom and side sheets, snackbar, tooltip, tabs/TabPanel, adaptive
  navigation bar/rail/drawer, toolbars, app bars, lists, cards, a virtualized
  ARIA data table, flat/wavy linear and circular progress, morphing loading
  indicator (plain/contained, 30 fps fallback) and a carousel. Shared
  focus-trap/roving-focus attachments, SVG progress geometry, reduced-motion
  behavior and 85 component tests.
- Complete gallery sections (actions, inputs, overlays, layout, data) with
  legal sample data, i18n catalog entries, axe checks across four
  theme/density/direction combinations, eight committed visual baselines and
  Playwright artefact upload in the gallery CI job.
- Lint enforcement for token-only colors/radii
  (`swarm/no-hardcoded-design-values`) and the `@tauri-apps/*` import boundary.
- App shell and IPC client (T2.3): SvelteKit routing with an adaptive
  `(app)` layout (navigation bar/rail/drawer from window size classes),
  persisted light/dark/AMOLED, density, and direction preferences, Home and
  Diagnostics screens, and a gallery back link that inherits the shell
  appearance. `initIpc()` uses the real Tauri transport inside Tauri, a
  dev/`--mode mock` dynamic mock that mirrors the Rust sample command in a
  plain browser, and an `unavailable` state in production; the production
  build fails if mock markers leak. The event projection store, error toasts
  keyed by error code, and the i18n error/shell catalog complete the client.
  Overlay header wrappers no longer add duplicate banner landmarks, verified
  by axe on the shell, error toast, and appearance sheet.
- Component gallery route (`/gallery`) with Playwright + axe accessibility and
  visual-regression suites and committed baselines.

- Repository foundations: Cargo and pnpm workspaces, pinned Rust toolchain,
  `just` workflows, lint configuration, dependency policy (`cargo-deny`), CI
  matrix, and contributor/security documentation.
- Phase 0 research records and architecture decision records under `docs/adr/`.
- Typed IPC contract in `crates/swarm-ipc` (`AppError` envelope, generic
  `EventEnvelope<T>`, `IPC_PROTOCOL_VERSION`, sample DTOs) and TypeScript
  bindings generated by `tauri-specta` into
  `apps/app/ui/src/lib/ipc/bindings.ts`; `just bindings` regenerates them and
  `just bindings-check` (part of `just check`) fails when they are stale.
- UI IPC boundary in `apps/app/ui/src/lib/ipc/`: generated-command wrappers,
  error-envelope normalization and message catalog, snapshot + delta projection
  with stale/recovery rules, and the `ipc_sample_roundtrip` stream self-test.
- Headless engine adapter in `crates/swarm-engine`: a `TorrentEngine` trait
  over embedded librqbit 9.1.0 covering session configuration, adding torrents
  from files, magnets, and URLs, metadata events, file selection,
  pause/resume/remove, force recheck, stats, peers, trackers, global rate
  limits, on-demand streams, fastresume persistence, and graceful shutdown,
  with typed errors and a loopback `testing` harness. Only this crate imports
  librqbit.
- Persistence and secret-storage crate `crates/swarm-store`: a typed `Store`
  repository over bundled SQLite with WAL, forward-only migrations (schema v2
  adds queue order and labels), crash-safe multi-row transactions, quarantine
  recovery for corrupt databases and orphaned WAL sidecars (original files are
  renamed to `.corrupt[.N]`, never deleted), and a `SecretStore` trait backed
  on desktop by the operating-system keychain (Credential Manager, Keychain,
  Secret Service); secrets are rejected from settings keys and never written
  to SQLite, logs, or error values. Android Keystore support is deferred to
  T7.1 with no stub or plaintext fallback.
- Core services in `crates/swarm-core` (ADR-0009): property-tested queue
  manager with separate download/seed active limits, stable order, and
  force-start; local-time alternate-speed schedule with midnight wrap and
  full-day windows applied through engine rate limits; ratio and seeded-time
  goals that pause or remove (keeping files) with paused time excluded;
  validated completion actions (notification, open folder, optional
  argument-vector program off by default) emitted once as
  `CoreEvent::TorrentCompleted`; four versioned settings sections persisted
  over `Store` with validation and per-section default fallback; a `Core`
  actor with bounded command and event channels, injectable `Clock`, 4 Hz
  coalesced `StatsUpdated` batches alongside immediate state-change events,
  startup reconciliation (prune/adopt/restore in persisted order), and ordered
  idempotent shutdown that persists queue order before shutting the engine
  down.
- Terminal harness `crates/swarm-cli` (`swarm-cli` binary): `add`, `list`,
  `stats`, `pause`, `resume`, `force-start`, and `limits` commands over a
  persistent state directory, plus the loopback `scenario` command that adds a
  deterministic local torrent through the full core and verifies completion,
  the completion event, downloaded bytes, and SHA-256 digests before cleaning
  up its temporary workspace.

### Changed

- Viewport-scoped statistics deltas and performance budgets (Phase 6, T6.4;
  ADR-0024): added `core_set_viewport` (69 registered commands in total) so
  each core subscription keeps an authoritative row cache plus the last row
  sent to it, sends statistics-only deltas only for rows the virtualized
  torrent table is rendering (plus selected rows and open overlays), catches
  hidden rows up when they scroll into view, still broadcasts structural
  changes for every row, and splits delta batches at 64 KiB preserving order.
  `CoreEvent::StatsUpdated` now shares one `Arc<[TorrentStatsSnapshot]>` per
  sample and structural mutations emit `TorrentsChanged`; the UI projection
  applies statistics-only deltas in place to keep row identity stable for
  untouched rows. Added Playwright performance tests for 2,000-row scroll
  frame pacing, coalesced statistics frame budgets, and search/filter
  latency, plus Rust unit/roundtrip/mock tests for the viewport protocol and
  chunking.
- The Home placeholder route was replaced by Torrents (`/`); primary
  navigation is now Torrents, Settings, Gallery, and Diagnostics, and the new
  `/settings` route hosts all settings sections. Appearance changes persist
  through the core UI-settings command in addition to local storage.
- `DataTable<Row>` supports optional single-row selection (`selectedIndex`,
  `onrowselect`, `aria-selected`); `TextField` prop types accept explicit
  `undefined`. Core settings expanded from four to nine versioned sections
  while keeping the existing `settings.queue.v1`, `settings.speed.v1`,
  `settings.seeding.v1`, and `settings.completion.v1` keys compatible.
  `swarm-ipc` now depends on `swarm-domain`, `swarm-core`, `swarm-engine`, and
  `swarm-store` for DTO and error conversion (still no Tauri or platform code).
- Removed the throwaway T0.3 hello spike (13 diagnostic commands, the hello
  page, wrappers, and error keys). The desktop shell now carries only the
  platform plugin, the sample IPC command, and the IPC contract self-test
  card; generated bindings were regenerated and the shell's runtime
  dependencies narrowed accordingly.

### Fixed

- Phase 9 fuzz hardening (T9.1): `MagnetLink` now rejects a tracker URL whose
  canonical normalized form exceeds 2,048 bytes even when the decoded input
  fit the limit. `cargo-fuzz` found that spaces decoded from `+` expand to
  `%20` during `Url` normalization, so a stored tracker could exceed the cap
  and the canonical magnet URI would fail to re-parse (`InvalidTracker`). Added
  a regression test. The `magnet_parse` fuzz target assertion was aligned with
  the percent-encoded canonical `xt` form, and Android emulator smoke retries
  now cover transient `adb` offline and exit-255 transport aborts while adbd
  reconnects. Nightly fuzz run `53138423579` on `main` commit `ee88698`
  passed all nine targets for 3,600 s each, and post-merge main CI run
  `53138411806` passed all 11 jobs.
- Phase 7 CI stabilization for runs `53097870092` (pull_request) and
  `53097866431` (push) on `e3329c0`: `Cargo.lock` now resolves `zbus` 5.19.3
  and 6.12.0 (with matching `zbus_macros` and `zbus_utils`) for
  RUSTSEC-2026-0752 / GHSA-jpqc-cvpm-8cx4, a D-Bus service deadlock published
  2027-01-01 that failed `cargo deny check` on all three `check` platforms;
  `cargo deny check` and `cargo audit` pass, and
  `docs/licenses/THIRD-PARTY-NOTICES.txt` was regenerated for the new zbus
  versions. The global reduced-motion rule in
  `packages/ui/src/lib/styles/base.css` now disables transitions
  (`transition: none !important`) instead of setting only
  `transition-duration: 0.01ms` on every element; with the initial
  `transition-property: all`, the old rule started real transitions on every
  property change, including inherited `font-size`, so the 200% text-scale
  Playwright check could read the 16px start value before the next frame
  instead of 32px and fail the `gallery` job. Fifty fresh-cache Chromium page
  runs and all 51 Chromium e2e tests passed locally; CI re-verification is
  pending at commit time.
- Phase 7 CI stabilization follow-up (CI run `53094838121` on `48210cb`):
  `swarm-core`'s `phase3_e2e` lifecycle test now sets
  `MobileConditions::unrestricted()` after both core starts, matching the
  other non-mobile test harnesses now that default conditions fail closed on
  unknown storage; without it the download stayed paused until timeout on all
  three `check` platforms. `scripts/android-smoke.mjs` now waits after HOME
  until the backgrounded `MainActivity` record reports `haveState=true`, a
  non-null `icicle` bundle and `state=STOPPED` before `kill -9`, so
  ActivityManager keeps the task across process death instead of force-removing
  it as "app died, no saved state" and relaunching into a new task. Two
  consecutive local emulator smoke runs passed; CI re-verification is pending
  at commit time.
- Phase 7 CI stabilization after fail-closed low-storage startup and the first
  emulator smoke run: `swarm-cli` now sets
  `MobileConditions::unrestricted()` after starting the core in both the
  persistent CLI and the `scenario` harness, so desktop CLI transfers are not
  held paused by the core's fail-closed unknown-storage gate; and
  `scripts/android-smoke.mjs` waits for ActivityManager to finish handling
  `dev.swarm.client` process death (its process record is removed) before
  relaunching, closing a race where a launch issued during death cleanup
  started a process with no resumed activity. Local `scenario` tests passed;
  CI verification is pending at commit time.
- `MagnetLink::to_uri()` now emits the canonical percent-encoded
  `magnet:?xt=urn%3Atbih%3A<hash>` form instead of the non-canonical
  unescaped URN, matching the round-trip parser contract and external-source
  normalization.
- Phase 5 streaming and playback fixes found during real-desktop and emulator
  verification: per-torrent rate-limit changes now apply in place through a
  shared librqbit `Limits` object instead of re-adding the torrent, so active
  stream downloads no longer stall; WebView2 cross-origin `<track>` loads are
  served by the loopback server's exact-origin CORS echo with
  `<video crossorigin="anonymous">`; Android loopback playback works under a
  release manifest that disables general cleartext traffic via a network
  security config allowing only `127.0.0.1`/`localhost`; Media3 sidecars are
  excluded from reported tracks while remaining selectable by `sidecar-<n>`;
  the Media3 `SurfaceView` uses `setZOrderOnTop(true)` so video renders above
  the opaque activity window; and `Dialog` headings clamp to two lines with a
  full-title tooltip so hostile long torrent titles no longer push compact
  dialog controls off screen.
- Phase 4 Search and Settings Search design review fixes: compact layouts no
  longer overflow horizontally (constrained grid tracks and `min-width: 0` in
  the Search screen and Settings sections, wrapping horizontal `RadioGroup`
  options, constrained `TextField` grid so long values cannot widen fields);
  the filtered-results summary renders as one localized ICU message instead of
  a concatenated suffix; unknown provider failure tokens are no longer shown as
  raw snake_case text; and compact and 200% text-scale overflow regression tests
  cover Search and Settings.
- Torrent table columns no longer clip at the real window widths; the Phase 3
  column widths and overflow rules live in `TorrentsScreen.svelte` instead of
  overriding the shared `DataTable` layout (real-desktop verification fix).
- M3E component defects found during real-desktop Phase 2 verification: M3E
  `Switch` geometry, state layer and disabled states; `TextField` label/input
  and trailing-control overlap (including the outlined notch background);
  wavy linear and circular progress rebuilt as stroked, round-capped centre
  lines with progress tokens, gap, stop indicator and real reduced-motion
  static rendering; `color-mix()` state layers now use percentage opacities
  (chips, snackbar action, search rows, gallery back link); `RadioGroup`
  visible label; `ButtonGroup` single-row horizontal scrolling; AMOLED filled
  card outline; `Snackbar` inverse dismiss contrast; `SearchBar` disabled
  styling; `SearchView` loading indicator and empty state; RTL block text
  resolution and form-control direction.
- `Menu` is anchored through a mount-time attachment (no `visibility`
  toggling), flips/clamps inside its containing block, mirrors RTL alignment,
  and restores focus to the trigger reliably under reduced motion.
- Queue-started torrents no longer stall in `Paused`/`Checking` when
  `resume` races librqbit 9.1.0's initial check; `LibrqbitEngine::resume`
  defers the unpause until initialization settles, cancellable by later
  pause/remove/recheck actions (ADR-0012, deterministic lifecycle regression
  test).
- Desktop debug builds no longer pick the wrong binary (`default-run =
"swarm-app"`), and the Tauri CSP permits inline style attributes
  (`style-src-attr 'unsafe-inline'`) so Svelte `style:` directives render
  geometry in the real WebView while scripts remain restricted to `'self'`.

### Security

- Forbidden-marker and skipped-test scanner (`xtask hygiene`) wired into CI.
- Secret scanner (`xtask secrets`) wired into CI and the pre-commit hook.
- Engine rejects unsafe torrent paths (traversal, reserved device names,
  symlinks, invalid encodings) and invalid embedded trackers before any file
  is written, and redacts backend errors into stable tokens.
