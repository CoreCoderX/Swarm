# ADR-0019: Android Media3 player plugin

- **Status:** Accepted (Android emulator verified; physical device pending)
- **Date:** 2026-12-30
- **Deciders:** Engineering agent (Phase 5 implementation)
- **Related tasks:** T5.4, T5.6
- **Related ADRs:** ADR-0004, ADR-0016, ADR-0020

## Context

ADR-0004 requires Android to play media through native Media3 ExoPlayer rather
than a WebView `<video>` element, with Tier 1 not shipped on Android. The core
playback actor drives an abstract `PlayerBackend` seam (`swarm-stream`) and must
not see Tauri, Kotlin, or Media3 types. External handoff on Android must use an
`ACTION_VIEW` intent (never a shell command), and local files must be shared
through an unexported `FileProvider` with a per-URI read grant instead of
`file://` URIs.

Tauri's Android plugin model exposes Rust-to-Kotlin calls through
`PluginHandle::run_mobile_plugin_async`. No plugin commands are exposed to
JavaScript, so the Tauri capability surface does not grow.

## Options considered

- **Dedicated `plugins/player-android` Tauri plugin with a Rust `Player`
  handle and `Media3Backend` adapter (chosen).** Mirrors the existing
  `plugins/platform-android` layout, keeps Kotlin confined to the plugin, and
  lets the shell inject `Option<Arc<dyn PlayerBackend>>` into the core only on
  Android.
- **Media3 inside the main shell crate.** Would mix third-party player types
  into `apps/app/src-tauri`, violating the thin-shell and seam rules.
- **`<video>` WebView fallback on Android.** ADR-0004 explicitly rules this out
  for Phase 5; device codec/behavior gaps would be hidden behind a WebView
  shim.
- **`file://` external intents.** Android throws `FileUriExposedException` on
  API 24+, so a `FileProvider` is mandatory.

## Decision

### Crate layout

`plugins/player-android` (package `tauri-plugin-player-android`, library
`tauri_plugin_player_android`) contains:

- `src/lib.rs`: `Player<R>` (typed handle to the native bridge),
  `Media3Backend<R>` (`PlayerBackend` implementation), native payload structs,
  and `UNSUPPORTED_PLATFORM`.
- `android/`: Gradle library module (`compileSdk = 37`, `minSdk = 24`,
  namespace `dev.swarm.player`), `Media3Plugin.kt`, `SwarmFileProvider.kt`,
  the manifest entries attaching the `FileProvider` and
  `android:networkSecurityConfig="@xml/swarm_player_network_security_config"`,
  `res/xml/swarm_player_file_paths.xml`, and
  `res/xml/swarm_player_network_security_config.xml` (base cleartext disabled;
  cleartext permitted only for exact `127.0.0.1` and `localhost` so loopback
  Media3 requests work even when the release manifest sets
  `android:usesCleartextTraffic="false"`).

`Player::init()` registers plugin id `dev.swarm.player`, class `Media3Plugin`,
and manages `Arc<Player<R>>`. On desktop the plugin still registers and manages
the handle, but every native call returns `PlayerError::new("unsupported_platform")`;
the shell never injects the backend on desktop.

### Native commands and track contract

Kotlin commands (Rust-only, never exposed to JS): `load`, `play`, `pause`,
`seek`, `selectAudio`, `selectSubtitle`, `stop`, `getState`,
`openExternalUrl`, `openExternalPath`.

- `load` takes `url`, `title`, `startPositionMs`, `autoplay`, and
  `subtitlesJson` (a JSON array of `{id,label,language,url}`). Only
  `http://127.0.0.1:` stream/subtitle URLs are accepted. At most 32 sidecar
  WebVTT tracks are attached as `MediaItem.SubtitleConfiguration` entries.
- Embedded track ids are `video-<group>-<index>`, `audio-<group>-<index>`, and
  `subtitle-<group>-<index>`. External sidecar text tracks are configured with
  Media3 and matched back through `SubtitleConfiguration` `Format.id` (stored
  in `sidecarConfigs` as `SidecarConfig` and resolved by
  `resolveSidecars(groups)` with label/language fallback), but they are
  **excluded from the reported `tracks` JSON** (as libmpv does): sidecars are
  reported separately in `subtitles` with ids `sidecar-<n>` and are selectable
  through those ids. Selection maps both embedded ids and `sidecar-<n>` back to
  the current `Tracks.Group` and applies `TrackSelectionOverride` /
  `setTrackTypeDisabled` without adding a sidecar entry to `tracks`; unknown
  ids reject with `track_not_found`, and `isTrackSupported == false` rejects
  with `unsupported_track`.
