# TASK.md — Swarm (working codename)

> Open-source, ad-free, cross-platform BitTorrent client with built-in search providers (Internet Archive, Torrents-CSV, optional Prowlarr/Torznab) and streaming.
> Stack: **Rust core + Svelte 5 UI + Tauri 2** (desktop + mobile).
> "Swarm" is a placeholder. The name lives in one place (`branding.toml`) so it can be renamed in one commit.

You are the engineering agent. **Read `AGENTS.md` first and follow it on every task.** This file says *what* to build and in *what order*. `AGENTS.md` says *how well* it must be built. If the two conflict, stop and raise it (see 0.3). Do not resolve it silently.

---

## 0. Operating protocol

### 0.1 Autonomous batches (one phase at a time)
1. **A batch is one complete phase** (all of its `T.X.*` tasks). When the human approves a phase, work through every task in it, in dependency order, **without asking for approval between tasks**. A task whose dependency is `Blocked` does not start. If the dependency is `Needs human verification`, continue only if its code and automated checks pass, and list the risk in the phase report.
2. **Stop at the phase gate.** After the last task, send the phase report (0.2) and wait. Never start the next phase without explicit approval.
3. **Before starting a batch,** read `AGENTS.md`, this file, and `PROGRESS.md`, then list every human decision or access the phase needs (section 2.2, devices, keys, accounts) in **one** message. If none block the start, begin immediately.
4. **Optional tasks** that need an approval (T4.6, and all of Phase 8) are not part of a batch unless the human has approved them.
5. **Batch order:** Phase 0 → 1 → 2 → 3 → 4 → 5 → 6 → 7 → 9. Phase 8 only if H3 becomes "go".
6. Every task ends with code, tests, docs, the Definition of Done (`AGENTS.md` §12), a commit, a Status Board update, and a new `PROGRESS.md` entry. Only then start the next task.
7. Git: work on branch `phase/<n>-<name>`, at least one commit per task. Push the phase branch if a remote is configured. **Never merge into `main`** until the human approves the phase.
8. Record every non-trivial technical choice as an ADR in `docs/adr/NNNN-title.md`. Each Phase-0 spike ends in an ADR.
9. Follow the strict instructions in `AGENTS.md` §0 at all times.

### 0.2 Reporting
After **each task**, append to `PROGRESS.md` (format in `AGENTS.md` §0.5) and continue. At the **phase gate**, send one report:
- **Tasks:** each task ID with its true status (Done / Blocked / Needs human verification).
- **Verified by:** commands run and their actual results.
- **Not verified:** what you could not run, why, and the exact steps for the human to check it.
- **Decisions:** ADRs created or updated.
- **Approval needed:** open questions, and what the next phase is.

### 0.3 When blocked
Block on a human only when:
- A choice affects licensing, legal exposure, store policy, code signing, or user privacy.
- An open decision (section 2.2) is required.
- A spike shows a fixed decision (section 2.1) is not viable.
- You would need to delete user data, rewrite git history, or add a network call that is not specified.
- You are still unsure after reading the docs and source, or cannot access them.

Do not stop the whole batch for one blocked task: finish every task that does not depend on it, then raise all blockers together. If nothing independent remains, ask immediately. A blocked task is never marked Done.

```
BLOCKED: <task id>
Question: <one sentence>
Checked: <docs/files/URLs you read>
Options: A) ... (cost/risk)  B) ... (cost/risk)
Recommendation: <A|B> because <reason>
Still progressing on: <independent task ids, or none>
```

---

## 1. Product

### 1.1 Vision
A fast, trustworthy, no-nonsense torrent client in the spirit of uTorrent/BitTorrent classic, without ads, bundled offers, telemetry, or accounts. It runs on Windows, macOS, Linux, and Android (iOS is gated, see H3). It can search for torrents through built-in keyless providers or the user's optional Prowlarr/Torznab and stream video while it downloads.

### 1.2 Principles
- **Core in Rust, UI is a view.** Svelte renders state and dispatches user intents. All logic, validation, persistence, networking, and orchestration is Rust.
- **Honest and private by default.** No telemetry, no ads, no accounts, no network calls the user did not trigger (the update check is a visible, switchable setting).
- **Reliable over clever.** Prefer proven components (librqbit, mpv, Media3, ExoPlayer-class players) over custom engines.
- **Designed, not generated.** Material 3 Expressive, custom-built. See `AGENTS.md` §10.

### 1.3 Non-goals (v1)
- Building our own BitTorrent engine, media decoder, or transcoder.
- Reimplementing Prowlarr or its indexer definitions.
- Web UI / remote control / headless daemon (the architecture must *allow* it later; do not build it).
- Social features, accounts, cloud sync, built-in VPN, built-in content catalog or "discover" feeds.
- Hosting or promoting any content or indexer, or bundling indexer definitions. Built-in search providers are keyless public services queried only on explicit user action: Internet Archive (enabled by default) and Torrents-CSV (disabled by default behind a notice); Prowlarr and Torznab are optional user-configured providers. Users remain responsible for provider terms and copyright. No background search, crawling, or "discover" feed.
- Online subtitle download (OpenSubtitles etc.). Only subtitles inside or beside the torrent in v1.

---

## 2. Decisions

### 2.1 Fixed (change only via ADR + human approval)
| ID | Decision |
|---|---|
| D1 | All logic in Rust. Svelte 5 + TypeScript renders and dispatches intents only. |
| D2 | Tauri 2 shell. Desktop: Windows, macOS, Linux. Mobile: Android first; iOS gated by H3. |
| D3 | Torrent engine: **librqbit** behind a `TorrentEngine` trait. Gaps are handled by the ladder in 3.4. |
| D4 | Async runtime: tokio. |
| D5 | Search: `SearchProvider` trait with built-in keyless Torrents-CSV (default off) and Internet Archive (default on) providers, plus optional user-configured Prowlarr REST API and generic Torznab (ADR-0014). |
| D6 | Playback: tiered `PlayerBackend` (section 3.5). No custom media engine. |
| D7 | UI: Svelte 5 (runes) + SvelteKit as a static SPA (`adapter-static`, SSR off). Own M3E component library in `packages/ui`. |
| D8 | Persistence: SQLite with versioned migrations. |
| D9 | IPC: typed commands + event channels, TypeScript bindings **generated** from Rust types. No hand-written duplicate types. |
| D10 | No telemetry, analytics, ads, or accounts. Crash data stays local; the user may export a redacted diagnostics bundle. |
| D11 | Monorepo: cargo workspace + pnpm workspace, tasks via `just`. |

