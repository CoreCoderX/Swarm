# Phase 5 streaming and playback review and evidence

Date: 2026-12-30. Scope: Phase 5 (T5.1–T5.6) on branch `phase/5-streaming`.
This is the engineering agent's own evidence and self-review, not human
sign-off.

## Status summary

| Item                                                                       | Status                       | Evidence                                                                                                                                                             |
| -------------------------------------------------------------------------- | ---------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| T5.1 loopback stream server and piece prioritization                       | Done                         | `swarm-stream` 19 lib + 5 server integration tests; `swarm-engine` stream/seek tests on a slow simulated swarm (recorded in `PROGRESS.md` T5.1)                      |
| T5.2 subtitle pipeline                                                     | **Needs human verification** | `swarm-stream` subtitle unit/proptest tests and fuzz-target clippy pass; `cargo fuzz run subtitle_convert` not run locally                                           |
| T5.3 Tier 1 player UI                                                      | **Needs human verification** | `PlaybackOverlay` / `playerView` / playback store / mock IPC Vitest tests; real WebView playback of a legal video while downloading not run                          |
| T5.4 Tier 2 backend seam and Android Media3 plugin                         | **Needs human verification** | `swarm-stream::player` seam and `tauri-plugin-player-android` 5 host tests pass; Android Gradle/Kotlin build and device not run; Windows libmpv deferred by ADR-0018 |
| T5.5 playback state and playlists                                          | Done                         | Hermetic `swarm-core` playback/playlist/resume/watched/autoplay tests and `swarm-stream::playlist` tests pass                                                        |
| T5.6 external-player handoff                                               | **Needs human verification** | `swarm-stream::external` command-construction tests and IPC validation-rejection roundtrips pass; real OS launch (Explorer/`open`/`xdg-open`) not exercised          |
| Real-desktop Windows Tier 1 playback and track switching                   | **Needs human verification** | No legal-video streaming run against the real Tauri/WebView2 runtime in this batch                                                                                   |
| Android emulator/device Media3 playback                                    | **Needs human verification** | `apps/app/src-tauri/gen/android` generation and native plugin compile not run locally                                                                                |
| Manual visual design review and screen-reader/keyboard pass                | **Needs human verification** | No Phase 5 design-review screenshots captured; automated component tests only                                                                                        |
| Live Prowlarr/Torznab and manual screen-reader checks (Phase 4 carry-over) | **Needs human verification** | Unchanged from `docs/reviews/phase-4/README.md`                                                                                                                      |
| T4.6 managed Prowlarr sidecar                                              | Not approved, not started    | H4 decision; no code                                                                                                                                                 |

## Automated verification run on the final code

All commands were run from the repository root on Windows 11 with the pinned
Rust 1.99.0 toolchain and `-j 2` on every Cargo invocation.

