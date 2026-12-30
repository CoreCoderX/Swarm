# ADR-0020: Windows libmpv Tier 2 backend

- **Status:** Accepted (supersedes ADR-0018)
- **Date:** 2026-12-30
- **Deciders:** Engineering agent (Phase 5 implementation)
- **Related tasks:** T5.4, T5.6
- **Related ADRs:** ADR-0004, ADR-0016, ADR-0018, ADR-0019

## Context

ADR-0004 selects **libmpv as Windows Tier 2** for multi-audio files, embedded
subtitles, and clips the WebView `<video>` element cannot decode, with Tier 1
remaining the default and "Open externally" always available. ADR-0018 deferred
the backend because the earlier environment had no `libmpv-2.dll` and no
verified embedding mechanism. That deferral explicitly listed the conditions
for revisiting it: an embedding spike, a DLL bundling/licensing plan, crash
isolation, and the ADR-0004 matrix run.

This phase has the DLL and a Windows host to verify on:

- `mpv-dev-x86_64-20261210-git-afd386480c.7z` from
  `shinchiro/mpv-winbuild-cmake`, SHA-256
  `9F7CB0C52E4E1297AA5AB2E33FE59273B81646A8D93B9361042D8D4C875D3AF5`,
  32,156,873 bytes, containing `libmpv-2.dll` (123,267,584 bytes, VersionInfo
  `mpv v0.42.0-269-gafd386480`, client API 2.7), `libmpv.dll.a`, and
  `include/mpv/*.h`.
- The existing `spikes/playback/libmpv/` C-API probe (mpv decoded all 32 matrix
  clips, loaded sidecar WebVTT, enumerated every audio and subtitle track) and
  the Tier 1 WebView2 matrix from ADR-0004.

The backend must stay behind the `PlayerBackend` seam (`swarm-stream`) so
`swarm-core` keeps owning sessions, resume, playlists, and autoplay-next
without depending on Windows, Tauri, or libmpv types. `unsafe` is forbidden in
the workspace except where explicitly allowed, so the native code needs a
single, documented home.

## Options considered

- **Depend on `tauri-plugin-libmpv` 0.3.2.** Rejected. It is a third-party
  plugin that packages its own DLL of unspecified provenance/version, targets
  transparent-window embedding through Tauri APIs (reported broken on Linux,
  untested on macOS), and gives no runtime fallback when the DLL is absent or
  incompatible. It also does not expose the per-session popup embedding needed
  to keep the WebView UI interactive over the video rectangle.
- **Link libmpv at build time (`raw-dylib` / import library).** Rejected. It
  makes the desktop build depend on a GPL binary SDK being present on every
  developer/CI machine and produces an executable that fails to start when the
  DLL is missing instead of falling back to Tier 1.
- **Own crate `plugins/player-windows` with runtime DLL loading, embedding a
  libmpv-owned popup window over the UI placeholder (chosen).** Keeps the
  dependency optional at build and run time, keeps native code in one crate,
  allows a clean Tier 1 fallback, and matches the existing
  `plugins/player-android` plugin layout.
- **In-process libmpv with `vo=null` or a child-window embed inside the
  WebView.** Rejected: `vo=null` has no video; embedding inside the WebView
  HWND would put a foreign child under WebView2's compositor and capture input.
  A separate top-level popup owned by the main window sits above the WebView
  without being its child.

## Decision

### Crate layout and fallback

`plugins/player-windows` (package `tauri-plugin-player-windows`) contains:

- `src/lib.rs`: crate root, `MainThreadDispatch` callback type, re-exports, and
  a non-Windows stub `WindowsPlayer` whose `try_available` returns `None`.
- `src/state.rs`: platform-independent, unit-tested logic: raw track to
  `PlayerTrack` mapping, probe/phase state machine, snapshot cache and diff
  events, `SurfaceRect` sanitization (finite, positive, bounded size),
  sidecar URL allowlist, `start`/`seek` option formatting, and mpv error
  mapping.
- `src/mpv.rs` (Windows): runtime `libloading` loader for `libmpv-2.dll` and a
  typed wrapper around the C API functions it uses.