### 2.2 Open — need a human answer (do not guess)
| ID | Question | Agent recommendation |
|---|---|---|
| H1 | Project license | **Decided 2026-12-27: GPL-3.0-or-later.** Matches Prowlarr (GPL-3.0), is compatible with Apache-2.0/MIT deps and LGPL mpv, and keeps forks open. This is not legal advice; a human confirms. |
| H2 | Final app name, bundle ID, icon | Keep the codename until decided. Provisional bundle ID `dev.swarm.client` lives in `branding.toml`. |
| H3 | iOS: go / no-go | **Decided 2026-12-27: no-go for v1.** Background torrenting is not viable on iOS and App Store acceptance of torrent clients is uncertain. Revisit after Android ships. Phase 8 is not approved. |
| H4 | Bundle Prowlarr as a desktop sidecar? | **Decided 2026-12-27: not in v1.** Connect to a user-run Prowlarr optionally (T4.1/T4.4); built-in keyless providers cover default search. Sidecar is T4.6, optional, and has GPL and size implications; T4.6 is not approved. |
| H5 | Distribution channels | GitHub Releases + F-Droid + Flathub + winget/Homebrew; Play Store later. |
| H6 | Code signing | Unsigned dev builds are fine. For releases, investigate free OSS signing programs (e.g. SignPath Foundation) and note Apple Developer Program cost for macOS notarization. |
| H7 | Default connection settings | DHT/PEX/LSD/uTP on. No auto-added public tracker lists. Encryption "prefer" if the engine supports it. |

---

## 3. Target architecture

### 3.1 Layout
```
swarm/
├─ Cargo.toml                 # workspace
├─ justfile  rust-toolchain.toml  deny.toml  branding.toml
├─ crates/
│  ├─ swarm-domain/           # pure types: ids, enums, errors, value objects. No IO, no tokio.
│  ├─ swarm-engine/           # TorrentEngine trait + librqbit adapter. Only crate that imports librqbit.
│  ├─ swarm-search/           # SearchProvider trait + built-in Torrents-CSV/Internet Archive, optional Prowlarr/Torznab
│  ├─ swarm-stream/           # loopback HTTP range server, subtitle conversion, playback session logic
│  ├─ swarm-store/            # SQLite persistence, migrations, settings, secrets abstraction
│  ├─ swarm-core/             # application services: queue, scheduler, limits, orchestration, event bus
│  ├─ swarm-ipc/              # DTOs + command/event definitions + binding generation
│  └─ swarm-cli/              # dev/headless harness driving swarm-core (used by integration tests)
├─ apps/
│  └─ app/
│     ├─ src-tauri/           # THIN Tauri crate: wiring, capabilities, plugins. No business logic.
│     └─ ui/                  # SvelteKit SPA
├─ packages/
│  └─ ui/                     # @swarm/ui — M3E design system (tokens, shapes, components, gallery)
├─ plugins/
│  ├─ player-android/         # Kotlin Tauri plugin (Media3) — only if T0.4 selects it
│  └─ platform-android/       # foreground service, storage access, permissions
├─ docs/  (architecture.md, adr/, runbooks/, security/threat-model.md)
├─ fuzz/                      # cargo-fuzz targets
└─ xtask/                     # codegen, licensing report, release helpers
```
Dependency direction (enforced in CI by `cargo-deny`/`cargo-modules` checks): `domain ← engine/search/stream/store ← core ← ipc ← src-tauri`. Nothing depends "up". `swarm-core` talks to adapters only through traits defined in `swarm-domain` or the owning crate.

### 3.2 The four seams (and no others)
1. `TorrentEngine` — add/remove/pause/resume, file selection and priorities, stats, peers, trackers, piece map, open-stream, rate limits, session config. Adapter: librqbit.
2. `SearchProvider` - search, result download, health. Adapters: built-in keyless Torrents-CSV and Internet Archive; optional Prowlarr and Torznab.
3. `PlayerBackend` — see 3.5.
4. `Store` — repositories over SQLite, plus `SecretStore` for API keys.

Everything else is concrete code. Do not add traits "for testing" unless a test genuinely needs a fake; use in-process fakes in `#[cfg(test)]` or a `testing` module.

### 3.3 Data flow
- **Commands** (UI → Rust): typed request/response, validated in Rust, return `Result<T, AppError>` with stable error codes.
- **Events** (Rust → UI): a coalesced snapshot/delta stream over a Tauri `Channel`. The core emits **at most ~2–4 Hz** for stats, immediately for state changes (added, finished, error). Never emit per-piece or per-packet events.
- **State ownership:** Rust owns truth. The UI keeps a read-only projection (Svelte `$state`) rebuilt from snapshots + deltas, and it must recover from missed events by requesting a fresh snapshot.

### 3.4 Engine-gap ladder
When a required feature is missing from librqbit, apply in this order and document in an ADR:
1. Implement it in `swarm-core` above the engine (queueing, scheduling, ratio/time limits, completion actions, per-torrent bookkeeping).
2. Contribute upstream to librqbit (preferred for protocol features).
3. Carry a small, documented vendored patch with a rebase plan.
4. Replace the adapter (e.g. libtorrent-rasterbar through a custom `cxx` bridge). **Last resort,** needs human approval, because Rust bindings for libtorrent in the ecosystem are young and cross-compiling to Android multiplies cost.

### 3.5 Playback tiers (`PlayerBackend`)
- **Tier 1 — HTML5 `<video>` over loopback.** The Rust stream server serves the torrent file with HTTP Range support. Works wherever the platform WebView can decode the container/codecs. Subtitles: convert SRT (and simple ASS) to WebVTT in Rust and attach as `<track>`.
- **Tier 2 — Native player when Tier 1 cannot play it** (MKV, HEVC, AC-3/DTS, multiple audio tracks, embedded subtitles):
  - Android: Media3/ExoPlayer via a Kotlin Tauri plugin (reports audio/subtitle tracks natively).
  - Desktop: libmpv embedding (Windows first; see research), else
  - **Escape hatch on every platform:** "Open in external player" handing the loopback URL (or file path) to the system/default player (mpv, VLC, etc.).