- All ExoPlayer access happens on the main looper through a `FutureTask` posted
  to the main `Handler` with a 10-second timeout. Rust rejects map to
  `PlayerError` with lowercase stable codes; `unsupported_media`,
  `decoder_failed`, and `unsupported_track` set `unsupported = true`.

### State polling and caching

`Media3Backend` owns a shared cache (`Mutex<Cache>`) and a cancellable poll task.
`load` stops any existing poller, calls native `load`, resets the cache from the
returned snapshot, and starts a 200 ms interval poller (`MissedTickBehavior::Skip`)
that calls `getState` and publishes diff events (`StateChanged`, `Position`,
`TracksChanged`, `Error`) up to 128 queued events. `snapshot()` and
`drain_events()` are synchronous cache reads as required by the seam. `stop`
cancels and joins the poller (2 s timeout, then abort), calls native `stop`, and
resets the cache. The core's 250 ms sampling tick coalesces these events to the
IPC budget.

### Surface overlay limitation

`Media3Plugin` adds a `SurfaceView` to `android.R.id.content` as a top-aligned
black overlay covering 45% of the display height, leaving the bottom part of the
WebView interactive. `ensureSurface()` calls `view.setZOrderOnTop(true)`
because the opaque activity window otherwise covers a behind-window
`SurfaceView` (found during emulator verification when audio/position advanced
but the video rectangle stayed black). Polished mobile player controls and
layout are T7.2 scope; this phase provides functional native video/audio with
the WebView controls below, and it does not attach a `SubtitleView` (subtitle
selection and Media3 track/cue state are verified; on-screen cue rendering is
not implemented in this phase). The surface is removed on `stop`.

**T7.2 slice e amendment:** this `SurfaceView` stage was replaced by a
`TextureView` stage with a plain-text subtitle cue overlay; see "On-screen
subtitle cues" below.

### External handoff

`openExternalUrl` accepts only `http://127.0.0.1:` URLs and launches
`Intent(ACTION_VIEW).setDataAndType(uri, "*/*")`. `openExternalPath` requires an
absolute existing file, obtains a content URI from
`FileProvider.getUriForFile(activity, "${packageName}.swarmplayer.fileprovider", file)`
(the plugin declares its own `dev.swarm.player.SwarmFileProvider` subclass and
authority so the provider does not merge with the Tauri template's own
`androidx.core.content.FileProvider` provider during manifest merging),
derives MIME from the extension (`MimeTypeMap`, fallback `*/*`), adds
`FLAG_GRANT_READ_URI_PERMISSION`, and launches `ACTION_VIEW`. Missing handlers
reject with `no_handler`; security exceptions reject with `launch_failed`. The
provider is `android:exported="false"` with `grantUriPermissions="true"` and
paths limited to app/data/cache/external roots.

### Error code mapping

Media3 `PlaybackException` codes map to: `unsupported_media` (unsupported true:
`DECODING_FORMAT_UNSUPPORTED`, `DECODING_FORMAT_EXCEEDS_CAPABILITIES`,
`PARSING_CONTAINER_UNSUPPORTED`, `PARSING_MANIFEST_UNSUPPORTED`,
`NOT_SUPPORTED`), `decoder_failed` (unsupported true: `DECODER_INIT_FAILED`,
`DECODER_QUERY_FAILED`, `DECODING_FAILED`, `DECODING_RESOURCES_RECLAIMED`,
`AUDIO_TRACK_INIT_FAILED`, `AUDIO_TRACK_WRITE_FAILED`), `malformed_media`
(`PARSING_CONTAINER_MALFORMED`, `PARSING_MANIFEST_MALFORMED`), `network_failed`
(`IO_NETWORK_CONNECTION_FAILED`, `IO_NETWORK_CONNECTION_TIMEOUT`),
`source_failed` (`IO_BAD_HTTP_STATUS`, `IO_INVALID_HTTP_CONTENT_TYPE`,
`IO_FILE_NOT_FOUND`, `IO_NO_PERMISSION`, `IO_CLEARTEXT_NOT_PERMITTED`,
`IO_READ_POSITION_OUT_OF_RANGE`), and `playback_failed` for everything else.
The IPC layer maps these to stable `error.playback.*` message keys; the UI
offers "Open externally" when `unsupported` is true or the player errors.

### On-screen subtitle cues (T7.2 slice e amendment, 2027-01-01)

