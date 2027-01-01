# Swarm architecture

> Status: Phases 1–6 are complete and approved (Phase 6 gate approved
> 2026-12-31; see `TASK.md` §9 and `PROGRESS.md`). Phase 5 delivered the
> loopback stream server, subtitle pipeline, Tier 1 player UI, the
> `PlayerBackend` seam with the Android Media3 plugin and Windows libmpv Tier 2
> plugin (ADR-0020), playback state/playlists, and external-player handoff.
> Phase 6 delivered desktop integration (ADR-0021), packaging/licensing/SBOM
> (ADR-0022), signed updates (ADR-0023), and the performance pass (ADR-0024).
> Phase 7 (Android) is approved (2027-01-01) with T7.1 Android platform
> plugin, T7.2 mobile UX, and T7.3 mobile hardening implemented (ADR-0003) and
> verified by host tests, local headless emulator smoke runs, and green CI
> runs `53101916900` (pull_request) / `53101909796` (push) on all 11 jobs at
> commit `63c1bb664a67f41834d3176166b06c474d709e53`, including the Android
> emulator smoke, `android-size`, `gallery`, `check` x3, `package` x3, `fuzz`,
> and `msrv` jobs. Physical on-device behavior for T7.1-T7.3 remains **Needs
> human verification** and is a v0.1 blocker. T7.4 (signed AAB/APK, F-Droid
> metadata, store listing) is excluded from the gate, blocked by the user
> pending T7.5 UI refinement after project completion (the scope of T7.5 is
> not yet defined; application name unconfirmed; keep version 0.1.0 and
> application ID `dev.swarm.client`; do not release or create tags) and the
> H5/H6 decisions; T9.2 and T9.4 also depend on T7.5 and are Blocked.
> Phase 9 hardening: T9.1 security review (ADR-0025) tightened capabilities
> and CSP, added the `xtask policy` and `pnpm-audit` gates to `just check`,
> expanded fuzzing to all nine `AGENTS.md` §5.3 targets with a nightly
> one-hour-per-target workflow, and re-validated dependencies (see §22). T9.1
> is Done: nightly fuzz run `53138423579` on `ee88698` passed all nine targets
> for 3,600 s each (after the suite exposed and drove fixes for a
> `magnet_parse` assertion error and a normalized tracker-length bug), and
> post-merge CI run `53138411806` passed all 11 jobs. T9.3 (ADR-0026) added
> the `swarm-cli soak`/`soak-worker` soak/chaos harness with a 15 s / 4
> torrent verification run in package tests, test-only disk-write fault and
> tracker refresh seams, and core/engine recovery fixes; the full 72 h / 120
> torrent run has not been executed (see §23). The Phase 9 gate remains
> Pending and the full soak run remains **Needs human verification**.
> Still **Needs human verification** from earlier phases: macOS /
> Linux runtime and installers/Flatpak, physical Android devices, API 37
> `ACCESS_LOCAL_NETWORK` enforcement, macOS/Linux Tier 1 hosts, manual
> screen-reader passes, live Prowlarr/Torznab, signed updater keys/endpoints
> (H5/H6), OS installer signing, and release installer bundling/signing with
> the GPLv3 libmpv notices. T4.6 (managed Prowlarr sidecar) is not approved and
> not started. Sections marked _(planned)_ describe the target agreed in
> `TASK.md` §3 and are implemented in later phases. Anything not marked planned
> exists in the repository today.

## 1. Principles

- **Rust owns all logic.** The Svelte UI renders state and dispatches intents;
  parsing, validation, queue/limit rules, state machines, retries, and persistence
  live in Rust (`AGENTS.md` §2.1, D1).
- **Four seams, no more:** `TorrentEngine`, `SearchProvider`, `PlayerBackend`, and
  `Store`/`SecretStore` (`TASK.md` §3.2). Third-party types stay inside the crate
  that owns the dependency.
- **Single source of truth:** Rust DTOs are the source for generated TypeScript
  bindings (D9, ADR-0007).
- **Fail closed on privacy and security:** no telemetry, no network calls the user
  did not trigger, loopback-only stream server with per-session tokens
  (`AGENTS.md` §5).

## 2. Crate and package map

| Path                  | Kind | Responsibility                                                                                                                                                                                                                                        | Phase 0 state                                                                                                                                                                                                                                                                 |
| --------------------- | ---- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `crates/swarm-domain` | lib  | Pure types: IDs, enums, value objects, errors (canonical `AppError`), magnet parsing, path sanitization; no IO/tokio                                                                                                                                  | present: T1.1                                                                                                                                                                                                                                                                 |
| `crates/swarm-engine` | lib  | `TorrentEngine` trait + embedded librqbit adapter (incl. preview, create, piece map, tracker re-add, in-place per-torrent limits, proxy/bind config, BEP 19 web-seed downloads and telemetry); `testing` feature harness                              | present: T1.2, Phase 3 management (ADR-0013), T4.3 web seeds (ADR-0015), in-place limits (T5.1/ADR-0013 amendment), T9.3 write-fault injection and multi-torrent test seeder (`testing` feature; ADR-0026)                                                                    |
| `crates/swarm-search` | lib  | `SearchProvider` trait, fail-closed HTTP transport, Prowlarr, generic Torznab, Torrents-CSV, and Internet Archive clients (ADR-0014)                                                                                                                  | present: T4.1, T4.2, T4.5; `fuzzing` feature exposes pure parser wrappers (T9.1)                                                                                                                                                                                              |
| `crates/swarm-stream` | lib  | Loopback HTTP Range server (validated-origin CORS media/track echo), subtitle conversion, natural-sort playlist/resume rules, `PlayerBackend` seam, validated external-player command construction (ADR-0016, ADR-0017, ADR-0020)                     | present: T5.1, T5.2, T5.3–T5.6; `fuzzing` feature exposes the Range parser wrapper (T9.1)                                                                                                                                                                                     |
| `crates/swarm-store`  | lib  | SQLite persistence, migrations, corrupt-DB recovery, `Store` and `SecretStore` seams, desktop OS-keychain adapter                                                                                                                                     | present: T1.3                                                                                                                                                                                                                                                                 |
| `crates/swarm-core`   | lib  | Queue, scheduler, limits, seeding goals, completion actions, event bus, settings, labels, speed history, watch polling, search orchestration, playback orchestration, mobile transfer gate, startup/shutdown                                          | present: T1.4, Phase 3 settings/watch/history/labels (ADR-0013), T4.4 search (ADR-0014), T5.3–T5.6 playback (ADR-0016), T7.1 mobile gate (ADR-0003), T9.3 failed-engine resume recovery (ADR-0026)                                                                            |
| `crates/swarm-ipc`    | lib  | IPC wire DTOs, envelopes, constants and pure contract logic (ADR-0007)                                                                                                                                                                                | present: `AppError`, `EventEnvelope`, sample contract, Phase 3 torrent/settings DTOs, Phase 4 search DTOs, Phase 5 playback DTOs, Phase 6 desktop/settings/update DTOs, T7.1 mobile DTOs/error rules                                                                          |
| `crates/swarm-cli`    | bin  | Terminal harness over `swarm-core`: `add`, `list`, `stats`, `pause`, `resume`, `force-start`, `limits`, loopback `scenario`, and `soak`/`soak-worker` chaos harness                                                                                   | present: T1.5, T9.3 soak/chaos harness (ADR-0026)                                                                                                                                                                                                                             |
| `apps/app/src-tauri`  | bin  | Thin Tauri 2 shell: plugins, capabilities, `AppState` (store + engine + core + secret store + optional Android/Windows player backend + desktop/updater/mobile seams), command forwarding, binding export                                             | present: Phase 4–6 commands incl. search/key/connection, 9 playback commands, 4 desktop/integration commands, `third_party_notices`, 6 update commands, 3 T7.1 mobile commands (72 total), deferred Android bootstrap, `core_subscribe`, graceful shutdown, `export_bindings` |
| `apps/app/ui`         | app  | SvelteKit static SPA (Svelte 5 runes)                                                                                                                                                                                                                 | present: typed IPC module, mock IPC (dev/mock only), Torrents, Search, Settings (incl. T7.1 Mobile section) and player screens, shell, gallery, Vitest/Playwright                                                                                                             |
| `packages/ui`         | lib  | `@swarm/ui` M3E design system: tokens, shapes, motion, icons, components                                                                                                                                                                              | tokens + spring motion + shape engine + Material Symbols subset + components (Phase 2; DataTable row selection; Dialog title clamp)                                                                                                                                           |
| `xtask`               | bin  | Repository automation: `hygiene`, `secrets`, and `policy` scanners                                                                                                                                                                                    | present: T9.1 `policy` gate (capabilities, CSP, workflow pins/permissions, `pnpm-audit`, fuzz coverage)                                                                                                                                                                       |
| `fuzz/`               | dev  | Nine `cargo-fuzz` targets covering all `AGENTS.md` §5.3 parsers (`magnet_parse`, `torrent_bencode`, `path_sanitize`, `subtitle_convert`, `prowlarr_response`, `torznab_response`, `torrents_csv_response`, `internet_archive_response`, `http_range`) | present: T5.2 `subtitle_convert` + 60 s PR smoke; T9.1 eight new targets, extensionless seed corpus, and daily 1 h/target nightly matrix; nightly run `53138423579` passed all nine targets (3,600 s each)                                                                    |
| `plugins/`            | dev  | Workspace plugin crates: Android platform/player and Windows player plugins (ADR-0019, ADR-0020)                                                                                                                                                      | present: `platform-android` (T7.1 service/notifications/network/locks/permissions/Keystore), `player-android` Media3 backend (T5.4), `player-windows` runtime libmpv backend (T5.4)                                                                                           |

Dependency direction (enforced by review and `cargo-deny`; automated module-graph
check planned): `domain ← engine | search | stream | store ← core ← ipc ← src-tauri`.
Nothing depends upward. `crates/swarm-core` and `crates/swarm-ipc` also depend
on `swarm-search` for provider tokens, the validated result model, and client
construction; HTTP/XML client internals stay inside `swarm-search` and
third-party types never appear in public signatures. `crates/swarm-ipc`
depends on `serde`, `specta`, `swarm-domain`, `swarm-core`, `swarm-engine`,
`swarm-search`, and `swarm-store` for DTO conversion, but never on Tauri or
platform code; `apps/app/src-tauri` is a thin wiring layer over
`swarm-core`/`swarm-engine`/`swarm-store`/`swarm-ipc`/`swarm-stream`,
`tauri-plugin-platform-android`, `tauri-plugin-player-android`,
`tauri-plugin-player-windows`, the desktop-only pinned plugins
(`tauri-plugin-autostart` 2.7.0, `tauri-plugin-deep-link` 2.6.3,
`tauri-plugin-notification` 2.8.1, `tauri-plugin-single-instance` 2.5.5,
`tauri-plugin-window-state` 2.5.1, `tauri-plugin-updater` 2.14.1; ADR-0021,
ADR-0023), plus desktop-only `reqwest` 0.13.5 (`socks`,
`rustls-no-provider`) and `time` for the updater transport/release dates,
Specta, and Tokio `sync`. The updater plugin is registered only from Rust on
desktop with no JavaScript updater permissions; the WebView talks to it only
through Swarm's own update IPC commands.
`plugins/player-windows` depends on `swarm-stream` (the `PlayerBackend` seam)
and keeps its `unsafe` libmpv/Win32 FFI confined to `mpv.rs`/`window.rs` per
ADR-0020; `crates/swarm-core` also depends on `swarm-stream` for playback
rules, the `PlayerBackend` seam, and stream-server ownership; `swarm-stream`
never depends upward. `plugins/platform-android` depends on `swarm-domain` and
`swarm-store` only to implement the `SecretStore` seam and redacted secret
validation through `AndroidSecretStore`; it exposes no plugin commands to
JavaScript. `apps/app/src-tauri/src/mobile.rs` defines the `MobilePlatform` and
`MobileCore` seams so the Android controller/planner are testable on the host
without Tauri plugin types in the planner. `crates/swarm-engine`
is the only crate that imports `librqbit`; its public API is expressed in
`swarm-domain` types and its own types, and backend failures become typed
`EngineError` tokens. Command metadata is read from
`#[tauri::command]` functions in `apps/app/src-tauri` and rendered into
`apps/app/ui/src/lib/ipc/bindings.ts` by `apps/app/src-tauri/src/bin/export_bindings.rs`.

## 3. Tooling and quality gates

- Pinned toolchain: Rust 1.99.0 (`rust-toolchain.toml`), edition 2024, MSRV 1.95.
- `xtask hygiene` fails on forbidden markers (`AGENTS.md` §0.2) and skipped or
  ignored tests; `xtask secrets` fails on high-signal credential patterns;
  `xtask policy` (`just policy`, part of `just check`) fails on capability,
  CSP, workflow-pinning/permission, `pnpm-audit`, or fuzz-coverage drift.
- `pnpm audit --audit-level high` runs as `just pnpm-audit` inside `just check`.
- Fuzzing: `fuzz/` is an independent workspace with nine target binaries and a
  committed lockfile mirroring the root `[patch.crates-io]` librqbit vendoring.
  `.github/workflows/nightly-fuzz.yml` runs each target daily for 3,600 seconds
  (dispatchable, `fail-fast: false`, artifacts on failure); the PR `fuzz` job
  remains a bounded 60-second `subtitle_convert` smoke run. `just fuzz <target>`
  runs one target locally with nightly Rust and `cargo-fuzz` installed.
- Clippy runs with `-D warnings`; production code denies `unwrap`/`expect`/`panic`/
  `todo`/`unimplemented`/`dbg!`/prints/panicking indexing/string slicing.
- `cargo-deny` checks licenses against `deny.toml`, wildcard bans, and
  crates.io-only sources; `cargo-audit` checks RustSec advisories. The
  `Cargo.lock` pins `zbus` 5.19.3 and 6.12.0 (patched for the D-Bus service
  deadlock RUSTSEC-2026-0752 / GHSA-jpqc-cvpm-8cx4); Swarm only uses zbus
  client-side through keyring/secret-service crates, but the fixed versions
  are required by `cargo-deny`.