- The **player reports its own tracks.** We do not build a container prober. The UI shows whatever audio/subtitle tracks the active backend exposes and lets the user pick.
- T0.4 decides which tiers ship in v1. Prefer fewer working tiers over more flaky ones.

---

## 4. Research notes (snapshot — re-verify in Phase 0)

**Observed**
- **librqbit** 9.0.1 is the current line seen on docs.rs (8.1.1 also seen). Feature flags/dependencies indicate: DHT, uTP (`librqbit-utp`), Local Service Discovery, UPnP port forwarding, rate limiting (`governor`), SOCKS5 proxy, PEX, fastresume, streaming with seek, torrent creation, pluggable session persistence, and "dynamic configurable storages" (release notes), which matters for Android storage.
- The project README lists **sequential downloading as the default and only mode**. Verify whether 9.x offers rarest-first; it matters for swarm health and seeding efficiency.
- A third-party client (NanoTorrent) states **no librqbit release implements BEP 52 (v2 torrents)** and carries patches for it, plus web-seed (BEP 19) support. Treat v2/hybrid torrents and web seeds as likely gaps.
- **Not verified:** MSE/PE protocol encryption, per-file priorities beyond select/deselect, per-torrent rate limits, IP-filter/blocklist, network interface binding, super-seeding, tracker editing. T0.2 must answer each.
- librqbit's own full HTTP API has no auth unless configured. **Do not expose it.** Use the embedded library API only.
- **Tauri background plugin** (`tauri-plugin-background-service`) exists: Android uses a foreground service; iOS only gets BGTaskScheduler windows (~30 s every 15+ min) and is killed on force-quit. Conclusion: **continuous background torrenting on iOS is not realistic.**
- **tauri-plugin-libmpv** (0.3.x): Windows fully tested; Linux "experimental, window embedding not working"; macOS untested; no mobile. It needs a transparent window and ships dynamic libs. Treat as Windows-only unless T0.4 proves more.
- **Prowlarr** (OpenAPI seen at v2.0.5.x): `GET /api/v1/search?query=&indexerIds=-1&categories=&type=&limit=&offset=` with header `X-Api-Key`. Authentication is mandatory in v1+. The Torznab surface is per-indexer (`/{indexerId}/api?t=search`); there is intentionally no aggregate Torznab endpoint, so use `/api/v1/search` for aggregate search. Prowlarr is a separate .NET server (GPL-3.0); it cannot run on mobile, so mobile uses a remote Prowlarr. A generated Rust `prowlarr` crate exists but is young; we need ~4 endpoints, so a small hand-written client with contract tests is preferred.
- **Material 3 Expressive:** the loading indicator is a looping morph through 7 of the 35 M3E shapes, intended for waits under ~5 s; longer progress uses the new wavy linear/circular indicators. Kotlin's `androidx.graphics.shapes` (RoundedPolygon + Morph) is the canonical shape engine. Flutter ports exist and are useful as references. `@material/web` is not expressive and should not be the base. A third-party "pure ESM M3E" web component library exists; it may be a **reference** only after a supply-chain review.
- **Rust bindings to libtorrent** (`lt-rs`, `libtorrent-sys`) exist but are early-stage (0.1.x/1.0 with narrow API coverage), a reason D3 starts with librqbit.

**Known platform risks to resolve by spike**
- Android storage: scoped storage means plain filesystem paths may not reach user-chosen folders. Options: app-specific external dir, MediaStore, or SAF tree URIs exposed as file descriptors to a custom librqbit storage backend.
- Android foreground-service type and time limits on recent Android versions.
- Cleartext HTTP to a LAN Prowlarr on Android (network security config) and local-network permission prompts on newer iOS/Android.
- Store policy for torrent clients (Google Play, Apple, F-Droid).

---

## 5. Feature requirements (uTorrent/BitTorrent parity)

Legend: **P0** = MVP, **P1** = v1.0, **P2** = after. "Engine" column is a *hypothesis* for T0.2 to confirm (Y = observed, ? = verify, N = likely gap → ladder 3.4).

### 5.1 Torrent management
| Feature | Pri | Engine |
|---|---|---|
| Add via .torrent file, magnet link, URL, drag-drop, clipboard detection | P0 | Y |
| Metadata fetch for magnets with live preview; choose files/folder before start | P0 | Y |
| Pause / resume / remove (with or without data) / force recheck | P0 | Y/? |
| Per-file select and priority (skip/low/normal/high) | P0/P1 | ? |
| Queue: max active downloads/seeds, order, force-start | P0 | N → core |
| Global and per-torrent rate limits; alternative-speed schedule | P0/P1 | Y/? |
| Seeding goals: ratio and time limit, then pause/remove | P1 | N → core |
| Labels / categories / save-path rules; incomplete vs complete directory; move on complete | P1 | core |
| Completion actions: notification, open folder; optional "run program" (opt-in, warned) | P1 | core |
| Create torrent (files/folder, trackers, private flag, piece size) | P1 | Y |
| Watch folder for .torrent files (desktop) | P1 | Y |
| Export/import settings and torrent list | P2 | core |
| RSS auto-download rules | P2 | core |

### 5.2 Network and privacy
| Feature | Pri | Engine |
|---|---|---|
| Listen port (random/fixed), UPnP/NAT-PMP mapping, port-check hint | P0 | Y/? |
| DHT, PEX, LSD, uTP, IPv6 | P0 | Y/? |
| Protocol encryption (prefer/require/off) | P1 | ? |
| SOCKS5 proxy (incl. proxy for peers/trackers) | P1 | Y |
| **Bind to network interface** + "pause if interface drops" (VPN kill-switch) | P1 | ? |
| IP blocklist import (ipfilter.dat / PeerGuardian formats) | P2 | ? |
| BitTorrent v2 / hybrid | P2 | N |
| BEP 19 web seeds (HTTP/HTTPS `url-list`, magnet `ws=`) | P0 (Phase 4 IA) | Y (vendored patch, ADR-0015) |