- `src/window.rs` (Windows): Win32 popup surface and CSS-to-screen geometry.
- `src/backend.rs` (Windows): `WindowsPlayer` and `WindowsBackend`
  (`PlayerBackend` implementation).

`WindowsPlayer::try_available(main_hwnd, dispatch)` locates
`libmpv-2.dll` in this order: `SWARM_LIBMPV_PATH` (a file or a directory
containing the DLL), the directory of the running executable, then
`resources/libmpv-2.dll` beside it. Missing, unloadable, or incompatible DLLs
(API major must be 2) log a `tracing::warn!` and return `None`. The shell then
injects no backend and the core keeps Tier 1 playback. When the DLL does load,
`WindowsPlayer` is injected and handles every Windows playback session (not
only multi-audio/embedded-subtitle files), so the backend is chosen once at
startup and cannot flap mid-session; "Open externally" remains available in
every case. The DLL is never loaded at build time and no C symbol is imported
by the executable. `just libmpv` runs `scripts/fetch-libmpv.ps1`, which
downloads or reuses the pinned archive, verifies the SHA-256 above, and
extracts `libmpv-2.dll` into `apps/app/src-tauri/resources/` (the script does
not wire release bundling; local runs use `SWARM_LIBMPV_PATH` or a copy beside
the executable, and a release installers change must bundle the DLL together
with the GPLv3 notices/source offer described below).

### Embedding and input

Each loaded session owns a borderless popup window created hidden on the UI
thread (via the injected dispatch callback) with class `SwarmLibmpvSurface`:

- Styles `WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS`, extended styles
  `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`; owner is the main application window
  HWND (so it stays above the main window and minimizes/closes with it, without
  an extra taskbar button).
- `WM_NCHITTEST` returns `HTTRANSPARENT` and `WM_MOUSEACTIVATE` returns
  `MA_NOACTIVATE`; `WM_ERASEBKGND` is handled to avoid flicker. Mouse and
  keyboard input therefore continue to reach the WebView controls drawn around
  and below the video rectangle.
- `--wid=<popup HWND>` makes libmpv create its own disabled child window inside
  the popup and resize it when the popup is moved/sized. The popup is shown
  with `SetWindowPos(HWND_TOP, SWP_NOACTIVATE | SWP_SHOWWINDOW)` once a
  rectangle is known.
- Stop hides the popup immediately (`ShowWindow(SW_HIDE)`) without waiting for
  libmpv; a detached `swarm-mpv-reap` thread calls `mpv_terminate_destroy` and
  then destroys the popup on the UI thread. The reaper may wait up to the
  engine's open timeout if libmpv is blocked in a property read, but the UI
  thread and Tauri commands never block on it.

### Geometry and UI contract

The UI renders a `.player__stage--native` placeholder (16:9, max-height 60vh,
black) above the native info/track rows when the active backend is
`windows_libmpv`. It reports the placeholder rectangle in CSS pixels relative
to the WebView viewport through the new Tauri command
`playback_surface(rect: Option<PlaybackSurfaceRectDto>)`:

- `PlaybackSurfaceRectDto { left, top, width, height }` (camelCase, `f64`,
  `deny_unknown_fields`) lives in `swarm-ipc::playback`.
- While a `windows_libmpv` session is open the UI reports the rectangle from
  `getBoundingClientRect()` on mount, resize observations, window resize, and a
  150 ms poll. Each poll sends the rectangle even when it is unchanged: the
  viewport-relative rectangle stays the same when the app window moves, so
  re-sending is what lets the shell reposition the native surface in screen
  space. On close or unmount the UI sends `null`.
- The shell forwards sanitized rectangles to `WindowsPlayer::set_surface`. The
  backend remembers the last rectangle so a following session (autoplay-next)
  is positioned before the UI reports again; `None` hides the surface.
- `window::screen_rect` converts CSS pixels to physical screen pixels:
  `GetClientRect(main HWND)` + `ClientToScreen` for the WebView origin, and
  `GetDpiForWindow(main HWND) / 96` as the scale factor. The backend validates
  rectangles to finite, non-negative, bounded values before applying them.

`playback_surface` is a no-op when no backend was injected (missing DLL, Tier
1, Android, macOS, Linux). The command returns no value and performs no
blocking work.

