# Phase 5 streaming and playback review and evidence

Date: 2026-12-30. Scope: Phase 5 (T5.1–T5.6) on branch `phase/5-streaming`.
This is the engineering agent's own evidence and self-review, not human
sign-off.

## Status summary

| Item                                                   | Status                                   | Evidence / reason                                                                                                                                                                                                                                                     |
| ------------------------------------------------------ | ---------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| T5.1 loopback stream server and piece prioritization   | Done                                     | `swarm-stream` unit/integration tests (CORS origin echo, hostile headers, ranges); `swarm-engine` slow-swarm stream/seek tests; real-desktop `streaming` 12/12                                                                                                        |
| T5.2 subtitle pipeline                                 | Done                                     | Subtitle unit/proptest/regression tests pass; `subtitle_convert` fuzz target and `fuzz/Cargo.lock` are committed; CI `fuzz (subtitle_convert)` job passed in run 52786790752 (60 s libFuzzer smoke; no local nightly/`cargo-fuzz` install exists in this environment) |
| T5.3 Tier 1 player UI                                  | Done                                     | `PlaybackOverlay`/`playerView`/store/mock tests, Playwright `phase5.spec.ts` 2/2 with axe, real-desktop `tier1` 14/14, 21 design-review screenshots with the Dialog long-title fix                                                                                    |
| T5.4 Tier 2 backends                                   | Done                                     | Windows libmpv real-desktop `libmpv` 33/33 + 10 plugin unit tests; Android Media3 emulator 24/24 (`full-results.json`); physical-device and non-x86_64 gaps are listed below as human verification                                                                    |
| T5.5 playback state and playlists                      | Done                                     | Hermetic `swarm-core`/`swarm-stream::playlist` tests plus real-desktop resume and autoplay-next (E01 → E02, not E10) in `libmpv` 33/33                                                                                                                                |
| T5.6 external-player handoff                           | **Needs human verification**             | Windows handoff verified in real desktop (OS handler process launched, stream handoff `loopback_url` DTO); macOS `open`, Linux `xdg-open`, and Android intents were not run on those systems                                                                          |
| Real-desktop Windows verification                      | Done                                     | `docs/reviews/phase-5/real-desktop/` (`verify-*.log`, `evidence-*.json`, 10 screenshots)                                                                                                                                                                              |
| Android emulator Media3 verification                   | Done (emulator only)                     | `docs/reviews/phase-5/android/` (`full-results.json`, `logcat-full.txt`, 5 screenshots); physical device remains **Needs human verification**                                                                                                                         |
| Subtitle fuzz run                                      | Done (CI)                                | `cargo-fuzz` 0.13.2 + nightly `nightly-2026-12-01` smoke job in `.github/workflows/ci.yml` passed: CI run 52786790752 (`pull_request`) and 52786782059 (`push`), job `fuzz (subtitle_convert)` success; not run locally because no nightly/`cargo-fuzz` is installed  |
| Design review and automated accessibility              | Done (manual screen-reader pass pending) | 21 screenshots under `design-review/`; Playwright axe checks pass; `Dialog` heading clamp + tooltip fix; manual screen-reader/keyboard pass remains **Needs human verification**                                                                                      |
| Live Prowlarr/Torznab and manual screen-reader (Ph. 4) | **Needs human verification**             | Unchanged from `docs/reviews/phase-4/README.md`                                                                                                                                                                                                                       |
| T4.6 managed Prowlarr sidecar                          | Not approved, not started                | H4 decision; no code                                                                                                                                                                                                                                                  |

## Real-desktop Windows verification

Run against the built Tauri/WebView2 Windows 11 app with isolated data
directories, legal synthetic test media and (for two scenarios) the pinned
`libmpv-2.dll` loaded via `SWARM_LIBMPV_PATH`. Evidence:
`real-desktop/logs/verify-{tier1,libmpv,streaming}.log` and
`real-desktop/logs/evidence-*.json`; screenshots in `real-desktop/shots/`.

- **`tier1` — 14/14 checks, 0 failures.** Launched with
  `SWARM_LIBMPV_PATH` pointing to a missing file so the shell falls back to
  Tier 1. A pre-populated legal MP4 (640×360, 20 s, sidecar `en`/`es` WebVTT)
  was added/verified complete; the session reported backend `tier1` and no
  native surface; WebView2 loaded metadata and played after clicking Play;
  switching the `en` sidecar showed cues (speech track `showing`, 2 cues — this
  is the check that found and fixed the WebView2 cross-origin `<track>` CORS
  issue, ADR-0016 amendment); seek to 9 s, pause hold, resume, ended at 20 s,
  and close all passed. Screenshots: `tier1-playing.png`, `tier1-ended.png`.
