# ADR-0019: Android Media3 player plugin

- **Status:** Accepted (on-device verification pending)
- **Date:** 2026-12-30
- **Deciders:** Engineering agent (Phase 5 implementation)
- **Related tasks:** T5.4, T5.6
- **Related ADRs:** ADR-0004, ADR-0016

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
  namespace `dev.swarm.player`), `Media3Plugin.kt`, the `FileProvider` manifest
  entry, and `res/xml/swarm_player_file_paths.xml`.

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
- Track ids are `video-<group>-<index>`, `audio-<group>-<index>`, and
  `subtitle-<group>-<index>`; external sidecar text tracks use their sidecar id
  (prefix `sidecar-`) from `Format.id`. Selection maps the id back to the
  current `Tracks.Group` and applies `TrackSelectionOverride` /
  `setTrackTypeDisabled`; unknown ids reject with `track_not_found`, and
  `isTrackSupported == false` rejects with `unsupported_track`.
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
WebView interactive. Polished mobile player controls and layout are T7.2 scope;
this phase provides functional native video/audio with the WebView controls
below. The surface is removed on `stop`.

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
  were run locally. The Kotlin compile, Gradle integration, and on-device
  runtime (codec matrix, track switching, intent handoff, resume) could not be
  executed in this environment because `apps/app/src-tauri/gen/android` is not
  initialized and no emulator/device run was performed. This is recorded as
  **Needs human verification** in `TASK.md`, `PROGRESS.md`, and
  `docs/reviews/phase-5/README.md`; the exact commands are listed there.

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