- `cargo fmt --all -- --check` -> exit 0.
- `cargo clippy -p swarm-stream --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0.
- `cargo clippy -p swarm-engine --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0.
- `cargo clippy -p swarm-core --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0.
- `cargo clippy -p swarm-ipc --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0.
- `cargo clippy -p tauri-plugin-player-android --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0.
- `cargo clippy -p swarm-app --all-targets --all-features -j 2 -- -D warnings`
  -> exit 0.
- `cargo clippy --manifest-path fuzz/Cargo.toml --all-targets -j 2 -- -D warnings`
  -> exit 0.
- `cargo test -p swarm-stream --all-features -j 2` -> 19 lib tests + 5 server
  integration tests passed.
- `cargo test -p swarm-core --all-features -j 2` -> 87 lib tests + `phase3_e2e`
  passed.
- `cargo test -p swarm-ipc --all-features -j 2` -> 29 tests passed.
- `cargo test -p tauri-plugin-player-android --all-features -j 2` -> 5 tests
  passed.
- `cargo test -p swarm-app --all-features -j 2` -> 8 `ipc_roundtrip` tests
  passed (including playback subscribe/state/report/close/open/playlist/control
  and external validation rejection before any OS launch).
- `just bindings-check` -> exit 0 (generated TypeScript bindings current).
- `just hygiene` -> `OK (366 files scanned)`.
- `just secrets` -> `OK (485 files scanned)`.
- `pnpm test` -> `@swarm/ui`: 13 files / 169 tests passed; `@swarm/app`:
  23 files / 220 tests passed (including `PlaybackOverlay`, `playerView`,
  playback store, and mock playback tests).
- `pnpm lint` -> exit 0.
- `pnpm --dir apps/app/ui typecheck` -> `svelte-check found 0 errors and 0
warnings`.
- `pnpm --dir apps/app/ui build` -> production build and
  `check-production-bundle.mjs` passed (`OK (30 files checked, no mock IPC
markers)`) during the UI implementation; no UI source changed afterwards.
- `cargo fmt --all -- --check` re-run after the final Rust test edit -> exit 0;
  affected clippy and test commands were re-run on the final code.

## Not verified and exact human steps

1. **Subtitle fuzz target (T5.2).** `cargo-fuzz` and a nightly toolchain are not
   installed locally. Install `cargo-fuzz` and nightly, then run from the repo
   root: `cargo +nightly fuzz run subtitle_convert -- -max_total_time=60`.
   Record the result here.
2. **Real-desktop Tier 1 playback (Phase 5 acceptance).** On Windows 11 with a
   legal test video (for example a Blender open-movie torrent), build and run
   the Tauri app (`just dev` or a debug build with isolated `SWARM_DATA_DIR`).
   While the torrent is still downloading, open the video from the torrent
   details sheet and verify: buffering shows "waiting for pieces" when pieces
   are unavailable; play/seek/pause/volume work; audio and embedded/sidecar
   subtitle tracks appear when the WebView reports them and can be switched;
   closing and reopening resumes at the saved position; watched state advances
   at 90%; autoplay moves to the next episode in natural order; an unsupported
   or undecodable file offers "Open externally" and opens without closing the
   active session. Repeat the check on macOS and Linux where available.
3. **Android Media3 backend (T5.4).** With `ANDROID_HOME`, `NDK_HOME`, and
   `JAVA_HOME` set and an emulator/device available, run `just android-init`
   and `just android x86_64`; verify the generated Android project compiles the
   `tauri-plugin-player-android` Kotlin sources, then install the APK and check
   load/play/pause/seek, track selection, position events, errors, and the
   Tier 2 overlay controls on the device. Windows libmpv remains deferred
   (ADR-0018) until an embedding spike passes locally.
4. **External-player launch (T5.6).** On each desktop OS, trigger "Open
   externally" for a completed local file and for an active stream URL and
   confirm the OS default handler opens the target (Windows `explorer.exe`,
   macOS `open`, Linux `xdg-open`) with no shell involvement and no argument
   injection from hostile file names.
5. **Design review and accessibility (T5.3).** Capture the player overlay in
   light/dark/AMOLED, compact/expanded widths, RTL and 200% text scale, with
   long/hostile titles and track labels; check keyboard-only flow, focus order,
   screen-reader announcements (`aria-live` buffering/error states), reduced
   motion, and touch target sizes on mobile.
6. **Carry-over checks.** Live Prowlarr/Torznab servers and a manual
   NVDA/VoiceOver/Orca pass on Search/Settings remain **Needs human
   verification**.

## Decisions recorded

- ADR-0016: loopback stream server, core-owned playback sessions, `PlayerBackend`
  seam, and external handoff.
- ADR-0017: subtitle decoding/conversion caps, same-origin subtitle sessions,
  and the fuzz target.
- ADR-0018: Windows libmpv Tier 2 deferred; Windows uses Tier 1 plus external
  fallback.
- ADR-0019: Android Media3 player plugin (host-tested, native build pending).