### 5.3 Inspect
| Feature | Pri |
|---|---|
| Torrent list: sort/filter/search, virtualized, multi-select, context menu | P0 |
| Detail panes: general, files, peers (flags, client, speeds, progress), trackers (status, edit), pieces map and availability, speed graphs | P0 files/general, P1 rest |
| Global stats and speed history | P1 |
| Peer country (offline GeoIP, license-checked database) | P2 |

### 5.4 Search (providers)

| Feature | Pri |
|---|---|
| Built-in keyless Internet Archive provider (enabled by default): advanced search, torrent URL construction, download via `url-list` web seeds | P0 |
| Built-in keyless Torrents-CSV provider (disabled by default with a third-party notice): normalized query (min 3 chars), cursor pagination, magnet download | P0 |
| Optional Prowlarr URL + API key (key stored only in the OS keystore); connection test, indexer/health status | P0 |
| Aggregate search across enabled providers with category/provider filters, sort by seeders/size/age, dedupe by info-hash, per-provider partial-failure reporting | P0 |
| One-tap "Download" from a result; validated magnet and `.torrent`-URL handling through the backend (Stream arrives with Phase 5) | P0 |
| Generic Torznab endpoint as a separate optional provider | P1 |
| Optional managed Prowlarr sidecar on desktop | P2 |

### 5.5 Streaming
| Feature | Pri |
|---|---|
| Stream a video file while downloading, with seeking; prioritizes pieces at the play cursor plus read-ahead and tail pieces | P0 |
| Audio-track and subtitle-track selection as exposed by the active backend; external SRT/VTT/ASS found beside the video | P0 |
| Resume position, watched state, next-episode autoplay in multi-file torrents | P1 |
| Picture-in-picture, casting, chapters, playback speed | P2 |
| "Open in external player" everywhere | P0 |

### 5.6 App shell
| Feature | Pri |
|---|---|
| Tray/menu-bar, start-on-login, single instance, `magnet:` and `.torrent` association (desktop) | P1 |
| Notifications; Android foreground service with pause/resume actions | P0 (Android) |
| Light/dark/AMOLED, dynamic color from seed (and system color on Android where available), density modes | P0 |
| Adaptive layout: compact/medium/expanded window classes | P0 |
| i18n-ready (English shipped); full keyboard navigation; screen-reader support | P0 |
| Signed auto-update (desktop, user-switchable); store updates on mobile | P1 |
| In-app log viewer, redacted diagnostics export | P1 |

---

## 6. Work breakdown

Estimates are rough working-days for one engineer; use them to size, not to promise.

### Phase 0 — Foundations and de-risking (spikes end in an ADR, not in shipped code)

**T0.1 Repo, tooling, CI** (P0, 2d)
- Cargo workspace, pnpm workspace, `rust-toolchain.toml`, `justfile` (`check`, `test`, `dev`, `build`, `android`), `deny.toml`, lint configs, pre-commit hooks, PR template, CODEOWNERS, `SECURITY.md`, `CONTRIBUTING.md`, ADR template.
- CI matrix: Windows, macOS, Ubuntu (fmt, clippy `-D warnings`, tests, `cargo deny`, `cargo audit`, UI lint/type-check/tests). Android build job (emulator tests can come later).
- Accept: a clean clone passes `just check` on all three OSes in CI; an intentionally bad PR (unused dep with banned license, failing clippy) is blocked.

**T0.2 Engine evaluation spike** (P0, 3d) → ADR-0002
- Build a throwaway harness around librqbit 9.x. Fill in the gap matrix for every "?" in section 5 (answer Y/N/Partial with evidence and version).
- Measure: add a magnet, fetch metadata, download a legal public torrent (a Linux ISO), seed to a second local instance, 500-torrent list memory, startup with persisted state, behavior on forced kill and restart (no re-hash storm).
- Confirm sequential vs rarest-first behavior and streaming piece prioritization.
- Cross-compile the engine for `aarch64-linux-android`.
- Accept: ADR lists each gap with its ladder step (3.4), effort estimate, and a go/no-go on librqbit. If no-go, use the BLOCKED template and do not start any task that depends on the engine choice.

**T0.3 Tauri mobile spike** (P0, 3d) → ADR-0003
- Run a "hello torrent" app on an Android emulator and a physical device: engine starts, downloads, survives screen-off with a foreground service, survives process kill and resumes.
- Resolve the Android storage strategy (app-specific vs MediaStore vs SAF-backed storage) with a working prototype for the chosen option.
- Determine foreground-service type and limits; notification actions; Wi-Fi-only toggle feasibility; cleartext-to-LAN configuration.
- iOS: document feasibility and App Store risk only; **do not build** unless H3 changes.
- Accept: ADR with measured battery/memory notes, chosen approach, and rejected alternatives.

**T0.4 Playback capability spike** (P0, 3d) → ADR-0004
- Build a test matrix: containers (MP4, MKV, WebM) × video (H.264, HEVC, VP9, AV1) × audio (AAC, AC-3, Opus) × multi-audio × embedded vs external subtitles, tested on WebView2, WKWebView, WebKitGTK, and Android WebView.
- Prototype Tier 1 over a loopback Range server fed by a fake file. Prototype libmpv on Windows and Media3 on Android only far enough to read tracks and play.
- Accept: ADR chooses which tiers ship in v1 per platform, with the matrix attached, and states the fallback ("open externally") per cell.

**T0.5 Prowlarr contract spike** (P0, 1.5d) → ADR-0005
- Run Prowlarr in Docker (pin a version); capture real responses for `/api/v1/system/status`, `/api/v1/indexer`, `/api/v1/search`, `/api/v1/health`, and a `.torrent` download through Prowlarr's proxy URL, using only legal test indexers or a local Torznab stub.
- Decide: hand-written client vs generated. Define a minimal typed model and the error taxonomy (unreachable, auth, timeout, partial indexer failure).
- Accept: recorded fixtures committed (secrets scrubbed); contract tests planned in T4.2.