### Session lifecycle and threading

`WindowsPlayer` holds the loaded `Arc<MpvLib>`, the main HWND, the dispatch
callback, the remembered surface rectangle, and a single active `Arc<Session>`:

- `Session` contains `handle: RwLock<Option<MpvHandle>>`, `closing: AtomicBool`,
  and `view: Mutex<ViewState>` (phase, last probe, pending seek, pending sidecar
  selection, event cache). Control commands take the handle read lock only to
  issue non-blocking `mpv_command_async` / `mpv_set_property_async` calls and
  then optimistically update the view.
- A poller thread (120 ms period) reads probe properties, calls
  `apply_probe`, clears a pending seek once the reported position is within
  1500 ms of the target, and applies a pending sidecar subtitle selection by
  matching the reported sidecar URL to its `sid`.
- An event thread waits on `mpv_wait_event(0.05)`: `FileLoaded` and
  `PlaybackRestart` publish `Loaded`, `EndFile` publishes `Ended` (EOF) or
  `Error`, and failed command replies publish `Error`. `Ended` followed by
  play/seek restarts libmpv with `keep-open=yes` at the requested position via
  `pause=false` + absolute seek while keeping the core from re-triggering
  `handle_ended`.
- Locks are never nested between handle and view. `reap` takes the handle write
  lock, terminates libmpv, and destroys the popup through the dispatcher.

### libmpv configuration and track mapping