- UI: Prettier, ESLint (flat config; `eslint-plugin-svelte`), TypeScript strict
  mode, Vitest (including the IPC module's mock-IPC tests).
- IPC bindings: `just bindings` regenerates
  `apps/app/ui/src/lib/ipc/bindings.ts` with `tauri-specta` 2.0.0-rc.30;
  `just bindings-check` fails when the committed file is stale and is part of
  `just check`, which CI runs on Linux, macOS and Windows. The generated file
  is committed, excluded from Prettier/ESLint (raw generator output), checked
  by `svelte-check`, exercised by Vitest, and scanned by `xtask hygiene`.
- Android: the CI `android` job on `ubuntu-latest` runs `just android-init` and
  `just android x86_64` from a clean checkout (JDK 21, Android SDK platform
  37.0, build-tools 36.1.0, NDK 28.2.13676358, Rust target
  `x86_64-linux-android`) and checks that the debug APK produced by the Tauri
  CLI (`app-universal-debug.apk`, containing the `x86_64` library) exists and
  is non-empty. Emulator smoke tests remain T7.3.

## 4. Data flow and IPC contract (ADR-0007)

- **Layers:** `crates/swarm-ipc` defines the wire types and pure contract
  logic (`EventEnvelope<T>`, `IPC_PROTOCOL_VERSION`, sample DTOs,
  `torrent.rs` with torrent/settings/label/create DTOs and the core snapshot +
  delta events, `search.rs` with search settings, provider, result,
  connection, and error DTO/conversions, and `playback.rs` with playback
  session/control/report/playlist/handoff DTOs and validation) and re-exports
  the canonical
  `AppError` envelope defined in `crates/swarm-domain`. `apps/app/src-tauri/src/ipc.rs` owns the single
  `builder()` command list and forwards commands to the `AppState` core;
  `apps/app/src-tauri/src/bin/export_bindings.rs` writes or checks the
  generated TypeScript. In the UI,
  `apps/app/ui/src/lib/ipc/` is the only module allowed to call Tauri:
  `bindings.ts` (generated), `index.ts` (normalized command wrappers, core
  subscription, and sample stream helper), `errors.ts` (envelope
  normalization, rule/field-aware `describeError`, and message catalog),
  `projection.ts` (sample snapshot + delta reducer),
  `torrentProjection.ts` (torrent list snapshot + delta projection),
  `state/playback.svelte.ts` (playback session projection), and
  `features/player/` (Tier 1/custom controls overlay).
  Components import only from `#lib/ipc/index.ts`.
- **Commands** (UI → Rust): typed request/response, validated in Rust, return
  `Result<T, AppError>` with the exact wire envelope
  `{ "code": string, "message_key": string, "details": { [key: string]: string } }`
  (`message_key` is snake_case as specified in TASK.md T0.7; payload DTO fields
  are camelCase). `code` is a stable `snake_case` identifier; `message_key` is
  an i18n key localized by the UI's English catalog (Rust never sends prose);
  `details` is always present and holds only short machine tokens (field/rule
  names, limits, operation/context tokens), never raw error text or secrets.
  Unknown codes/keys fall back to `error.ipc.internal`; non-envelope
  rejections from the framework or transport are normalized by the UI to
  `ipc_unavailable` (`error.ipc.unavailable`). Phase 3 commands added 35 core
  commands (36 including `ipc_sample_roundtrip`): core stream/stat/list,
  torrent get/preview/add/pause/resume/force-start/force-recheck/remove/file
  selection/details/peers/trackers/set-trackers/piece-map/speed-history/limits/
  seed-goal/labels/queue-order/create, label list/delete, and settings get/save
  for each section. Validation errors carry `details.field` + `details.rule`;
  `describeError` maps known rule tokens (with field-specific overrides such as
  the proxy scheme) to localized inline messages. Phase 4 adds 11 search
  commands (48 registered commands in total): `settings_set_search`, `search`,
  `search_cancel`, `search_download`, `search_providers`,
  `search_set_prowlarr_key`, `search_clear_prowlarr_key`,
  `search_set_torznab_key`, `search_clear_torznab_key`, `search_test_prowlarr`,
  and `search_test_torznab`. Search failures use stable codes
  (`search_invalid_query`, `search_unavailable`, `search_rate_limited`,
  `search_provider_failed`, `search_download_failed`, `search_cancelled`,
  `secret_unavailable`) with `error.search.*` message keys and short
  machine-token details; API keys are write-only arguments and never appear in
  responses, settings, or errors. Phase 5 adds 9 playback commands (57
  registered commands in total): `playback_subscribe`, `playback_playlist`,
  `playback_open`, `playback_close`, `playback_control`, `playback_report`,
  `playback_state`, `playback_external`, and `playback_surface` (UI reports the
  native video placeholder rectangle, `Option<PlaybackSurfaceRectDto>`, for the
  Windows libmpv popup; a no-op for Tier 1/Android/absent DLL). Playback failures use stable codes
  (`playback_not_active`, `playback_external_rejected`,
  `playback_external_launch_failed`, plus validation/internal envelopes) with
  `error.playback.*` message keys; validated local paths and loopback URLs
  never return to the WebView. Phase 6 T6.1 adds 4 desktop/integration commands
  (61 registered commands in total): `settings_set_desktop` (reconciles the OS
  login item before persisting, rolls back on persistence failure),
  `app_platform` (`desktop`, `android`, or `flatpak`), `desktop_set_labels`
  (validated localized tray/notification labels) and
  `external_sources_subscribe` (snapshot + live `ExternalSourceEvent` stream
  of validated `magnet:` links and `.torrent` files opened through the OS;
  pending queue capacity 32, snapshot `seq = 1`, live sources `seq = 2+`).
  T6.2 adds `third_party_notices` (62 registered commands in total), returning
  the shell version and compiled-in third-party notices text. Phase 6 T6.3 adds
  6 update commands (68 registered commands in total):
  `settings_set_update` (persists the enabled flag/channel in core, then applies
  it to the updater controller), `update_status`, `update_subscribe`
  (snapshot + live `UpdateStreamEvent` stream), `update_check`,
  `update_download_and_install`, and `update_cancel`. Update failures use stable
  codes `update_unconfigured`, `update_disabled`, `update_unsupported`,
  `update_check_failed`, `update_download_failed`, `update_install_failed`,
  `update_cancelled`, `update_busy`, and `update_not_ready` with
  `error.update.*` message keys and short rule tokens only. Phase 6 T6.4 adds
  `core_set_viewport` (69 registered commands in total), which accepts at most
  256 viewport info hashes, validates and deduplicates them, and stores the
  rendered row set (plus selected rows and open overlays) so the core stream
  can scope statistics deltas to visible rows (ADR-0024). Phase 7 T7.1 adds 3
  mobile commands (72 registered commands in total): `settings_set_mobile`
  (persists `settings.mobile.v1` and applies the transfer gate immediately),
  `mobile_status` (live network/battery/storage/blockers/permissions/foreground
  snapshot; a benign `supported: false` snapshot on desktop), and
  `mobile_request_permission` (requests `notifications` or `local_network`;
  `mobile_unsupported` rule `not_android` on desktop). Mobile failures use
  stable codes `mobile_unsupported`, `mobile_unavailable`, and
  `mobile_permission_failed` with rules `not_android`, `controller`, `busy`,
  `rejected`, and `platform`, and `error.mobile.*` message keys.
- **Events** (Rust → UI): streaming commands take a per-call
  `tauri::ipc::Channel<EventEnvelope<T>>`; global Tauri events are not used for
  domain streams. The envelope is
  `{ "protocolVersion": number, "seq": number, "emittedAtMs": number, "payload": T }`.
  `protocolVersion` equals `IPC_PROTOCOL_VERSION` (currently `1`, also exported
  to TypeScript); `seq` starts at `1` on each channel and increases by one per
  message; `emittedAtMs` is informational Unix epoch milliseconds; `payload` is
  a domain enum tagged with `"type"` in `snake_case`. `core_subscribe` sends an
  initial `CoreStreamEvent::Snapshot` (`seq = 1`, all rows in queue order),
  returns the same snapshot, and then forwards coalesced
  `CoreStreamEvent::Delta` envelopes (`upserted` rows and `removed` hashes)
  derived from `CoreEvent`s; bursts are drained into one delta computed from
  the authoritative `core.list()`. Slow subscribers that lag recover from the
  next authoritative list, and the UI projection requests a fresh subscription
  on sequence gaps or reconnect. State transitions are emitted immediately;
  stats are coalesced by the core to at most 4 Hz; no per-piece or per-packet
  events are sent (TASK.md §3.3). Since T6.4 (ADR-0024), each subscription
  keeps the authoritative rows and the last row sent to the subscriber:
  statistics deltas are limited to the reported viewport (the UI reports the
  rendered table range plus selected rows and open overlays; hidden rows catch
  up when they enter the viewport), structural changes are still sent for
  every row, and delta envelopes are split at 64 KiB preserving order.
  `CoreEvent::StatsUpdated` carries a shared `Arc<[TorrentStatsSnapshot]>`;
  `TorrentsChanged` and other non-statistics core events force an
  authoritative refresh.
- **Snapshot + delta rules:** the first message is a snapshot (`seq = 1`) that
  replaces the projection. A delta applies only while the projection is
  current and its `seq` is exactly `lastSeq + 1`. A snapshot with a higher
  `seq` replaces the projection and clears staleness. Wrong protocol version,
  malformed envelope/payload, unknown payload variant, delta before a
  snapshot, duplicates/out-of-order envelopes and sequence gaps are rejected:
  the last accepted projection stays intact, the projection is marked stale,
  and the UI requests a fresh snapshot (a new channel starts at `seq = 1` from
  the empty projection). The sample command `ipc_sample_roundtrip` and
  `runSampleRoundtrip` demonstrate this end to end, including one automatic
  resubscribe when a stream ends stale.
- **State ownership:** Rust owns truth; the UI keeps a read-only projection
  built from snapshots + deltas and recovers from missed events by requesting a
  fresh snapshot. The sample self-test card on the shell page runs the
  generated command and displays the projected state; the throwaway hello
  screen was removed in T1.2.
- **Versioning:** `IPC_PROTOCOL_VERSION` is bumped only for breaking changes to
  envelopes, commands, arguments, constants, types, event variants or error
  code meanings. Additive changes (new commands, optional fields, event
  variants, error codes) keep the version; consumers ignore unknown fields and
  treat unknown variants as stale.

## 5. Torrent lifecycle and playback sessions (Phase 5, ADR-0016)

`crates/swarm-engine` (T1.2) owns the engine adapter behind `TorrentEngine`:
session configuration, add from `.torrent`/magnet/URL, metadata-resolved events,
file selection, pause/resume/remove, the force-recheck forget-and-re-add
workaround, stats, peers, trackers, global rate limits, on-demand streams, and
graceful shutdown with fastresume persistence. Phase 3 adds metadata/URL preview,
torrent creation (including the BEP 27 private flag), piece maps with
per-piece peer availability, tracker editing through a tracker-preserving
re-add (top-level bencode rewrite with the `info` dictionary byte-identical;
ADR-0013), in-place per-torrent rate-limit changes on the live torrent via a
shared `Limits` object (ADR-0013 Phase 5 amendment; `torrent_set_rate_limits`
no longer re-adds, so active streams survive; `TorrentRecord.rate_limits` is a
`RwLock` and tracker re-adds seed the current limits), per-file priority tiers,
tracker announce status, per-peer flags and derived rates, cumulative
upload/download accounting, fail-closed SOCKS5 proxying, and interface
binding plus an interface-drop kill switch. Engine-internal gaps use small
vendored patches to librqbit 9.1.0, librqbit-tracker-comms 9.1.0, and
librqbit-dualstack-sockets 0.7.0 under `vendor/` with `[patch.crates-io]`
(rebase plan in ADR-0013); the engine itself is still librqbit. `resume`
defers the backend unpause when the torrent is
still running librqbit's initial check (a per-torrent token cancels the deferral
on a later pause, remove, or recheck), avoiding the librqbit 9.1.0
lost-peer-stream race (ADR-0012). Added torrents are keyed by
domain `InfoHash`; librqbit failures are mapped to typed `EngineError` values
and its types never appear in public signatures. Queueing, seeding goals,
scheduling, labels and path rules, completion actions, watch-folder polling,
speed history, and orchestration belong to `swarm-core` (T1.4 and Phase 3,
section 8). BEP 19 web-seed downloads (T4.3, ADR-0015) are ported into vendored
`librqbit`/`librqbit-core` as a minimal delta (`url-list`/`ws=` parsing with
bounds and dedupe, up to four active seed workers with piece reservation, range
requests, padding, hash verification, `Retry-After` backoff, hash-failure
disable, and pause/delete cancellation); the `swarm-engine` web-seed HTTP client
applies the same fail-closed proxy/interface/DNS/redirect/timeout policy as
search requests, allows plain `http://` seeds with hash integrity and no
credential headers, revalidates up to five redirects, and never contacts web
seeds for a private torrent or private literal/DNS targets. Playback session state machines belong to `swarm-stream`/`swarm-core`
(Phase 5, section 14); engine and playback findings are recorded in ADR-0002,
ADR-0004, ADR-0012, ADR-0013, ADR-0016, ADR-0017, ADR-0018 (superseded),
ADR-0019, and ADR-0020.

## 6. Platform notes

- Desktop: Windows, macOS, Linux (Tauri 2).
- Mobile: Android first; iOS is not in v1 (H3, 2026-12-27). T7.1 adds the
  Android foreground service (`dataSync`, 6 h/24 h budget, `onTimeout` pauses
  transfers), localized structured notifications with throttled speed updates,
  `NetworkCallback` facts, conditional wake/Wi-Fi locks, Android Keystore
  `SecretStore`, external-to-internal storage fallback, runtime permission
  aliases, and the mobile transfer gate; emulator smoke tests are T7.3 and
  on-device behavior remains **Needs human verification**.
- Prowlarr is user-run; no managed sidecar in v1 (H4, 2026-12-27).

## 7. Persistence and secrets (T1.3, ADR-0008)

- `crates/swarm-store` owns the `Store` and `SecretStore` seams. `Store` is an
  async, object-safe repository trait (`Arc<dyn Store>` in `swarm-core`)
  covering torrent metadata, queue order, labels, JSON settings, search
  history, and playback positions; callers supply all `*_ms` timestamps so the
  store never reads the system clock.
- `SqliteStore` runs bundled SQLite (`rusqlite` 0.44) on Tokio's blocking
  pool over one mutex-guarded connection. File databases use WAL,
  `synchronous = FULL`, foreign keys, `secure_delete`, and a 5 s busy timeout;
  multi-row changes such as queue reordering and label replacement are single
  transactions.
- Schema migrations are forward-only and versioned through
  `PRAGMA user_version` (currently 3: torrents with queue position and
  cumulative `uploaded_bytes`/`downloaded_bytes` totals, settings, search
  history, playback positions, labels and torrent-label links, all `STRICT`).
  Each migration runs atomically with its version bump; databases from a
  newer build fail with `SchemaTooNew` and are not modified.
- Opening checks the SQLite header and `PRAGMA integrity_check` before
  migrating. Unusable databases and orphaned WAL/SHM/journal sidecars are
  renamed to a free `<name>.corrupt[.N]` sibling (never overwritten) and a
  fresh database is created; `OpenReport` reports the outcome and the log
  entry carries only the reason token.
- Secrets never live in SQLite. `SecretStore` stores API keys in the desktop OS
  keychain through `keyring-core` plus `windows-native-keyring-store`,
  `apple-native-keyring-store`, and `zbus-secret-service-keyring-store` 2
  (zbus 6.9 on Linux); all calls run on the blocking pool, errors are redacted
  tokens, and setting keys that name secret material are rejected. Search
  settings persist as the non-secret `settings.search.v1` JSON section, while
  Prowlarr and Torznab API keys live only in `SecretStore` under
  `prowlarr.api_key` and `torznab.api_key`. On Android, T7.1 implements the
  same `SecretStore` trait with `AndroidSecretStore` over the native platform
  plugin: AES-256-GCM under a non-exportable AndroidKeyStore key (key name as
  AAD, random 12-byte IV, 128-bit tag), Base64 stored in app-private
  `swarm_secrets` SharedPreferences. There is no plaintext fallback: Keystore
  or storage failures reject and map to stable `SecretError`s; secrets never
  enter SQLite or logs. The Android workspace is `<root>/swarm` with
  `downloads/`, `session/`, and `swarm.sqlite3`, preferring the app-specific
  external files directory while external storage is mounted and non-empty
  and falling back to app-private `Context.getFilesDir()`; exporting completed
  downloads to shared storage via MediaStore/SAF remains a follow-up.

## 8. Core services (T1.4, ADR-0009)

- `crates/swarm-core` sits between the engine and store seams and depends on
  `swarm-domain`, `swarm-engine`, and `swarm-store`; no third-party engine or
  store type appears in its public API. Pure modules own the rules:
  `QueueManager` (two independent slot classes for downloads and seeds, stable
  queue order, force-start bypassing limits, download→seed reclassification,
  exact-permutation reorder, over-limit release from the highest queue position),
  `SpeedSchedule` (validated weekly local-time windows, half-open with
  midnight wrap and full-day windows), `SeedGoal`/`SeedTimer` (ratio in integer
  hundredths, accumulated seeded time excluding paused time, pause or remove
  keeping files), `CompletionActions` (notify, open folder, optional
  argument-vector program off by default), and `SettingsService` (versioned
  JSON sections for queue, speed, seeding, completion, network, paths, advanced,
  UI, and watch settings, plus per-torrent seed-goal and limit override maps,
  with per-section default fallback and validation before persistence).
- `Core` is a handle to one actor task that exclusively owns queue state,
  torrent runtimes, settings, and coalescing buffers. Commands use a bounded
  `mpsc` channel (capacity 64) with oneshot replies; events use a bounded
  `broadcast` channel (capacity 64). Time and local weekday/minute come from
  the injected `Clock` (`SystemClock` via `jiff`, `ManualClock` under
  `testing`).
- Events: state transitions, completion, removal, and speed-limit changes are
  emitted immediately; `StatsUpdated` batches all managed torrents at most once
  per 250 ms (≤ 4 Hz), shares one `Arc<[TorrentStatsSnapshot]>` across
  subscribers, and suppresses unchanged snapshots; structural mutations also
  emit `TorrentsChanged { at_ms }` (T6.4, ADR-0024). `TorrentCompleted`
  carries the configured completion actions for the platform shell to execute
  and fires once per torrent, before a goal-driven `TorrentRemoved` in the same
  sample.
- Startup: load settings, reconcile store rows with engine torrents (prune
  stale rows and adopt unknown engine torrents, reported in `StartupReport`),
  rebuild the queue in persisted order, pause engine-active restored torrents
  so the queue is the only authority, apply effective speed limits, then
  reconcile queue and goals. Background sampling runs on a cancellable task
  (default 250 ms; disabled in options or driven manually via `sample`).
- Shutdown: idempotent, serialized `Core::shutdown` cancels the token, joins
  the sampling task, persists queue order, and only then shuts the engine down;
  a store failure is still reported after the engine has been shut down.
- Phase 3 core services (ADR-0013): settings now cover queue, speed, seeding,
  completion, network, paths, advanced, UI, and watch sections plus versioned
  per-torrent seed-goal and rate-limit override maps; `Core` also serves
  metadata/URL preview, torrent creation, per-torrent labels (case-insensitive
  canonical set stored through the existing label tables), tracker edits, file
  selection, queue reordering, and detail queries (including BEP 19 web-seed
  state and verified byte telemetry). The 250 ms sample loop records
  per-torrent and global speed history (one sample per second, capacity 120),
  scans the configured watch folder at most once every 2,000 ms (at most 16
  top-level `.torrent` files of 1 byte to 16 MiB per scan, added once per
  `path|length|mtime` key), applies per-torrent rate limits and seed goals,
  persists cumulative upload/download totals (schema V3) and uses cumulative
  downloaded bytes for ratios/global stats, and runs the interface-drop kill
  switch (pausing active torrents while the bound interface is not
  operationally up and resuming them after it returns; unknown/error interface
  state counts as down). Shared DTO/error conversions for `swarm-ipc` map core
  and engine validation rules to stable `details.field` + `details.rule`
  tokens.
- Phase 4 search orchestration (T4.4, ADR-0014): `SettingsService` persists
  `settings.search.v1` (`SearchSettings`) with Internet Archive enabled by
  default and Torrents-CSV, Prowlarr, and generic Torznab disabled by default;
  optional Prowlarr/Torznab URLs are required when enabled and validated
  (`http`/`https`, no embedded credentials, length cap). `Core::search`
  validates the query, runs the enabled providers concurrently, cancels and
  supersedes any in-flight search, reports per-provider status
  (`ok`/`partial`/`failed`/`disabled`/`not_configured`, degraded indexers,
  retry-after), deduplicates by validated v1 info hash (highest seeders
  representative replaces the entry wholesale; provider and source-label lists
  merge, capped at eight labels; releases without an infohash never merge),
  caps each provider at 50 results and the aggregate at 200, and stores only
  the latest completed result set. Downloads pass the opaque
  `(provider, result_id)` pair back: the core resolves the stored validated
  release, re-checks that the provider is still enabled and configured,
  re-fetches through the provider's validated download path (magnet or
  same-origin `.torrent` with content-type, size, and info-hash validation),
  and adds it through the normal `Core::add` path. Prowlarr
  (`prowlarr.api_key`) and Torznab (`torznab.api_key`) keys are read from
  `SecretStore` per operation via `Core::start_with_secrets`; key writes
  validate and store, clears are idempotent, connection tests check the
  persisted URL/key, and provider status exposes only a `key_configured`
  boolean.
