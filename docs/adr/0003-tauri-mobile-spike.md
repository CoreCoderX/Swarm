# ADR-0003: Adopt the Tauri 2 Android shell with a `dataSync` foreground service and app-specific external storage

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent (spike measurements and recommendation); project
  owner (H1 GPL-3.0-or-later, H3 iOS not in v1, H4 Prowlarr is user-run)
- **Related tasks:** T0.3; T7.1 and T7.2 follow-up resolutions recorded below
- **Related ADRs:** ADR-0001, ADR-0002, ADR-0007 (future IPC contract); follow-ups
  in T7.1, T7.2, T7.3, T7.4

## Context

T0.3 asks for a "hello torrent" application on Android that proves the mobile
architecture before Phase 1 commits to it:

- an engine that starts, downloads, survives screen-off under a foreground
  service, and survives process kill and resumes from persisted state;
- a resolved storage strategy (app-specific vs MediaStore vs SAF-backed) with a
  working prototype;
- decisions for the foreground-service type and its limits, notification
  actions, the Wi-Fi-only toggle, and cleartext-to-LAN configuration;
- an iOS feasibility and App Store risk note only (H3 keeps iOS out of v1);
- measured battery and memory notes, chosen approach, and rejected alternatives.

### Prototype shipped with this ADR

Nothing in the T0.3 prototype is an engine or UI foundation; the parts and their
fate:

| Part                                                         | Location                                                            | Fate                                                      |
| ------------------------------------------------------------ | ------------------------------------------------------------------- | --------------------------------------------------------- |
| Platform plugin (Rust crate + Kotlin/Android library module) | `plugins/platform-android/`                                         | Seed for T7.1; workspace member, unit-tested on host      |
| Hello engine, poller, Tauri commands                         | `apps/app/src-tauri/src/hello.rs`                                   | Throwaway; replaced by `crates/swarm-engine` in Phase 1/2 |
| Hello page and typed IPC wrapper                             | `apps/app/ui/src/routes/+page.svelte`, `apps/app/ui/src/lib/ipc.ts` | Throwaway; replaced by the real UI                        |
| Host seeder + tracker (`serve` scenario)                     | `spikes/engine/` (T0.2 harness)                                     | Test harness only                                         |
| Android build recipes                                        | `justfile` (`android-init`, `android`)                              | Kept                                                      |

### Pinned versions and environment

- **Rust/JS:** Rust 1.99.0; `tauri 2.13.1`, `tauri-build 2.8.1`, `@tauri-apps/api 2.13.0`,
  Tauri CLI 2.13.1; `librqbit = "=9.1.0"` with `default-features = false` and
  `features = ["rust-tls", "http-api-client"]` (ADR-0002). `tokio` only for
  `sync`/`time`; `url 2`, `serde`, `serde_json`, `thiserror 2`.
- **Android toolchain:** compileSdk/targetSdk **37** (Android 17), minSdk **24**,
  NDK 28.2.13676358, Gradle 9.9.2, Android Gradle Plugin 9.5.2, Kotlin 2.2.10,
  `androidx.core:core-ktx:1.13.1`. Application id `dev.swarm.client` (provisional,
  H2 still open). `apps/app/src-tauri/gen/android/` is generated and gitignored.
- **Plugin manifest additions (merged manifest checked with `aapt2`):**
  `INTERNET`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`,
  `POST_NOTIFICATIONS`, `ACCESS_NETWORK_STATE`, `ACCESS_LOCAL_NETWORK`;
  `SwarmForegroundService` is `exported=false` with
  `foregroundServiceType=dataSync` (`0x1`).
- **Test environment:** Windows 11 Home 10.0.26300, Ryzen 7 8845HS, 15.3 GB RAM.
  Android emulator AVD `Medium_Phone_API_36.1` (Android 16, API 36,
  `sdk_gphone64_x86_64`, Google APIs Play Store image, 2 GB RAM, x86_64,
  1080×2400 @ 420 dpi, headless, `-gpu swiftshader_indirect`, cold boot).
  The data partition had to be raised from 6 GB to 12 GB because the 249.3 MB
  debug APK did not fit ("Requested internal only, but not enough space").
- **Not available in this session:** a physical Android device (no device
  attached to `adb`), an API 37 system image, any iOS toolchain/device, and
  Docker. Those items are therefore `Needs human verification`, never `Done`.

## Options considered

### Storage strategy

- **Option A — app-specific external files directory (chosen).**
  `Context.getExternalFilesDir(null)` (observed:
  `/storage/emulated/0/Android/data/dev.swarm.client/files`) with a `swarm/`
  subdirectory for downloads, persist session and state files. No storage
  permission is required, the path is a normal POSIX directory that librqbit
  can write multi-file torrents into, and it survives process death. Costs:
  the directory is removed on uninstall, Android 11+ blocks other apps and file
  managers from browsing `Android/data`, so finished downloads must be exported
  (MediaStore/SAF) before users can open them from other apps easily.
- **Option B — internal `filesDir` only.** Always available and private, but
  equally invisible to the user, awkward to inspect, and no benefit over the
  app-specific external directory on modern devices where both share the same
  data partition. Rejected as the only location; a fallback when external
  storage is unmounted remains a T7.1 task (the prototype returns
  `storage_unavailable` in that case).
- **Option C — MediaStore.** Correct for publishing finished media into shared
  collections, wrong for an engine workspace: no arbitrary directory layout, no
  atomic rename/seek/fastresume semantics, API-level differences, and deleting
  or resuming partial downloads is unreliable. Rejected for engine storage; it
  is the right tool for a future "export/save to Downloads" action.
- **Option D — SAF tree.** User-granted document trees are provider-backed
  URIs, not filesystem paths; librqbit cannot write through them without a
  heavyweight shim, I/O goes through DocumentsProvider, and persistent
  permissions add user friction. Rejected for engine storage; acceptable for
  import/export pickers later.
- **Option E — shared `/sdcard/Download` with legacy storage or
  `MANAGE_EXTERNAL_STORAGE`.** Broad filesystem access is a privacy/security
  liability and Play restricts it. Rejected.

### Foreground-service type and limits

- **Option A — `dataSync` (chosen).** Matches active download/upload.
  `FOREGROUND_SERVICE_DATA_SYNC` is a normal permission for this type. Since
  targetSdk 35, Android imposes a **6-hour-per-24-hour** budget on `dataSync`
  foreground services running in the background: when exhausted the system
  calls `Service.onTimeout(startId, fgsType)` and the app must call
  `stopSelf()` within seconds; `startForeground()` throws
  `ForegroundServiceStartNotAllowedException` until the user brings the app to
  the foreground (which resets the budget). `dataSync` services also cannot be
  started from `BOOT_COMPLETED` (Android 15+).
- **Option B — `specialUse`.** No 6-hour timeout, but requires the
  `PROPERTY_SPECIAL_USE_FGS_SUBTYPE` declaration and a Play review justification.
  A general BitTorrent client does not meet the narrow special-use bar.
  Rejected as the primary type; could be revisited only if the Play listing
  qualifies for a specific declared use.
- **Option C — `mediaProcessing`.** Same 6-hour budget and semantically wrong
  (it is for transcoding/media processing, not network transfer). Rejected.
- **Other paths (not chosen for v1):** a user-initiated data-transfer job
  (`JobInfo.setUserInitiated(true)`, API 34+) is worth evaluating in T7.1 as a
  companion for transfers the user expects to outlive six background hours.
  It was not prototyped here.

### Notification actions

- **Option A — explicit service `PendingIntent`s + shared snapshot (chosen).**
  Pause/Resume/Stop actions target `SwarmForegroundService` with
  `PendingIntent.getService(..., FLAG_UPDATE_CURRENT or FLAG_IMMUTABLE)`.
  The service updates a synchronized snapshot (`SwarmForegroundState`), Rust
  polls the snapshot and reconciles the torrent engine. No activity needs to be
  alive and no broadcast is exported.
- **Option B — activity intents.** Every action would bring the app UI to the
  foreground; slower, and the engine action would still have to cross into
  Rust. Rejected.
- **Option C — manifest broadcast receiver.** Adds an exported surface and
  permission considerations for no benefit over a direct explicit service
  intent. Rejected.

### Wi-Fi-only enforcement

- **Option A — Rust-side polling of `ConnectivityManager` (chosen for the
  prototype).** Every active tick (300 ms) the poller reads the own-network
  status and pauses/resumes the engine when `wifi_only` is set and the active
  transport is not Wi-Fi. No extra thread or callback plumbing, and the policy
  is visible in the status file.
- **Option B — `ConnectivityManager.NetworkCallback` push events.** More
  efficient (no 300 ms polling while active) and reliable for transient
  switches. Recommended follow-up for T7.1 rather than a different policy.

### Cleartext-to-LAN

- **Option A — native engine sockets stay allowed, WebView stays locked (chosen).**
  The generated Gradle template sets `usesCleartextTraffic` to `true` only for
  debug builds and `false` by default/release. Rust HTTP(S) (reqwest/hyper in
  librqbit) opens native sockets and is not governed by
  `NetworkSecurityPolicy`, so `http://` torrent URLs, HTTP trackers and a LAN
  Prowlarr keep working even with `usesCleartextTraffic=false`; the WebView CSP
  (`connect-src 'self' ipc: http://ipc.localhost`) already prevents the UI from
  fetching LAN HTTP. Verified by running a debug APK rebuilt with
  `usesCleartextTraffic=false` (see Evidence, Run C).