**T0.6 M3E feasibility spike** (P0, 3d) → ADR-0006
- Port the RoundedPolygon + Morph algorithm to TypeScript (or WASM from Rust if faster; decide on measurement) with unit tests against reference outputs from Kotlin's `graphics-shapes`.
- Prototype the morphing loading indicator and wavy progress with Svelte 5 + Canvas/SVG. Test on a low-end Android WebView.
- Accept: sustained 60 fps (or documented fallback to 30 fps) on the target low-end device; `prefers-reduced-motion` produces a static alternative; ADR records rendering approach (SVG path vs Canvas vs CSS `clip-path`).

**T0.7 IPC contract and codegen** (P0, 2d) → ADR-0007
- Evaluate `tauri-specta` (or equivalent) for generating TypeScript bindings from Rust command/event types. Fallback: `specta`/`ts-rs` + a build step.
- Define the error envelope `{ code, message_key, details }`, the event envelope, snapshot+delta rules, and the versioning policy.
- Accept: a sample command and event round-trip with generated types; CI fails if generated bindings are stale.

### Phase 1 — Headless core (no UI)

**T1.1 Domain model** (P0, 2d) — `swarm-domain`
- Newtypes: `InfoHash`, `TorrentId`, `FileIndex`, `Bytes`, `Rate`, `Percent`; enums for torrent state; `AppError` with stable codes; validation for magnets and paths.
- Accept: property tests for parsing and path sanitization (reject `..`, absolute paths, reserved Windows names, NUL, over-long names, symlink traversal).

**T1.2 Engine adapter** (P0, 5d) — `swarm-engine`
- Implement `TorrentEngine` over librqbit: session config, add (magnet/file/url), metadata events, file selection, pause/resume/remove, stats, peers, trackers, rate limits, open-stream, graceful shutdown.
- Only this crate imports librqbit. Expose librqbit failures as typed errors; never leak its types.
- Accept: integration test with an in-process seeder and leecher over loopback completes a multi-file torrent with hash verification; shutdown during download resumes without a full re-hash.

**T1.3 Store** (P0, 3d) — `swarm-store`
- SQLite schema + migrations for torrents (app-level metadata, labels, queue order), settings, search history, playback positions. `SecretStore` trait with a complete OS-keychain implementation on desktop. The Android Keystore implementation is scope of T7.1; do not add a stub or plaintext fallback for it.
- Accept: migration tests (forward-only, tested from every previous version); corrupt-DB recovery test; secrets never appear in the DB or logs.

**T1.4 Core services** (P0, 5d) — `swarm-core`
- Queue manager, rate-limit/scheduler, seeding goals, completion actions, event bus with coalescing, settings service, startup restore, shutdown ordering.
- Accept: deterministic tests using an injectable clock; queue rules verified with property tests (never exceeds max active; order stable; force-start honored).

**T1.5 CLI harness** (P0, 2d) — `swarm-cli`
- Drive the full core from the terminal (add, list, stats, pause, limits). Used by integration/e2e tests and for debugging without UI.
- Accept: scripted CI scenario adds a local torrent and verifies completion.

### Phase 2 — UI shell and design system

**T2.1 `@swarm/ui` foundations** (P0, 5d)
- Tokens: HCT-based color roles from a seed (use a maintained color-utilities library), light/dark/AMOLED, type scale (self-hosted variable font; no CDN), M3E shape scale plus the shape-morph library from T0.6, elevation/state layers, **spring-based motion tokens** (expressive spatial/effects).
- Component gallery route with every component in every state, theme, and density.
- Accept: gallery passes automated axe checks; visual-regression baseline committed; zero hard-coded colors/radii outside tokens (lint rule).

**T2.2 Core components** (P0, 8d)
- Buttons, button groups, split buttons, FAB/FAB-menu, icon buttons, chips, switches/checkbox/radio, sliders, text fields, search bar/view, menus, dialogs, bottom/side sheets, snackbar, tooltip, tabs, navigation rail/bar/drawer (adaptive), toolbars, app bars, lists, cards, **virtualized data table**, progress (linear flat/wavy, circular flat/wavy), **morphing loading indicator** (plain and contained), carousel.
- Accept: each component has keyboard support, focus-visible styling, ARIA semantics, RTL support, and reduced-motion behavior; unit tests (vitest + testing-library) for behavior; gallery snapshots.

**T2.3 App shell and IPC client** (P0, 3d)
- Routing, adaptive layout (window size classes), the single `ipc` module (the only place allowed to call Tauri `invoke`), the event projection store, error toasts keyed by error code, i18n scaffolding.
- Accept: UI runs against a mock IPC in the browser (for fast dev and Playwright), and against the real core inside Tauri.

### Phase 3 — Torrent management (parity features)

**T3.1 List and add flows** (P0, 5d): torrent list, add dialog (file/magnet/URL/drag-drop/clipboard), metadata preview, file selection, save-path choice.
**T3.2 Detail panes** (P0/P1, 6d): general, files (priorities), peers, trackers (add/remove/edit), pieces map, speed graphs.
**T3.3 Queue, limits, scheduler, seeding goals** (P0/P1, 4d): UI + core wiring.
**T3.4 Settings** (P0, 4d): connection, speed, BitTorrent, paths, proxy, interface binding, UI, advanced; every setting validated in Rust with inline errors.
**T3.5 Create torrent, watch folder, labels** (P1, 4d).
**T3.6 Engine-gap closures** (P0/P1, variable): implement each gap decision from ADR-0002 (ladder 3.4).
- Accept for Phase 3 overall: an end-to-end test adds, downloads, pauses, resumes, restarts the app, seeds to a ratio goal, and removes with data, on all desktop OSes; the list stays at 60 fps with 2,000 torrents (synthetic).

### Phase 4 — Search (Prowlarr)