- Completion actions are configuration plus a typed event here; native
  execution (notifications, opening folders, spawning the configured program)
  belongs to the platform shell (T6.1/T7.1). Persistent per-torrent overrides
  and seeding controls are implemented in T3.3.
- Phase 7 T7.1 mobile transfer gate (ADR-0003): `MobileSettings
{wifi_only, battery_aware}` persists as `settings.mobile.v1` (both toggles
  off by default). `MobileConditions` carries network metering/connectivity,
  charging/saver/battery percent, and available storage, with a fail-closed
  default (metered, not charging, unknown battery and storage). The pure
  policy reports blockers: `wifi_only` (enabled and metered or disconnected),
  `battery` (enabled and discharging below 20%, saver without charging, or
  unknown battery), and `low_storage` (free bytes below 256 MiB regardless of
  toggles). Charging always allows battery; toggles off still stop transfers
  below the storage floor to protect user data. `Core::set_transfer_conditions`
  applies the gate immediately, pausing active torrents while blocked and
  resuming queue-eligible ones when cleared without overriding user pauses,
  and `Core::transfer_work`/`pause_all`/`resume_all` serve the Android mobile
  controller actor (`apps/app/src-tauri/src/mobile.rs`).

## 9. CLI harness (T1.5)

- `crates/swarm-cli` is a binary harness that wires `LibrqbitEngine`,
  `SqliteStore`, `SystemClock`, and `Core` together for integration/e2e tests
  and debugging without a UI. Normal commands (`add`, `list`, `stats`,
  `pause`, `resume`, `force-start`, `limits`) operate on a persistent state
  directory (`--state <DIR>`, default `<system temp>/swarm-cli`) containing
  `swarm.sqlite3`, `downloads/`, and engine persistence under `engine/`.
  `add` accepts a `.torrent` path, magnet link, or HTTP(S) URL, plus
  `--folder` and `--force-start`; `limits` reads or updates queue limits
  (`--max-downloads`, `--max-seeds`) and normal speed limits (`--download-bps`,
  `--upload-bps`). Every command starts the core (restoring persisted state),
  executes one operation, and shuts down in core teardown order.
- `swarm-cli scenario` is the scripted CI acceptance scenario: it builds a
  deterministic two-file torrent from pattern data, serves its tracker over
  loopback (`TestServer`), seeds it in-process (`TestSeeder`), starts a
  loopback-only engine with a fresh SQLite store in that workspace and
  `Core` (background sampling enabled), adds the local torrent through
  `Core::add`, waits with a bounded 60 s deadline for `Seeding` with full
  progress and a matching `CoreEvent::TorrentCompleted`, verifies both
  downloaded files against the deterministic pattern and SHA-256 digests, and
  prints a `scenario: PASS` marker. Its RAII temporary workspace is removed on
  exit; engine, seeder, and test server are shut down and joined before
  cleanup. Output never echoes unsanitized torrent names (control characters
  are replaced) and scenario errors map to stable stage/kind tokens only.
- `crates/swarm-cli/tests/scenario.rs` runs the compiled binary for the
  loopback scenario, `--help`/usage exit codes, and persistence of `limits`
  across separate invocations, with unit tests in `src/main.rs` covering
  argument parsing, path validation, and display sanitization.
- `swarm-cli soak` and the internal `swarm-cli soak-worker` command implement
  the T9.3 soak/chaos harness (§23, ADR-0026, `docs/runbooks/soak.md`). The
  short 15 s / 4 torrent verification run is covered by
  `crates/swarm-cli/tests/soak.rs`; its plan/clock/manifest/status logic has
  unit tests in `src/soak.rs`.

## 10. UI design system and component gallery (T2.1/T2.2, ADR-0008, ADR-0010)

- `packages/ui` (`@swarm/ui`) owns the M3 Expressive design system. Tokens are
  regenerated from one seed by `packages/ui/scripts/generate-tokens.mjs` and
  committed (`tokens.css`, `roles.generated.ts`, `motion.generated.ts`);
  `tokens:check` fails on drift. Colors, shapes, type scale, elevation, state
  layers, spring motion (`linear()` easing + settle durations) and the
  self-hosted Roboto Flex variable font are consumed only through custom
  properties; ESLint `swarm/no-hardcoded-design-values` rejects literal colors
  and radii outside generated token files and tests.
- 37 Svelte 5 rune components cover buttons, button groups, split buttons,
  FAB/FAB menu, icon buttons, chips, switch, checkbox, radio group, slider,
  text fields, search bar/view, menus, dialogs, bottom/side sheets, snackbar,
  tooltip, tabs/TabPanel, adaptive navigation bar/rail/drawer, toolbars, app
  bars, lists, cards, virtualized data table, flat/wavy linear and circular
  progress, morphing loading indicator (plain/contained, 30 fps fallback) and
  carousel. Shared attachments in `packages/ui/src/lib/internal/attachments.ts`
  implement modal focus trapping/restoration and roving toolbar focus; overlay
  and input components accept all user-facing strings as props.
- Progress and loading indicators are SVG-only: `progress/geometry.ts` builds
  stroked, round-capped sine centre lines for wavy linear and circular
  indicators (flat indicators are straight strokes), `progress/schedule.ts`
  schedules phases, and `MorphingLoader` morphs M3E shapes with a `FramePacer`
  that drops from 60 to 30 fps under sustained slow frames. Reduced motion
  renders static shapes/captions and static centre lines instead of animation.
  The global reduced-motion rule in `packages/ui/src/lib/styles/base.css`
  collapses animations to 0.01ms and disables CSS transitions outright with
  `transition: none !important` rather than setting only a 0.01ms
  `transition-duration` on `*`; the latter composes with the initial
  `transition-property: all` and starts real transitions on every property
  change, including inherited `font-size`/`color`, which makes computed styles
  lag a frame (the 200% text-scale Playwright check caught the stale 16px
  value before the next frame). Progress and switch geometry come from
  component tokens (`--md-comp-progress-*`, `--md-comp-switch-*`).
- `Menu` is `position: fixed` and anchored by a mount-time attachment that
  positions and focuses synchronously (checked item, first enabled item, or the
  menu), clamps/flips inside its containing block, mirrors RTL start/end, and
  restores focus to the trigger on close; no `visibility` toggling is involved,
  which keeps keyboard focus reliable under reduced motion. The Tauri CSP adds
  `style-src-attr 'unsafe-inline'` for Svelte `style:` directives while
  keeping `script-src 'self'` and `style-src 'self'`.
- `DataTable<Row>` renders a windowed set of fixed-height rows inside a
  scrollable viewport with `role="grid"`, `aria-rowcount`/`aria-rowindex`,
  roving `tabindex`, RTL-aware grid keyboard navigation, header sorting and
  row activation. Optional single-row selection (`selectedIndex`, `onrowselect`)
  adds `aria-selected` state; the Torrents screen uses it for the selected
  torrent and its detail sheet.
- The `/gallery` route composes sections in `apps/app/ui/src/lib/gallery/`
  (foundations, actions, inputs, overlays, layout, data) with shared token-only
  styles and legal sample data (1,000 Linux ISO entries, Blender open movies).
  Playwright verifies the gallery with axe in light/dark/AMOLED and
  comfortable/compact and LTR/RTL combinations, eight visual baselines, and
  interaction flows for selection, controls, tabs, dialogs/sheets/menus,
  search, snackbars/tooltips, carousel/navigation/list and the data table.
  `scripts/check-production-bundle.mjs` fails the production build if dev-only
  mock IPC markers leak into `build/`.

## 11. App shell, IPC runtime, and i18n (T2.3, ADR-0011)

- Routing is a client-rendered SvelteKit SPA (`ssr = false` in
  `src/routes/+layout.ts`). The root layout imports `@swarm/ui/styles.css` and
  awaits `initIpc()` before rendering. The `(app)` route group wraps Torrents
  (`/`), Search (`/search`), Settings (`/settings`), and Diagnostics
  (`/diagnostics`) in the adaptive shell (`(app)/+layout.svelte`):
  `Navigation`, `AppBar`, main content, the appearance `SideSheet`, and
  `ErrorToastHost`. The `/gallery`
  showcase stays outside the shell for full-bleed visual baselines and links
  back to the app. The Phase 2 placeholder Home screen was replaced by the
  Torrents screen in T3.1.
- The shell chooses navigation bar, rail, or drawer from Material 3 window
  size classes computed from `window.innerWidth` (`compact` ≤ 599 px, `medium`
  600–839 px, `expanded` ≥ 840 px; `lib/layout/windowSize.ts`) and updates on
  resize. Navigation targets use SvelteKit's typed `resolve()` route IDs.
- Appearance preferences (theme, density, direction) persist in
  `localStorage` under `swarm.appearance` (`lib/state/appearance.svelte.ts`),
  tolerate malformed or blocked storage, apply through
  `applyDesignAttributes` on `<html>`, and are inherited by the gallery as its
  fallback appearance before query parameters. Phase 3 makes the Rust-persisted
  `settings.ui.v1` value the durable source of truth: `lib/state/uiAppearance.ts`
  reconciles the local copy on startup (a pre-Phase-3 local choice migrates once
  when the core still holds defaults; otherwise the core value wins) and
  persists every change through the UI-settings command.
- `lib/ipc/index.ts` is the only UI module that calls Tauri commands.
  `initIpc()` selects the real Tauri transport when `isTauri()` is true; in a
  plain browser it dynamically imports `mock.ts` only when
  `import.meta.env.DEV || import.meta.env.MODE === "mock"`, and otherwise
  reports `unavailable`. Because the condition is compile-time constant in
  production, the mock chunk is not emitted; `scripts/check-production-bundle.mjs`
  enforces this (`swarm-mock-ipc`, `installMockIpc`, `mockIPC` markers).
  `pnpm build:mock` intentionally includes the mock. `mock.ts` reproduces the
  Rust sample command validation, error envelope, snapshot/delta channel
  delivery, and response through `@tauri-apps/api/mocks`.
- `lib/state/sample.svelte.ts` projects command runs into a `SampleStore`
  (projection, last run, running flag, typed error), ignores concurrent runs,
  marks the projection `stale` on failure, and reports errors. `ErrorToastStore`
  keys alerts by error `code`, merging repeats by incrementing a count and
  moving the entry to the end of the queue so it stays the latest visible
  toast; `ErrorToastHost` renders the latest entry in a `role="alert"`
  `Snackbar`.
  Error `message_key` values resolve through the i18n catalog
  (`lib/i18n/messages.ts`) with an `error.ipc.internal` fallback.
- `lib/i18n/index.svelte.ts` provides ICU `t()`/`formatNumber()` over typed
  English message keys; all shell, torrent management, settings, diagnostics,
  and gallery strings live in the catalog rather than in components or Rust.
- Overlay components (`SideSheet`, `Dialog`, `BottomSheet`) use `<div>`
  wrappers for their internal headers so dialogs do not introduce duplicate
  banner landmarks.

## 12. Phase 3 torrent management (T3.1–T3.6, ADR-0013)

- **Desktop wiring:** `apps/app/src-tauri/src/state.rs` (`AppState`) opens
  `swarm.sqlite3` under the app data folder (`SWARM_DATA_DIR` overrides it for
  isolated verification), loads persisted settings, resolves the download root
  (settings override or `USERPROFILE/Downloads` on Windows, `HOME/Downloads`
  elsewhere, temp fallback), starts the librqbit engine with
  `engine_config_from_settings` (listen port, discovery flags, proxy, interface
  binding, limits, persistence under `<data>/engine`), and starts `Core::start`.
  Startup failure shuts the engine down before returning the `AppError`; on
  `RunEvent::Exit`, `lib.rs` runs `core.shutdown()` so queue order and engine
  state flush gracefully. `tauri.conf.json` sets `dragDropEnabled: false` so the
  webview delivers HTML5 file drops to the Torrents screen.
- **Torrents screen** (`lib/features/torrents/`): the virtualized `DataTable`
  list with search/filter/selection, pause/resume/force-start/force-recheck/
  remove (with a keep-data choice) toolbar actions, queue move up/down, label
  filter, drag-and-drop and clipboard .torrent/magnet/URL handling, and the Add
  dialog (File, Magnet, URL tabs; metadata preview; per-file selection and
  priority tiers; save path; start-paused/force-start; labels).
  `CreateTorrentDialog` builds a `.torrent` from a folder/file with name,
  trackers, piece length, output path, and a BEP 27 Private torrent checkbox.
  `LabelDialog` assigns labels. The Downloaded detail value shows cumulative
  downloaded bytes, while selected progress is counted per selected file so a
  skipped file sharing a boundary piece never pushes progress past 100%.
- **Details sheet** (`TorrentDetailsSheet.svelte`): General, Files (select/skip
  plus priority tier selects, with progress and sizes), Peers (flags, pieces
  have/total, rates), Trackers (add/remove/edit; async re-add; per-tracker
  announce state/error), Pieces (have-bitfield grid with peer-availability
  shading, summary and legend), and Speed (SVG speed graphs backed by the
  core's 1 s history samples with textual summaries). Per-torrent limits and
  seed goal editors validate through the core. The General tab lists BEP 19 web
  seeds when present (validated URL, localized state token
  `idle`/`downloading`/`backing_off`/`disabled`, and verified bytes written to
  disk) from `TorrentDetailsDto.webSeeds`. Speeds and progress use
  `lib/format.ts`; projections live in `lib/state/torrents.svelte.ts`,
  `lib/ipc/torrentProjection.ts`, and `lib/state/settings.svelte.ts`.
- **Settings screen** (`lib/features/settings/`): Connection (listen port/mode,
  proxy, interface binding, kill switch, DHT/trackers/LSD/UPnP), BitTorrent,
  Speed limits (normal limits and the weekly alternate-speed schedule), Queue,
  Seeding goals, On completion, Paths and watch folder, Search (provider
  toggles, Torrents-CSV notice, optional Prowlarr/Torznab URLs, write-only key
  fields with configured indicators, Save/Clear, and Test connection),
  Desktop integration (start-on-login and hide-to-tray immediate-persist
  switches on desktop, an explicit platform note on Android; T6.1),
  Appearance, Advanced, and Labels. Every field is validated in the
  core/engine; input errors arrive as `details.field` + `details.rule` and
  render inline next to the field, while engine-construction settings note
  "Restart required to take effect."
- **Engine gaps:** Phase 3 closes the deferred gaps through core-side work and
  small documented vendored patches (ADR-0013): proxy fail-closed handling
  (listener/uTP/UPnP, DHT, LSD, and UDP trackers disabled, proxied TCP peer and
  HTTP tracker/metadata traffic), per-file priority tiers, tracker announce
  status/errors, peer flags/rates, per-piece availability, create-torrent
  private flag, Windows interface binding, interface-drop kill switch, and
  persistent upload/download totals. BEP 19 web seeds land in T4.3 (ADR-0015).
  Remaining out-of-scope ADR-0002 items are explicit: MSE/PE encryption,
  v2/hybrid torrents, rarest-first, and SOCKS UDP proxying (UDP trackers are
  disabled under a proxy).
- **Testing:** `apps/app/ui/e2e/phase3.spec.ts` and `phase4.spec.ts` (mock IPC
  flows plus axe), `apps/app/ui/e2e/performance.spec.ts` (2,000 synthetic
  rows, 60 fps scroll budget), `crates/swarm-core/tests/phase3_e2e.rs`
  (real-core add → download → pause → resume → restart → seed-to-ratio →
  remove-with-data over loopback), `crates/swarm-engine/tests/{management,phase3_gaps,proxy,web_seeds}.rs`,
  and real-desktop Windows evidence under `docs/reviews/phase-3/`. The
  `performance` Playwright project runs only the performance spec (separate
  from the default `chromium` project).

## 13. Phase 4 search (T4.1–T4.5, ADR-0014, ADR-0015)

- **Providers and defaults:** `swarm-search` implements the `SearchProvider`
  seam with four providers: Internet Archive (enabled by default), Torrents-CSV
  (disabled by default behind an explicit third-party notice), and optional
  user-configured Prowlarr and generic Torznab (both disabled by default).
  Search is strictly user-initiated; the app bundles no indexer definitions or
  tracker lists and performs no background search, crawling, feed polling, or
  "discover" surface.
- **Fail-closed transport:** one shared HTTP client builder for provider and
  torrent-download requests disables implicit system/environment proxies
  (`no_proxy()`), accepts only an explicit SOCKS5/SOCKS5h proxy, binds the
  configured interface and fails when unavailable, filters DNS/literal targets
  to public addresses while allowing the configured provider origin under a
  same-origin policy, revalidates every redirect, and caps response size,
  content type, and redirect hops with timeouts, bounded jittered retries, and
  cancellation. Provider URLs are validated as `http`/`https` origins without
  embedded credentials; Prowlarr sends its key only in the `X-Api-Key` header
  to the configured origin and strips `apikey` from proxy URLs; Torznab rejects
  stored credentials in result URLs and adds `apikey` only at request time.
- **Untrusted data:** provider titles are sanitized to plain text (control and
  bidi characters stripped, length capped, rendered as text with no `{@html}`);
  hashes, sizes, category ids, item counts, XML depth/attributes, and bencode
  torrents are bounded and validated. Download sources are restricted to valid
  magnets or same-origin configured-provider/constructed Internet Archive URLs
  (ADR-0014). Prowlarr/Torznab errors are redacted to stable tokens, and secret
  values or raw provider bodies never reach settings, logs, errors, or DTOs.
- **Web seeds:** T4.3 vendors `librqbit-core` 9.1.0 and ports the minimal BEP 19
  subset of upstream rqbit PR #739 into `vendor/librqbit` (`url-list`/`ws=`
  parsing with bounds and dedupe; web-seed workers with piece reservation,
  range requests, padding zeros, hash verification, `Retry-After` backoff,
  hash-failure disable; live-state spawn and pause/delete cancellation). The
  `swarm-engine` web-seed HTTP client applies the same fail-closed
  proxy/interface/DNS/redirect/timeout policy, allows plain `http://` seeds with
  hash integrity and no credential headers, and never contacts seeds for
  private torrents or private targets. Web-seed telemetry exposes each seed's
  validated URL, worker state (`idle`/`downloading`/`backing_off`/`disabled`),
  and verified bytes through `TorrentEngine::web_seeds` → `Core::web_seeds` →
  `TorrentDetailsDto.webSeeds`; the details General tab renders the list with
  localized states and byte counts. The real-desktop run confirmed all three
  `url-list` entries and 2,760,700 bytes delivered by the HTTPS seed.