- **Option B — a `network_security_config` cleartext exception for LAN domains.**
  Only relevant to Java/WebView clients; the UI never talks HTTP directly, so
  this would loosen protections without helping the engine. Rejected for v1.
- **Option C — allow cleartext globally in release.** Unnecessary exposure.
  Rejected.

### iOS (documentation only, H3 keeps iOS out of v1)

- **Option A — foreground-only iOS client** (no background transfers, no
  seeding while backgrounded, streaming-first). This is the only realistic App
  Store-compatible scope if H3 ever flips.
- **Option B — try to keep a BitTorrent engine alive in the background.**
  Not implementable as a regular App Store app: iOS suspends apps shortly after
  they enter the background; declared background modes are purpose-specific
  (audio, location, VoIP, Bluetooth, external accessory, etc.) and App Review
  Guideline 2.5.4 restricts background services to their intended purposes.
  Background `URLSession` transfers cover HTTP(S) only and are handed to the
  system daemon, and `BGProcessingTask`/`BGAppRefreshTask` are discretionary
  maintenance windows scheduled by the system, not a durable daemon. Rejected.
- **Store risk.** Apple rejected a BitTorrent-related app in 2009 on copyright
  infringement grounds (TorrentFreak), and reviewers keep broad discretion over
  apps connected to unauthorised distribution. Any iOS build needs legal and
  product review before work starts; nothing was built for iOS in T0.3.

## Decision

1. **Android shell and ownership.** The app is a Tauri 2 shell. A dedicated
   mobile plugin crate, `tauri-plugin-platform-android` (Rust plugin
   `"platform"` + Kotlin class `dev.swarm.platform.PlatformPlugin`), owns
   Android platform concerns: foreground service, notification, launch extras,
   network status, storage paths, device info and runtime permissions. Torrent
   logic stays in Rust. Every Kotlin command is called only from Rust through
   `PluginHandle::run_mobile_plugin_async`; none is reachable from the webview.
2. **Storage.** All engine data lives under
   `<getExternalFilesDir(null)>/swarm/`:
   `downloads/` (payload), `session/` (librqbit fastresume and torrent cache),
   `hello-state.json` (versioned persisted state, written atomically through a
   temporary file and rename) and `hello-status.json` (2 s diagnostic mirror
   for tests). No storage permission is requested. If external storage is
   unavailable the prototype fails with `storage_unavailable`; T7.1 must decide
   between a fallback and asking the user to mount storage. Export of finished
   downloads to shared storage uses MediaStore/SAF in a later task, not the
   engine workspace.
3. **Foreground service.** `SwarmForegroundService` runs as type `dataSync`,
   returns `START_NOT_STICKY`, posts notification id `4201` on channel
   `swarm_downloads` (importance low, no badge), and enters the foreground
   with `ServiceCompat.startForeground(..., FOREGROUND_SERVICE_TYPE_DATA_SYNC)`.
   Start failures (`SecurityException`, background-start restriction, exhausted
   budget) are recorded in the snapshot (`lastStartError`) so Rust sets
   `fgs_suppressed` and does not retry in a loop; an explicit user start/resume
   re-arms the attempt. `onTimeout(startId, fgsType)` records the timeout,
   removes the notification and calls `stopSelf(startId)`; Rust observes the
   timeout count, marks the torrent paused, persists that state and stops the
   engine. The six-hour background budget is accepted for v1: background
   transfers pause when the system ends them, the user sees "paused", and
   reopening the app resets the budget so the transfer can continue.
4. **Notification actions.** The notification offers Pause/Resume (depending on
   state) and Stop. All three are service `PendingIntent`s
   (`FLAG_UPDATE_CURRENT or FLAG_IMMUTABLE`, one request code per action);
   tapping the notification opens the activity with the launcher intent.
   `SwarmForegroundState` exposes a snapshot (`running`, `paused`,
   `startedAtMs`, `lastAction`, `actionSeq`, `startCount`, `stopCount`,
   `destroyedCount`, `timedOut`, `timeoutCount`, `lastStartError`, `title`,
   `text`, `updatedAtMs`). The Rust poller (300 ms active, 2 s idle)
   reconciles `actionSeq`: pause sets `userPaused`, resume clears it, stop
   removes the engine and persists `active=false`. Notification text updates
   go through `PlatformPlugin.updateForeground`, which updates the snapshot and
   re-posts directly (never a background `startService`, which Android 12+
   would reject); Rust throttles updates to one per second or on a paused-state
   change. The measured wakelock cost of that cadence (Evidence) makes
   throttling to changed text and a longer interval a T7.1 requirement.
5. **Wi-Fi-only toggle.** Feasible and implemented: a persisted `wifiOnly` flag
   (launch extra `--ez swarm_wifi_only true` or the UI checkbox) plus the
   active transport from `ConnectivityManager`; when enabled and transport is
   not `wifi` the engine is paused (`wifiPaused`), the notification says
   "waiting for Wi-Fi", and the engine resumes automatically when Wi-Fi
   returns. Caveat: a VPN active network reports transport `vpn`, so the
   prototype pauses even if the underlying link is Wi-Fi; T7.1 should inspect
   underlying networks and decide how to treat Ethernet/metred links.
6. **Cleartext to LAN.** Keep Rust as the only network client; treat
   `http://` torrent/tracker URLs as valid engine inputs regardless of the
   Android cleartext flag; keep the WebView on the existing CSP and have no
   WebView HTTP calls. The generated project defaults release to
   `usesCleartextTraffic=false`; because `gen/android` is gitignored, T7.4 must
   make that manifest policy explicit and tested in the release pipeline
   instead of relying on generated defaults. On Android 17 (targetSdk 37) the
   manifest declares `ACCESS_LOCAL_NETWORK`; the plugin exposes it as a runtime
   permission (`localNetwork`) and the app maps it to "unknown" below API 37
   (where `INTERNET` already grants local access). Runtime grant/deny behaviour
   on an API 37 image remains unverified.
7. **iOS.** Not built (H3). Feasibility is foreground-only; background seeding
   or background BitTorrent transfers are not realistic on iOS, and App Store
   risk remains high. Revisit only on an explicit H3 change with legal review.
8. **Throwaway boundary.** `hello.rs`, the hello commands and the hello page
   are removed when `swarm-engine` and the real UI land. The Kotlin service,
   notification, snapshot and permission plumbing are kept and hardened in
   T7.1. `hello-state.json` is not a production schema; the real store is T1.3.

## Consequences

- **Positive:** the full mobile loop is proven on an Android 16 emulator:
  cold-start from launch extras, HTTP torrent fetch, 64 MiB transfer with
  SHA-256 match, pause/resume/stop from notification actions, screen-off
  survival with screen off and activity backgrounded, `kill -9` recovery with
  fastresume (restored at 90.2% and completed), Wi-Fi-only pause on LTE and
  resume on Wi-Fi, and HTTP transfer with `usesCleartextTraffic=false`.