**T4.1 Provider trait, network policy and optional Prowlarr client** (P0, 3d) - `swarm-search`
- `SearchProvider` trait and validated result/error model (ADR-0014). Shared fail-closed HTTP transport: explicit SOCKS5 proxy only (`no_proxy()` disables implicit system/environment proxies), interface binding with fail-closed errors, filtered DNS/literal-address SSRF policy, redirect and response-size/content-type caps, timeouts, bounded retries with jitter and cancellation.
- Minimal optional Prowlarr v1 client per ADR-0005: status, indexers, health, indexerstatus, search (query, categories, indexerIds, limit, offset), `.torrent` fetch through the same-origin proxy URL with `X-Api-Key` header auth (key loaded from `SecretStore`, never persisted in settings), typed errors, partial-failure detection, redaction. Prowlarr is disabled by default.
- Accept: unreachable/401/timeouts/partial results map to distinct typed errors; no API key or raw Prowlarr description appears in logs, errors or DTOs; SSRF/redirect/size/content-type policy tests pass.

**T4.2 Built-in keyless providers and contract/security tests** (P0, 3d)
- Torrents-CSV provider (default off with explicit third-party notice): query normalization (min 3 chars, replace `:`/`&`, collapse whitespace), `after` cursor pagination, validated infohash/infohash-derived magnet, typed rate-limit/error handling.
- Internet Archive provider (default on): Lucene-escaped `advancedsearch.php` query, identifier validation, string-or-array titles, constructed `https://archive.org/download/<id>/<id>_archive.torrent` download URL, descriptive User-Agent, 429 + `Retry-After` handling and bounded concurrency.
- Fixture-based contract tests (recorded/scrubbed provider responses) and local loopback stub tests; malicious-result suite (HTML/JS in titles, huge sizes, bogus hashes, off-origin URLs, private-range redirects, oversized/wrong content-type torrent bodies). Optional live checks for built-in providers and Prowlarr/Torznab run only manually behind a non-default Cargo feature and env vars, never as ignored tests in CI; live Prowlarr remains `Needs human verification` until user infrastructure is provided.
- Accept: fixture, contract, malicious-result and SSRF tests pass hermetically; live IA/Torrents-CSV manual results recorded in `docs/reviews/phase-4/`.

**T4.3 Internet Archive web-seed downloads** (P0, 3d) - vendored engine patch (ADR-0015)
- Vendor `librqbit-core` 9.1.0 and port the minimal BEP 19 subset of upstream rqbit PR #739 into `vendor/librqbit`: `url-list`/`ws=` parsing with bounds/dedupe, web-seed workers (piece reservation, range requests, padding zeros, hash verification, backoff/Retry-After, hash-failure disable), live-state spawn and pause/delete cancellation.
- Web-seed HTTP client built by `swarm-engine` with fail-closed proxy/interface binding, filtered DNS and literal-IP checks, redirect validation (up to 5 hops), and timeouts; plain `http://` seeds allowed for BEP 19/IA with hash integrity and no credential headers.
- Accept: loopback synthetic web-seed download (single-file and multi-file) completes with no peers; pause cancels; private literal/DNS seeds are not contacted; malformed `url-list` entries are ignored/bounded; the Internet Archive sample torrent parses and maps its file URL; injected proxy/interface policy tests pass.

**T4.4 Search UX, settings and onboarding** (P0, 4d)
- Rust: `SearchSettings` (`settings.search.v1`) with provider toggles and validated Prowlarr/Torznab URLs, `SecretStore` keys (`prowlarr.api_key`, `torznab.api_key`) with write-only IPC set/clear/status commands, core orchestration (concurrent providers, cancel previous search, dedupe by infohash, per-provider partial failures, opaque result-id download resolution with torrent byte validation), typed IPC DTOs/commands and regenerated bindings.
- Svelte: Search screen with debounced search, in-flight cancel, provider/category filters, sort (seeders/size/age), dedupe, health badges, per-provider failure banner, empty/loading/error/needs-setup states with the M3E loading indicator, one-tap Download (no Stream button before Phase 5), hostile titles rendered as text. Settings section with provider toggles, Torrents-CSV notice, optional Prowlarr/Torznab URL + write-only key fields and "Test connection".
- Accept: unit/UI/e2e tests cover happy, partial-failure, empty, validation, key-redaction and malicious-title flows; keys never cross IPC back to the UI; manual screen-reader testing recorded as `Needs human verification`.

**T4.5 Generic Torznab provider** (P1, 2d)
- Optional Torznab `t=search` RSS/XML provider using `quick-xml` under size/depth caps; `torznab:attr` parsing (seeders, leechers, infohash, magneturl, category, size), `torznab.api_key` read from `SecretStore` only, secrets rejected in configured URLs, same-origin URL/magnet validation, typed errors, fixture and local stub tests.
- Accept: fixtures and local stub parse; malicious XML/titles/URLs and private-range redirects are rejected; optional live verification behind feature/env only.

**T4.6 Managed Prowlarr sidecar (desktop, optional)** (P2, 6d): only after H4 approval. Lifecycle, port selection, API-key bootstrap, health, shutdown, GPL source-offer obligations, installer size impact. Document an ADR first. Not approved, not started.
- Accept for Phase 4 overall: aggregate search works across the built-in providers, dedupes valid infohashes, reports per-provider failures, and downloads both a Torrents-CSV magnet and an Internet Archive `.torrent` via web seeds without peers; all provider/torrent/web-seed requests honor proxy/interface settings fail-closed; hostile results cannot inject URLs or scripts; no API key reaches settings, logs, errors or IPC; live built-in checks are recorded manually, and live Prowlarr plus manual screen-reader testing remain `Needs human verification`.
### Phase 5 — Streaming and playback

**T5.1 Loopback stream server** (P0, 4d) — `swarm-stream`
- Bind `127.0.0.1` on a random port; per-session unguessable token in the path; strict `Host` check (anti DNS-rebinding); no permissive CORS (missing `Origin` allowed; a single validated loopback/Tauri origin gets an exact `Access-Control-Allow-Origin` echo with `Vary: Origin` for media/track fetches, no wildcard or credentials; duplicate/bad origins rejected); correct `Range`/`206`/`416`/`Content-Type`/`Accept-Ranges`; backpressure; cancels on client disconnect.
- Engine `open_stream` drives piece prioritization (play cursor + read-ahead window + tail pieces for containers that need an index at the end).
- Accept: seek-heavy tests against a slow simulated swarm; no stalls on forward seeks into undownloaded regions beyond the expected wait; server rejects requests without a valid token/host.