Options applied before `mpv_initialize`: `wid`, `config=no`, `terminal=no`,
`input-default-bindings=no`, `input-vo-keyboard=no`, `osc=no`, `osd-bar=no`,
`ytdl=no`, `sub-auto=no`, `audio-display=no`, `keep-open=yes`, `idle=yes`,
`force-window=yes`, `vo=gpu`, `hwdec=auto-safe`, `hr-seek=yes`,
`network-timeout=45`, `sid=no`, optional `start=<seconds>` when a start
position is requested, and `sub-files=<url1;url2;...>` for sidecar WebVTT
tracks. Only loopback HTTP URLs (`http://127.0.0.1:...`), at most 256 bytes and
without control characters, whitespace, `;`, `"`, or `\`, are passed to
`sub-files`; invalid sidecars are skipped. When `autoplay` is false the `pause`
property is set before `loadfile`.

Track ids are `video-<id>`, `audio-<id>`, `subtitle-<id>` for embedded mpv
tracks and `sidecar-<file index>` for sidecar files. Audio selection sets `aid`
to the integer id; subtitle selection sets `sid` to the integer id or `"no"`.
Seeking uses an absolute target in seconds with three decimals. libmpv errors
map to stable codes: `unsupported_media` (format/parameter/audio/video
unsupported), `loading_failed` (loading failed / nothing to play), and
`playback_failed` for everything else, with `unsupported = true` only for the
unsupported family.

### License of the libmpv build

Swarm is `GPL-3.0-or-later` (`Cargo.toml`, `LICENSE`). The pinned
`shinchiro/mpv-winbuild-cmake` build is compatible:

- mpv's `meson.options` declares `gpl` as `true` by default ("GPL (version 2 or
  later) build"), and mpv's `Copyright` states mpv as a whole is GPLv2+ by
  default. `packages/mpv.cmake` does not pass `-Dgpl=false`, so the DLL is a
  GPLv2+ mpv build.
- `packages/ffmpeg.cmake` configures FFmpeg with `--enable-gpl
--enable-version3 --enable-libx264 --enable-libx265`, i.e. a GPLv3 FFmpeg
  (x264 and x265 are GPLv2+). Linking GPLv2+ mpv with GPLv3 FFmpeg produces a
  GPLv3-covered combined work (GPLv2+ code may be combined with GPLv3 under
  GPLv3 section 13).
- GPLv3 is compatible with Swarm's GPL-3.0-or-later. The DLL is loaded at run
  time and is not linked into Swarm's executable, but distributing the DLL
  with Swarm still requires conveying it under GPLv3 terms with corresponding
  source availability (mpv, FFmpeg, and the bundled libraries from the same
  build configuration). The pinned archive contains no license text file, so a
  release that bundles the DLL must also ship the GPLv3 license text, notices,
  and a written offer / source mirror for the exact build.

## Consequences

- **Positive:** ADR-0004's Windows Tier 2 is implemented behind the
  `PlayerBackend` seam; multi-audio, embedded subtitle, and sidecar subtitle
  switching work in-app without exposing libmpv to the UI; the DLL stays an
  optional runtime dependency with automatic Tier 1 fallback; `unsafe` remains
  confined to one crate; all snapshot/track/validation logic is pure Rust tested
  on every OS.
- **Negative / costs:** `libmpv-2.dll` is ~123 MB and is not committed to the
  repository. Developers and release packaging must fetch the pinned archive
  and place the DLL at `SWARM_LIBMPV_PATH`, beside `swarm-app.exe`, or in
  `resources/`. A release that bundles it must satisfy GPLv3 source/license
  obligations. Popup positioning depends on the 150 ms geometry poll and is
  Windows-only; embedding and track switching must be re-verified on real
  hardware after any libmpv or Tauri upgrade.
- **Fallback:** every failure (missing/incompatible DLL, window creation,
  `mpv_initialize`, playback error) leaves Tier 1 available and "Open
  externally" is always present.
- **Verification status:** real Windows 11 desktop runs against the built
  Tauri/WebView2 app with the pinned DLL (`SWARM_LIBMPV_PATH`) passed:
  - `verify5.mjs tier1` (with no libmpv DLL): **14/14** checks (Tier 1
    fallback selected, legal MP4 metadata/playback in WebView2, seek, pause and
    resume, ended state, sidecar WebVTT loading and cue display through the
    CORS-enabled loopback server, close).
  - `verify5.mjs libmpv`: **33/33** checks (backend reported
    `windows_libmpv`; borderless `SwarmLibmpvSurface` popup class/styles/
    geometry; play/pause/seek/resume; three audio tracks and two embedded plus
    two sidecar subtitles; embedded and sidecar switching; autoplay-next moved
    to episode E02 not E10; external handoff launched a process; popup
    destroyed on close).
  - `verify5.mjs streaming`: **12/12** checks (playback while downloading,
    seek into missing pieces shows "Waiting for pieces...", resume once pieces
    arrive, complete download, EOF).
  - Evidence: `docs/reviews/phase-5/real-desktop/logs/` (`verify-*.log`,
    `evidence-*.json`) and `docs/reviews/phase-5/real-desktop/shots/`.
  - `plugins/player-windows` has 10 platform-independent unit tests covering
    snapshot/phase mapping, EOF settling, pending seek, track filtering/ids,
    error mapping, surface validation, sidecar URL allowlist, seek formatting,
    and event diffing; `cargo test -p tauri-plugin-player-windows` passes.
  - Android/emulator verification is recorded separately in ADR-0019 and
    `docs/reviews/phase-5/README.md`.
  - Remaining **Needs human verification** items: macOS/Linux Tier 1 playback,
    a physical Android device, direct popup mouse/keyboard pass-through and
    moving the app window (geometry/visibility were verified visually from
    screenshots; popup styles make input pass through by design), and release
    installer bundling/signing with the GPLv3 notice and source offer.

## Evidence and sources

- `docs/adr/0004-playback-capabilities.md`, `docs/adr/0018-windows-libmpv-deferred.md`.
- `plugins/player-windows/src/{lib,state,mpv,window,backend}.rs`.
- `apps/app/src-tauri/src/{lib,state,ipc}.rs`, `crates/swarm-ipc/src/playback.rs`.
- `shinchiro/mpv-winbuild-cmake` `packages/{mpv,ffmpeg}.cmake`; mpv
  `meson.options` and `Copyright`; FFmpeg license documentation.
- Local archive: `mpv-dev-x86_64-20261210-git-afd386480c.7z`, SHA-256
  `9F7CB0C52E4E1297AA5AB2E33FE59273B81646A8D93B9361042D8D4C875D3AF5`.
- `scripts/fetch-libmpv.ps1`, `justfile` (`just libmpv`).
- Verification evidence: `docs/reviews/phase-5/real-desktop/logs/{verify,evidence}-{tier1,libmpv,streaming}.{log,json}`
  and `docs/reviews/phase-5/real-desktop/shots/`.