- **Settings and secrets:** `settings.search.v1` (`SearchSettings`) persists
  provider toggles and optional URLs. Keys live only in `SecretStore` under
  `prowlarr.api_key` and `torznab.api_key`; IPC key commands are write-only
  (set, clear, boolean `keyConfigured` status), and keys never cross IPC back
  to the UI.
- **IPC:** `crates/swarm-ipc/src/search.rs` defines and tests the DTOs and
  conversions (`SearchRequestDto`, `SearchResponseDto`, `SearchSettingsDto`,
  `SearchProviderInfoDto`, `ConnectionInfoDto`, `DegradedIndexerDto`), exported
  to TypeScript by `just bindings`. `TorrentDetailsDto` also carries
  `webSeeds` (`WebSeedDto { url, state, downloadedBytes }`) from the
  `torrent_details` command. `apps/app/src-tauri` forwards the 11 search
  commands and `AppState` starts the core with the desktop `SecretStore`.
- **UI:** the `/search` route (`lib/features/search/`) provides a debounced
  (300 ms) search field, in-flight cancel, provider and category filters, sort
  by seeders/size/age, defensive infohash dedupe, provider health badges,
  per-provider failure banner, idle/loading (`MorphingLoader`)/empty/error/
  needs-setup/filtered-empty states, and one-tap Download (no Stream button
  before Phase 5). Results render titles as plain text with clamped wrapping and
  show provider/source labels, size, seeders, age, and magnet/torrent kind;
  `searchView.ts` holds pure filter/sort/dedupe helpers with unit tests. The
  Settings **Search** section exposes provider toggles, the Torrents-CSV notice,
  optional Prowlarr/Torznab URLs, write-only key fields with configured
  indicators and Save/Clear actions, and **Test connection**. The mock IPC
  (`lib/ipc/mock.ts`, excluded from production builds) mirrors the search
  contract with deterministic query triggers (`empty`, `partial`, `unavailable`,
  `hostile`/`malicious`, `slow`) and boolean-only key status. The Phase 4
  design review (30 screenshots in `docs/reviews/phase-4/design-review/`) fixed
  compact Search overflow, wrapping horizontal `RadioGroup` options,
  constrained `TextField` fields, a single-message filtered-results summary,
  and raw unknown provider-error tokens; compact Search/Settings and 200%
  text-scale overflow checks are Playwright regressions.
- **Tests and evidence:** `swarm-search` has 35 unit/loopback-stub/fixture tests;
  `swarm-core` has 70 unit tests (including search orchestration, settings
  validation, key errors, dedupe, cancellation, download resolution, and
  web-seed forwarding) plus `phase3_e2e`; `swarm-ipc` has 19 unit tests;
  `swarm-app` has 5 `ipc_roundtrip` tests; `swarm-engine` has four synthetic
  web-seed integration tests including telemetry state/byte accounting; the UI
  has Vitest coverage for search view/store, settings, errors, web-seed state
  labels, and mock IPC (150 app tests / 19 files, plus 169 `@swarm/ui` tests);
  Playwright `e2e/phase4.spec.ts` covers ten search/Settings scenarios including
  axe checks, compact viewport overflow, and 200% text scale; the full Chromium
  suite (48 tests) plus the two-test `performance` project pass. Manual live
  checks and the real-desktop Windows Internet Archive download (31/31 checks)
  are recorded in `docs/reviews/phase-4/README.md`; live Prowlarr/Torznab and
  manual screen-reader testing remain **Needs human verification**.

## 14. Phase 5 streaming and playback (T5.1–T5.6, ADR-0016–ADR-0020)

- **Loopback stream server (T5.1):** `swarm-stream::server` binds
  `127.0.0.1:0`, issues 64-hex per-session tokens, caps active sessions at 32,
  and validates `Host`/`Origin`/`Sec-Fetch-*` strictly: exact single `Host`;
  a missing `Origin` is allowed, a present `Origin` must be the single loopback
  or Tauri application origin (duplicate/bad origins `403`); `Sec-Fetch-*`
  headers are checked only when present (`no-cors` media destinations
  `video`/`audio`/`track`/`empty`, or `cors` with `video`/`audio`/`track` and
  a validated origin); only `GET`/`HEAD` are allowed (other methods/`OPTIONS`
  `405`). Validated origins get an exact `Access-Control-Allow-Origin` echo
  with `Vary: Origin` (no wildcard/credentials) because WebView2 loads
  `<video crossorigin="anonymous">` and its `<track>` children in CORS mode
  (ADR-0016 amendment). It serves only the registered file with
  `200`/`206`/`416`/`HEAD` Range handling, `Accept-Ranges: bytes`,
  `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, a 64 KiB
  bounded body with backpressure, and reader drop on client disconnect.
  `swarm-engine::open_stream` requests read-ahead plus a tail-index window for
  `.mp4`/`.m4v`/`.mov`/`.mkv`/`.webm` through the vendored librqbit
  `StreamOptions` extension (current piece → tail window → forward read-ahead).
- **Subtitle pipeline (T5.2):** sidecar discovery detects `.srt`/`.vtt`/`.ass`
  siblings (case-insensitive, language suffixes up to 16 ASCII characters,
  capped at 16 tracks and 4 MiB per file), decodes with BOM/strict UTF-8 plus
  `chardetng`/`encoding_rs` fallback, rejects binary/oversized input, converts
  SRT/ASS to bounded WebVTT (cue/time/markup caps, ASS override stripping), and
  validates WebVTT before serving. The `subtitle_convert` `cargo-fuzz` target
  lives in `fuzz/` (with committed `fuzz/Cargo.lock`); CI runs a bounded 60 s
  smoke run with `cargo fuzz`. T9.1 expanded `fuzz/` to nine targets covering
  every §5.3 parser, and the nightly matrix verified all nine for 3,600 s each
  (see §22).
- **Playback orchestration (T5.3–T5.6):** `swarm-core::PlaybackManager` owns the
  lazy stream server, one active playback session, playlist construction in
  natural episode order, resume-position and watched (≥ 90%) persistence
  (throttled to 5 s, a 1 s position delta, or structural changes through the
  existing `Store` playback rows), sidecar subtitle registration, backend
  polling/control, autoplay-next on `ended`, and validated external handoff.
  `swarm-stream::playlist` owns pure natural-sort/resume/watched rules;
  `swarm-stream::player` defines the `PlayerBackend` seam; `swarm-stream::
external` builds direct `Command` argument arrays (`explorer.exe`, `open`,
  `xdg-open`) with no shell interpolation and rejects control characters,
  leading dashes, relative paths, and targets outside the output root.
- **Tier 1 UI (T5.3):** `PlaybackOverlay.svelte` renders a custom M3E control
  surface over `<video>` (no native `controls`) with play/pause, seek, volume,
  track menus reported by the media element, and status/availability messaging.
  Buffering that coincides with incomplete piece availability or a missing
  play-position piece shows "waiting for pieces" rather than a spinner.
  Unsupported or decode errors offer "Open externally" using the validated
  `playback.external` command without closing the active session. Non-Tier 1
  backends render backend-reported status/availability/tracks and dispatch
  controls through `playback.control`.
- **Tier 2 backends (T5.4):**
  - **Android Media3 (`plugins/player-android`, ADR-0019):** Rust `Player` handle
    and `Media3Backend` adapt Media3 to `PlayerBackend` with typed
    load/control/track/error DTOs; Kotlin `Media3Plugin` runs ExoPlayer on the
    main looper, polls state every 200 ms, exposes embedded track ids and
    resolves sidecar ids `sidecar-<n>` without adding sidecars to reported
    `tracks`, and draws video in a top-aligned native stage covering 45% of
    the display height with a `TextureView` plus a plain-text subtitle cue
    overlay (T7.2 slice e, §20.5). A plugin-scoped
    `SwarmFileProvider` handles local-file external intents and
    `swarm_player_network_security_config.xml` enables cleartext only for exact
    `127.0.0.1`/`localhost`.
  - **Windows libmpv (`plugins/player-windows`, ADR-0020, supersedes
    ADR-0018):** runtime-loads `libmpv-2.dll` (API major 2) from
    `SWARM_LIBMPV_PATH`, beside the executable, or `resources/` beside it. When
    it loads, `WindowsPlayer` handles every Windows playback session; when
    absent/incompatible, Tier 1 remains. Each session owns libmpv in an
    owned borderless popup (`SwarmLibmpvSurface`, `WS_EX_TOOLWINDOW |
WS_EX_NOACTIVATE`, hit-test transparent, no activate) placed from the
    UI-reported `.player__stage--native` rectangle via `playback_surface`
    (CSS → screen using client rect + DPI). A 120 ms poller reads mpv probe
    properties and an event thread handles `FileLoaded`/`PlaybackRestart`/
    `EndFile`; stop hides the popup immediately and a reaper thread calls
    `mpv_terminate_destroy` then destroys the popup on the UI thread. Playback
    while pieces are missing maps loaded+seeking/paused-for-cache to
    `Buffering` ("waiting for pieces"). `keep-open=yes` makes polled
    `eof-reached` the authoritative EOF signal. `unsafe` is confined to
    `mpv.rs`/`window.rs`. The pinned shinchiro DLL is GPLv3-covered and
    compatible with Swarm's GPL-3.0-or-later; bundling it in a release requires
    GPLv3 text/notices and a source offer (ADR-0020).
  - Backends report their own track capabilities; the UI does not call
    `canPlayType` to decide capabilities.
- **Playback state machine and threading:**
  - Core session status flows `idle → loading → playing ⇄ paused`, with
    `buffering` during missing pieces/restart, `ended` at EOF (or autoplay-next
    into the next playlist entry), and `error` on backend failure; closing or
    autoplay-next persists position/watched state and stops the backend and
    stream session. Tier 1 reports telemetry via `playback_report`; native
    backends are polled by the core and publish diff events on the coalesced
    playback broadcast (stats ≤ 4 Hz).
  - Windows threading: Tauri UI thread creates/destroys the popup via a
    dispatcher; each session has an event thread (mpv wait_event 50 ms), a
    poller thread (120 ms probe reads), and control calls that only issue
    non-blocking async mpv commands under a handle read lock; a detached reaper
    takes the write lock, terminates libmpv, and dispatches popup destruction
    (`reap` never blocks the UI thread or Tauri commands). Surface updates are
    synchronous and touch only the last-rectangle state.
  - Android threading: Tauri mobile plugin commands hop to the main looper via
    `FutureTask` with a 10 s timeout; Rust `Media3Backend` keeps a cache plus a
    cancellable 200 ms poller joined on stop; core sampling coalesces events.
- **IPC and UI data flow:** `crates/swarm-ipc/src/playback.rs` defines and
  validates the playback DTOs, control intents, telemetry reports, playlist
  entries, external handoff, and `PlaybackSurfaceRectDto` (camelCase,
  `deny_unknown_fields`, finite/bounded). `apps/app/src-tauri` forwards the 9
  playback commands, keeps playback events off the torrent delta channel, and
  launches only `swarm-stream`-validated external targets. The playback
  projection (`state/playback.svelte.ts`) enforces strict envelope sequencing
  and protocol version, reconnects after gaps, and the mock IPC
  (`lib/ipc/mock.ts`) mirrors the playback contract for browser tests.
- **Tests and evidence:** `swarm-stream` has 19 lib tests (server, subtitle,
  playlist, player seam, external construction, proptest properties) plus 5
  server integration tests; `swarm-core` has 87 lib tests including Tier 1
  report/control/playlist/persistence/external validation plus `phase3_e2e`;
  `swarm-ipc` has 29 tests; `tauri-plugin-player-android` has 5 desktop host
  tests; `tauri-plugin-player-windows` has 10 platform-independent tests
  (`state.rs`); `swarm-app` has 8 `ipc_roundtrip` tests including playback
  subscribe/state/report/close/open/playlist/control/external validation and
  `playback_surface`; the UI has player overlay/view, playback store, mock
  playback, and Dialog clamp tests (see `docs/reviews/phase-5/README.md` for
  the final suite counts), plus Playwright `e2e/phase5.spec.ts` (2 scenarios).
  Verification evidence is in `docs/reviews/phase-5/`: real Windows desktop
  runs `tier1` 14/14, `libmpv` 33/33, `streaming` 12/12; Android emulator
  `full-results.json` 24/24; 21 design-review screenshots under
  `design-review/`. The remaining **Needs human verification** checklist is in
  `docs/reviews/phase-5/README.md`.

## 15. Phase 6 desktop polish (T6.1, ADR-0021)

- **Shell seams and plugins:** `apps/app/src-tauri/src/desktop.rs` owns shell
  state behind four narrow traits (`AutostartController`, `Notifier`,
  `TrayController`, `ActionRunner`) with fakes in unit tests;
  `desktop/platform.rs` (compiled only on Windows/macOS/Linux) is the only
  place naming Tauri plugin types. Desktop-only pins:
  `tauri-plugin-autostart` 2.7.0, `tauri-plugin-deep-link` 2.6.3,
  `tauri-plugin-notification` 2.8.1, `tauri-plugin-single-instance` 2.5.5,
  `tauri-plugin-window-state` 2.5.1 (`default-features = false`, all
  `Apache-2.0 OR MIT`). Single-instance registers first and forwards
  arguments plus working directory; it restores/focuses the main window.
  No JavaScript plugin capabilities are added in T6.1; T9.1 later removed all
  desktop ACL permissions from the default capability (`permissions: []`, §22).
- **Tray, notifications, autostart, close behavior:** the tray is built lazily
  from a blocking worker on the first `desktop_set_labels` call (Tauri
  tray/menu calls wait on the main thread); labels come from the UI catalog,
  are validated in Rust (`empty`/`too_long`/`control_chars`, 120-char tray
  labels, 240-char notification templates), and completion notifications wait
  in a bounded 16-entry queue until labels arrive; torrent names are stripped
  of control characters and rendered single-pass with a 512-char cap.
  `settings_set_desktop` reconciles the OS login item first and rolls it back
  if core persistence fails; failures return `desktop_autostart_failed` with a
  rule token. Closing the main window hides to the tray only when the tray
  exists and `hide_to_tray_on_close` is enabled; window state excludes
  `VISIBLE`.
- **External sources (`magnet:` / `.torrent`):** `tauri.conf.json` declares the
  `magnet` deep-link scheme and `.torrent` file association; startup
  arguments are parsed on all desktop platforms, `on_open_url` handles live
  links, macOS reads `get_current` once, and only Linux calls `register_all()`
  at runtime. Arguments are untrusted: magnets are normalized through
  `swarm-domain`, `.torrent` files are extension/size/regular-file checked and
  read on the blocking pool (8-entry path channel, 32-entry pending queue).
  The hub sends a `snapshot` (`seq = 1`) of pending sources on subscribe and
  live `source` events (`seq = 2+`); failed delivery resets the sequence and
  requeues. The UI projection keeps unconsumed sources across reconnects,
  rejects gaps/out-of-order/malformed envelopes by marking the stream stale,
  reconnects with a bounded delay, and hands the oldest source to the Add
  Torrent dialog (keyed remount per add session). The layout pushes labels on
  mount and locale changes and navigates to Torrents when a source arrives.
- **Completion actions:** the shell listens for core `TorrentCompleted` events
  and runs configured notify/open-folder/run-program actions; folder open uses
  `explorer`/`open`/`xdg-open`, program launch uses direct argument arrays and
  reaps child processes on a dedicated thread. No torrent-controlled text is
  interpolated into a shell.
- **Settings parity:** the Settings screen loads `app_platform` alongside
  settings. Desktop shows immediate-persist start-on-login and hide-to-tray
  switches (optimistic desired state, disabled while saving, revert plus
  localized error on failure); Android shows an explicit platform note with
  no dead controls. Android tray/notification/intent work remains T7.1/T7.2.
- **Tests:** `swarm-app` 14 lib tests (autostart reconcile, errors, external
  argument/file parsing, hub sequencing/requeue/limits, notification queue,
  label dispatch), 13 `ipc_roundtrip` tests (desktop settings/autostart
  rollback/failure, labels and close gating, external-source stream),
  `swarm-core` 88 lib tests (desktop settings round trip/default fallback),
  `swarm-ipc` 38 lib tests (desktop DTOs/validation/rendering), domain 40
  tests (canonical magnet URI); UI has new projection/store/label/Desktop
  section suites and extended mock/error/wrapper tests (27 files, 252 tests),
  plus `pnpm --filter @swarm/app typecheck`, root ESLint, and production build.
  Real OS integration checks remain **Needs human verification**.

## 16. Phase 6 packaging, licensing, and SBOM (T6.2, ADR-0022)

- **Installer metadata and resources:** `apps/app/src-tauri/tauri.conf.json`
  declares GPL-3.0-or-later, `licenseFile`, and explicit bundle resources
  `licenses/LICENSE` and `licenses/THIRD-PARTY-NOTICES.txt`; explicit resource
  files prevent the local `resources/libmpv-2.dll` from being packaged.
  Platform overlays `tauri.windows.conf.json` (MSI + NSIS, fixed WiX upgrade
  code, no downgrades, per-user NSIS), `tauri.macos.conf.json` (app + DMG,
  minimum macOS 10.13, hardened runtime), and `tauri.linux.conf.json` (deb,
  rpm, AppImage with media framework and AppStream metainfo) are merged by
  Tauri. The development-only `export_bindings` binary requires the opt-in
  `bindings` feature, so the default `cargo build --bins` used by
  `tauri build` and the Tauri bundler leave it out of installers (only
  `swarm-app` is shipped). `packaging/flatpak/dev.swarm.client.yml` builds a
  local Flatpak from the Linux `.deb`;
  `packaging/linux/dev.swarm.client.metainfo.xml` is the AppStream metadata.
- **License pipeline:** `about.toml`/`about.hbs` drive `cargo-about` 0.9.3 for
  Rust crates; `scripts/generate-licenses.mjs` combines that with
  `pnpm licenses list --json --prod` license files and writes the committed
  `docs/licenses/THIRD-PARTY-NOTICES.txt`. `just licenses-check` (part of
  `just check`/CI) fails when the report is stale. The About Settings section
  calls `third_party_notices`, which returns the compiled-in notices text and
  version; the dialog renders it as read-only plain text.
- **SBOM:** `scripts/generate-sbom.mjs` merges the normalized all-targets Rust
  `cargo-cyclonedx` 0.5.10 SBOM with production JavaScript components,
  rebuilding the JS dependency graph from `pnpm list --prod --depth Infinity