**T5.2 Subtitle pipeline** (P0, 3d): detect sidecar `.srt/.vtt/.ass`, decode with encoding detection, convert SRT/ASS to WebVTT for Tier 1; fuzz the converter.
**T5.3 Tier 1 player UI** (P0, 4d): custom M3E video controls over `<video>`, buffering state tied to piece availability (show "waiting for pieces", not an infinite spinner), error fallback to "Open externally".
**T5.4 Tier 2 backends** (per ADR-0004, 6–10d): Android Media3 plugin and/or Windows libmpv, implementing `PlayerBackend` (load, play/pause/seek, tracks, select audio/subtitle, position events, errors).
**T5.5 Playback state and playlists** (P1, 3d): resume position, watched flag, natural-sort episode order, autoplay next.
**T5.6 External-player handoff** (P0, 1.5d): per-platform launch with a validated URL/path; no shell string interpolation.
- Accept for Phase 5: play a legal test video (e.g. Blender open-movie torrent) while it downloads, switch audio and subtitle tracks on supported backends, seek, close and resume, and fall back to external player when the backend reports "unsupported".

### Phase 6 — Desktop polish and release

**T6.1 Native integration** (P1, 4d): tray/menu bar, start-on-login, single instance, `magnet:`/`.torrent` association, notifications, window state.
**T6.2 Packaging** (P1, 4d): installers (MSI/NSIS, DMG, AppImage/deb/rpm, Flatpak manifest), reproducible-build notes, SBOM, third-party license report generation.
**T6.3 Updater** (P1, 3d): signed updates, user-switchable, release-channel aware, rollback guidance.
**T6.4 Performance pass** (P1, 3d): against budgets in `AGENTS.md` §9, with profiles attached to the PR.

### Phase 7 — Android

**T7.1 Android platform plugin** (P0, 6d): foreground service + notification actions, Android Keystore-backed `SecretStore`, wake/Wi-Fi locks as justified by T0.3, storage backend (per ADR-0003), runtime permissions, "Wi-Fi only" and battery-aware settings.
**T7.2 Mobile UX** (P0, 6d): compact layouts, bottom navigation, sheets instead of dialogs, predictive back, share-sheet and `magnet:` intent handling, edge-to-edge, system dynamic color, on-screen Android subtitle rendering (subtitle cues rendered in the app over the Media3 player).
**T7.3 Mobile hardening** (P0, 4d): process-death recovery, low-storage handling, Doze behavior, emulator smoke tests in CI, APK/AAB size budget.
**T7.4 Release** (P1, 3d): signed AAB/APK, F-Droid metadata (no proprietary deps), store-listing text that does not promote infringement. **Blocked by user:** "User need UI refinement after completion of project". Application name is unconfirmed; keep version 0.1.0 and application ID `dev.swarm.client`; do not release or create tags. **Blocked by T7.5** (UI refinement, Blocked by user).
**T7.5 UI refinement** (P0, scope defined with user): post-project UI refinement requested by the user. **Blocked by user:** "User need UI refinement after completion of project". The scope is not yet defined; no UI redesign starts until the user provides it. T7.4, T9.2, and T9.4 depend on this task and are Blocked while it is Blocked.

### Phase 8 — iOS (blocked on H3)
Only if H3 flips to "go": foreground-only operation, streaming-first, explicit user expectations, App Store policy review. No work before approval.

### Phase 9 — Hardening and 1.0
**T9.1 Security review** (P0, 4d): update the threat model; run cargo-fuzz targets for ≥ 1 h each in CI nightly; dependency review; Tauri capability audit (least privilege per window); CSP audit.
**T9.2 Accessibility and i18n audit** (P0, 3d): screen readers (NVDA/VoiceOver/TalkBack), keyboard-only, contrast, reduced motion, large text, RTL pseudo-locale. **Blocked by T7.5** (UI refinement, Blocked by user).
**T9.3 Soak and chaos** (P0, 3d): 72-hour soak with 100+ torrents; kill -9 tests; disk-full; network flap; clock changes.
**T9.4 Docs and release** (P0, 2d): README with honest feature/limitation list, `ARCHITECTURE.md`, user guide, legal notice (no content, user responsibility), `CHANGELOG.md`, v1.0 tag. **Blocked by T7.5** (UI refinement, Blocked by user).

---

## 7. Cross-cutting requirements (apply to every task)
- **No UI logic leaks:** parsing, validation, state machines, rate math, queue rules, URL/magnet handling are Rust. The UI formats numbers/dates for display (Intl) and nothing more.
- **Untrusted input everywhere:** torrent names, file paths, tracker URLs, peer data, web-seed URLs/data, provider responses (Prowlarr/Torznab JSON/XML, Torrents-CSV/Internet Archive JSON), subtitle files, and result titles/links are hostile until validated. See `AGENTS.md` §5.
- **Resilience:** every long operation is cancellable, has a timeout, and reports progress. App kill at any instant must not corrupt state or lose a completed download.
- **Privacy:** the only outbound connections are torrent-protocol traffic, web-seed HTTP(S) requests declared by a torrent, user-triggered requests to enabled search providers (built-in Torrents-CSV/Internet Archive and optional user-configured Prowlarr/Torznab), user-initiated downloads, and the optional update check.
- **Cross-platform parity:** if a feature differs by platform, the difference is explicit in code (`cfg`), in settings UI, and in docs.

## 8. MVP definition (first usable release, "v0.1")
Desktop (Windows + Linux + macOS): add torrents (file/magnet), manage queue and limits, file selection, detail panes, settings, search across built-in providers and optional Prowlarr/Torznab with one-tap download, Tier 1 streaming with external-player fallback, tray, signed installers where possible. M3E UI complete for these screens. Android MVP follows as v0.2. **v0.1 blockers:** physical Android device verification of the Phase 7 Needs human verification items — T7.1 foreground service/notification actions, Android Keystore `SecretStore`, wake/Wi-Fi locks, runtime permissions, Wi-Fi-only/battery-aware gating and storage backend; T7.2 edge-to-edge insets, predictive back, share-sheet/`magnet:` intents, system dynamic color and on-screen Media3 subtitle cues; T7.3 process-death recovery, Doze, and low-storage/disk-full handling.