- **Negative / costs:**
  - `dataSync` is capped at 6 h per 24 h in the background; no continuous
    overnight seeding without a foreground app or a `specialUse` justification.
  - `START_NOT_STICKY` plus process death means a killed process needs the user
    (or another launcher path) to reopen the app before transfers resume.
  - App-specific external storage is not user-browsable on Android 11+ and is
    deleted on uninstall; export is a required follow-up.
  - Polling `getServiceState` every 300 ms while active, plus one notification
    re-post per second, is measurable overhead: in a 46 s background transfer
    window the app UID used ~5.0 s CPU and the notification manager held a
    partial wakelock 7.8 s (36 posts). Both should shrink in T7.1.
  - The emulator gives no trustworthy absolute battery drain
    (`Computed drain: 0`), so only CPU, wakelock, packet and memory counters are
    meaningful here; real battery figures need a physical device.
  - The Android build emits one `unused_must_use` warning from Tauri's generated
    mobile entry wrapper because `swarm_app_lib::run` returns
    `tauri::Result<()>`; desktop `main` propagates the error. T7.1 should add a
    mobile startup error channel (logcat/JNI) rather than silencing it.
  - **Dependency advisory:** moving librqbit into the workspace dependency graph
    pulls `ringbuf 0.4.8` through `librqbit-utp 0.7.0` (an unconditional
    dependency of librqbit 9.1.0). `cargo deny` and `cargo audit` flag
    RUSTSEC-2026-0293 (double free / use-after-free when an element's `Drop`
    panics inside `Consumer::skip`/`clear`). `librqbit-utp 0.7.0` requires
    `ringbuf ^0.4.7`; the fixed `0.5.2` is semver-incompatible and no newer
    librqbit-utp is pinned. The ignore with this reasoning is recorded in
    `deny.toml` and `.cargo/audit.toml`; **the project owner must confirm this
    risk acceptance at the Phase 0 gate**, and T9.1 must re-check when
    librqbit-utp updates `ringbuf`.
  - **RUSTSEC-2026-0293 reachability re-verified from source (2026-12-28):
    unreachable.** Advisory `RUSTSEC-2026-0293` (dated 2026-09-21, categories
    `memory-corruption`, fixed in `ringbuf 0.5.2`) affects only
    `Consumer::skip` and `Consumer::clear` in `ringbuf < 0.5.2`:
    `ringbuf-0.4.8/src/traits/consumer.rs:227-237` (`skip`) and `:242-252`
    (`clear`) loop `ptr::drop_in_place` over occupied slots and call
    `advance_read_index` only after the loop, so a panic in an element's
    `Drop` mid-loop leaves the read index on already-dropped slots and the
    buffer destructor drops them again. Dependency scope: `cargo tree -i
ringbuf --locked` resolves `ringbuf v0.4.8 <- librqbit-utp v0.7.0 <-
librqbit v9.1.0 <- swarm-app v0.1.0` only (one `ringbuf` entry in
    `Cargo.lock`; no other workspace crate reaches it). Usage in
    `librqbit-utp-0.7.0`: the only
    ring buffer type is `type RingBuf = SharedRb<Heap<u8>>`
    (`src/stream_tx.rs:129`); all `RingBuf` use in `src/stream_tx.rs` and
    `src/stream_dispatch.rs` is `new`, `split`, `push_slice`, `as_slices`,
    `capacity`, `is_empty`, `grow`, and `skip`. `clear` is never called
    anywhere in `librqbit-utp 0.7.0`. The only affected call is
    `self.consumer.lock().skip(count)` in `UserTx::truncate_front`
    (`src/stream_tx.rs:82-91`), reached from `stream_dispatch.rs:1000-1001`
    with `result.on_ack_result.acked_bytes`; the other `.skip(...)` matches in
    the crate are `Iterator::skip` on slices/args, not ring-buffer calls.
    The element type is `u8`, which has no `Drop` implementation (no drop
    glue; `core::ptr::drop_in_place::<u8>` is a no-op and cannot panic), so
    the loop in `skip` cannot unwind before `advance_read_index`. A buffer
    drop also only visits `u8` slots. Therefore the panicking-`Drop` trigger
    required by RUSTSEC-2026-0293 cannot occur in this dependency tree, and
    the advisory is unreachable. Keep the `deny.toml` / `.cargo/audit.toml`
    ignores until `librqbit-utp` moves to `ringbuf >= 0.5.2`; T9.1 re-checks
    this evidence on every librqbit-utp update.
- **Follow-ups:**
  - **Human verification for T0.3:** run the same APK/tests on a physical
    Android device; verify `ACCESS_LOCAL_NETWORK` grant/deny on an API 37
    device or image; record real battery drain with `dumpsys batterystats` on
    hardware; re-run the 6 h timeout path (can be shortened only on rooted/test
    builds) and deep-Doze behaviour.
  - **T7.1:** `NetworkCallback`, notification throttling, storage fallback and
    export, mobile startup error reporting, Keystore, wake/Wi-Fi locks as
    justified by this ADR, and evaluation of user-initiated data-transfer jobs.
  - **T7.3:** process-death matrix, low-storage, Doze, emulator smoke tests in
    CI.
  - **T7.4:** explicit release manifest policy (cleartext false, no debug
    permissions), signing, AAB.
  - **T1.x:** delete `hello.rs` and move the engine behind `swarm-engine`.
  - **T9.2:** WebView DOM was not exposed to `uiautomator` (node reported as
    `NAF`), so accessibility verification needs TalkBack on a real build.

## T1.2 follow-up: hello spike removed

- T1.2 deleted `apps/app/src-tauri/src/hello.rs` together with the 13 hello
  commands, the hello UI page and wrappers, and the `error.hello.*` keys.
  The shell retains `Platform::init()`, the typed `ipc_sample_roundtrip`
  command, the IPC self-test card, and `export_bindings`; the generated
  TypeScript bindings were regenerated and the shell no longer depends on
  `librqbit`, `serde`, `tokio`, or `url` (`serde_json` remains a test-only
  dependency for `tests/ipc_roundtrip.rs`). Only `crates/swarm-engine` imports
  `librqbit` now.
- The Android foreground-service measurements and platform-plugin behaviour
  recorded above remain the platform evidence for T7.1; the real engine is
  wired behind IPC in Phase 3, and `hello-state.json` was never a production
  schema.

## T7.1 follow-up resolution (2026-12-31)

The production shell (`apps/app/src-tauri/src/mobile.rs`), the platform plugin
(`plugins/platform-android/`), `swarm-core`, `swarm-ipc`, and the Settings UI
now implement the T7.1 follow-ups listed above. The decisions and their limits:

1. **Structured notification.** `ForegroundRequest`/`ServiceState` carry only
   structured fields (downloading/seeding/queued counts, `paused`, stable
   `waitingReason` tokens `wifi_only`/`battery`/`low_storage`, aggregate speeds,
   lifecycle counters). `SwarmNotifications.kt` composes all user-visible prose
   from localized `res/values/strings.xml` strings, plurals, and
   `Formatter.formatFileSize`; Rust never sends prose. The notification remains
   a low-importance `swarm_downloads` channel with Pause/Resume and Stop
   immutable service `PendingIntent`s and a content intent to the activity.