- **`libmpv` — 33/33 checks, 0 failures.** Pinned `libmpv-2.dll` loaded; the
  session reported `windows_libmpv`. Verified the owned `SwarmLibmpvSurface`
  popup class/styles/geometry/DPI/ownership and the `mpv` child filling it;
  the MKV `S01E01.mkv` (24.021 s) exposed 3 audio tracks (English AAC stereo,
  Spanish AC-3, Japanese Opus), 2 embedded subtitles (English SRT, Spanish
  ASS) and 2 sidecars (`en`, `es`). Play/pause/seek/resume passed; switching to
  Spanish AC-3, Japanese Opus, embedded English/Spanish subtitles, sidecar
  `en`, and subtitles Off all updated the mpv probe and UI selection; sidecar
  selection cleared embedded selection. Closing stopped the popup (none left
  alive) and reopened at the persisted 10917 ms resume position; autoplay then
  advanced to `S01E02.mkv` (natural order, not `S01E10.mkv`) with the popup
  recreated; "Open externally" launched an OS handler process and stream
  handoff returned a `loopback_url` DTO; final close exited gracefully with
  code 0. Screenshots: `libmpv-desktop-{paused,playing,autoplay-next}.png`,
  `libmpv-subtitle-{embedded-en,sidecar-en}.png`.
- **`streaming` — 12/12 checks, 0 failures.** Legal Internet Archive
  "Big-buck-bunny-trailer" torrent (declared web seeds) was still downloading
  at 10.24% when playback opened on `Big-buck-bunny_trailer.mp4`; availability
  reported missing pieces; playback started while the torrent was unfinished
  (640 ms reported 2.08 s after open); seeking to ~28.5 s into a missing piece
  showed status `buffering` with the UI text "Waiting for pieces..." (this is
  the check that found the loading/restart-state bug fixed by mapping
  paused-for-cache/seeking to `Buffering`); playback resumed at 29040 ms once
  pieces arrived and kept advancing; the torrent reached 100%; the playlist
  moved to the `.webm` sibling and reached EOF (`ended` at 32480 ms).
  Screenshots:
  `streaming-desktop-{playing-while-downloading,waiting-for-pieces,resumed-after-pieces}.png`.

Related annotations: `plugins/player-windows` has 10 platform-independent unit
tests (`cargo test -p tauri-plugin-player-windows`), and the engine's per-torrent
rate-limit change now applies in place so it no longer tears down active streams
(ADR-0013 Phase 5 amendment, `open_stream_survives_per_torrent_rate_limit_change`).

## Android emulator Media3 verification

Device: `Medium_Phone_API_36.1` AVD (Android 16 / API 36, x86_64), debug
universal APK. Final Kotlin plugin compiled through Gradle
`:app:assembleUniversalDebug` (the local Gradle build skipped the Rust task and
packaged only the previously built x86_64 `.so`). The emulator had no external
internet, so the harness used a local seeder and HTTP tracker through
`adb reverse` with a legal synthetic MKV set. Evidence:
`android/full-results.json` (**24 checks, 0 failures**),
`android/logcat-full.txt`, `android/full-0{1,2,4,5,6}-*.png`.

Verified: torrent add + complete download from the local seeder; two MKV files
present; playback opened with backend `android_media3`; duration 8003 ms;
position advanced; pause held position and resume continued; seek to 5.2 s;
exactly five reported tracks (video VP8, English/French Vorbis audio, English/
French embedded SubRip subtitles) with sidecars excluded; French audio,
embedded French subtitle, and `sidecar-0` selection with no sidecar entry in
`tracks`; subtitles disabled; ended at 8003 ms; close cleared state and removed
the `SurfaceView`. Video visibly rendered after the `setZOrderOnTop(true)`
fix found during emulator checks; loopback cleartext works through
`swarm_player_network_security_config.xml` (exact `127.0.0.1`/`localhost` only).

Known limitations of this run: emulator only; debug APK with only the x86_64
Rust library in the final local build; external-player intent handoff was not
exercised in the harness; the temporary top-45% stretched `SurfaceView` layout
is Phase 7.2 scope; no `SubtitleView` is attached, so on-screen subtitle cue
rendering is not implemented in this phase (selection and Media3 track/cue
state are verified). These are recorded as **Needs human verification** below.

## UI, Playwright, and design review

- **Vitest:** `@swarm/app` 23 files / **225 tests** (including
  `PlaybackOverlay.test.ts` 25 tests, playback store, `playerView`, mock
  playback, IPC contract) and `@swarm/ui` 13 files / **170 tests** (including
  `overlays.test.ts` 16 tests with the new Dialog long-title clamp/tooltip
  test), **395 tests total, all passed** on the final code. See the final
  `just check` section below.