--json` so transitive edges are deterministic, sorts components and
  dependencies, validates reachability, derives the serial from the normalized
  content, and writes `dist/sbom/swarm-<version>.cdx.json` (gitignored).
  `just sbom-check` regenerates twice with `SOURCE_DATE_EPOCH=0` and compares
  bytes.
- **Build wrapper and CI:** `scripts/tauri-build.mjs` runs `tauri build` with
  `CARGO_BUILD_JOBS=2`, validates bundle sources (GPL metadata, license
  resources, no libmpv resource), and verifies expected artifacts per host OS.
  `just build` and `just release-dry-run` wrap it; CI installs `cargo-about`
  and `cargo-cyclonedx` for `just check` and has a manual/scheduled `package`
  matrix dry-run.
- **Flatpak platform:** `app_platform` reports `flatpak` on non-Android Linux
  when `FLATPAK_ID` is non-empty. The UI treats it as desktop for tray labels
  and external-source events, disables the start-on-login switch with a
  dedicated localized note, and `TauriAutostart` rejects enable/disable with
  `desktop_autostart_failed` rule `flatpak` while reporting `is_enabled=false`
  so startup reconciliation stays quiet.
- **Verification:** on the Windows host, `just licenses-check` (6 JS
  production packages, 519,329-byte report), `just sbom-check` (735,622 bytes,
  deterministic), and `just build` produced
  `Swarm_0.1.0_x64_en-US.msi` (10,817,536 bytes) and
  `Swarm_0.1.0_x64-setup.exe` (7,775,374 bytes); MSI extraction and the NSIS
  script include only `swarm-app.exe`, `licenses/LICENSE`, and
  `licenses/THIRD-PARTY-NOTICES.txt` (no `export_bindings.exe`, no
  `libmpv-2.dll`). `swarm-ipc` has 40 lib tests, `swarm-app` 14 lib tests and
  14 `ipc_roundtrip` tests, and the UI suites have 13 files/170 tests in
  `@swarm/ui` and 28 files/255 tests in `@swarm/app/ui`; bindings check,
  hygiene, secrets, typecheck, ESLint, Prettier, and production UI build
  passed. Details are in `PROGRESS.md`; macOS/Linux/Flatpak packaging, Flatpak
  linting, and signed installers remain **Needs human verification**.

## 17. Phase 6 signed updates T6.3 (ADR-0023)

- **Seam and ownership:** `apps/app/src-tauri/src/update.rs` defines the
  `UpdateBackend` seam (support/provisioning, check, download, install, clear)
  and a single owner actor (`UpdateActor`) with bounded channels (commands 64,
  completions 8, progress 8), cancellation tokens, and a join path on shutdown
  (`AppState::shutdown` shuts the updater down first). `tauri-plugin-updater`
  2.14.1 and `reqwest` stay inside the desktop adapter
  `apps/app/src-tauri/src/desktop/updater.rs`; third-party types never cross
  the seam. The plugin is registered from Rust on desktop only, after the
  deep-link plugin, with capabilities unchanged at T6.3 (no JS updater
  permissions; T9.1 later emptied the desktop capability, §22). The desktop adapter module is compiled only for
  Windows/macOS/Linux (`cfg(any(target_os = "windows", target_os = "macos",
target_os = "linux"))`), not for Android.
- **Provisioning (fail closed):** `SWARM_UPDATER_PUBKEY`,
  `SWARM_UPDATER_STABLE_ENDPOINT`, and `SWARM_UPDATER_BETA_ENDPOINT` are
  compile-time `option_env!` values, trimmed in memory. A build is `Ready` only
  when the pubkey is non-empty printable ASCII ≤ 256 bytes and at least one
  channel endpoint is a valid absolute `https` URL with a host, no
  credentials, no fragment, ≤ 2048 bytes, and no control/internal whitespace.
  Missing/whitespace-only and invalid values log fixed `*_missing`/`*_invalid`
  tokens only. `tauri.conf.json` carries `requireSignedVersion: true`,
  `allowDowngrades: false`, empty `pubkey`/`endpoints` and no
  `createUpdaterArtifacts` in the base config; signed release builds overlay
  `createUpdaterArtifacts: true` with secrets supplied by CI/operator
  (runbook §5). There is no channel fallback: selecting beta requires a beta
  endpoint and stable requires a stable endpoint, otherwise the action fails
  closed with `update_unconfigured`.
- **State machine:** persisted `settings.update.v1` defaults to disabled and
  stable. Public phases are `disabled`, `unconfigured`, `unsupported`, `idle`,
  `available`, `downloading`, `ready`, `installing`, and `error`; runtime phases
  are visible only when provisioning is `Ready`, and enabled+unprovisioned shows
  `unconfigured`. Check sends a request only on user action and only with the
  plugin's fixed user agent and standard headers (no user/install id, no
  background polling, no telemetry). Download sends
  `Accept: application/octet-stream` and `User-Agent: Swarm/<currentVersion>`.
  Bytes are capped at 512 MiB and verified with the plugin's minisign signature
  check (`Update::verify`) on a blocking thread after download and again on
  install (`Update::install` on a blocking thread). Progress is coalesced to at
  most one status event per 250 ms (state transitions publish immediately);
  the stream sends a snapshot (`seq = 1`) then `seq = 2+` status events.
  Cancelling a check returns to `idle` and clears backend state/metadata;
  cancelling a download retains the announced release and resets progress to 0
  (partial bytes discarded). Install success stays in `installing` until the
  process restarts/exits; install is not cancellable (`update_not_ready`).
  Changing update or network settings to a different value cancels any active
  operation, clears the pending payload, resets runtime state, and publishes;
  the same value is a no-op returning the current status. Persistence happens
  in core before the controller is updated.
- **Network policy:** update check/download honor the configured explicit
  SOCKS5 proxy (`socks5`/`socks5h`, no system/environment proxy fallback) and
  interface binding. On Linux/macOS the bound interface name is passed to
  `reqwest`; on Windows interface binding fails closed with
  `update_unsupported`/rule `interface_unsupported`. Check timeout is 30 s,
  connect 15 s, read 30 s, redirects capped at 5; endpoints and download URLs
  must be HTTPS. Errors carry only stable codes/message keys and short rule
  tokens (`unconfigured`, `unsupported`, `disabled`, `network`, `timeout`,
  `http`, `invalid_response`, `signature`, `unsupported_format`,
  `download_size`, `interface_unsupported`, `install`, `busy`, `not_ready`,
  `cancelled`).
- **UI:** `UpdateStore` projects the update stream with strict envelope
  validation (protocol version, positive safe-integer `seq`, finite
  `emittedAtMs`, allowed phase set, nullable metadata, bounded byte counts,
  typed error shape, snapshot/delta sequencing) and marks stale on invalid or
  gap events. Settings → Update (`UpdateSection.svelte`) has the enable switch
  and stable/beta radios (optimistic save through core with revert on failure,
  radios disabled while updates are off/saving), status text, Check and
  Download and install buttons gated on a current enabled stream and actionable
  phase, Cancel, inline action error and status error (`describeError`),
  release version/date/plain-text notes (never HTML), determinate progress (or
  indeterminate while total is unknown) with formatted byte counts, and manual
  rollback guidance. Dev/mock IPC mirrors disabled/unconfigured fail-closed
  behavior, snapshot+status streaming, and validation.
- **Tests and verification:** `swarm-core` 89 lib tests (update settings
  persistence/default/round trip), `swarm-ipc` 44 lib tests (update DTOs,
  serialization shape, sanitizers, error helpers), `swarm-app` 34 lib tests
  (config validation, controller phases/cancellation/coalescing/network policy,
  desktop adapter unit tests) and 16 `ipc_roundtrip` tests (update stream,
  settings/network propagation, fail-closed commands), UI 31 files/280 tests
  (update projection, store, IPC wrappers, mock fail-closed/stream/validation,
  error mapping, `UpdateSection` interactions), plus bindings check, hygiene,
  secrets, license report freshness (`docs/licenses/THIRD-PARTY-NOTICES.txt`
  regenerated, 577,424 bytes), SBOM determinism (744,374 bytes), typecheck,
  ESLint, Prettier, and production UI build (30 files, no mock IPC markers).
  Real signed update checks/downloads/installs, endpoint hosting, channel
  manifests, and tamper verification require H5/H6 provisioning and remain
  **Needs human verification**.

## 18. Phase 6 performance pass T6.4 (ADR-0024)

- **Viewport-scoped statistics deltas:** `core_set_viewport(info_hashes)` (IPC,
  69 registered commands in total) accepts at most 256 info hashes, validates
  each hash and deduplicates case-insensitively in order, and stores the
  rendered row set plus selected rows/open overlays in a `watch` channel
  (`ViewportState`). An empty list is a valid viewport distinct from the
  default all-rows behavior before the first report. Invalid input returns the
  stable `invalid_request` envelope with short `info_hashes`/`too_many` or
  `info_hashes`/`invalid` tokens.
- **Core stream cache and forwarder (`apps/app/src-tauri/src/core_stream.rs`):**
  each subscription keeps the authoritative rows/hashes and the last row sent
  to that subscriber (`sent: BTreeMap<InfoHash, TorrentDto>`). Statistics-only
  deltas are emitted only for viewport rows whose cached row differs from the
  sent baseline; hidden rows catch up when they scroll into view. Structural
  changes (`TorrentsChanged` and other non-statistics core events) broadcast for
  every row, with hidden rows limited to structural field changes, so queue
  order, filters, and selection stay correct. `chunk_delta` reserves 512 bytes
  of envelope overhead, measures serialized rows and removed hashes, and splits
  batches at `MAX_DELTA_CHUNK_BYTES = 64 KiB` preserving order; an oversized
  individual row is isolated, never truncated. Statistics flushes are
  coalesced at 250 ms; lagged receivers and failed `apply_stats` calls trigger
  an authoritative `core.list()` refresh.
- **Core and DTO:** `CoreEvent::StatsUpdated.stats` is an
  `Arc<[TorrentStatsSnapshot]>` built once per 250 ms sample and shared across
  subscribers; unchanged snapshots are suppressed. Structural mutations emit
  `CoreEvent::TorrentsChanged { at_ms }`. `apply_torrent_stats` updates only the
  statistics-derived DTO fields while preserving structural fields, with a test
  proving equivalence to a fresh snapshot conversion.
- **UI:** `DataTable` reports its visible data-row range through
  `onrangechange`; `TorrentsScreen` combines it with selected/details/label/remove
  overlay rows and publishes it to `TorrentsStore`. The store normalizes without
  reactive allocation, skips identical viewports, throttles to 250 ms, keeps one
  invocation in flight with epoch-guarded stale-response handling, and resends
  after a fresh snapshot. `applyTorrentEnvelope` uses an in-place fast path for
  statistics-only deltas without removals or queue-position changes so untouched
  row identities stay stable. The dev mock mirrors viewport tracking, hidden-row
  statistics stride budget (32), structural dirty flags, catch-up on scroll,
  and chunking.
- **Measured budgets (Windows 11 shared host, release build; full method and
  caveats in `docs/reviews/phase-6/README.md`):**
  - cold start with 200 synthetic persisted torrents: wall 1.102-1.772 s with
    CDP/Playwright attached (median 1.227 s), WebView page-to-ready 0.637-0.879 s;
  - idle with 100/100 rows paused via IPC (detached CDP, ~10 s sample): app
    process 40,349,696 bytes working set / 11,776,000 private (well under the
    150 MB budget excluding WebView); total tree including 6 WebView2 processes
    463,319,040 / 242,388,992 bytes (reported separately); total CPU 0.991% of
    one core (app 0.14%, WebView2 0.85%); attached-CDP reference was 4.24%;
  - Playwright performance suite on final code: 2,000-row scroll average
    16.666 ms / p95 16.8 ms / max 16.8 ms (18 rows in DOM), statistics-frame
    run average 16.666 ms / p95 16.7 ms / max 16.8 ms with 4 updates observed
    (13 rows in DOM, `changedAfterBaseline=true`), search filter 35.6 ms
    (budget <150 ms); all 50 Chromium E2E and 3 performance tests passed;
  - Windows installer sizes versus T6.2 baseline: exe 30,612,480 vs 28,945,408
    bytes (+5.76%), MSI 11,481,088 vs 10,817,536 bytes (+6.13%), NSIS 8,127,003
    vs 7,775,374 bytes (+4.52%); all below the 10% regression threshold and
    still excluding `libmpv-2.dll`.
- **Tests and checks on final code:** `cargo fmt --all -- --check`; targeted
  `cargo clippy -p swarm-core -p swarm-ipc -p swarm-app --all-targets