The top-z-ordered `SurfaceView` is replaced by a top-aligned `FrameLayout`
stage (45% of display height) added to `android.R.id.content`. The stage holds
an ExoPlayer `TextureView` (`setVideoTextureView`) and, added after it, a
caption `TextView` so cues draw above the video inside the normal view
hierarchy while the WebView below remains interactive; the caption view is not
clickable or focusable. A `Player.Listener` receives `onCues(CueGroup)` and
passes `Cue.text` values to `SwarmSubtitleText.compose`, which renders plain
text only (no `Spanned`/HTML), strips ISO control characters and bidi
override/isolate marks, normalizes tabs and line endings, trims lines, and
bounds output to 8 cues, 4 lines, and 512 characters with at most 2,048 input
characters inspected per cue. Empty cues hide the overlay; selecting a
subtitle, disabling subtitles, `load`, and `stop` clear it, and `stop` removes
the stage and releases the player. Cue placement, styling, and bitmap cues are
not reproduced. No `media3-ui` dependency or command surface was added. Six
JVM tests (`SwarmSubtitleTextTest`, JUnit 4.13.2) pass via
`:tauri-plugin-player-android:testDebugUnitTest`, and the plugin compiles via
`:tauri-plugin-player-android:compileDebugKotlin`. Real-device rendering and
compositing remain **Needs human verification** (emulator smoke tests are
T7.3).

## Consequences

- **Positive:** ADR-0004's Android tier is implemented behind the same
  `PlayerBackend` seam and IPC contract as Tier 1; no JS-accessible native
  commands; external intents and local file sharing follow Android security
  rules; host-side Rust adapter compiles and unit-tests on desktop.
- **Negative / costs:** sidecar WebVTT loading depends on Media3 subtitle
  parsing over the loopback URL; audio codecs without a device decoder surface
  as `unsupported_media` and the UI must direct the user to "Open externally".
  The temporary surface overlay is not a finished mobile layout (T7.2).
- **Verification status:** Media3 1.11.2 APIs were verified against the local
  Gradle cache jars with `javap`. The desktop Rust build, clippy, and unit tests
  were run locally. `just android-init` generated the Android project;
  `:app:assembleUniversalDebug` compiled the Kotlin plugin sources and produced
  an APK (the local verification build skipped the Rust Gradle task and
  packaged only the already-built x86_64 `.so` for the emulator). On the
  `Medium_Phone_API_36.1` x86_64 emulator (Android 16, API 36), the end-to-end
  harness passed **24/24 checks** (`docs/reviews/phase-5/android/full-results.json`,
  `logcat-full.txt`, `full-01..06.png`): torrent add/download from a local
  seeder via `adb reverse`; `android_media3` backend selected; MKV playback
  reached `playing` with duration 8003 ms and advancing position; pause/resume;
  seek; exactly five reported tracks (video, two audio, two embedded
  subtitles, no sidecars); French audio and embedded French subtitle selection;
  two sidecars listed and `sidecar-0` selectable without adding a `tracks`
  entry; subtitles disabled; ended at 8003 ms; close cleared state and removed
  the `SurfaceView`; video visibly rendered in the top overlay (SurfaceFlinger
  frames and screenshots). Remaining gaps, recorded as **Needs human
  verification** in `TASK.md`, `PROGRESS.md`, and
  `docs/reviews/phase-5/README.md`: a physical Android device, non-x86_64 ABI
  builds in the local run, external-player intent handoff, Media3 codec/track
  matrix on a real device, and on-screen subtitle cue rendering (no
  `SubtitleView` in this phase).

## Evidence and sources

- `docs/adr/0004-playback-capabilities.md`, `docs/adr/0016-loopback-stream-server-and-players.md`.
- `plugins/platform-android/` layout and `PlatformPlugin.kt` annotation pattern.
- `tauri-2.13.1` source: `src/plugin/mobile.rs` (`PluginHandle::run_mobile_plugin_async`),
  `src/plugin/mobile_response.rs` (`PluginInvokeError::InvokeRejected` with
  optional `code`).
- Media3 1.11.2 jars inspected with `javap`: `androidx.media3.common.PlaybackException`,
  `Player`, `TrackSelectionParameters.Builder`, `Tracks.Group`, `MediaItem.SubtitleConfiguration.Builder`,
  and `androidx.media3.exoplayer.ExoPlayer`.
- Local spike `spikes/playback/android/app/src/main/java/dev/swarm/playbackspike/Media3Activity.java`
  for ExoPlayer surface/track/error usage.
- `plugins/player-android/android/src/main/java/dev/swarm/player/{Media3Plugin.kt,SwarmFileProvider.kt}`,
  `plugins/player-android/android/src/main/{AndroidManifest.xml,res/xml/*.xml}`.
- Emulator evidence: `docs/reviews/phase-5/android/` (24/24 checks, logcat,
  screenshots).