- **Playwright Phase 5 (`apps/app/ui/e2e/phase5.spec.ts`, 2/2):**
  1. Streams an incomplete mock torrent file over a range-capable loopback stub
     using the committed 3.02 s synthetic `e2e/fixtures/tiny.webm`; shows
     "Streaming from peers" and file availability; switches the `en` sidecar
     subtitle to `showing`; pauses, runs axe (zero violations), closes, reopens
     at the paused position, and autoplays `episode-02.webm`.
  2. Broken-media stub shows the localized unsupported error, keeps "Open
     externally" enabled, confirms external handoff without closing the player,
     and passes axe.
- **Design review (21 screenshots in `design-review/`):** captured with the
  browser mock IPC in light, dark, and AMOLED; compact and expanded widths;
  RTL pseudo-locale; 200% text scale; compact density; loading, paused,
  playing, error fallback with handoff; subtitles menu open (light/dark/RTL/
  compact); and hostile long title/menu. The hostile long-title compact capture
  exposed that the `Dialog` heading pushed controls out of view; the heading
  now clamps to two lines with a full-title tooltip (`Dialog.svelte`,
  `overlays.test.ts`), and the long-title/menu screenshots were regenerated
  and visually checked. Existing M3E tokens, motion, focus-visible styling,
  semantic roles, and text-only rendering of untrusted strings were reviewed in
  the captures. Manual screen-reader and keyboard-walkthrough passes remain
  **Needs human verification**.

## Subtitle fuzz target