---

## 9. Status Board (agent keeps this current)

Allowed values: `Not started`, `In progress`, `Blocked`, `Needs human verification`, `Done`. `Done` means every acceptance criterion was run and passed.

| Task | Status |
|---|---|
| T0.1 | Needs human verification |
| T0.2 | Needs human verification |
| T0.3 | Needs human verification |
| T0.4 | Needs human verification |
| T0.5 | Needs human verification |
| T0.6 | Needs human verification |
| T0.7 | Needs human verification |
| T1.1 | Done |
| T1.2 | Done |
| T1.3 | Done |
| T1.4 | Done |
| T1.5 | Done |
| T2.1 | Done |
| T2.2 | Done |
| T2.3 | Done |
| T3.1 | Done |
| T3.2 | Done |
| T3.3 | Done |
| T3.4 | Done |
| T3.5 | Done |
| T3.6 | Done |
| T4.1 | Done |
| T4.2 | Done |
| T4.3 | Done |
| T4.4 | Done |
| T4.5 | Done |
| T4.6 | Not started |
| T5.1 | Done |
| T5.2 | Done |
| T5.3 | Done |
| T5.4 | Done |
| T5.5 | Done |
| T5.6 | Needs human verification |
| T6.1 | Needs human verification |
| T6.2 | Needs human verification |
| T6.3 | Needs human verification |
| T6.4 | Needs human verification |
| T7.1 | Needs human verification |
| T7.2 | Needs human verification |
| T7.3 | Needs human verification |
| T7.4 | Blocked |
| T7.5 | Blocked |
| T9.1 | Done |
| T9.2 | Blocked |
| T9.3 | Needs human verification |
| T9.4 | Blocked |

**Blocked by user:** T7.5 (UI refinement) - "User need UI refinement after completion of project"; scope is not yet defined. T7.4 (Release), T9.2 (Accessibility and i18n audit), and T9.4 (Docs and release) depend on T7.5 and are Blocked. Do not release or create tags; the application name remains unconfirmed, and version 0.1.0 plus application ID `dev.swarm.client` are kept. Physical Android device checks for T7.1-T7.3 remain Needs human verification and are v0.1 blockers. T9.1 is Done: nightly fuzz run `53138423579` on `main` commit `ee88698` passed all nine targets for 3,600 s each (jobs 3,773-3,889 s), after fixing a tracker normalization cap bug found by run `53129144210`, and post-merge main CI run `53138411806` passed all 11 jobs. T9.3's full 72-hour / 120-torrent soak (expected 35 kills and 35 flaps) remains Needs human verification; run it per `docs/runbooks/soak.md`. The Phase 9 gate remains Pending.

| Phase gate | Human approval |
|---|---|
| Phase 0 | Approved |
| Phase 1 | Approved (2026-12-28; Android CI run 52310499423 green) |
| Phase 2 | Approved (2026-12-29; owner's conditional approval satisfied — real-desktop review defects fixed and verified, CI run 52397634313 green; ADR-0012 flagged for explicit human sign-off) |
| Phase 3 | Approved (2026-12-29; CI run 52496841471 green on all six jobs on ebe2bf0; real-desktop Windows rerun 75/75 in docs/reviews/phase-3; ADR-0013 and ADR-0012 accepted with no accepted privacy, security, or data-loss risk; manual screen-reader testing remains Needs human verification) |
| Phase 4 | Approved (2026-12-30; commit 28ada6c CI runs 52587242087/52587252782 green on all six jobs; real-desktop Windows Internet Archive search + peerless web-seed download 31/31 in docs/reviews/phase-4; Search/Settings design review 30 screenshots with fixes; live Prowlarr/Torznab and manual screen-reader testing remain Needs human verification; T4.6 not started) |
| Phase 5 | Approved (2026-12-30; owner confirmed Windows playback works; ADR-0020 GPL-3.0-or-later + libmpv notices + source offer accepted, exact pinned DLL obligations to verify before packaging; CI runs 52786782059/52786790752/52789677093/52789684172 green on all seven jobs including fuzz on bbe86c5/0dd51ba/0fb9669; real-desktop Windows 14/14+33/33+12/12 and Android emulator 24/24 evidence in docs/reviews/phase-5; remaining NHV: macOS/Linux Tier 1, physical Android device/non-x86_64/external intents/on-screen subtitle cues (now required in T7.2), macOS/Linux/Android external handoff, direct libmpv popup input/window move/DPI, release DLL bundling/GPLv3 notices, manual screen-reader pass, Phase 4 carry-over) |
| Phase 6 | Approved (2026-12-31; gate satisfied per user: CI runs 52936849556/52936855626 green on all 10 jobs on ab43a9ac6b1544f83071b7d9a10c3e6e8c3e2c57, including macOS/Ubuntu/Windows package builds and Android debug APK; Windows 11 NSIS install/real-desktop integration/uninstall evidence in docs/reviews/phase-6; local `just check`, `cargo deny check`, `cargo audit`, `just licenses-check`, `just sbom-check` passed; T6.1-T6.4 remain Needs human verification for macOS/Linux/Flatpak, MSI, signed updater keys/endpoints, visual toast/click, magnet default user choice, GPLv3 source offer, OS signing, on-device Android, and manual screen readers) |
| Phase 7 | Approved (2027-01-01; CI runs 53101916900 (pull_request) and 53101909796 (push) green on all 11 jobs at 63c1bb664a67f41834d3176166b06c474d709e53, including Android emulator smoke, `android-size`, and `gallery`; T7.1-T7.3 remain Needs human verification; T7.4 excluded and Blocked, depending on T7.5 UI refinement which is Blocked by user; no release, tag, signing key, app-name, or app-ID change; T7.1-T7.3 physical-device checks are v0.1 blockers) |
| Phase 9 | Pending |

**Open human decisions:** H2 name/bundle ID · H5 distribution · H6 signing · H7 default connection settings. Resolved 2026-12-27: H1 (GPL-3.0-or-later) · H3 (iOS no-go for v1) · H4 (Prowlarr user-run, no sidecar in v1).