--all-features -j 2 -- -D warnings`; `cargo test -p swarm-core -p swarm-ipc
--all-features -j 2` (90 core + 1 integration + 45 IPC passed);
  `cargo test -p swarm-app --all-features -j 2` (43 lib + 17 `ipc_roundtrip`
  passed); bindings check (`coreSetViewport` present); hygiene OK (412 files);
  secrets OK (547 files); `pnpm lint`; `pnpm typecheck` (0 errors/warnings);
  `pnpm test` (`@swarm/ui` 13 files/172 tests, `@swarm/app/ui` 32 files/292
  tests; 464 total); full `pnpm --dir apps/app/ui test:e2e` (50 Chromium + 3
  performance passed); `just build` exit 0 with production-bundle check (30
  files, no mock IPC markers). Full workspace `just check` and dependency
  scans were not rerun on this slice per shared-machine limits; deny/audit/
  license/SBOM inputs are unchanged since T6.3 (license report 577,424 bytes,
  SBOM 744,374 bytes).
- **Not verified / human steps:** mid-range-laptop and uninstrumented cold
  start/idle measurements, real WebView frame pacing during Tauri IPC events,
  byte-level IPC wire payload capture, macOS/Linux behavior, warm-swarm
  first-frame ≤ 5 s and downloaded-range seek ≤ 2 s final-code benchmarks,
  and Android battery/wake-lock limits (Phase 7) remain **Needs human
  verification**; T6.1-T6.3 carry their own open items listed in
  `docs/reviews/phase-6/README.md`.

## 19. Phase 7 Android platform foundation T7.1 (ADR-0003 follow-up resolution)

- **Mobile controller (`apps/app/src-tauri/src/mobile.rs`):** `MobilePlatform`
  and `MobileCore` seams keep Tauri plugin and core internals behind testable
  traits. `MobilePlanner` is pure; `MobileController` owns one actor with
  bounded command (32) and permission-completion (4) channels, a 1 s tick,
  transfer-condition refresh every 2 s, permission refresh every 5 s, an
  immediate service-state observation per tick, and a 5 s throttle for
  speed-only notification updates. Structured changes update immediately;
  `updateForeground` is never replaced by a background `startService`;
  `SERVICE_NOT_RUNNING` triggers republish on the next plan. Pause/Resume/Stop
  service actions reconcile through `actionSeq` into `Core::pause_all`/
  `resume_all`; `stop`/timeout suppress starts until app resume or an explicit
  controller resume clears the suppression. Permission requests are serialized
  (one in flight, `busy` for concurrent requests) and run on a separate async
  task so the actor keeps serving status.
- **Native platform plugin (`plugins/platform-android/`):** Kotlin
  `PlatformPlugin` exposes foreground start/update/stop/state, storage facts,
  network facts, battery facts, permission query/request, launch config,
  logcat error reporting, and Keystore-backed secret commands; no plugin
  commands are exposed to JavaScript. `SwarmForegroundService` is a
  `dataSync` foreground service with a low-importance `swarm_downloads`
  channel; `SwarmNotifications` composes all prose from localized string
  resources/plurals/`Formatter` and attaches Pause/Resume/Stop service actions
  and a content intent; `onTimeout` records `timedOut`, releases locks, and
  stops. `SwarmNetworkMonitor` registers a `ConnectivityManager.NetworkCallback`
  and caches active-network facts fail-closed; `SwarmTransferLocks` holds a
  partial wake lock (and a Wi-Fi lock only while on Wi-Fi) only when the
  service is running, unpaused, unrestricted, and has active/queued work,
  releasing everything on pause/stop/timeout/destroy/network change.
  `SwarmSecrets` implements Keystore AES-256-GCM encryption; `model.rs`/
  `lib.rs` provide `AndroidSecretStore` over the `SecretStore` seam.
- **Android bootstrap and startup reporting:** platform plugin commands must
  run on the Android main thread, so calling them from Tauri's setup callback
  would deadlock. `AppState` on Android starts `Pending`, `setup` returns
  without blocking, and a background task resolves the workspace through the
  plugin (external mounted → external app-files dir, otherwise internal) and
  publishes `Ready` or `Failed` over a watch channel; IPC waits on that state
  and receives the startup error envelope on failure. Bootstrap and service
  errors log stable tokens (no secrets or paths) via `Platform::log_error` to
  logcat tag `Swarm` and `tracing::error`; the Settings -> Mobile view shows
  live status, blockers, permission buttons for `prompt`/
  `prompt-with-rationale`, and explicit inline errors.
- **Verification:** host unit/roundtrip tests for core policy, IPC and
  controller planner/actor; UI typecheck/lint/Vitest/build; `cargo fmt --check`;
  targeted Clippy; and `tauri android build --debug --target x86_64 --apk`
  producing `app-universal-debug.apk`. On-device runtime behavior, runtime
  permission prompts, notification actions, lock hold/release, Keystore
  round-trips, storage fallback, API 37 `ACCESS_LOCAL_NETWORK`, and the 6 h
  service timeout remain **Needs human verification**; emulator smoke tests
  are T7.3 and the public-release export flow (MediaStore/SAF) is a follow-up
  before mobile public release.

## 20. Phase 7 Android mobile UX T7.2 (ADR-0003 follow-up resolution)

### 20.1 Edge-to-edge safe areas and adaptive surfaces (slice a)

- **Safe-area contract:** `apps/app/ui/src/app.html` opts into
  `viewport-fit=cover`. `packages/ui/src/lib/styles/base.css` defines
  `--swarm-safe-{top,right,bottom,left}` as
  `max(env(safe-area-inset-*), var(--swarm-native-inset-*))`; the native
  variables fall back to `0px`, so desktop and the component gallery render
  unchanged. The native bridge `mobile_safe_area_insets` returns
  `SafeAreaInsetsDto` from `PlatformPlugin.getSafeAreaInsets`, which reads
  `WindowInsetsCompat.Type.systemBars() or displayCutout()`, divides by the
  display density, and resolves `{top,right,bottom,left}` in CSS pixels.
  `SafeAreaInsets::sanitized` (Rust) and `normalizeSafeAreaInsets` (UI) clamp
  non-finite/negative values to zero and cap each edge at 200 px; desktop and
  platform errors fall back to zeros. The UI root layout
  (`apps/app/ui/src/routes/+layout.svelte`) watches the command on mount,
  resize, orientation change, and visibility change, coalesces overlapping
  refreshes, ignores responses after teardown, and writes
  `--swarm-native-inset-*` on `document.documentElement`.
- **Shell chrome:** `AppBar` adds the top inset to its height and pads content
  away from the top and side insets. `NavigationBar` pads its destination row
  above the bottom inset and beside horizontal insets.
  `NavigationRail`/`NavigationDrawer` widen their surface by the horizontal
  insets and pad all edges. `.shell__main` pads inline edges and (on
  medium/expanded) the bottom inset; compact windows delegate the bottom inset
  to the navigation bar. `Dialog.scrim` pads with
  `max(--md-sys-space-4, --swarm-safe-*)` on each physical side. `BottomSheet`
  gains a footer `actions` snippet, `role` (`dialog` | `alertdialog`), and
  non-dismissible support; its surface extends behind the gesture bar while
  content pads above it, and its height is clamped to `min(85dvh, 36rem)` with
  a `vh` fallback. `SideSheet` clamps to the viewport width and pads physical
  edges.
- **Viewport store and adaptive surfaces:**
  `apps/app/ui/src/lib/layout/viewport.svelte.ts` exposes a reactive
  `ViewportStore` (`width`, derived `size` using the existing Material 3
  `windowSizeClass` thresholds) and a `viewport` singleton. The root layout
  attaches it to window resizes; `(app)/+layout.svelte` reads `viewport.size`
  instead of tracking its own width. `AdaptiveDialog` renders `Dialog` on
  medium/expanded and `BottomSheet` on compact; `AdaptiveSheet` renders
  `SideSheet` on medium/expanded and `BottomSheet` on compact, forwarding
  title, content, close label, role, side and dismissible semantics. The shell
  appearance sheet, add/create/label dialogs, torrent details sheet, torrent
  removal confirmation, and About dialog use these wrappers.
- **Compact torrents:** `TorrentsScreen` uses `viewport.size === "compact"` to
  narrow the queue to Name, Status, and Progress columns
  (`torrentTableColumns`) and to keep Pause, Resume, and Details as buttons
  while moving Force start, Force recheck, Labels, Move up, Move down, and
  Remove into a `Menu` anchored to a "More actions" icon button.
  `torrentActionEnabled` and `compactOverflowMenu` in `torrentView.ts` are the
  single source of action enablement for both the compact menu and the wide
  toolbar. Wide layouts keep all nine columns and nine toolbar buttons.
- **Verification (slice a):** host tests cover safe-area normalization and
  watcher coalescing, the viewport store, adaptive surface swapping,
  `BottomSheet` footer actions/alertdialog semantics, compact column/action
  helpers, and IPC desktop/mock fallbacks; `e2e/shell.spec.ts` exercises
  compact bottom sheets, compact columns, overflow-menu enablement, the remove
  confirmation rendered as a bottom sheet, and restoration of the desktop
  toolbar after widening. Existing desktop phase3-phase5 and gallery e2e,
  axe, unit, typecheck, lint, Prettier, and build checks pass. On-device
  rendering of native insets remains **Needs human verification** (emulator
  smoke tests are T7.3).

### 20.2 Predictive back (slice b)

- **Android opt-in and capability:** `plugins/platform-android/android/src/main/AndroidManifest.xml`
  sets `android:enableOnBackInvokedCallback="true"` on `<application>`; the
  merged debug manifest produced by `:app:processUniversalDebugMainManifest`
  contains the attribute. `apps/app/src-tauri/capabilities/android.json`
  (`android-back`, `platforms: ["android"]`) originally granted only
  `core:app:allow-exit` with back-listener registration/removal from
  `core:app:default`; T9.1 tightened it to exactly
  `core:app:allow-exit`, `core:app:allow-register-listener`, and
  `core:app:allow-remove-listener`, while the desktop capability now grants no
  core or plugin permissions (§22). No plugin commands beyond the stock Tauri
  app plugin are exposed.
- **Back controller:** `apps/app/ui/src/lib/layout/back.ts` is the pure routing
  policy (`handleAndroidBack`) and subscription lifecycle
  (`connectAndroidBack`). Order: dismiss the topmost overlay via
  `dismissTopOverlay` (`dismissed`), stay put when a non-dismissible alert
  blocks it (`blocked`), otherwise navigate to the torrents route from any
  non-home path, and exit only from `/` with no overlay. Navigation and exit
  failures are caught (sync and async) and reported to the error-toast sink;
  teardown unregisters once, ignores late subscription results, and stops
  routing events. The UI root layout (`apps/app/ui/src/routes/+layout.svelte`)
  calls `getAppPlatform()` on mount, connects only when it reports `android`,
  and disconnects on unmount, covering both shell routes and `/gallery`.
  Desktop and browser mock platforms never invoke the app plugin.
- **IPC boundary:** `apps/app/ui/src/lib/ipc/index.ts` is the only module that
  imports `@tauri-apps/api/app`. `subscribeAndroidBackButton` wraps
  `onBackButtonPress` and returns a normalized unregister function; `exitApp`
  invokes the app plugin's `exit(0)` command, which resolves and calls
  `finishAffinity()` on Android. The listener stays registered for the Android
  session so Tauri's callback handles every back press instead of falling back
  to webview history.
- **Shared overlay stack:** `packages/ui/src/lib/internal/attachments.ts` keeps
  one ordered stack of open overlays. `modal()` (`Dialog`, `BottomSheet`,
  `SideSheet`, `SearchView`) pushes focus-trapping modal entries;
  `Menu` registers a dismissible non-modal entry through
  `dismissibleOverlay` while open. A single document keydown capture listener
  routes Escape and Tab trapping to the topmost entry only, so menus over
  dialogs close first and stacked dialogs no longer close together.
  `dismissTopOverlay()` is exported from `@swarm/ui` and returns
  `none`/`dismissed`/`blocked`; `Menu` also guards deferred positioning against
  teardown.
- **Verification (slice b):** `packages/ui` 13 files/178 tests pass (5 new
  overlay-stack tests covering topmost modal dismissal, blocked alert dialogs,
  menu-over-dialog ordering, and topmost-only Escape); `apps/app/ui` 37
  files/334 tests pass (11 new back-controller tests for routing order,
  blocked overlays, sync/async failures, teardown, and late unregistration;
  1 new IPC test covering `plugin:app|register_listener`,
  `plugin:app|remove_listener`, and `plugin:app|exit`); full Chromium e2e 51
  passed; typecheck both packages 0 errors/0 warnings; ESLint 0 warnings;
  Prettier clean; production UI build passes (30 files checked, no mock IPC
  markers); Gradle manifest merge succeeds with the opt-in attribute; narrow
  `cargo check -p swarm-app -j 2` validates the capability. On-device
  predictive-back gesture handling, animation, activity finish, and
  physical-device behavior remain **Needs human verification** (emulator smoke
  tests are T7.3).

### 20.3 Share-sheet and `magnet:` intents (slice c)

- **Manifest filters:** `plugins/platform-android/build.rs` calls
  `tauri_plugin::mobile::update_android_manifest("SWARM EXTERNAL INTENTS",
"activity", ...)` to add `VIEW` `magnet` (`DEFAULT` + `BROWSABLE`) and `SEND`
  `text/plain` (`DEFAULT`) filters to the generated activity. Tauri's
  `tauri-file-associations` block from `bundle.fileAssociations` already covers
  `SEND`/`SEND_MULTIPLE`/`VIEW` for `application/x-bittorrent` and
  `.*\.torrent`, so no MIME `.torrent` filter is duplicated. The build script
  emits a Cargo warning and keeps building if the manifest cannot be updated
  (the helper is a no-op off Android). The merged `universalDebug` manifest
  contains both blocks inside the exported `singleTask` activity.
- **Native intake:** `SwarmExternalIntents.kt` holds a bounded queue (8
  in-flight and ready entries, 4 MiB per streamed file, 16,384 magnet chars,
  8 MiB queued payload chars) and reads content-provider streams on a private
  daemon executor so the Android main thread never blocks.
  `PlatformPlugin.load()` attaches the application context and captures the
  cold intent once per process; `onNewIntent(intent)` forwards warm intents.
  Intents carrying `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY` are ignored so
  returning from recents never replays an old share. `ACTION_VIEW` accepts
  `magnet:`, `content:`, and `file:` URIs; `ACTION_SEND` accepts magnet text
  from `EXTRA_TEXT` plus one stream URI; `ACTION_SEND_MULTIPLE` accepts stream
  URIs; `clipData` is the fallback when a stream extra is absent. Shared text
  is not MIME-filtered (the platform filter cannot inspect text), and
  non-magnet text is ignored. Stream names come from
  `OpenableColumns.DISPLAY_NAME` (or the `file:` last path segment, or
  `shared.torrent` when the MIME type is `application/x-bittorrent`), must end
  in `.torrent`, and are read with a bounded 16 KiB buffer; rejections log only
  stable tokens (`queue_full`, `not_attached`, `executor_rejected`,
  `processing_failed`, `name_missing`, `extension`, `open`, `too_large`,
  `empty`, `read`, `intent_parse`). The `takeExternalIntents` plugin command
  returns ready entries oldest first as `{kind, text, fileName, fileBase64}`
  (`fileName`/`fileBase64` may be null) and is reachable only from Rust, like
  every other platform-plugin command.
- **Bridge and validation:** `ExternalIntent`/`ExternalIntents` in
  `plugins/platform-android/src/model.rs` mirror that payload in camelCase;
  `Platform::take_external_intents` calls the plugin on Android and returns
  `UnsupportedPlatform { operation: "take_external_intents" }` elsewhere.
  Base64 is decoded with a pre-decode encoded-length check and a post-decode
  byte check against `MAX_EXTERNAL_INTENT_FILE_BYTES` (16 MiB), requiring
  canonical padding and rejecting non-zero trailing bits with `too_large`,
  `empty`, or `invalid_base64`. The native 4 MiB stream cap is deliberately
  tighter than the 16 MiB shell DTO limit so a content provider is never read
  past a mobile-friendly bound. `ShellDesktop::ingest_external_intents`
  converts each intent into `ExternalSourceDto::magnet` or
  `ExternalSourceDto::torrent_file`, rejecting mismatched fields
  (`unexpected_file`, `unexpected_text`), missing values (`name_missing`,
  `file_missing`), unknown kinds (`unsupported_kind`), and mapping magnet and
  file validation failures to stable rule tokens before publishing to the
  existing bounded `ExternalHub` queue (32 entries) that feeds the UI stream.
  Rejected intents are dropped and logged with only the rule token.
- **Controller and UI:** `MobilePlatform::take_external_intents` and the new
  `MobileExternalSink` trait decouple the controller; the production sink is
  `ShellDesktop`, passed by `bootstrap_android`. The mobile actor drains at
  startup (before `refresh_all`), on every one-second tick (warm intents can
  arrive while the activity stays resumed and file reads finish
  asynchronously), and after a `Resumed` command (Tauri delivers `onNewIntent`
  before `onResume`). Empty batches are not forwarded; platform errors are
  logged via `platform_error_rule` without stopping the controller and retried
  on the next trigger. The UI starts `externalSources` for `android` through
  `supportsExternalSources` in `(app)/+layout.svelte`, so cold-start intents
  queued before the webview subscribes arrive in the initial snapshot and warm
  intents arrive as live events to the existing Add Torrent flow.
- **Verification (slice c):** `tauri-plugin-platform-android` 19 tests pass (3
  new: camelCase/default deserialization, canonical padded Base64 decode rules,
  bounded decode); `swarm-app` 67 lib tests pass (2 new controller drain tests
  covering startup/tick/resume and failure recovery, 3 new shell validation and
  hub intake tests) and 18 `ipc_roundtrip` tests pass; `apps/app/ui` 37
  files/335 tests pass (new `supportsExternalSources` test); typecheck 0
  errors/0 warnings; root ESLint and Prettier clean; production UI build passes
  (30 files checked, no mock IPC markers); `just bindings-check` OK (no
  exported binding changes), `just hygiene` OK (432 files), `just secrets` OK
  (571 files), `just ui-tokens-check` OK; narrow clippy with `-D warnings` and
  `cargo fmt --check` clean; Gradle
  `:tauri-plugin-platform-android:compileDebugKotlin` and
  `:app:processUniversalDebugMainManifest` succeed offline, and the merged
  `universalDebug` manifest carries the new filters. Real-device share-sheet
  and `magnet:` delivery, cold/warm activity lifecycle, recents flag behavior,
  content-provider reads, and the on-device Add Torrent flow remain **Needs
  human verification**; no full `tauri android build` APK was rerun for this
  slice (emulator smoke tests are T7.3).

### 20.4 System dynamic color (slice d)

- **Platform palette:** `SwarmDynamicColor.kt` reads the Material You system
  role colors (`android.R.color.system_*_light` and `*_dark`) on Android 14
  and newer (API 34, `Build.VERSION_CODES.UPSIDE_DOWN_CAKE`). API 34-36
  publish 31 role resources; the six secondary roles are derived
  deterministically (`inverseSurface` from `onSurface`, `inverseOnSurface`
  from `surface`, `inversePrimary` from `primaryContainer`, `surfaceTint` from
  `primary`, and `shadow`/`scrim` as `#000000`). Releases below API 34 only
  expose raw tone palettes, not role colors, so they report
  `{available:false, light:null, dark:null}` and the UI keeps the seed
  palette. Unresolvable resources log the stable token
  `system_color_unavailable` and degrade to unavailable. The plugin command
  `getDynamicColor` (Tauri `@Command`, reachable only from Rust) returns the
  light and dark schemes as `#RRGGBB` strings for the 37 camelCase roles.
- **Bridge validation:** `DynamicColor`/`DynamicColorScheme` in
  `plugins/platform-android/src/model.rs` mirror that payload with serde
  defaults. `DynamicColor::sanitized` accepts a palette only when `available`
  is true and every role in both schemes is a valid `#rrggbb` value,
  lowercasing hex digits; any missing or malformed role discards the whole
  palette as unavailable so partial system colors never reach CSS.
  `Platform::dynamic_color` calls the plugin on Android and returns the
  unavailable default on other targets.
- **Shell and IPC:** `swarm-ipc` gains `DynamicColorDto` and
  `DynamicColorSchemeDto` (camelCase, deny unknown fields, defaults).
  `MobilePlatform::dynamic_color` is handled by the controller actor
  (`MobileCommand::DynamicColor`); platform errors log via
  `platform_error_rule` and fall back to the unavailable DTO. The
  `mobile_dynamic_color` command (command 74 of 74) returns the unavailable
  DTO on desktop, when the mobile controller is absent, and on Android below
  14 or on failure; `apps/app/ui/src/lib/ipc/index.ts` exposes
  `getDynamicColor()` and the mock returns unavailable. Bindings were
  regenerated (`just bindings`).
- **UI application:** `apps/app/ui/src/lib/theme/dynamicColor.ts` validates
  the payload against all 37 `COLOR_ROLES` exported by `@swarm/ui`, maps each
  role to its `--md-sys-color-*` custom property, and writes or removes only
  those properties on `document.documentElement`. Light uses the light
  scheme, dark uses the dark scheme, and AMOLED uses the dark scheme while
  forcing the eight surface-family roles (`background`, `surface`,
  `surfaceDim`, `surfaceContainerLowest`, `surfaceContainerLow`,
  `surfaceContainer`, `surfaceContainerHigh`, and `surfaceContainerHighest`)
  to the generated `THEME_COLORS.amoled` values.
  `watchDynamicColor` reads on mount and on `visibilitychange`, coalesces
  overlapping refreshes, keeps the last palette when a read fails, and
  ignores late responses after teardown. `DynamicColorStore` holds the active
  selection; `(app)/+layout.svelte` starts the watcher in `onMount` and an
  `$effect` keyed on `appearance.current.theme` applies the palette and clears
  it on teardown/theme change.