2. **Notification throttling and reconciliation.** The mobile controller actor
   ticks once per second (down from the prototype's 300 ms poll), refreshes
   conditions every second tick (2 s) and permission state every fifth tick
   (5 s), and polls `getServiceState` on each tick. Static changes (counters,
   paused state, waiting reason) update the notification immediately; speed-only
   changes are throttled to one update per 5 s
   (`NOTIFICATION_SPEED_INTERVAL_MS`). Updates call `updateForeground` directly
   (never a background `startService`); a `SERVICE_NOT_RUNNING` rejection makes
   the planner republish the notification on the next plan. Notification actions
   are reconciled through `actionSeq`; `pause`/`resume` map to
   `Core::pause_all`/`resume_all`; `stop`/`timeout` pause all and suppress
   further foreground starts until an explicit resume or app foreground event.
   Start failures (`lastStartError` or a 10 s unconfirmed start) suppress retry
   loops; the app foreground (`RunEvent::Resumed` -> `notify_resumed`) and the
   controller's `resume` path clear the suppression and re-evaluate.
3. **Foreground-service timeout and date.** `dataSync` remains the type with the
   6 h per 24 h background budget. `onTimeout` records `timedOut`/`timeoutCount`,
   releases locks, removes the notification, and stops the service; Rust pauses
   all torrents, persists the state, and stops driving the service. Reopening
   the app resets the budget and allows the user to resume. The six-hour path
   remains unexercised in real time (T0.3 limits).
4. **`NetworkCallback` and Wi-Fi-only.** `SwarmNetworkMonitor.kt` registers a
   `ConnectivityManager.NetworkCallback`, caches the active network facts
   (`connected`, `transport`, `validated`, `metered`, `vpnActive`,
   `availableTransports`, `changeSeq`), refreshes on every callback, and forces a
   lock sync on change. Missing capabilities, registration failure, or a probe
   exception fail closed as disconnected and metered. `NetworkCapabilities`
   reports every transport present on the active network; the primary transport
   prefers Wi-Fi, Ethernet, VPN, cellular, Bluetooth, USB, other. The Wi-Fi-only
   policy is enforced in `swarm-core` against the metered/connected facts
   (`metered = !connected || active network is metered`), not against transport
   equality. This replaces the prototype's `transport != wifi` rule: Ethernet
   and a VPN link that reports unmetered are allowed, while a metered or
   unvalidated cellular link (or missing facts) is blocked. Underlying networks
   behind a VPN are not enumerated individually; if Android reports the VPN
   active network as metered or without `NET_CAPABILITY_NOT_METERED`, it blocks.
5. **Wake and Wi-Fi locks.** `SwarmTransferLocks.kt` holds a non-reference-
   counted `PARTIAL_WAKE_LOCK` only while the service is running, not paused,
   has no waiting restriction, and has at least one downloading, seeding, or
   queued torrent. A `WifiLock` is additionally held only while that condition
   holds and the primary transport is `wifi` (`WIFI_MODE_FULL_LOW_LATENCY` on
   API 29+, `WIFI_MODE_FULL_HIGH_PERF` below; `CHANGE_WIFI_STATE` is not
   needed). Both locks are released on pause, stop, timeout, destroy, network
   change away from Wi-Fi, and whenever no active/queued work remains. Acquire
   or release failures are logged as warnings and never crash the service. The
   old prototype's 300 ms poll and 1 Hz notification refresh — the measured
   avoidable wakelock cost — are gone; real hardware battery drain is still
   unmeasured.
6. **Storage fallback and export.** `StorageInfo::app_storage_root()` prefers
   the app-specific external files directory while
   `Environment.getExternalStorageState() == "mounted"` and the path is
   non-empty, and otherwise falls back to app-private `Context.getFilesDir()`
   so transfers continue when external shared storage is unmounted or
   read-only. `available_bytes_for_storage()` reads the matching volume's
   `StatFs` free bytes for the low-storage guard. The Android workspace is
   `<root>/swarm` with `downloads/` payload, `session/` engine state, and
   `swarm.sqlite3`; no storage permission is requested. Exporting completed
   downloads into shared storage via MediaStore/SAF is not part of T7.1 and
   remains a follow-up before mobile public release.
7. **Android Keystore `SecretStore`.** `AndroidSecretStore` implements the
   existing `SecretStore` seam over the plugin's `getSecret`/`setSecret`/
   `deleteSecret` commands. `SwarmSecrets.kt` encrypts values with AES-256-GCM
   under a non-exportable AndroidKeyStore key (`dev.swarm.secrets.v1`, 12-byte
   random IV, 128-bit tag) with the secret key name bound as AAD, and stores
   `Base64(iv || ciphertext)` in the app-private `swarm_secrets`
   `SharedPreferences` file committed synchronously. Keys are validated
   (1-128 lowercase ASCII letters/digits/`.`/`_`/`-`, alphanumeric at both
   ends), values are non-empty UTF-8 up to 2048 bytes with no NUL. There is
   deliberately no plaintext fallback: Keystore/storage failures reject the
   call, native messages are dropped, and Rust maps them to stable
   `SecretError`s (`SECRET_CORRUPT` → `CorruptEntry`, `INVALID_*` →
   `InvalidValue`, anything else → `Unavailable`). Rust re-validates loaded
   values and treats malformed ones as corruption. On non-Android targets the
   adapter fails closed with `Unavailable`; secrets never enter SQLite or logs.
   The plugin exposes no JavaScript commands; the shell calls it only from Rust.
8. **Runtime permissions.** The plugin declares aliases `postNotification`
   (`POST_NOTIFICATIONS`) and `localNetwork` (`ACCESS_LOCAL_NETWORK`), with
   states `granted`, `denied`, `prompt`, `prompt-with-rationale`, or `unknown`.
   `localNetwork` is expected to report `unknown` on API levels below 37
   (where `INTERNET` already covers local network access); the exact
   per-API-level normalization comes from Tauri's permission plumbing and has
   not been checked on a device. The manifest declares `FOREGROUND_SERVICE`,
   `FOREGROUND_SERVICE_DATA_SYNC`, `POST_NOTIFICATIONS`, `ACCESS_NETWORK_STATE`,
   `WAKE_LOCK`, and `ACCESS_LOCAL_NETWORK`. The mobile controller serializes
   permission requests through the actor (one in flight; concurrent requests
   get `mobile_permission_failed` with rule `busy`), runs the prompt on a
   separate async task so the controller actor keeps serving status, and
   returns a fresh status. The Settings UI shows request buttons
   only for `prompt`/`prompt-with-rationale`; grant/deny on an API 37 image is
   still unverified because no API 37 system image is installed.
9. **Startup error reporting.** Android cannot call platform plugin commands
   or resolve app paths inside Tauri's `setup` callback because those calls
   dispatch to the Android main thread, which is still draining setup. The
   shell now manages a pending `AppState` (`Pending` → `Ready`/`Failed` watch
   channel) and runs `bootstrap_android` on a background task once setup
   returns; `build_app` on Android only builds the event loop and reports a
   `build_app` failure to stderr. Bootstrap failures log stable codes/tokens
   (never secrets or file contents) through `Platform::log_error` to logcat
   under tag `Swarm` (truncated to 2000 chars) and `tracing::error`, and are
   returned to IPC callers as the startup error envelope. Foreground-service
   start failures are reported in `foreground.lastStartError` (stable tokens
   for bridge errors, or the native `lastStartError` from the service), and
   state transition/start failures are logged with structured tokens.
10. **User-initiated data-transfer job evaluation.** Android 14+ (API 34)
    `JobScheduler` user-initiated jobs (`JobInfo.Builder.setUserInitiated(true)`)
    were evaluated for background-only transfer work and rejected for v0.2:
    jobs provide no ongoing foreground notification with Pause/Resume/Stop
    actions, are scheduled/deferred by the system with execution windows and
    constraints, and cannot sustain continuous peer/seeding sockets or the
    visible "download active" contract this app requires. The `dataSync`
    foreground service with the 6 h/24 h budget plus automatic pause on
    `onTimeout` remains the model. If a future feature needs deferred
    maintenance while the app is not foregrounded (for example periodic
    checkpoint cleanup), a user-initiated job can be re-evaluated for that
    narrow non-transfer purpose.
11. **Mobile transfer policy (`swarm-core`).** `MobileSettings
{wifi_only, battery_aware}` is persisted as `settings.mobile.v1` (defaults
    off) and exposed through `settings_set_mobile`, `mobile_status`, and
    `mobile_permission_request` (72 registered IPC commands total). The pure
    policy marks Wi-Fi-only when enabled and the active network is metered;
    battery-aware when enabled and the device is discharging below 20%, in
    battery saver, or with unknown battery level; and low storage whenever free
    bytes are below 256 MiB, regardless of the toggles, to protect against data
    loss. `MobileConditions::default()` fails closed (metered, not charging,
    unknown battery/storage). `Core::set_transfer_conditions` pauses active
    torrents while any blocker applies and resumes queue-eligible torrents when
    cleared, preserving user pauses and notification Pause state;
    `Core::transfer_work` reports user-desired active work separately from
    visible counters so the service stays alive while a restriction waits.
    Settings -> Mobile shows the two switches, live network/battery/storage,
    blockers, foreground state, permission states, and desktop shows an
    explicit Android-only note; the desktop mock mirrors the unsupported
    status and validation.

**Verification limit.** This slice was verified with host unit/roundtrip tests,
UI typecheck/lint/tests/build, `cargo fmt --check`, targeted Clippy, and a
successful `tauri android build --debug --target x86_64 --apk` (debug APK built
on Windows). It has not yet been exercised on an emulator or device: runtime
permissions, notification actions with the new structured text, wake/Wi-Fi
lock behavior, Keystore encrypt/decrypt, storage fallback, and the 6 h timeout
remain **Needs human verification**; emulator smoke tests are T7.3.

## Evidence and sources

### End-to-end runs on the final code (emulator API 36, x86_64)

The host `engine-spike serve` scenario served one 64 MiB (`hello.bin`,
piece length 262,144 B) file to the emulator over `10.0.2.2`, advertising its
tracker on `http://10.0.2.2:<port>/announce/hello`. Device facts were read from
`hello-status.json` under
`/storage/emulated/0/Android/data/dev.swarm.client/files/swarm/`.

**Run A — debug APK (`usesCleartextTraffic=true` from generated template),
rate limit 1,048,576 B/s, cold start with extras:**

| Check                     | Observed                                                                                                                                                                                                                                                                                                                                                                      |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Cold start extras         | `am start -n dev.swarm.client/.MainActivity --es swarm_hello_url http://10.0.2.2:63257/hello.torrent --ez swarm_auto_start true --ei swarm_rate_limit_bps 1048576`; `LaunchState: COLD`, `TotalTime: 4683 ms`                                                                                                                                                                 |
| Engine start              | events `added torrent …`, `engine started (fresh add)`, `rate_limit_bps=Some(1048576)`; FGS `foreground service start requested` 3.2 s after start                                                                                                                                                                                                                            |
| FGS state                 | `dumpsys activity services`: `isForeground=true foregroundId=4201 types=0x00000001`; notification title `Swarm · downloading`                                                                                                                                                                                                                                                 |
| Notification Pause (tap)  | status `phase=paused`, `torrentState=paused`, `userPaused=true`, `lastAction=pause`, `actionSeq=2`; notification title `Swarm · paused`, text `hello.bin · paused · 42% · 27.2 MiB / 64.0 MiB`; events `notification action: pause`, `engine pause applied`                                                                                                                   |
| Notification Resume (tap) | `phase=downloading`, `userPaused=false`, `lastAction=resume`, `actionSeq=3`, event `engine resume applied`                                                                                                                                                                                                                                                                    |
| Screen-off survival       | `input keyevent 26` → `mWakefulness=Asleep`; after 10 s progress 28,835,840 → 38,797,312 B with FGS `isForeground=true`                                                                                                                                                                                                                                                       |
| Process kill and resume   | `run-as dev.swarm.client kill -9 <pid>` at 60,555,264 B (90.2%); `pidof` empty, service gone, persisted state still `active=true`; cold relaunch with no extras → events `bootstrap: resuming torrent (persisted active state)`, `restored torrent from session persistence`, `engine started (restored from persistence)`; `restoredFromPersistence=true`; reached `seeding` |
| Integrity                 | device `sha256sum downloads/hello.bin` = `74c3912b207a9e7f4a4e2b2a751a55b19bc33859048fde3aaaf249447599bd4a` = seeder `ready.json`                                                                                                                                                                                                                                             |
| Wi-Fi-only                | UI checkbox on → event `wifi-only set to true`; `svc wifi disable` with mobile data on → transport `cellular`, `metered=true`, `wifiPaused=true`, `phase=paused`, notification `Swarm · paused` / `hello.bin · waiting for Wi-Fi · 64.0 MiB / 64.0 MiB`; `svc wifi enable` → transport `wifi`, `wifiPaused=false`, `phase=seeding`                                            |
| Notification Stop (tap)   | `phase=stopped`, `torrentState=none`, `running=false`, `lastAction=stop`, `stopCount=1`, `destroyedCount=1`, service record gone, persisted `active=false`                                                                                                                                                                                                                    |
| Seeder totals for Run A   | `uploaded_bytes=68,583,424` (64 MiB = 67,108,864 + 1,474,560 re-fetched after the kill), `announces=220` at first stop                                                                                                                                                                                                                                                        |

**Run B — second fresh download against the same long-lived seeder, rate limit
4,194,304 B/s (first measurement attempt):**

- The transfer stopped at exactly `progressBytes=4,194,304` and never advanced
  for ~22 minutes while the torrent stayed `live`, the app kept polling
  (notification posts continued), and the tracker kept receiving announces
  (seeder `announces` reached 723). The seeder log shows one 4 MiB increment
  and then no further upload. Restarting the app did not help; the cause was
  not isolated (throwaway seeder harness vs. emulator networking). Memory and
  battery counters from this run are reported below with the stall noted.
- The emulator process exited during the later wait (`adb devices` empty);
  results were already written to files by the measurement script.

**Run C — debug APK rebuilt with `usesCleartextTraffic=false`, fresh seeder
(`10.0.2.2:56286`), rate limit 1,048,576 B/s, fresh data:**

| Check                                          | Observed                                                                                                                                                                                                                       |
| ---------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| APK manifest                                   | `aapt2 dump xmltree … AndroidManifest.xml`: `usesCleartextTraffic=false`                                                                                                                                                       |
| HTTP torrent + tracker with cleartext disabled | events `added torrent from http://10.0.2.2:56286/hello.torrent`, `engine started (fresh add)`; download progressed to completion                                                                                               |
| Background/screen-off transfer                 | Home + `keyevent 26`; `mWakefulness=Asleep`; progress 12,320,768 B at 17.3 s uptime → 50,331,648 B at 61.6 s uptime (~38.0 MB in 44.3 s while backgrounded, screen off)                                                        |
| Completion                                     | `phase=seeding`, `progressBytes=67,108,864`, FGS running; device SHA-256 matches `74c3912b…499bd4a`; seeder report `ok=true`, `finished=true`, `uploaded_bytes=67,108,864` (1.0× file size), `announces=82`, `held_ms=209,939` |
| Notification record (seeding)                  | id 4201, channel `swarm_downloads`, importance 2 (low), `category=progress`, `actions=2`, flags `ONGOING_EVENT                                                                                                                 | ONLY_ALERT_ONCE | NO_CLEAR | FOREGROUND_SERVICE`, `vis=PRIVATE`; taps in Run A exercised Pause/Resume/Stop |

### Memory (`dumpsys meminfo dev.swarm.client`, KiB)

| State                                                    | Run | TOTAL PSS | Native Heap | Java Heap |   Code | TOTAL RSS |
| -------------------------------------------------------- | --- | --------: | ----------: | --------: | -----: | --------: |
| UI foreground, engine stopped (after notification Stop)  | B   |   118,251 |       5,228 |    10,464 | 23,756 |   166,040 |
| Cold start, engine bootstrapping (~2 s after launch)     | C   |   135,104 |      10,600 |    16,412 | 62,480 |   230,212 |
| Foreground, fresh download running early (~0.8 MiB in)   | B   |   170,586 |      24,232 |    14,660 | 59,956 |   280,496 |
| Background, screen off, active download (~48 MiB in)     | C   |   125,920 |      18,232 |     9,244 | 21,532 |   227,360 |
| Background, screen off, engine live but transfer stalled | B   |   179,058 |      24,392 |    14,572 | 59,904 |   291,832 |
| Foreground, seeding complete 64 MiB                      | C   |   134,108 |       9,480 |    10,656 | 28,224 |   209,640 |

WebView + Tauri runtime dominate the baseline (≈118 MB PSS with the engine
stopped). The librqbit engine and its buffers add roughly 5–15 MB of native
heap in the clean run; total PSS stayed between 118 MB and 180 MB across all
sampled states. The higher readings in Run B (up to 180 MB) were taken while
the WebView was foreground and the transfer was stalled; the cause of the
spread was not isolated. No OOM or low-memory kill occurred on the 2 GB AVD.

### Battery and CPU counters (simulated battery, unplugged via `dumpsys battery

set ac 0`, `dumpsys batterystats --reset`, screen off, app backgrounded)

| Metric                                                      |        Run B (62 s window, stalled engine) |     Run C (46.1 s window, active 1 MiB/s download) |
| ----------------------------------------------------------- | -----------------------------------------: | -------------------------------------------------: |
| `Time on battery` / screen off                              |                             62.50 s / 100% |                                     46.07 s / 100% |
| `Time on battery screen doze`                               |                                       0 ms |                                               0 ms |
| `Computed drain` (system estimate)                          |                                      0 mAh |                                              0 mAh |
| App UID `u0a228` attributed power                           |                               0.000824 mAh |                                        0.00119 mAh |
| App UID CPU (user + system)                                 |                   0.94 s + 4.85 s = 5.79 s |                           0.73 s + 4.28 s = 5.01 s |
| `NotificationManagerService:post:dev.swarm.client` wakelock |                  9.878 s partial, 49 posts |                          7.801 s partial, 36 posts |
| Foreground service runtime                                  |                                    62.50 s |                                            46.07 s |
| `u0a228` network                                            | 9.37 KB rx / 13.40 KB tx (139/141 packets) | 37.98 MB rx / 451.28 KB tx (28,615/10,459 packets) |
| `deviceidle` state at window end                            |                                not sampled |          `mState=INACTIVE`, `mLightState=INACTIVE` |

Reading of these numbers:

- The emulator's power model reports zero computed drain for every app, so
  absolute mAh figures are not usable; the CPU, wakelock, packet and FGS
  counters are the meaningful measurements. Real battery drain must be measured
  on a physical device.
- The notification refresh at 1 Hz keeps a partial wakelock for roughly 17% of
  wall time in both windows (36 posts in 46 s, 49 posts in 62 s, ~0.22 s each).
  This is the largest avoidable background cost observed and motivates a
  change-driven, slower notification update interval in T7.1.
- During active background transfer at 1 MiB/s the app used ~5 s CPU per 46 s;
  it received 38 MB over Wi-Fi with 451 KB sent. The engine kept downloading
  with the screen off and the activity backgrounded for the whole window.

### Limits of the measurements

- No physical Android device was attached; all runs are on one AVD
  (`Medium_Phone_API_36.1`), so thermals, modem power, Wi-Fi power save and
  vendor background restrictions are unmeasured.
- The 6-hour `dataSync` timeout was not waited out. The handling code paths
  (`onTimeout`, timeout counter, Rust pause/persist, start-error suppression)
  were reviewed and unit-tested where testable, not exercised in real time.
- Doze did not engage within the 46 s window (`mState=INACTIVE`); deep-Doze
  behaviour and the notification permission-denied path are unverified on
  device.
- `ACCESS_LOCAL_NETWORK` runtime enforcement needs Android 17 (API 37); the
  emulator image is API 36, where the plugin's state is normalised to
  `unknown` and the UI hides the request button.
- `uiautomator dump` exposes the WebView only as a single `NAF` node, so the
  UI checkbox and buttons were driven from screenshot coordinates; the DOM was
  not testable through accessibility tooling here.
- Run B's transfer stall at 4 MiB was not reproduced in Run C with a fresh
  seeder; it should be re-checked by the T1.2 engine integration tests with an
  in-process seeder.

### Documentation and source files consulted

- Foreground-service timeouts (6 h / 24 h `dataSync` budget, `onTimeout`,
  budget reset on foreground, `ForegroundServiceStartNotAllowedException`):
  <https://developer.android.com/develop/background-work/services/fgs/timeout>
- Foreground-service types (`dataSync`, `specialUse`, `mediaProcessing`):
  <https://developer.android.com/develop/background-work/services/fgs/service-types>
- Notification runtime permission (Android 13+):
  <https://developer.android.com/develop/ui/views/notifications/notification-permission>
- Local network permission (Android 17 / targetSdk 37; implicit through
  `INTERNET` below 37):
  <https://developer.android.com/privacy-and-security/local-network-permission>
- App-specific storage and scoped storage:
  <https://developer.android.com/training/data-storage>
- MediaStore and Storage Access Framework:
  <https://developer.android.com/training/data-storage/shared/media>,
  <https://developer.android.com/training/data-storage/shared/documents-files>
- App Review Guidelines 2.5.4 (background services only for their intended
  purposes): <https://developer.apple.com/app-store/review/guidelines/>
- Apple background task APIs (`BGProcessingTask` scheduling is discretionary):
  <https://developer.apple.com/documentation/backgroundtasks/bgprocessingtask>;
  background `URLSession`: <https://developer.apple.com/documentation/foundation/urlsession>
- Apple's 2009 rejection of a BitTorrent-related iPhone app:
  <https://torrentfreak.com/apple-bans-bittorrent-software-090511>
- `librqbit 9.1.0` rate limiting (`Limits`, `Quota::per_second`,
  `prepare_for_download`): `librqbit-9.1.0/src/limits.rs`,
  `src/torrent_state/live/mod.rs:1700-1719`.
- RUSTSEC-2026-0293 and `librqbit-utp 0.7.0` ring-buffer usage:
  <https://rustsec.org/advisories/RUSTSEC-2026-0293>,
  `librqbit-utp-0.7.0/src/stream_tx.rs:83,129`, `src/stream_dispatch.rs`.
- Tauri mobile entry-point wrapper: `tauri-macros-2.8.1/src/mobile.rs:62-92`.
- Tauri plugin JNI and command plumbing: `tauri-2.13.1/src/plugin/mobile.rs`,
  `tauri-2.13.1/mobile/android/src/main/java/app/tauri/plugin/Plugin.kt`.
- Repository files: `plugins/platform-android/` (`PlatformPlugin.kt`,
  `SwarmForegroundService.kt`, `SwarmForegroundState.kt`,
  `SwarmNotifications.kt`, `AndroidManifest.xml`, `build.gradle.kts`),
  `apps/app/src-tauri/src/{lib.rs,hello.rs}`, `apps/app/ui/src/lib/ipc.ts`,
  `apps/app/ui/src/routes/+page.svelte`, `spikes/engine/src/serve.rs`,
  `justfile`, `docs/security/threat-model.md`.

## T7.2 mobile UX resolution (2026-12-31)

### Slice (a): edge-to-edge safe areas and adaptive surfaces

- **Safe-area bridge.** `MainActivity.kt` (Tauri template) already calls
  `enableEdgeToEdge()`, so the webview draws under system bars and display
  cutouts. `app.html` sets `viewport-fit=cover`;
  `packages/ui/src/lib/styles/base.css` defines `--swarm-safe-*` as the maximum
  of `env(safe-area-inset-*)` and the native `--swarm-native-inset-*` values.
  `PlatformPlugin.getSafeAreaInsets` reports
  `systemBars() or displayCutout()` in density-independent pixels;
  `mobile_safe_area_insets` (IPC command 73 in the T7.2 slice) sanitizes
  non-finite/negative values to zero and caps edges at 200 px in both Rust
  (`SafeAreaInsets::sanitized`) and TypeScript (`normalizeSafeAreaInsets`).
  Desktop and platform failures return zeros, so the CSS `env()` fallback stays
  in charge. The command is called only from the UI root layout through
  `ipc/index.ts`; no plugin commands are exposed to JavaScript.
- **Watcher.** `watchSafeAreaInsets` applies the first reading immediately,
  refreshes on `resize`, `orientationchange`, and `visibilitychange`, never
  overlaps requests (a change during an in-flight request queues one follow-up),
  ignores late responses after teardown, and keeps the last values on failure.
  The root layout attaches the viewport store and the watcher in `onMount` and
  tears both down on unmount.
- **Adaptive layout.** The shell, dialogs, side sheets, and compact torrent
  screen read one shared `viewport` store instead of each keeping a local
  width. Material 3 window size classes keep their existing thresholds
  (`compact <= 599`, `medium <= 839`, `expanded` above): compact windows use
  `BottomSheet` for dialogs and side sheets, keep Pause/Resume/Details plus a
  "More actions" menu on the torrent toolbar, and show only Name, Status, and
  Progress in the queue table; medium/expanded windows keep `Dialog`,
  `SideSheet`, the nine-button toolbar, and all nine columns. Enablement rules
  live in `torrentActionEnabled`/`compactOverflowMenu` so the two layouts
  cannot drift.
- **Limits.** Native window insets are compiled and unit-tested at the Rust
  boundary only; their real values on a device (gesture nav, 3-button nav,
  landscape cutout) are **Needs human verification**. Predictive back, intent
  handling, dynamic color, and Media3 cue rendering are the remaining T7.2
  slices.

### Slice (b): predictive back

- **Platform opt-in.** `plugins/platform-android/android/src/main/AndroidManifest.xml`
  sets `android:enableOnBackInvokedCallback="true"` on `<application>`; the
  merged debug manifest carries the attribute. Tauri's `AppPlugin` enables its
  `OnBackPressedCallback` only while a `back-button` listener is registered (or
  the webview can navigate history), so the UI keeps the listener registered
  for the Android session and never relies on webview history. The new
  Android-only capability `apps/app/src-tauri/capabilities/android.json`
  (`android-back`) grants only `core:app:allow-exit`; listener registration and
  removal come from `core:app:default`, desktop capabilities remain
  `core:default` only, and no plugin command is exposed beyond the stock app
  plugin.
- **Routing order.** `apps/app/ui/src/lib/layout/back.ts` implements the pure
  routing policy: dismiss the topmost overlay (`dismissed`), stay put for a
  non-dismissible alert (`blocked`), otherwise go to the torrents route from
  any other path, and only exit from `/` with no overlay. Navigation and exit
  failures are reported through the error-toast sink without throwing. The
  root layout (`apps/app/ui/src/routes/+layout.svelte`) registers the listener
  after `app_platform` reports `android`, so `/gallery` (outside the app shell)
  is covered too; it unregisters on teardown and ignores late subscription
  results. Desktop and browser mock runs never call the app plugin.
- **Overlay stack.** `packages/ui/src/lib/internal/attachments.ts` owns one
  shared overlay stack used by `modal()` surfaces (`Dialog`, `BottomSheet`,
  `SideSheet`, `SearchView`) and dismissible non-modal overlays (`Menu` via
  `dismissibleOverlay`). One document keydown capture listener routes Escape
  and Tab focus trapping to the topmost entry only, so a menu over a dialog
  closes first and stacked dialogs no longer close together; `dismissTopOverlay`
  is exported from `@swarm/ui` for the Android back controller. `Menu` also
  guards its deferred positioning against teardown.
- **IPC boundary.** `apps/app/ui/src/lib/ipc/index.ts` is the only module that
  imports `@tauri-apps/api/app`; `subscribeAndroidBackButton` wraps
  `onBackButtonPress` and exposes an unregister function, and `exitApp` invokes
  the app plugin's `exit` command (Android finishes the activity via
  `finishAffinity`). Both normalize errors through `toAppError`.
- **Limits.** The manifest attribute and listener plumbing are compiled and
  tested on host, but Android 13+ gesture handling, prediction visuals,
  activity finish, and physical-device back behavior remain **Needs human
  verification**. Intent handling, dynamic color, and Media3 cue rendering are
  the remaining T7.2 slices.

### Slice (c): share-sheet and `magnet:` intents

- **Manifest.** `plugins/platform-android/build.rs` injects a
  `SWARM EXTERNAL INTENTS` block into the generated activity with `VIEW`
  `magnet` (`DEFAULT` + `BROWSABLE`) and `SEND` `text/plain` (`DEFAULT`)
  filters via `tauri_plugin::mobile::update_android_manifest`. The
  `tauri-file-associations` block generated from `bundle.fileAssociations`
  already handles `.torrent` (`application/x-bittorrent` / `.*\.torrent`,
  `SEND`, `SEND_MULTIPLE`, `VIEW`), so it is not duplicated. The build script
  logs a Cargo warning instead of failing when the manifest cannot be updated;
  the helper is a no-op outside Android builds.
- **Native intake.** `SwarmExternalIntents.kt` is a process-wide bounded queue
  and background reader. `PlatformPlugin.load()` attaches the application
  context and captures the cold `activity.intent` once per process;
  `onNewIntent(intent)` submits warm intents. Intents with
  `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY` are skipped. `ACTION_VIEW` accepts
  `magnet:`, `content:`, and `file:` URIs; `ACTION_SEND` takes magnet text from
  `EXTRA_TEXT` plus a single `EXTRA_STREAM`; `ACTION_SEND_MULTIPLE` takes
  stream URIs; `clipData` is the fallback when no stream extra exists. Text is
  trimmed and required to start with `magnet:` (case-insensitive, at most
  16,384 chars); streams are named from `OpenableColumns.DISPLAY_NAME` (or the
  `file:` last path segment, or `shared.torrent` when the provider reports
  `application/x-bittorrent`), must end in `.torrent`, are read through a
  16 KiB buffer up to 4 MiB, and must be non-empty. The queue holds at most 8
  in-flight and ready entries, 8 MiB of queued payload characters, and parses
  on one daemon executor thread so the main thread never blocks on a provider
  stream. Rejections log only stable tokens, never names or URIs. The
  `takeExternalIntents` command drains ready entries oldest first as
  `{kind, text, fileName, fileBase64}` and has no JavaScript exposure.
- **Bridge and validation.** The Rust plugin models the batch as
  `ExternalIntent`/`ExternalIntents` (camelCase, defaults) and exposes
  `Platform::take_external_intents()`, which calls `takeExternalIntents` on
  Android and returns `UnsupportedPlatform` elsewhere. `base64` canonical
  padded decoding uses a pre-decode encoded-length bound and a post-decode byte
  bound of 16 MiB (`MAX_EXTERNAL_INTENT_FILE_BYTES`), surfacing `too_large`,
  `empty`, or `invalid_base64`. The native 4 MiB read cap is intentionally
  lower than the 16 MiB shell cap.
  `ShellDesktop::ingest_external_intents` validates each intent
  (`unexpected_file`, `unexpected_text`, `name_missing`, `file_missing`,
  `unsupported_kind`, `magnet_empty`, `invalid_magnet`, and the existing
  `torrent_file` rule tokens) and publishes only normalized
  `ExternalSourceDto` values into the existing bounded `ExternalHub` queue; a
  rejected intent is dropped and logged by rule token only. The UI therefore
  needs no new intent-specific state: `(app)/+layout.svelte` starts
  `externalSources` for `android` via `supportsExternalSources`, using the
  existing snapshot for cold-start intents and live events for warm ones.
- **Controller seam.** `MobilePlatform` gains `take_external_intents`;
  `MobileExternalSink` is implemented by `ShellDesktop` and injected in
  `bootstrap_android`. The mobile actor drains at startup, on every one-second
  tick (warm intents while resumed plus asynchronous native reads), and after
  `Resumed` (Tauri calls `onNewIntent` before `onResume`). Empty batches are
  ignored, and platform failures are logged through `platform_error_rule` and
  retried without stopping the controller.
- **Limits.** Kotlin/Rust/TS boundaries are compiled and covered by host tests
  and the merged manifest check; no emulator/device run was performed for this
  slice. Real share-sheet and `magnet:` delivery, cold/warm activity lifecycle,
  recents relaunch flags, content-provider streams, and the Add Torrent flow on
  device remain **Needs human verification**. Dynamic color and Media3 cue
  rendering are the remaining T7.2 slices.

### Slice (d): system dynamic color

- **Platform palette.** `SwarmDynamicColor.kt` reads the system role colors
  `android.R.color.system_<role>_light` and `system_<role>_dark` on Android 14+
  (API 34, `UPSIDE_DOWN_CAKE`); releases below API 34 expose only raw tone
  palettes and return `{available:false, light:null, dark:null}` so the seed
  palette stays active. API 34-36 publish 31 role resources, so the six
  remaining roles are derived deterministically: `inverseSurface` from
  `onSurface`, `inverseOnSurface` from `surface`, `inversePrimary` from
  `primaryContainer`, `surfaceTint` from `primary`, and `shadow`/`scrim` as
  `#000000`. Resource lookups are guarded, log only the stable token
  `system_color_unavailable` on failure, and degrade to unavailable. The
  `getDynamicColor` plugin command has no JavaScript exposure.
- **Bridge validation.** `DynamicColor`/`DynamicColorScheme` mirror the
  payload in camelCase with serde defaults; `DynamicColor::sanitized` requires
  `available: true` and a complete valid `#rrggbb` value for all 37 roles in
  both schemes, normalizing to lowercase and discarding the entire palette on
  any missing or malformed role. `Platform::dynamic_color` calls the plugin on
  Android and returns the unavailable default elsewhere.
- **Shell and IPC.** `swarm-ipc` adds `DynamicColorDto` /
  `DynamicColorSchemeDto`; `MobilePlatform::dynamic_color` is served by the
  controller actor and logs platform failures through `platform_error_rule`
  while returning the unavailable DTO. `mobile_dynamic_color` is registered
  as IPC command 74 (74 total) and returns unavailable on desktop, without a
  controller, on Android below 14, or on failure. Bindings are regenerated.
- **UI mapping and lifecycle.** `apps/app/ui/src/lib/theme/dynamicColor.ts`
  validates every `COLOR_ROLES` entry from `@swarm/ui`, maps roles to
  `--md-sys-color-*` properties on `document.documentElement`, and overrides
  only those properties. `light` uses the light scheme, `dark` the dark
  scheme, and `amoled` the dark scheme with the eight surface-family roles
  forced to `THEME_COLORS.amoled` values. `watchDynamicColor` reads on mount
  and `visibilitychange`, coalesces overlapping refreshes, ignores responses
  after teardown, and keeps the last palette on failure. The app shell layout
  applies the palette in an `$effect` keyed on `appearance.current.theme` and
  clears it on teardown; the mock bridge reports unavailable.
- **Limits.** Kotlin/Rust/TS boundaries are compiled and covered by host tests;
  no device or emulator run was performed for this slice. Real Material You
  palettes, wallpaper-driven changes, and the Android 12-13 fallback remain
  **Needs human verification**. Media3 on-screen cue rendering is the
  remaining T7.2 slice.

### Slice (e): on-screen Media3 subtitle cues

- **Stage and overlay.** `Media3Plugin` replaces the top-z-ordered
  `SurfaceView` with a top-aligned `FrameLayout` stage (45% of display height)
  added to `android.R.id.content`. The stage holds an ExoPlayer `TextureView`
  (`setVideoTextureView`) and a later-sibling caption `TextView` drawn above
  the video; the WebView below stays interactive and the caption view is
  neither clickable nor focusable. No `media3-ui` dependency, new command, or
  JavaScript exposure is added.
- **Cues and sanitization.** A `Player.Listener.onCues(CueGroup)` update feeds
  all current `Cue.text` values through `SwarmSubtitleText.compose`. The
  sanitizer renders plain text only (never `Spanned`/HTML), removes ISO
  control characters and bidi override/isolate marks (`U+061C`, `U+200E`,
  `U+200F`, `U+202A`-`U+202E`, `U+2066`-`U+2069`), normalizes tabs/line
  endings, collapses blank lines, trims lines, and bounds output to 8 cues, 4
  lines, and 512 characters with at most 2,048 input characters inspected per
  cue. Empty cues hide the overlay; `selectSubtitle` (both branches), `load`,
  and `stop` clear it; `stop` removes the stage and releases the player. Cue
  placement, styling, and bitmap cues are intentionally not reproduced.
- **Tests and limits.** `SwarmSubtitleTextTest` (JUnit 4.13.2, 6 tests) runs
  through `:tauri-plugin-player-android:testDebugUnitTest`, and the plugin
  compiles through `compileDebugKotlin`. No Rust or UI change was needed.
  Device rendering (cue timing, texture compositing above the WebView,
  embedded and sidecar tracks, inset layout) remains **Needs human
  verification**; emulator smoke tests are T7.3. T7.2 implementation is now
  complete across slices (a)-(e), so `TASK.md` moves T7.2 to **Needs human
  verification** while T7.3 and T7.4 remain not started and the Phase 7 gate
  remains pending.

## T7.3 mobile hardening resolution (2027-01-01)

T7.3 is implemented in slices (a) process-death recovery, (b) Doze behavior,
(c) low-storage handling, (d) emulator smoke tests in CI, and (e) APK/AAB size
budget. Each slice keeps persistent code in Rust, Kotlin plugin modules, UI, or
scripts/CI (no edits to the generated Android project), adds host tests where
the logic is testable off-device, and leaves physical-device behavior under
**Needs human verification**.

### Slice (a): process-death recovery

- **Saved-state sentinel.** `SwarmLaunchState` consumes a boolean sentinel
  from the activity's `SavedStateRegistry` under `dev.swarm.platform.launch` and
  registers a provider that writes it on the next save. `PlatformPlugin.load`
  passes the result to `SwarmExternalIntents.captureCold(intent,
restoredFromSavedState)`. A restored activity still carries the original
  launch intent; the sentinel makes `shouldCaptureColdIntent` false so the
  replay is not submitted as a new external request, while the intent is still
  marked consumed for the process. Saved-state failures default to a fresh
  launch. `androidx.savedstate:savedstate:1.2.1` is declared explicitly (already
  on the AndroidX Activity classpath) and `junit:junit:4.13.2` is added as a
  test dependency.
- **Tests and limits.** Four JUnit tests in `SwarmExternalIntentsTest` cover
  the pure capture decision (`--offline --no-daemon`). A real Android process
  kill and task recreation is not exercised by host tests; it is covered by
  the emulator smoke tests in slice (d) and final on-device verification.

### Slice (b): Doze behavior

- **Fact and policy.** `PlatformPlugin.getBatteryStatus` reports
  `PowerManager.isDeviceIdleMode` as `deviceIdle` in addition to percent,
  charging, and saver. `BatteryStatus.device_idle` defaults to `false` (also
  `MobileConditions::default()` and `unrestricted()`); the controller copies
  it into `MobileConditions.device_idle` on its 2 s refresh and resume
  refresh. `transfer_blockers` adds `TransferBlocker::DeviceIdle` after
  `LowStorage`, unconditionally when `device_idle` is true, mirroring the
  low-storage guard: the system defers network traffic and ignores wake locks
  while idle, so active torrents are paused until the device wakes and
  `SwarmTransferLocks.sync` releases its locks whenever `waitingReason` is
  non-empty. No receiver, permission, or wake lock is added.
- **Shell, notification, and UI.** `MobileBlockerDto::DeviceIdle`
  (`"device_idle"`) and `MobileBatteryDto.device_idle` (`deviceIdle`) are
  exported to TypeScript through the regenerated bindings. The notification
  waiting reason `"device_idle"` maps through the new testable
  `SwarmNotifications.waitingTextRes` to
  `notification_waiting_device_idle` ("Waiting for device to wake"). The
  settings screen adds the `device_idle` blocker and the "Device idle (Doze)"
  battery label.
- **Tests and limits.** Host tests cover the core policy and blocker order,
  plugin camelCase/default deserialization, IPC mapping, the controller
  status/waiting-reason/clear-on-wake flow, the Kotlin waiting-text mapping,
  and the UI labels; `just bindings` regenerated the TypeScript DTOs.
  Real-device Doze transitions remain **Needs human verification**; the
  emulator smoke test in slice (d) exercises `cmd deviceidle force-idle` and
  `unforce`.

### Slice (c): low-storage handling

- **Fail-closed unknown storage.** `transfer_blockers` treats unknown free
  space (`available_storage_bytes: None`) the same as below-threshold space
  and emits `TransferBlocker::LowStorage`; previously an absent storage fact
  skipped the guard. `MobileConditions::unrestricted()` now reports
  `Some(u64::MAX)` so desktop cores (which call `set_transfer_conditions` with
  it at startup) never block, while `MobileConditions::default()` keeps the
  gate engaged. On Android, `bootstrap_android` starts with the default
  conditions so restored active torrents stay paused until the controller's
  first platform refresh supplies real free space, and a failed
  `getStorageInfo` call falls back to `StorageInfo::default()` (unknown) and
  blocks with `low_storage`. `MobileStatusDto.storage.low` reflects unknown
  space as low; the UI already shows the unknown-space text with the low
  storage suffix.
- **Tests and limits.** Core policy tests cover unknown storage, desktop
  unrestricted storage, and blocker ordering; a new core restart test
  (`startup_with_unknown_storage_keeps_restored_active_torrents_paused_until_facts_arrive`)
  verifies restored active torrents do not resume until ample storage is
  reported; a controller test covers the storage-info failure fallback; and a
  UI test covers unknown-storage rendering. The core test harness sets a known
  ample-storage baseline after startup for non-mobile tests. Real-device
  low-storage conditions remain **Needs human verification**.

### Slice (d): emulator smoke tests in CI

- **What runs.** `scripts/android-smoke.mjs` (invoked by `just android-smoke`)
  installs the debug APK on a running emulator/device and drives adb-only
  scenarios: cold launch; warm and cold `magnet:` intents; process-death
  recreation (HOME, `run-as ... kill -9`, launcher relaunch restoring the same
  task id in a new process); and a Doze cycle (`dumpsys battery unplug`,
  `cmd deviceidle force-idle deep`, `unforce`, `dumpsys battery reset`). Each
  scenario asserts the activity is resumed, the process is alive, and logcat
  has no app `FATAL EXCEPTION`/ANR. The script is destructive and requires a
  debuggable APK.
- **CI wiring.** The `android` job installs `emulator` and
  `system-images;android-36;google_apis;x86_64`, enables KVM, creates a
  `pixel_5` `swarm-smoke` AVD, boots it headless, waits for
  `sys.boot_completed=1`, and runs the script; failure diagnostics (logcat and
  emulator log) upload as an artifact. No new GitHub Actions were added.
- **Verification and limits.** Local headless runs via `just android-smoke`
  on `Medium_Phone_API_36.1` passed all scenarios against a freshly rebuilt
  debug APK containing slices (a)-(c), with battery/Doze state restored. Emulator smoke tests exercise
  lifecycle and lifecycle-adjacent behavior only; they do not replace
  physical-device verification (real Doze transitions, low storage, permission
  flows, Media3 rendering), and a green GitHub Actions run must be confirmed
  on the next push.

### Slice (e): APK/AAB size budget

- **Measured artifacts.** Unsigned x86_64 release build on 2027-01-01 on
  Windows (branch `phase/7-android`, commit `f678df5`;
  `tauri android build --target x86_64 --apk --aab`, `CARGO_BUILD_JOBS=2`,
  JDK 21, NDK 28.2.13676358, workspace release profile with thin LTO,
  codegen-units 1, and stripped symbols):
  - `app-universal-release-unsigned.apk`: 26,711,302 bytes (25.47 MiB);
    `lib/x86_64/libswarm_app_lib.so` is 24,426,712 bytes stored uncompressed;
    single x86_64 ABI.
  - `app-universal-release.aab`: 13,795,397 bytes (13.16 MiB); the native
    library compresses to 9,785,514 bytes; single x86_64 ABI; includes AGP's
    `BUNDLE-METADATA` mapping file.
    No signing configuration or keys were used. The debug APK (~801 MB with
    debug symbols and an incremental-packaging gap) is not representative and is
    not budgeted.
- **Budget and enforcement.** `scripts/android-size-budget.mjs` records these
  measured sizes as baselines and enforces each artifact at baseline + 10%
  (AGENTS.md section 9): APK <= 29,382,433 bytes (28.02 MiB) and AAB <=
  15,174,937 bytes (14.47 MiB). `just android-size` runs the script with
  `--build`, which invokes the Tauri CLI build with `CARGO_BUILD_JOBS=2` and
  then checks both outputs; the script also accepts existing artifacts and
  `--apk`/`--aab` overrides, and fails on missing, empty, or over-budget
  files. A dedicated `android-size` CI job builds the unsigned release
  artifacts and runs the check; no new GitHub Actions were added and no
  artifacts are uploaded or published.
- **Verification and limits.** The local check passed for both measured
  artifacts, and the over-budget (30 MiB dummy APK) and missing-artifact
  failure paths were exercised (both exited 1). The budget covers single-ABI
  x86_64 unsigned release artifacts measured on Windows; T7.4 must report
  full multi-ABI signed AAB/APK sizes against this baseline and update the
  budget (with an ADR note) if a justified regression occurs. A green CI run
  of the new job remains **Needs human verification**.