`fuzz/Cargo.toml` + `fuzz/fuzz_targets/subtitle_convert.rs` run SRT/VTT/ASS
conversion over arbitrary bytes and assert WebVTT prefix, no NUL, and the
output cap. `fuzz/Cargo.lock` (lock v4) is committed. `.github/workflows/ci.yml`
has a `fuzz` job (`nightly-2026-12-01`, `cargo-fuzz =0.13.2`, 20 min timeout)
that runs `cargo fetch --locked --manifest-path fuzz/Cargo.toml` and then
`cargo fuzz run subtitle_convert -- -max_total_time=60 -rss_limit_mb=2048
-timeout=10` from `fuzz/` (cargo-fuzz 0.13.2's `run` has no `--locked` flag).
No nightly toolchain or `cargo-fuzz` is installed locally, so this was
verified by CI: runs `52786782059` (`push`) and `52786790752` (`pull_request`)
both completed with job `fuzz (subtitle_convert)` succeeding on commit
`bbe86c5`.

## Automated verification run on the final code

All commands were run from the repository root on Windows 11 with the pinned
Rust 1.99.0 toolchain and `-j 2` on every Cargo invocation. On the final code,
**`just check` exited 0** (full log captured during the run):

- `cargo fmt --all -- --check` -> exit 0.
- `cargo clippy --workspace --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0.
- `cargo test --workspace --all-features -j 2` -> **370 passed, 0 failed,
  0 ignored** across 45 test binaries.
- `cargo run -p swarm-app --bin export_bindings -j 2 -- --check` -> up to date.
- `cargo run -p xtask -j 2 -- hygiene` -> `hygiene: OK (379 files scanned)`.
- `cargo run -p xtask -j 2 -- secrets` -> `secrets: OK (505 files scanned)`.
- `cargo deny check` -> exit 0; `cargo audit` -> exit 0 with the already
  accepted warnings (chrono unmaintained, yanked `field-offset 0.3.7` via
  gtk/muda).
- `pnpm format:check`, `pnpm --filter @swarm/ui tokens:check`, `pnpm lint`,
  `pnpm typecheck` -> exit 0.
- `pnpm test` -> `@swarm/ui` 13 files / 170 tests passed; `@swarm/app`
  23 files / 225 tests passed (395 tests total, 0 failures).
- `pnpm --dir apps/app/ui build` -> `production-bundle: OK (30 files checked,
no mock IPC markers)`.

Also run separately on the final code:

- `pnpm --dir apps/app/ui test:e2e`: the Chromium project passed 50/50
  including Phase 5 `phase5.spec.ts` 2/2 with axe. In a local rerun on this
  shared Windows host the `performance` project's 2,000-row scroll test
  exceeded its 17.5 ms average budget (20.37 ms full run; 18.50 ms isolated
  rerun) and failed; the CI `gallery (axe + visual)` job runs the same command
  and passed on Ubuntu for `bbe86c5` and `0dd51ba`. The Phase 5 diff does not
  touch the torrent-list hot path, and the threshold was not weakened.
- Real-desktop Windows `verify5.mjs` (`tier1` 14/14, `libmpv` 33/33,
  `streaming` 12/12) and Android emulator harness (`full-results.json` 24/24)
  as described above.
- **GitHub Actions PR #6 CI on commit `bbe86c5`:** push run `52786782059` and
  pull-request run `52786790752` both completed `success`. Every job passed on
  both runs: `check (windows-latest)`, `check (macos-latest)`,
  `check (ubuntu-latest)`, `msrv (1.95.0)`, `gallery (axe + visual)`,
  `android (x86_64 debug APK)`, and `fuzz (subtitle_convert)`.
- **Follow-up docs commit `0dd51ba`:** push run `52789677093` and pull-request
  run `52789684172` also completed `success` on all seven jobs.

## Not verified and exact human steps

1. **macOS/Linux Tier 1 playback (T5.3).** On macOS and Linux (WebKitGTK),
   build with `just dev` or a debug build, add a legal test video torrent (for
   example Blender open movie or Big Buck Bunny), and verify: play while
   downloading; "waiting for pieces" buffering when seeking into missing
   pieces; play/pause/seek/volume; sidecar subtitle loading and selection
   (WebKitGTK CORS/codec behavior may differ from WebView2); resume across
   close/reopen; watched state; autoplay-next; unsupported fallback and
   "Open externally" without closing the session.
2. **Physical Android device and remaining Android gaps (T5.4).** On a real
   device with the signed/release configuration, run `just android-init` and
   `just android` for the device ABI, verify Media3 playback of the media
   matrix (codecs, multiple audio/subtitle tracks, sidecars), rotation/lifecycle
   and process death, and external-player `ACTION_VIEW` via the unexported
   `FileProvider`. On-screen subtitle cue rendering is not implemented in this
   phase (no `SubtitleView`); the temporary top-45% layout is Phase 7.2 scope.
3. **External-player handoff on macOS/Linux/Android (T5.6).** Trigger "Open
   externally" for a completed local file and for an active stream URL; confirm
   the OS handler opens it with argument arrays only (`open`, `xdg-open`,
   Android `ACTION_VIEW` + URI grant) and no session is closed. (Windows
   Explorer/Media Player launch was observed in the `libmpv` scenario.)
4. **Windows libmpv interaction details (T5.4).** Visually and manually verify
   that mouse clicks/scroll and keyboard input over the video rectangle reach
   the WebView controls (the popup uses `HTTRANSPARENT`/`MA_NOACTIVATE`; input
   was not injected into the real desktop run), and move/resize the app window,
   including across monitors with different DPI, to confirm the 150 ms surface
   rectangle tracking.
5. **Release packaging and licensing (T5.4, ADR-0020).** A release that bundles
   `libmpv-2.dll` must ship the GPLv3 license text, notices, and a source offer
   for the exact pinned shinchiro build/configuration, and verify signed
   installer behavior on a clean machine. The fetched DLL is gitignored and was
   not bundled by the local builds.
6. **Manual screen-reader/keyboard pass (T5.3, T9.2).** Check NVDA/VoiceOver/
   Orca on the player overlay: focus order, visible focus, Escape/close, track
   menus (`menuitemradio`), seek slider, `aria-live` buffering/error
   announcements, 200% text scale, RTL, and reduced motion.
7. **Carry-over checks.** Live Prowlarr/Torznab servers and the manual
   NVDA/VoiceOver/Orca pass on Search/Settings remain **Needs human
   verification** from Phase 4.

## Decisions recorded

- ADR-0016: loopback stream server, core-owned playback sessions, `PlayerBackend`
  seam, external handoff; amended for exact-origin CORS media/track echo
  required by WebView2 `<video crossorigin="anonymous">` + `<track>`.
- ADR-0017: subtitle decoding/conversion caps, same-origin subtitle sessions,
  fuzz target.
- ADR-0018: Windows libmpv deferral (superseded by ADR-0020).
- ADR-0019: Android Media3 player plugin, sidecar exclusion/selection,
  loopback-only network security config, `FileProvider`, `setZOrderOnTop`.
- ADR-0020: Windows libmpv Tier 2 backend: runtime DLL loading and Tier 1
  fallback, owned popup surface + geometry command, libmpv options/track
  mapping, GPLv3 license compatibility and release obligations, verification
  results and remaining human checks.
- ADR-0004 amendment: when the Windows libmpv DLL loads it handles every
  Windows playback session; otherwise Tier 1 remains.
- ADR-0013 Phase 5 amendment: per-torrent rate limits update the live torrent
  in place (vendored librqbit shared `Limits`), so active streams survive limit
  changes.