- **Verification (slice d):** `tauri-plugin-platform-android` 22 tests pass (3
  new dynamic-color model tests); `swarm-ipc` 53 tests pass (1 new DTO test);
  `swarm-app` 68 lib tests pass (1 new controller test covering sanitization,
  failure fallback, recovery, and shutdown) and 18 `ipc_roundtrip` tests pass
  (existing desktop-fallback test asserts `mobile_dynamic_color` returns the
  unavailable DTO); `apps/app/ui` 38 files/345 tests pass (new
  `dynamicColor.test.ts` plus IPC mock/command coverage); root typecheck,
  ESLint, Prettier, and production build pass (31 files, no mock IPC
  markers); `just bindings-check`, `just hygiene` (436 files), `just secrets`
  (575 files), and `just ui-tokens-check` pass; narrow clippy with
  `-D warnings` and `cargo fmt --check` are clean; Gradle
  `:tauri-plugin-platform-android:compileDebugKotlin --offline --no-daemon`
  succeeds. Real-device Material You palettes, live wallpaper changes, and
  API 33 fallback remain **Needs human verification** (emulator smoke tests
  are T7.3); no full `tauri android build` APK was rerun for this slice.

### 20.5 On-screen Media3 subtitle cues (slice e)

- **Native stage and overlay:** `Media3Plugin.kt` adds a top-aligned
  `FrameLayout` stage covering 45% of the display height to
  `android.R.id.content`: a `TextureView` renders video via
  `ExoPlayer.setVideoTextureView`, and a `TextView` caption overlay is added
  after it in the stage so it draws above the video while staying in the
  normal view hierarchy above the WebView. `TextureView` replaces the earlier
  `setZOrderOnTop(true)` `SurfaceView` so caption text can composite over the
  video without a separate window; the WebView below stays interactive and
  the caption view is not clickable or focusable. No new dependency or
  `media3-ui` module is used (`media3-ui` is not in the offline Gradle cache),
  and no plugin command or JavaScript surface is added.
- **Cue pipeline:** A `Player.Listener` registered on each ExoPlayer forwards
  `onCues(CueGroup)` `Cue.text` values to `SwarmSubtitleText.compose` and
  writes the resulting plain `String` to the overlay. Cue text is untrusted:
  `SwarmSubtitleText` renders plain text only (never `Spanned`/HTML), strips
  ISO control characters and bidi override/isolate marks (`U+061C`, `U+200E`,
  `U+200F`, `U+202A`-`U+202E`, `U+2066`-`U+2069`), normalizes tabs, CR/CRLF,
  and Unicode line separators, collapses blank lines, trims each line, and
  bounds output to 8 inspected cues, 4 lines, and 512 characters after
  inspecting at most 2,048 input characters per cue. Empty cue groups hide the
  overlay. Selecting a different subtitle, disabling subtitles (`trackId`
  null), `load` (which removes the old stage first), and `stop` clear the
  overlay; `stop` also releases the player and removes the stage. Cue
  positions, styles, and bitmap cues are not reproduced (plain bottom-aligned
  captions).
- **Verification (slice e):** `plugins/player-android/android/src/test/java/
dev/swarm/player/SwarmSubtitleTextTest.kt` (JUnit 4.13.2 added as
  `testImplementation`) contains 6 new JVM tests covering plain/multiline
  join, control and bidi stripping, blank-line collapse and trimming,
  empty/null cues, line/character/cue caps, and inspected-input bounds; all
  pass with `:tauri-plugin-player-android:testDebugUnitTest --offline
--no-daemon`, and `:tauri-plugin-player-android:compileDebugKotlin`
  compiles cleanly. No Rust or UI sources changed, so the bindings and UI
  suites are unchanged (`just bindings-check` still passes). On-device
  rendering of overlaid cues (embedded and sidecar tracks, texture
  compositing above the WebView, layout with edge-to-edge insets) remains
  **Needs human verification** (emulator smoke tests are T7.3); no full
  `tauri android build` APK was rerun for this slice.

## 21. Phase 7 Android mobile hardening T7.3 (ADR-0003 follow-up resolution)

### 21.1 Process-death recovery (slice a)

- **Problem:** Android may kill Swarm's background process while the task stays
  in recents. When the user returns, the activity is recreated with the
  original launch intent still attached, and the platform plugin's cold intent
  intake previously treated that replay as a new external request, reopening an
  old `magnet:` link or shared `.torrent` in the Add Torrent flow.
- **Saved-state sentinel:** `PlatformPlugin.load` asks `SwarmLaunchState` (new
  Kotlin helper) whether the activity was restored from saved state.
  `SwarmLaunchState.consumeRestored` consumes the `dev.swarm.platform.launch`
  key from the activity's `SavedStateRegistry` (available because
  `MainActivity` extends `AppCompatActivity`), reads a boolean sentinel, and
  registers a saved-state provider that writes the sentinel on the next save.
  Saved-state registration failures are caught and treated as a fresh launch so
  a real cold start is never suppressed. The helper adds
  `androidx.savedstate:savedstate:1.2.1` explicitly to the platform plugin
  module (already present transitively through AndroidX Activity).
- **Intent intake decision:** `SwarmExternalIntents.shouldCaptureColdIntent(
restoredFromSavedState, alreadyCaptured)` is a pure decision: a cold intent
  is captured only for a fresh launch that has not captured one yet. The
  replayed intent is marked as consumed even when suppressed, so later
  recreations cannot pick it up either; `onNewIntent` warm delivery and the
  `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY` recents check are unchanged. Process
  death inside the Rust core remains covered by the existing persisted state
  and active-torrent restart behavior.
- **Verification (slice a):** `SwarmExternalIntentsTest` (JUnit 4.13.2 added as
  `testImplementation` in the platform plugin module, 4 tests) covers fresh
  capture, restored-state suppression, once-per-process capture, and the
  combined case; all pass with `:tauri-plugin-platform-android:testDebugUnitTest
--offline --no-daemon` and the plugin compiles through `compileDebugKotlin`.
  Real emulator process-death recreation remains part of the T7.3 emulator
  smoke tests (slice d); on-device verification is still pending.

### 21.2 Doze behavior (slice b)

- **Detection:** The Android `getBatteryStatus` plugin command now also reads
  `PowerManager.isDeviceIdleMode` and returns it as `deviceIdle`
  (`BatteryStatus.device_idle` in the plugin model, defaulting to `false`).
  No broadcast receiver, new permission, or wake lock is added; the existing
  mobile controller observes the fact through its 2 s conditions refresh and
  the immediate refresh on controller resume.
- **Policy:** `MobileConditions.device_idle` is a new fact (default `false`;
  `MobileConditions::unrestricted()` keeps it `false`) and
  `TransferBlocker::DeviceIdle` (`"device_idle"`) is appended after
  `LowStorage` in blocker order. Like low storage, Doze always blocks active
  transfers regardless of the Wi-Fi-only and battery-aware toggles, because
  the system defers network traffic and ignores wake locks while the device is
  idle. `set_transfer_conditions` pauses active torrents while idle and
  resumes only the torrents that still want work once the device leaves Doze.
  `SwarmTransferLocks.sync` already releases the partial wake lock and Wi-Fi
  lock whenever `waitingReason` is non-empty.
- **Reporting:** The shell maps `TransferBlocker::DeviceIdle` to
  `MobileBlockerDto::DeviceIdle` (`"device_idle"`) and adds
  `MobileBatteryDto.device_idle` (`deviceIdle`) to `MobileStatusDto.battery`;
  the foreground notification receives `waitingReason = "device_idle"`.
  `SwarmNotifications.waitingTextRes` maps scheduler tokens to string
  resources (extracted for host tests) and adds
  `notification_waiting_device_idle` ("Waiting for device to wake"). The UI
  adds the `device_idle` blocker label, shows "Device idle (Doze)" in the
  battery facts, and `messages.ts` carries both strings.
- **Verification (slice b):** `swarm-core` mobile tests (11) cover the new
  always-on blocker and its ordering; `tauri-plugin-platform-android` Rust
  model tests (22) cover `deviceIdle` camelCase serialization and default;
  `swarm-ipc` mobile tests (8) cover DTO mapping and serialization;
  `swarm-app` mobile tests (23, including the new controller test
  `device_idle_blocks_transfers_and_clears_when_device_wakes`) cover the
  status, waiting reason, and clear-on-wake flow; the platform plugin's JUnit
  suite (10 tests, including 6 new `SwarmNotificationsTest` cases) covers the
  waiting-text mapping; `apps/app/ui` `MobileSection` tests (6) and the
  affected `settingsStore`/mock tests (41 across 3 files) pass, `svelte-check`
  reports 0 errors/0 warnings, and clippy is clean on the changed Rust crates.
  Bindings were regenerated (`deviceIdle`, `"device_idle"`). Real-device Doze
  transitions remain **Needs human verification**; emulator `force-idle`
  coverage is part of slice d.

### 21.3 Low-storage handling (slice c)

- **Unknown free space fails closed:** `transfer_blockers` now emits
  `TransferBlocker::LowStorage` when `MobileConditions.available_storage_bytes`
  is `None` (unknown) as well as when it is below
  `LOW_STORAGE_THRESHOLD_BYTES`. `MobileConditions::unrestricted()`, used by
  desktop startup, sets `available_storage_bytes: Some(u64::MAX)` so desktop
  transfers are never held back by the mobile guard, while
  `MobileConditions::default()` keeps unknown storage and now engages the
  low-storage gate. On Android, `bootstrap_android` starts the core with the
  default conditions before the mobile controller receives platform facts, so
  restored active torrents stay paused until a real free-space value arrives
  and resume afterward if the volume is above the threshold. A
  `getStorageInfo` failure falls back to `StorageInfo::default()`, whose
  unknown free bytes now produce the `low_storage` blocker instead of allowing
  writes.
- **Status and UI:** `MobileStatusDto.storage.low` is now
  `available.is_none_or(|bytes| bytes < threshold)` (unknown counts as an
  active low-storage guard), while unsupported desktop status keeps
  `low = false`. The settings screen already renders "Free space unknown
  (threshold ...)" with the "Low storage" suffix when `low` is true, and a new
  test covers that combination. Only the generated binding doc comment changed;
  no DTO shape changed.
- **Verification (slice c):** `swarm-core` mobile unit tests (12) cover the
  unknown-storage blocker, unrestricted `Some(u64::MAX)`, and default
  fail-closed behavior; the full `swarm-core` lib suite (105 tests, including
  the new `startup_with_unknown_storage_keeps_restored_active_torrents_paused_until_facts_arrive`)
  passes; `swarm-ipc` mobile tests (8) pass; `swarm-app` mobile tests (24,
  including the new `storage_failure_fails_closed_with_low_storage_until_storage_recovers`)
  pass; `MobileSection` tests (7, including unknown-storage rendering) and
  `svelte-check` pass; clippy is clean on the changed crates. The core test
  harness now establishes a known ample-storage baseline after startup so
  tests that are not about mobile gating keep their previous behavior; the
  `phase3_e2e` lifecycle test does the same after both its initial and restart
  `Core::start` calls. Real-device low-storage behavior remains **Needs human
  verification**.

### 21.4 Emulator smoke tests in CI (slice d)

- **Script:** `scripts/android-smoke.mjs` is an adb-only Node script (no new
  dependencies) run through `just android-smoke`. Against one booted emulator
  or test device and a debuggable debug APK it clears app data and checks:
  cold start from the launcher intent; warm `magnet:` intent delivery into the
  running process; cold `magnet:` launch from an external intent;
  process-death recovery (HOME, `run-as <package> kill -9 <pid>`, launcher
  relaunch restores the same task id in a new process); and a Doze cycle
  (`dumpsys battery unplug`, `cmd deviceidle force-idle deep`, `get deep ==
IDLE`, wait past the controller refresh, `unforce`, `dumpsys battery
reset`). Each phase asserts the activity is resumed, the process is alive,
  and logcat contains no `FATAL EXCEPTION`/ANR for `dev.swarm.client`; the
  script restores Doze and battery state in a `finally` block and fails with a
  clear message on timeout or unexpected `am start` output. After
  `am force-stop` and after the `kill -9` process-death probe, the script waits
  until both `pidof` is empty and ActivityManager has removed the
  `dev.swarm.client` `ProcessRecord` before launching again, so a launch cannot
  race pending process-death cleanup and leave a new process without a resumed
  activity. Before the `kill -9`, it also waits for the backgrounded activity
  record to report `haveState=true` with a non-null `icicle` bundle and
  `state=STOPPED`, because ActivityManager force-removes a task whose process
  dies before its stopped state was saved ("app died, no saved state"), which
  would make the relaunch start a new task instead of restoring the existing
  one. It is destructive (clears app data, toggles battery/Doze state) and
  requires a debuggable APK for `run-as`.
- **CI:** the `android` job in `.github/workflows/ci.yml`, after building and
  verifying the x86_64 debug APK, installs the SDK `emulator` package and
  `system-images;android-36;google_apis;x86_64` with `sdkmanager`, enables KVM
  through a udev rule, creates a `pixel_5` AVD named `swarm-smoke`, boots it
  headless (`-no-window -no-audio -no-boot-anim -gpu swiftshader_indirect
-no-snapshot -no-metrics`), waits for `sys.boot_completed=1`, and runs
  `node scripts/android-smoke.mjs`. On failure the step saves logcat to
  `android-smoke-logcat.txt` and uploads it with the emulator log as the
  `android-smoke-diagnostics` artifact. No new GitHub Actions were added (all
  existing actions remain pinned by commit SHA).
- **Verification (slice d):** local headless runs via `just android-smoke` on
  the `Medium_Phone_API_36.1` AVD (Android 16, API 36, x86_64) against a
  freshly rebuilt debug APK containing slices (a)-(c) passed install, cold
  start, warm and cold magnet intents, process-death restoration of the same
  task in a new pid, and the forced deep-Doze cycle, with battery/Doze state
  restored afterwards; two consecutive runs passed after the saved-state wait
  fix (2027-01-01). The CI `android` job is green in runs `53101916900` /
  `53101909796` on `63c1bb6`; real-device behavior remains **Needs human
  verification** and is a v0.1 blocker.

### 21.5 APK/AAB size budget (slice e)

- **Measurements:** On 2027-01-01 an unsigned x86_64 release build
  (`pnpm --dir apps/app exec tauri android build --target x86_64 --apk --aab`
  with `CARGO_BUILD_JOBS=2`, JDK 21, NDK 28.2.13676358, and the workspace
  release profile: thin LTO, one codegen unit, stripped symbols) produced:
  - `app-universal-release-unsigned.apk`: 26,711,302 bytes (25.47 MiB),
    universal x86_64, with `lib/x86_64/libswarm_app_lib.so` at 24,426,712
    bytes stored uncompressed, 2,542,540 bytes of DEX, and resources.
  - `app-universal-release.aab`: 13,795,397 bytes (13.16 MiB), single x86_64
    ABI, with the native library compressed to 9,785,514 bytes (the AAB also
    carries AGP's `BUNDLE-METADATA` mapping file).
    The debug APK is not budgeted: it carries unstripped debug symbols and Gradle
    incremental-packaging padding (about 801 MB observed), which is not
    representative of release artifacts.
- **Budget and enforcement:** `scripts/android-size-budget.mjs` records those
  bytes as baselines and enforces each artifact at baseline + 10%
  (AGENTS.md section 9): APK ? 29,382,433 bytes (28.02 MiB) and AAB ?
  15,174,937 bytes (14.47 MiB). `just android-size` runs
  `node scripts/android-size-budget.mjs --build`, which spawns the unsigned
  release build with `CARGO_BUILD_JOBS=2`, then reports both sizes and fails on
  a missing, empty, or over-budget artifact. The script can also check
  existing artifacts and accepts `--apk`/`--aab` overrides. Updating a
  baseline requires a new measurement and an ADR update.
- **CI and verification (slice e):** a new `android-size` job in
  `.github/workflows/ci.yml` initializes the generated Android project and
  runs `just android-size` on ubuntu-latest; it uses only existing pinned
  actions, uses no signing keys, and publishes no artifacts. Locally the
  unsigned release build and `node scripts/android-size-budget.mjs` passed
  (25.47 MiB APK vs 28.02 MiB budget, 13.16 MiB AAB vs 14.47 MiB budget);
  the over-budget (30 MiB dummy APK) and missing-artifact paths both exited
  nonzero with clear messages. The CI `android-size` job is green in runs
  `53101916900` / `53101909796` on `63c1bb6`; full multi-ABI release
  measurements and signed T7.4 artifacts remain in T7.4 (excluded, Blocked,
  pending T7.5 UI refinement).

### 21.6 Phase 7 gate record

- **Gate:** Phase 7 approved on 2027-01-01 with T7.4 excluded. CI runs
  `53101916900` (pull_request) and `53101909796` (push) both completed with
  `success` on all 11 jobs at commit
  `63c1bb664a67f41834d3176166b06c474d709e53`; PR #8 was mergeable
  (`mergeable_state: clean`) on that head. Earlier CI stabilization fixes in
  `48210cb`, `e3329c0`, `87eb418`, and `63c1bb6` addressed the CLI mobile gate,
  the emulator saved-state race, the zbus advisory/third-party notices sync,
  and the reduced-motion transition flake.
- **Status:** T7.1-T7.3 remain **Needs human verification** for physical
  Android devices and are v0.1 blockers: T7.1 foreground
  service/notification actions, Android Keystore `SecretStore`, wake/Wi-Fi
  locks, runtime permissions, Wi-Fi-only/battery-aware gating, and storage
  backend; T7.2 edge-to-edge insets, predictive back, share-sheet/`magnet:`
  intents, system dynamic color, and on-screen Media3 subtitle cues; T7.3
  process-death recovery, Doze, and low-storage/disk-full handling.
- **Blocked work:** T7.4 (Release) is Blocked by user and depends on T7.5 UI
  refinement, which is Blocked by user ("User need UI refinement after
  completion of project"; scope not yet defined). T9.2 and T9.4 depend on
  T7.5 and are Blocked. No release, tag, signing key, app-name change, or
  application-ID change was made; version remains 0.1.0 and application ID
  `dev.swarm.client`.

## 22. Phase 9 security review T9.1 (ADR-0025)

### 22.1 Least-privilege capabilities and CSP

- **Desktop capability (`apps/app/src-tauri/capabilities/default.json`):**
  `identifier: "default"`, `windows: ["main"]`, `permissions: []`. Tauri
  ACLs gate core/plugin commands; Swarm's own `#[tauri::command]` handlers are
  not ACL-gated, so the WebView keeps working with zero Tauri core/plugin
  permissions. Desktop plugins (autostart, deep-link, notification,
  single-instance, window-state, updater, libmpv, external player) are invoked
  only from Rust. The UI imports only Swarm IPC commands,
  `@tauri-apps/api/core` (`Channel`, `isTauri`), and `@tauri-apps/api/app`
  (`exit`, `onBackButtonPress`).
- **Android capability (`apps/app/src-tauri/capabilities/android.json`):**
  `identifier: "android-back"`, `platforms: ["android"]`, `windows: ["main"]`,
  `permissions: ["core:app:allow-exit", "core:app:allow-register-listener",
"core:app:allow-remove-listener"]`. This replaces `core:app:default` with the
  exact three stock app-plugin permissions needed by the predictive-back
  controller; no filesystem, shell, HTTP, or desktop plugin permission exists.
- **CSP (`apps/app/src-tauri/tauri.conf.json`):** unchanged baseline plus three
  directives: `form-action 'none'; frame-src 'none'; worker-src 'none'`. The
  final policy is `default-src 'self'; script-src 'self'; style-src 'self';
style-src-attr 'unsafe-inline'; img-src 'self' data:; font-src 'self';
connect-src 'self' ipc: http://ipc.localhost; media-src 'self'
http://127.0.0.1:*; object-src 'none'; base-uri 'self'; frame-ancestors
'none'; form-action 'none'; frame-src 'none'; worker-src 'none'`. No
  `unsafe-inline`/`unsafe-eval` appears in `script-src` and no `unsafe-eval`
  appears anywhere. `style-src-attr 'unsafe-inline'` stays because the UI sets
  dynamic inline style attributes; `media-src http://127.0.0.1:*` stays for
  loopback stream playback; every UI `<form>` calls `preventDefault()` in its
  `onsubmit` handler and no web worker is used, so the new directives are
  behavior-preserving.

### 22.2 Policy gate, audit wiring, and dependency review

- **`xtask policy` (`just policy`, part of `just check`):** validates exact
  capability files/identifiers/windows/platforms/permission sets, the full CSP
  directive baseline (rejecting missing, duplicate, or extra directives),
  the `pnpm-audit` and `policy` recipes and their presence in `just check`,
  top-level read-only `permissions:` and full 40-hex SHA (or local `./`) pins
  for every `uses:` in every `.github/workflows/*.yml`, and the
  `fuzz/Cargo.toml` target set, target source files, nightly schedule,
  `workflow_dispatch`, 3,600-second duration, and complete matrix coverage (flow
  sequence or block list).
  Integration tests in `xtask/tests/policy.rs` build throwaway trees and cover
  each rule with positive and negative cases.
- **Dependency review (2027-01-01):** `cargo deny check` reports advisories,
  bans, licenses, and sources all ok; `cargo audit` reports no vulnerabilities
  and five allowed warnings (unmaintained `chrono` RUSTSEC-2026-0543,
  `zbus_names` RUSTSEC-2026-0371, `zvariant` RUSTSEC-2026-0370,
  `zvariant_derive` RUSTSEC-2026-0372; yanked `field-offset`), unchanged from
  the Phase 7 baseline; `pnpm audit --audit-level high` reports no known
  vulnerabilities and is now in `just check`; `scripts/generate-licenses.mjs
--check` and `scripts/generate-sbom.mjs --check` pass (`xtask` gained only
  the already-locked `serde_json` dependency, so `Cargo.lock` only adds that
  dependency edge; the third-party notices report and SBOM generator
  determinism check are unchanged).

### 22.3 Fuzzing coverage and nightly workflow

- **Pure fuzz entry points:** `swarm-search` and `swarm-stream` gained a
  non-default `fuzzing` feature (`#[cfg(feature = "fuzzing")] pub mod
fuzzing`). `swarm-search::fuzzing` exposes parse wrappers with fixed
  synthetic origins (`https://prowlarr.invalid/`, `https://torznab.invalid/`,
  `https://archive.org/`) for Prowlarr, Torznab, Torrents-CSV, and Internet
  Archive bodies, `validate_torrent_bytes`, and `release_invariants_hold`
  (result-id prefix and text caps, title/label sanitization round-trip, size and
  category bounds/uniqueness, magnet/hash agreement, and scheme/host/userinfo/
  secret-query/fragment rules per provider source). Production provider code
  now calls the same extracted pure helpers (`parse_search_body`,
  `validate_release`, `validate_item`, `validate_doc`,
  `archive_torrent_url`, `decode_page`, `collect_page`). `swarm-stream::fuzzing`
  exposes `parse_http_range` wrapping the loopback server's `parse_range`.
- **Nine targets:** `magnet_parse`, `torrent_bencode`, `path_sanitize`,
  `subtitle_convert` (existing), `prowlarr_response`, `torznab_response`,
  `torrents_csv_response`, `internet_archive_response`, and `http_range`.
  Targets assert parser invariants rather than only non-crashing: magnet
  canonical round-trip (within `MAX_MAGNET_BYTES`) and tracker/name bounds,
  bencode determinism and expected-hash accept/reject, path sanitizer output
  rules, subtitle output prefix/length/NUL rules, provider release invariants
  (plus duplicate-free Internet Archive IDs and bounded row/limit counts), and
  HTTP Range full/partial/`None` invariants including zero-length entities.
  Seeds live in `fuzz/corpus/<target>/` (fixture-derived Prowlarr/Torznab/
  Torrents-CSV/Internet Archive/torrent bodies plus minimal magnet/path/range
  inputs). `fuzz/Cargo.toml` mirrors the root `[patch.crates-io]` librqbit
  vendoring entries and `fuzz/Cargo.lock` is regenerated accordingly.
- **Workflow:** `.github/workflows/nightly-fuzz.yml` runs daily
  (`cron: "41 3 * * *"`) and on `workflow_dispatch`, with top-level
  `permissions: contents: read`, pinned action SHAs, a 90-minute job timeout,
  `fail-fast: false`, a nine-target flow-style matrix, `cargo fetch --locked
--manifest-path fuzz/Cargo.toml`, and
  `cargo fuzz run ${{ matrix.target }} -- -max_total_time=3600
-rss_limit_mb=2048 -timeout=10`, uploading `fuzz/artifacts/<target>` on
  failure. `ci.yml`'s existing 60-second `subtitle_convert` smoke job is
  unchanged. `just fuzz <target>` runs one target locally when nightly Rust
  and `cargo-fuzz` are installed.
- **Verification:** provider tests include malformed, invalid-JSON/XML,
  oversized-body (`MAX_PROVIDER_RESPONSE_BYTES + 1`), oversized-URL, and
  oversized-field/title/row cases; new fuzz-wrapper unit tests cover wrapper
  parsing and invariant rejection. Locally on stable Rust 1.99.0,
  `cargo check --manifest-path fuzz/Cargo.toml --all-targets -j 2` succeeds
  (all nine binaries compile); Windows could not execute libFuzzer locally
  because MSVC lacks the ASAN runtime. GitHub Actions verification: run
  `53117924206` (on `a6eca92`) passed 8/9 targets but failed `magnet_parse` on
  the wrong canonical-prefix assertion; after correcting it, run `53129144210`
  (on `6d010ee`) passed 8/9 targets and found a real `magnet_parse` round-trip
  bug (a decoded tracker within 2,048 bytes could normalize past the cap, so
  canonical reparse returned `InvalidTracker`), fixed in `ee88698` by checking
  the normalized URL length. Run `53138423579` on `ee88698` passed all nine
  targets for 3,600 s each (job durations 3,773-3,889 s; `magnet_parse`
  11,551,230 runs in 3,601 s), with no failure artifacts. Post-merge main CI
  run `53138411806` passed all 11 jobs on `ee88698`.

### 22.4 T9.1 status

T9.1 changes are implemented with tests, ADR-0025, updated threat model, and
this section. Local gates passed: `cargo test` for `xtask`, `swarm-search`
(with `fuzzing`), `swarm-stream` (with `fuzzing`), `swarm-domain`; clippy
`--all-targets --all-features -D warnings`; `cargo run -p xtask -- policy`;
`cargo check -p swarm-app --lib -j 2` (Tauri build script validates the
tightened capabilities); `cargo deny check`; `cargo audit`;
`pnpm audit --audit-level high`; `licenses-check`; `sbom-check`. T9.1
acceptance is satisfied: nightly fuzz run `53138423579` on `ee88698` passed
all nine targets for 3,600 s each, and post-merge main CI run `53138411806`
passed all 11 jobs. The earlier nightly runs `53117924206` and `53129144210`
exposed the `magnet_parse` assertion error and normalized tracker cap bug,
fixed in `6d010ee` and `ee88698`. T9.1 is Done. T9.2/T9.4 remain Blocked on
T7.5; T9.3's full soak remains **Needs human verification** and the Phase 9
gate remains Pending.

## 23. Phase 9 soak and chaos T9.3 (ADR-0026)

### 23.1 Harness architecture

- **Supervisor (`swarm-cli soak`):** defaults to 259,200 s (72 h) and 120
  torrents. `--duration` accepts 10-604,800 s, `--torrents` accepts 1-500, and
  optional `--workspace DIR` selects an empty/nonexistent directory preserved
  for inspection; otherwise a temporary workspace is removed on exit. The
  supervisor generates `soak-0000`... torrents (two files per torrent:
  `data.bin` 96 KiB plus `nested/extra.bin` 32 KiB, 8 KiB pieces, deterministic
  pattern bytes), writes `manifest.txt`, creates `torrents/<hex>.torrent` and
  `seed/<name>/...`, starts a loopback `TestServer` tracker on
  `/announce/soak`, hosts every torrent in one `TestSeeder::start_many`
  session with upload capped at `clamp(total_bytes * 3 / duration, 64 KiB/s,
4 MiB/s)`, and spawns the worker child with `std::env::current_exe()
soak-worker --workspace DIR` and inherited stdio. Plan intervals scale from
  the duration and clamp to the full-run schedule below.
- **Worker (`swarm-cli soak-worker`):** internal child process that opens
  `SqliteStore` at `state/swarm.sqlite3`, a loopback-only `EngineConfig`
  (`127.0.0.1:0`, `TcpOnly`, trackers on, DHT/UPnP/local discovery off,
  unlimited rate limits, downloads at `state/downloads`, engine persistence at
  `state/engine`), `LibrqbitEngine::start_with_write_fault`, `Core` with
  default options (background sampling enabled) and unrestricted mobile
  transfer conditions. A `ChaosClock` wraps `SystemClock` with an atomic
  millisecond offset; its epoch time is floored at 0 and local time wraps by
  weekday/minute-of-week modulo seven days.
- **Status and recovery:** the worker writes `status.txt` via `status.tmp` +
  replace every tick and logs tagged lifecycle/fault lines to stdout. Startup
  recovery calls `Core::list`, resumes persisted `Paused` and `Failed`
  torrents (counting resumes/disk recoveries), and re-adds manifest torrents
  missing from the core (covering a kill between churn remove and re-add).
  `EngineConfig` gains a test-only `force_tracker_interval` applied to
  librqbit `AddTorrentOptions`, so each added torrent re-announces at
  `tracker_refresh` and rediscover peers after a flap. The engine treats
  pausing a torrent in backend `Error` state as a no-op so queue bookkeeping
  can release its slot; `Core::resume`, `force_start`, and `resume_all`
  re-initialize engine-failed torrents before queue reconciliation so explicit
  recovery actually clears librqbit's error state.

### 23.2 Fault schedule

| Fault         | Plan derivation                                                         | Short (15 s, 4)                | Full (72 h, 120)                 | Implementation                                                                                                                                                                                                                                                                              |
| ------------- | ----------------------------------------------------------------------- | ------------------------------ | -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Kill -9       | `clamp(D/8, 8 s, 2 h)`                                                  | 8 s, 1 expected                | 2 h, 35 expected                 | Supervisor reads/accumulates the last status counters, calls `Child::kill` (SIGKILL on Unix, `TerminateProcess` on Windows), waits, clears `status.txt`, respawns worker; `restarts == kills`.                                                                                              |
| Network flap  | every `clamp(D/10, 4 s, 2 h)`, down `clamp(flap_every/4, 300 ms, 20 s)` | every 4 s down 1 s, 3 expected | every 2 h down 20 s, 35 expected | Stops seeder session and sets tracker peers to empty; after down starts new seeder and updates tracker peers. Tracker stays reachable (avoids librqbit's 10 s error backoff).                                                                                                               |
| Disk-full     | every `clamp(D/12, 5 s, 3 h)`, hold `clamp(disk_every/5, 600 ms, 10 s)` | every 5 s held 1 s             | every 3 h held 10 s              | Test-only `WriteFault` makes faulting storage return `ErrorKind::StorageFull` on `pwrite_all`/`pwrite_all_vectored`; injects after ensuring an active writer (churns a completed torrent if all complete), counts `Failed` torrents seen, clears and resumes failed torrents.               |
| Clock changes | every `clamp(D/20, 2 s, 1 h)`                                           | every 2 s                      | every 1 h                        | `ChaosClock` offsets rotate `+37 min`, `-11 h`, `+26 h`, `-45 min`, `-2 days`, `+5 min`, `0`.                                                                                                                                                                                               |
| Pause/resume  | every `clamp(D/30, 1 s, 15 min)`                                        | every 1 s                      | every 15 min                     | Alternates pausing an active torrent and resuming a chaos-paused torrent.                                                                                                                                                                                                                   |
| Churn         | every `clamp(D/12, 2 s, 30 min)`                                        | every 2 s                      | every 30 min                     | Removes a completed non-paused torrent with file deletion and re-adds from manifest `torrents/<hash>.torrent` with explicit output folder.                                                                                                                                                  |
| Drain         | `drain_timeout = clamp(D/2, 15 s, 30 min)`                              | 15 s                           | 30 min                           | After duration, supervisor restores seeder if down and writes `drain`; worker clears fault, resets clock offset, resumes paused/failed torrents, waits until all torrents complete and not paused/failed, writes `phase=done` and exits 0; timeout writes `drain_timeout` status and fails. |

### 23.3 Verification and pass criteria

- After drain the supervisor requires child exit success, `phase=done`, and
  `managed == complete == N`; it verifies every file (`data.bin` and
  `nested/extra.bin` per torrent) by SHA-256 against the seed files and prints
  `soak: verified torrents=N files=2N mismatches=0`.
- Criteria: `kills >= expected_kills` (`floor((duration-1 ms)/kill_every)`),
  `flaps >= expected_flaps`, and each cumulative worker counter
  (`disk_faults`, `disk_failures`, `disk_recoveries`, `clock_jumps`, `pauses`,
  `resumes`, `churn_cycles`) at least 1. Only then does it print `soak: stats
kills=.. restarts=.. flaps=.. ...` and `soak: PASS` and exit 0; errors use
  stable `soak failed during <stage> (<kind>)` tokens. Counters are summed from
  the last persisted worker status before each kill plus the final worker's
  counters, so they are conservative lower bounds if a kill lands after an
  event but before status persistence.
- **Short verification:** `crates/swarm-cli/tests/soak.rs` runs the 15 s /
  4 torrent scenario end to end and asserts `soak: PASS`, verified 4 torrents /
  8 files, kill/restart/flap/drain markers, exact `kills=1` and `flaps=3`, and
  every counter above >= 1. `src/soak.rs` unit tests cover plan scaling,
  clock shifts, manifest round-trip/rejection, and status round-trip/corruption.
  `crates/swarm-engine/tests/soak_faults.rs` covers multi-torrent seeding and
  disk-write fault failure/pause no-op/resume recovery; the extended `core`
  stats-failure resume test covers explicit resume, force-start, and
  resume-all clearing engine-failed torrents.
- **Full run:** `cargo run --release -p swarm-cli -j 2 -- soak --duration
259200 --torrents 120 --workspace <empty absolute dir>` (or `just soak
259200 120`). Full plan: kills/flaps every 2 h (35 each), flaps down 20 s,
  disk faults every 3 h for 10 s, clock jumps every 1 h, pause/resume every
  15 min, churn every 30 min, tracker refresh 30 s, drain timeout 30 min,
  upload 64 KiB/s. See `docs/runbooks/soak.md`.
- **Honesty boundaries:** disk-full is an injected `StorageFull` error at the
  storage wrapper (not a filled host volume); network flap stops the seeder and
  empties tracker peers (not an OS NIC/firewall change); clock jumps affect
  `Core`'s `Clock` (not the OS clock); kills terminate the worker child process
  (not host power loss).

### 23.4 T9.3 status

Implemented with tests, ADR-0026, runbook, and this section. Local verification
on 2027-01-01 (Windows): `cargo test -p swarm-cli -j 2` (10 unit, 3 scenario,
1 short-soak test pass); manual 15 s / 4 torrent run printed verified 4
torrents / 8 files and `soak: PASS`; `cargo test -p swarm-core --lib -j 2`
(105 pass); `cargo test -p swarm-engine --all-features -j 2` (all pass);
clippy `-D warnings` on `swarm-cli`, `swarm-core`, and `swarm-engine` (default
and all features); `cargo check -p swarm-app --lib -j 2`. **Needs human
verification:** the full 72-hour / 120-torrent soak (and its 35 expected kills
and flaps) has not been executed. CI on the merged T9.3 code is green (main
run `53138411806`, 11/11 on `ee88698`). The Phase 9 gate remains Pending;
T9.2/T9.4 remain Blocked on T7.5.
