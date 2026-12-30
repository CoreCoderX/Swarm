# ADR-0004: Ship WebView Tier 1 on desktop, Media3 as Android's player, and libmpv as Windows Tier 2

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent (spike measurements and recommendation); project
  owner (H1 GPL-3.0-or-later, H3 iOS not in v1, H4 Prowlarr is user-run)
- **Related tasks:** T0.4
- **Related ADRs:** ADR-0003 (Android shell), ADR-0007 (future IPC contract),
  ADR-0019 (Android Media3), ADR-0020 (Windows libmpv); follow-ups in T5.1,
  T5.2, T5.3, T5.4

## Context

T0.4 asks for a measured playback decision before Phase 5 commits to player
work:

- a test matrix of containers (MP4, MKV, WebM) × video (H.264, HEVC, VP9, AV1)
  × audio (AAC, AC-3, Opus) × multi-audio × embedded vs external subtitles,
  tested on WebView2, WKWebView, WebKitGTK, and Android WebView;
- a Tier 1 prototype (`<video>` over a loopback HTTP Range server fed by a fake
  file) and Tier 2 prototypes for libmpv on Windows and Media3 on Android, far
  enough to read tracks and play;
- an ADR that chooses which tiers ship in v1 per platform, attaches the matrix,
  and states the fallback ("open externally") per cell.

Constraints from `TASK.md` §3.5 that shape the decision:

- **Tier 1** is HTML5 `<video>` over the loopback stream server; subtitles are
  converted to WebVTT and attached as `<track>`.
- **Tier 2** is a native player when Tier 1 cannot play it: Media3/ExoPlayer via
  a Kotlin Tauri plugin on Android, libmpv embedding on desktop (Windows first).
- "Open in external player" is the escape hatch on every platform, handing the
  loopback URL or file path to the system/default player.
- **The player reports its own tracks.** Swarm does not build a container
  prober; the UI shows the audio and subtitle tracks the active backend exposes.
- Prefer fewer working tiers over more flaky ones.

What could be measured in this session:

- **Windows 11** host: WebView2 runtime, Playwright WebKit (supplementary), and
  libmpv through its C client API.
- **Android 16 emulator** (API 36, x86_64): system Android WebView and Media3
  1.11.2.
- **Not available:** any macOS or Linux host (so WKWebView and WebKitGTK cannot
  be run), and a physical Android device. Those cells are marked
  `Needs human verification` and are never reported as passing.

### Prototype shipped with this ADR

Nothing in `spikes/playback/` is production code. The parts and their fate:

| Part                                              | Location                               | Fate                                                          |
| ------------------------------------------------- | -------------------------------------- | ------------------------------------------------------------- |
| Matrix generator                                  | `spikes/playback/tools/make_matrix.py` | Kept for reproducing the matrix and human-verification runs   |
| Result runners and summarizer                     | `spikes/playback/tools/`               | Kept for reproducing runs                                     |
| Browser harness (auto-runs the matrix)            | `spikes/playback/harness/`             | Spike evidence; not embedded in the app                       |
| Loopback Range server and harness host            | `spikes/playback/server/`              | Throwaway prototype; seeds T5.1 only                          |
| WebView2 host (WinForms)                          | `spikes/playback/webview2/`            | Throwaway probe                                               |
| Android app (`WebViewActivity`, `Media3Activity`) | `spikes/playback/android/`             | Throwaway probe; records the Media3 choices for T5.4          |
| libmpv C-API probe (Rust)                         | `spikes/playback/libmpv/`              | Throwaway probe; proves decode and track enumeration for T5.4 |
| Generated clips, subtitles, raw JSON              | `spikes/playback/out/`                 | Gitignored; delete after use                                  |

The Tauri plugin `player-android/` from the repository layout is only created
if Media3 is selected; it is selected here, and T5.4 owns that plugin.

### Test matrix

`python spikes/playback/tools/make_matrix.py` generates **32 clips** (1,497,220
bytes total) with ffmpeg `N-121583-g4348bde2d2` (2025-10-31). Every clip is 2 s,
160×90 at 10 fps (`testsrc2`), with a distinct audio tone per track so tracks
can be told apart. Video and audio streams are encoded once and remuxed with
`-c:v copy -c:a copy`.

| Group              | Rows | Detail                                                                                           |
| ------------------ | ---- | ------------------------------------------------------------------------------------------------ |
| MP4 codec grid     | 12   | {H.264, HEVC, VP9, AV1} × {AAC, AC-3, Opus}; `mp4-h264-aac` also carries external `en.vtt`       |
| MKV codec grid     | 12   | {H.264, HEVC, VP9, AV1} × {AAC, AC-3, Opus}; `mkv-h264-aac` also carries external `en.vtt`       |
| WebM codec grid    | 2    | VP9+Opus and AV1+Opus; `webm-vp9-opus` also carries external `en.vtt`                            |
| Multi-audio        | 2    | MP4 H.264 + AAC (eng) + AC-3 (spa); MKV H.264 + AAC (eng) + AC-3 (spa) + Opus (jpn)              |
| Embedded subtitles | 4    | MP4 H.264/AAC + `mov_text`; MKV H.264/AAC + SubRip; MKV H.264/AAC + ASS; WebM VP9/Opus + WebVTT  |
| External subtitles | —    | `subs/en.vtt` (two cues: 0.2–1.8 s and 1.8–2.0 s) attached via `<track>` to the three rows above |

Notes on matrix choices:

- **WebM multi-audio is not applicable.** The WebM Project's guidelines define
  WebM as a Matroska subset for VP8/VP9 video with Vorbis/Opus audio; a WebM
  maintainer states WebM "lists at most one video and audio track per file"
  (webm-discuss, 2013). Multi-audio is therefore tested in MP4 and MKV only.
- **WebM AV1+Opus** is included as a real-world row: ffmpeg writes it and
  current players accept it, while the WebM guidelines still name VP8/VP9 as
  the WebM video codecs. It is a useful differentiator between WebViews.
- **Subtitles:** embedded rows carry one subtitle stream in the container
  (`mov_text` in MP4, SubRip and ASS in MKV, WebVTT in WebM). External subtitles
  are a sidecar `.vtt` fetched over the same loopback server.

### Pinned versions and environment

- **Host:** Windows 11 Home 10.0.26300, Ryzen 7 8845HS, 15.3 GB RAM.
- **WebView2:** runtime **159.0.4402.78** (user agent Chrome/159.0.0.0
  Edg/159.0.0.0). Installed Store codec packages on this host:
  `Microsoft.HEVCVideoExtension 2.5.55.0`, `Microsoft.VP9VideoExtensions
1.2.48.0`, `Microsoft.AV1VideoExtension 2.0.35.0`,
  `Microsoft.WebMediaExtensions 2.1.51.0`. **These are host-specific:** HEVC,
  VP9, AV1, and AC-3 playback in WebView2 depend on OS codec packages.
- **WebView2 probe:** .NET SDK 9.0.201, `Microsoft.Web.WebView2 1.0.4402.50`,
  WinForms host.
- **Android emulator:** AVD `Medium_Phone_API_36.1` (Android 16, API 36,
  `sdk_gphone64_x86_64`, 2 GB RAM, 1080×2400, headless, `-gpu
swiftshader_indirect`, cold boot). System WebView **134.0.6998.135**.
- **Media3 probe:** `androidx.media3:media3-exoplayer:1.11.2` (latest stable on
  Google Maven at spike time; 1.12.0-rc02 is the pre-release), `compileSdk` /
  `targetSdk` **37**, `minSdk` **24**, AGP 9.5.2, Gradle 9.9.2, Java 17
  language level. Application id `dev.swarm.playbackspike`, `usesCleartextTraffic
= true` for the loopback HTTP server. Media3 decodes through platform
  `MediaCodec`; no published `media3-exoplayer-ffmpeg` or `media3-decoder-ffmpeg`
  artifact exists on Google Maven (both returned 404).
- **libmpv probe:** `mpv-dev-x86_64-20261210-git-afd386480c.7z` from
  `shinchiro/mpv-winbuild-cmake`, **mpv v0.42.0-269-gafd386480**, client API
  **2.7**, `libmpv-2.dll` 123,267,584 bytes. The Rust probe links it with MSVC
  `raw-dylib` and runs with `vo=null`, `ao=null`, `hwdec=no`, `config=no`.
- **Playwright WebKit (supplementary):** Playwright 1.66.1 for Python, WebKit
  build 2413 on Windows; user agent reports `Macintosh; ... Version/27.2
Safari/605.1.15` with `platform=Win32`. This is Playwright's own WebKit
  build, **not WKWebView and not WebKitGTK**; it is never counted as evidence
  for either.
- **Loopback server:** `spikes/playback/server`, std-only Rust 1.99.0, binds
  `127.0.0.1:47821`, token-prefixed paths (`/t04spike/`), `Host` validation,
  single-range `206`/`416` handling, harness at `/t04spike/harness.html`.

## Options considered

### Which tiers ship per platform

- **Option A — Tier 1 everywhere plus external player only.** Cheapest, but the
  matrix rejects it: no measured WebView exposes embedded subtitle tracks or
  audio track selection (`audioTracks` is unsupported in WebView2 and Android
  WebView), so multi-audio and embedded-subtitle rows could only ever open
  externally. Tier 1 also depends on OS codecs (WebView2 depends on installed
  Store extensions; Android WebView decoded no AC-3 audio).
- **Option B — measured per-platform mix (chosen).** Tier 1 on desktop;
  **Media3 as the only in-app Android player** (Android WebView is measured for
  evidence but not shipped as a video tier); **libmpv as Windows Tier 2**;
  macOS and Linux ship Tier 1 + "open externally" with no Tier 2 in v1. This
  keeps the fewest tiers that actually cover the matrix: Media3 strictly
  dominates Android WebView (same codec reach on the emulator plus track
  enumeration/selection and embedded subtitle conversion), and libmpv is the
  only measured backend that lists every audio and subtitle track on Windows.
- **Option C — Tier 2 everywhere.** Tier 1 on Android as well as Media3, and
  libmpv on macOS and Linux. Rejected: adds a second Android player with no
  extra codec coverage, and research notes say libmpv embedding on Linux is
  "experimental, window embedding not working" while macOS is untested. More
  tiers, none verified on those two platforms.

### Android player: Media3 vs FFmpeg extension vs WebView

- **Media3 1.11.2 (chosen).** Reached READY and played all 32 clips; exposes
  video/audio/text track groups with MIME, codecs, language, label, and
  supported/selected flags; selects audio via `TrackSelectionOverride`; selects
  embedded text (MP4 `mov_text`, MKV SubRip and ASS are converted to
  `application/x-media3-cues`); plays external WebVTT through
  `SubtitleConfiguration`. AC-3 is the one audio gap on the emulator because
  Media3 relies on platform decoders and the emulator has none.
- **Media3 with the FFmpeg extension built from source.** Would add AC-3
  decoding in-app, but no prebuilt artifact is published; it requires building
  FFmpeg through the NDK and accepting the resulting LGPL/GPL obligations.
  Rejected for v1: higher build and licensing cost than "open externally" for
  the AC-3 rows; revisit only if real-device data shows a large AC-3 population
  without device decoders.
- **Android WebView Tier 1.** Rejected as a shipped player: no `audioTracks`,
  no embedded `textTracks`, and 8 AC-3 rows played video with zero decoded
  audio. It has no advantage over Media3 on this matrix.

### Windows Tier 2 embedding mechanism

- **libmpv (chosen player).** The C-API probe proves mpv decodes and plays all
  32 clips, loads the external VTT, and enumerates every audio and subtitle
  track with codec, language, and title.
- **Embedding mechanism is a T5.4 task.** `tauri-plugin-libmpv` 0.3.2 (latest
  on crates.io, published 2025-11-24) is the first candidate: it packages the
  dynamic libraries and handles transparent-window embedding on Windows, while
  its Linux embedding is reported broken and macOS untested. The raw C API used
  by the probe is the fallback. The probe used null video/audio outputs, so
  on-screen embedding is **not yet verified**; T5.4 starts with an embedding
  check before building the rest of the backend.

### macOS and Linux Tier 2

Rejected for v1: no host was available to measure libmpv embedding, and the
plugin research notes unresolved window embedding on Linux and untested macOS
support. v1 ships Tier 1 + "open externally" there; a future ADR can add a
Tier 2 after human verification.

## Decision

### Tiers shipped in v1

| Platform              | Tier 1 (`<video>` over loopback)         | Tier 2 (native player)                                                                    | Fallback        |
| --------------------- | ---------------------------------------- | ----------------------------------------------------------------------------------------- | --------------- |
| Windows (WebView2)    | Yes — default player                     | **libmpv** for multi-audio, embedded subtitles, and any clip Tier 1 cannot decode         | Open externally |
| Android (Tauri shell) | No — not shipped as a video player       | **Media3 ExoPlayer 1.11.2** via Kotlin Tauri plugin (`player-android`, T5.4); only player | Open externally |
| macOS (WKWebView)     | Yes — default player (matrix unverified) | No Tier 2 in v1                                                                           | Open externally |
| Linux (WebKitGTK)     | Yes — default player (matrix unverified) | No Tier 2 in v1                                                                           | Open externally |
| iOS                   | Out of v1 (H3)                           | Out of v1                                                                                 | —               |

Rules that apply on every platform:

1. **"Open externally" is always available** in the player UI, regardless of
   the selected tier. It hands the loopback URL (while the playback session is
   active) or the file path (when the download is complete) to the system or
   default player.
2. **The backend reports tracks.** The UI lists the audio and subtitle tracks
   returned by `<video>` + WebVTT `<track>` (Tier 1), libmpv, or Media3; Swarm
   never parses containers to guess codec or track support.
3. **No capability decisions from `canPlayType`.** Measured results show it is
   unreliable in both directions: WebView2 returned `probably` for
   `av01`/`ac-3`, while Android WebView returned `""` for `video/x-matroska`
   yet played every MKV row, and Playwright WebKit returned `probably` for
   formats it then failed to decode. Playback attempts and error events are the
   capability signal.

### Windows

- **Tier 1 is the default.** `<video>` points at the loopback Range URL for the
  selected file; external subtitles (sidecar SRT/ASS converted to WebVTT by
  T5.2) are attached as `<track>`. On the test host Tier 1 played all 32 clips
  with decoded video and audio, including AC-3 and all four embedded-subtitle
  clips; embedded text tracks are not exposed by the WebView API, so Tier 1
  does not show embedded subtitles.
- **Tier 2 (libmpv) is selected** whenever the stream has more than one audio
  track, has embedded text tracks, or Tier 1 fires an error / reports the codec
  unsupported (for example a machine without the HEVC/VP9/AV1 Store extensions
  or without an AC-3 decoder). libmpv lists all audio and subtitle tracks and
  decodes every matrix clip. If libmpv cannot be embedded (T5.4 check fails) or
  is unavailable, those cells fall back to **open externally**; libmpv is not
  shipped in a half-working state.
- **Fallback per cell:** every cell where neither Tier 1 nor Tier 2 succeeds is
  "open externally". On the measured host no cell needs it for decode; cells
  that need Tier 2 (multi-audio, embedded subtitles) use external fallback if
  Tier 2 is absent.

### Android

- **Media3 is the only in-app player** (T5.4 Kotlin plugin `player-android`).
  It is fed the loopback Range URL as a `MediaItem`; external subtitles use
  `MediaItem.SubtitleConfiguration` with `MimeTypes.TEXT_VTT`; embedded text and
  audio selections use `TrackSelectionOverride` on
  `TrackSelectionParameters`.
- **AC-3 without a device decoder:** Media3 reports the audio track
  `isTrackSupported = false`; the player keeps playing the video, shows the
  audio track as unsupported, and offers **open externally** (an external
  player with AC-3 support). On a device whose `MediaCodec` exposes an AC-3
  decoder the same cell plays in-app through Media3; this ADR does not claim
  that, because the emulator has none.
- **WebM embedded WebVTT:** Media3 1.11.2 did not expose the embedded WebVTT
  track as a text group (`no text track group in current tracks`); subtitles
  for that cell go **open externally** (or stay off). MP4 `mov_text`, MKV
  SubRip, and MKV ASS are exposed and selectable.
- **Fallback per cell:** the 8 AC-3 rows (audio via open externally, video still
  plays), MP4 multi-audio switching to the AC-3 track on the emulator
  (open externally), and WebM embedded WebVTT subtitles (open externally). Any
  Media3 error is the same fallback.

### macOS and Linux

- **Tier 1 only in v1:** `<video>` over the loopback Range URL plus WebVTT
  `<track>` and **open externally** as the fallback for every cell. No Tier 2.
- The matrix cells are `Needs human verification` until the harness is run in a
  real WKWebView host (macOS) and a WebKitGTK host (Linux). Until then every
  cell on those platforms is treated as "try Tier 1; on error, open
  externally". The Playwright WebKit column is supplementary and does not
  change this.

### iOS

Out of v1 per H3. Foreground-only feasibility remains as recorded in ADR-0003;
no playback work.

### Matrix

Notation for the tables:

- `T1` — Tier 1 `<video>` played video and the harness observed decoded video
  and audio (non-black pixel sample 144/144, `requestVideoFrameCallback` frames
  ≥ 5, `webkitVideoDecodedByteCount` and `webkitAudioDecodedByteCount` > 0).
- `WV` — Android WebView (measured, **not shipped**) with the same criteria as
  `T1`; `WV v` means video played but `webkitAudioDecodedByteCount` was 0.
- `T2` — Windows libmpv: loaded, `time-pos` reached 0.5 s or EOF with no error
  (null video/audio output, software decoding), tracks enumerated. Android
  Media3: reached `STATE_READY` and played past 500 ms with video and audio
  tracks selected and reported supported.
- `T2 v` — Media3 played the video and advanced ≥ 500 ms, but marked the audio
  track unsupported (`isTrackSupported = false`) and decoded no audio.
- `→ext` — the fallback for that cell is **open externally**.
- `HV` — needs human verification (no macOS/Linux host in this session);
  fallback until verified is open externally.
- `✓` (Playwright column) — video frames reached the canvas (pixel sample
  144/144); WebKit does not expose decoded-byte counters or
  `requestVideoFrameCallback`, so audio decode is not measurable. `timeout` —
  no metadata within 6 s. `err3` — `MediaError` code 3, "Media failed to
  decode".

#### Table A — codec grid (26 rows; `(+ext VTT)` marks the three rows that also carry external `en.vtt`)

| Clip                       | Windows WebView2 | Windows libmpv | macOS WKWebView | Linux WebKitGTK | Android WebView (measured, not shipped) | Android Media3 | Playwright WebKit (supplementary) |
| -------------------------- | ---------------- | -------------- | --------------- | --------------- | --------------------------------------- | -------------- | --------------------------------- |
| `mp4-h264-aac` (+ext VTT)  | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | ✓                                 |
| `mp4-h264-ac3`             | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | ✓                                 |
| `mp4-h264-opus`            | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | ✓                                 |
| `mp4-hevc-aac`             | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | ✓                                 |
| `mp4-hevc-ac3`             | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | ✓                                 |
| `mp4-hevc-opus`            | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | ✓                                 |
| `mp4-vp9-aac`              | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | ✓                                 |
| `mp4-vp9-ac3`              | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | ✓                                 |
| `mp4-vp9-opus`             | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | ✓                                 |
| `mp4-av1-aac`              | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | err3                              |
| `mp4-av1-ac3`              | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | err3                              |
| `mp4-av1-opus`             | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | err3                              |
| `mkv-h264-aac` (+ext VTT)  | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | timeout                           |
| `mkv-h264-ac3`             | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | timeout                           |
| `mkv-h264-opus`            | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | timeout                           |
| `mkv-hevc-aac`             | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | timeout                           |
| `mkv-hevc-ac3`             | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | timeout                           |
| `mkv-hevc-opus`            | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | timeout                           |
| `mkv-vp9-aac`              | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | timeout                           |
| `mkv-vp9-ac3`              | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | timeout                           |
| `mkv-vp9-opus`             | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | timeout                           |
| `mkv-av1-aac`              | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | err3                              |
| `mkv-av1-ac3`              | T1               | T2             | HV →ext         | HV →ext         | WV v →ext                               | T2 v →ext      | err3                              |
| `mkv-av1-opus`             | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | err3                              |
| `webm-vp9-opus` (+ext VTT) | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | timeout                           |
| `webm-av1-opus`            | T1               | T2             | HV →ext         | HV →ext         | WV                                      | T2             | err3                              |

Windows caveat for every `T1` cell: the decode carries only on a machine with
the relevant OS codec packages (this host has HEVC, VP9, AV1, and Web Media
Extensions installed). A machine without them falls back to Tier 2 (libmpv) or
**open externally**.

#### Table B — multi-audio, embedded subtitles, external subtitles (6 special rows + external VTT)

| Clip                                                                 | Windows WebView2                                              | Windows libmpv                                                    | Android WebView (measured)              | Android Media3                                                                        | macOS / Linux |
| -------------------------------------------------------------------- | ------------------------------------------------------------- | ----------------------------------------------------------------- | --------------------------------------- | ------------------------------------------------------------------------------------- | ------------- |
| `mp4-h264-multiaudio` (AAC eng + AC-3 spa)                           | T1 (AAC); `audioTracks` unsupported, switch →ext              | T2; lists AAC eng (selected) and AC-3 spa; switching left to T5.4 | WV (AAC); no `audioTracks`, switch →ext | T2 (AAC); second track `!ac3` unsupported on emulator, switch →ext                    | HV →ext       |
| `mkv-h264-multiaudio` (AAC eng + AC-3 spa + Opus jpn)                | T1 (AAC); no switch →ext                                      | T2; lists all three audio tracks                                  | WV (AAC); no switch →ext                | T2; all three listed; switch to Opus jpn verified (position 595 → 1240 ms)            | HV →ext       |
| `mp4-h264-aac-embedded` (`mov_text`)                                 | T1; `textTracks` empty →ext                                   | T2; `mov_text` sub listed and selected                            | WV; `textTracks` empty →ext             | T2; `application/x-quicktime-tx3g` → cues, selectable via override ✓                  | HV →ext       |
| `mkv-h264-aac-embedded` (SubRip)                                     | T1; `textTracks` empty →ext                                   | T2; `subrip` sub listed                                           | WV; `textTracks` empty →ext             | T2; `application/x-subrip` → cues, selectable via override ✓                          | HV →ext       |
| `mkv-h264-aac-embedded-ass` (ASS)                                    | T1; `textTracks` empty →ext                                   | T2; `ass` sub listed                                              | WV; `textTracks` empty →ext             | T2; `text/x-ssa` → cues, selectable via override ✓                                    | HV →ext       |
| `webm-vp9-opus-embedded` (WebVTT)                                    | T1; `textTracks` empty →ext                                   | T2; `webvtt-webm` sub listed                                      | WV; `textTracks` empty →ext             | T2; no text track group in current tracks → text →ext                                 | HV →ext       |
| External `en.vtt` on `mp4-h264-aac`, `mkv-h264-aac`, `webm-vp9-opus` | `<track>` readyState 2, mode `showing`, cues=2 on all three ✓ | `sub-add … select`: external `webvtt` track listed and selected ✓ | cues=2, mode `showing` on all three ✓   | `SubtitleConfiguration` `TEXT_VTT` → `x-media3-cues` group, selectable via override ✓ | HV →ext       |

Playwright WebKit (supplementary) on the special rows: `mp4-h264-multiaudio`
and `mp4-h264-aac-embedded` played, `mkv-h264-multiaudio` and the three
MKV/WebM embedded rows timed out, and external VTT cues=2 worked on the one
row it reached (`mp4-h264-aac`). `audioTracks.length` was 0 and embedded
`textTracks` was empty there, so its `audioTracks` object being present did not
translate into usable track selection.

#### Fallback summary per cell

| Platform | Cells that play natively in v1                                                                                                  | Cells whose fallback is "open externally"                                                                                                                                                                                         |
| -------- | ------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows  | 32/32 via Tier 1 on this host; libmpv also 32/32                                                                                | Any cell where Tier 1 errors (missing OS codec package); multi-audio and embedded-subtitle cells if Tier 2 is absent; every cell if both tiers fail                                                                               |
| macOS    | None verified yet                                                                                                               | All 32 cells until WKWebView human verification passes; any failing cell after verification                                                                                                                                       |
| Linux    | None verified yet                                                                                                               | All 32 cells until WebKitGTK human verification passes; any failing cell after verification                                                                                                                                       |
| Android  | 24 of 32 rows play video + audio in Media3 (18 non-AC-3 codec rows, 2 multi-audio, 4 embedded); MKV multi-audio switching works | 8 AC-3 rows: video plays, audio → open externally when the device has no AC-3 decoder (the emulator has none); MP4 multi-audio switch to AC-3 → open externally on the emulator; WebM embedded WebVTT subtitles → open externally |

## Amendments

- **2026-12-30 — Windows libmpv backend implemented (ADR-0020).** Windows
  libmpv Tier 2 is now shipped in `plugins/player-windows`, runtime-loaded from
  an optional `libmpv-2.dll`. Backend selection changed from per-file
  capability matching to one startup decision: when the DLL loads,
  `windows_libmpv` handles every Windows playback session (the UI reports the
  backend's own tracks, so multi-audio and embedded/sidecar subtitles are
  always available); when the DLL is absent or incompatible, Tier 1 remains
  the fallback. "Open externally" stays available in every case. Android
  Media3 is recorded in ADR-0019. Real Windows desktop verification results
  are in ADR-0020 and `docs/reviews/phase-5/README.md`.

## Consequences

- **Positive:** Windows gets a zero-extra-dependency default player that
  handles every measured clip on a fully equipped host, with libmpv as the
  track-aware Tier 2; Android gets one player that exposes tracks, switches
  supported audio, and renders embedded MP4/MKV subtitles; no container prober
  is needed; "open externally" covers every unsupported or unverified cell.
- **Negative / costs:**
  - Windows ships a second native dependency (the mpv dev archive's
    `libmpv-2.dll` is 123,267,584 bytes; the shipped size needs measuring in
    T5.4) and its GPL/LGPL notice obligations must be reviewed before
    distribution.
  - libmpv's on-screen embedding on Windows is unverified; the probe used null
    outputs. T5.4 must pass the embedding check before Tier 2 ships, and
    otherwise falls back to open externally.
  - WebView2 codec coverage varies by machine; HEVC/VP9/AV1/AC-3 tests passed
    because Store codec packages were installed.
  - Android in-app AC-3 needs a platform decoder; the emulator had none.
    Media3 1.11.2 does not expose WebM embedded WebVTT.
  - macOS and Linux Tier 1 are unverified in this session; the Playwright WebKit
    column is not a substitute.
  - The matrix uses 2 s synthetic clips at 160×90; long-GOP seeking, 4K, HDR,
    and subtitle styling (ASS positioning/fonts) are not covered here.
- **Follow-ups:**
  - **T5.1:** production `swarm-stream` server (random loopback port,
    unguessable token, `Host`/`Origin`/`Sec-Fetch-*` validation, one file per
    session, Range/206/416, session teardown) built from the spike's lessons.
  - **T5.2:** sidecar `.srt`/`.vtt`/`.ass` detection, encoding detection, and
    SRT/ASS→WebVTT conversion for Tier 1.
  - **T5.3:** Tier 1 `<video>` controls, buffering tied to piece availability,
    and the always-available "Open externally" action.
  - **T5.4:** `PlayerBackend` trait; Android `player-android` Media3 plugin from
    the `Media3Activity` probe; Windows libmpv embedding check (first candidate
    `tauri-plugin-libmpv` 0.3.2, fallback direct C API) and backend; measure
    packaged size and confirm licence notices.
  - **Human verification:** run the harness in real WKWebView (macOS) and
    WebKitGTK (Linux) hosts, and on a physical low-end Android device with both
    activities; update Tables A and B and the status board.
  - **Re-run the harness** when WebView2/WebKit/Media3 majors change; the
    matrix generator and runners are committed under `spikes/playback/`.

## Evidence and sources

### Commands run

- Matrix: `python spikes\playback\tools\make_matrix.py` → 32 clips, 1,497,220
  bytes; `ffprobe` confirmed MP4 language tags (`eng`/`spa`/`jpn`), MKV titles,
  and embedded streams (`mov_text`, `subrip`, `ass`, `webvtt`) in the expected
  containers.
- Server: `cargo fmt`, `cargo clippy --all-targets -j 2 -- -D warnings`, and
  `cargo test -j 2` in `spikes/playback/server` (4 tests pass). Manual probes:
  `Range: bytes=0-99` → `206` with `Content-Range: bytes 0-99/35216`; an
  unsatisfiable range → `416`; wrong token → `404`; harness and `subs/en.vtt`
  → `200`.
- WebView2: `dotnet build spikes\playback\webview2\WebView2Probe.csproj -c
Release`; ran `WebView2Probe.exe <harness-url> <user-data-dir> 240` →
  `PROBE_EXIT=0`, result JSON 23,084 bytes.
- Android: `gradlew.bat --no-daemon assembleDebug` (BUILD SUCCESSFUL);
  `adb reverse tcp:47821 tcp:47821`; `adb install -r` the debug APK; launched
  `dev.swarm.playbackspike/.WebViewActivity` with
  `url=http://127.0.0.1:47821/t04spike/harness.html?label=android-webview`
  (result 22,996 bytes), then `.Media3Activity` with
  `base=http://127.0.0.1:47821/t04spike`, `label=android-media3` (result 33,831
  bytes).
- libmpv: `cargo build -j 2 --release` in `spikes/playback/libmpv`; ran
  `python spikes\playback\tools\run_libmpv.py <out> <libmpv-probe.exe>
http://127.0.0.1:47821/t04spike libmpv-windows` (32/32 `played=true`).
- Playwright WebKit: `pip install --target <dir> playwright==1.66.1`;
  `python -m playwright install webkit`; ran
  `run_webkit.py "http://127.0.0.1:47821/t04spike/harness.html?label=webkit-pw"`.
- Gates: `pnpm format:check`, `pnpm lint`, and `just check` from the repository
  root.

### Measured results

- **WebView2 (32/32 played, 0 errors):** every clip had pixel sample 144/144
  non-black, ≥ 5 `requestVideoFrameCallback` frames, and non-zero decoded video
  bytes (min 10,459). Audio decode was non-zero on all 24 non-AC-3 rows (min
  5,335 bytes) and all 8 AC-3 rows (21,504 bytes each). External VTT: cues=2,
  mode `showing` on all 3 rows. Embedded rows: `textTracks` length 0 on all 4.
  Multi-audio: `audioTracks` unsupported on both rows, no switch. `canPlayType`
  returned `probably` for `hvc1.1.6.L30.B0`, `vp09.00.10.08`, `av01.0.05M.08`,
  `ac-3`, and `opus`, `maybe` for `video/x-matroska` and `video/webm`.
- **Android WebView 134 (32/32 video played, 0 errors):** pixel 144/144 on all
  32; video decode bytes > 0 (min 9,795); 24 rows decoded audio (min 6,162
  bytes); the 8 AC-3 rows (4 MP4 + 4 MKV codec rows) had audio decode bytes 0.
  External VTT cues=2 `showing` on all 3 rows; embedded `textTracks` empty on
  all 4; `audioTracks` unsupported on both multi-audio rows. `canPlayType` was
  `""` for `video/mp4; codecs="ac-3"` and `video/x-matroska` even though every
  MKV row played.
- **Android Media3 1.11.2 (32/32 ready and played):** positions at check time
  509–624 ms; no player errors. AC-3 rows: audio group present with
  `sampleMimeType=audio/ac3`, `isTrackSupported=false`, not selected; video
  played. MKV multi-audio: groups listed AAC (selected), AC-3 (unsupported),
  Opus; switching via `TrackSelectionOverride` to group 3 track 0 (Opus, ja)
  succeeded and position advanced 595 → 1240 ms. MP4 multi-audio: second track
  AC-3 unsupported, so no supported unselected audio track to switch to.
  Embedded text: MP4 `x-quicktime-tx3g`, MKV `x-subrip`, MKV `text/x-ssa` each
  converted to an `x-media3-cues` group and selected via override; WebM
  embedded WebVTT produced no text group. External VTT: `text/vtt` external
  subtitle converted to `x-media3-cues`, selected via override. Track metadata
  included language and title from MKV tags (for example `日本語 Opus`,
  `Español AC-3`).
- **libmpv v0.42.0-269-gafd386480 (32/32 loaded and played):** `timePos` 0.5 s
  or later (or external subtitle delay to 1.2–1.3 s) with `error=null`. Track
  lists reported correct codecs (`h264`, `hevc`, `vp9`, `av1`, `aac`, `ac3`,
  `opus`, `mov_text`, `subrip`, `ass`, `webvtt`, `webvtt-webm`) and languages.
  `mp4-h264-multiaudio`: AAC eng selected, AC-3 spa present.
  `mkv-h264-multiaudio`: AAC eng selected, AC-3 spa and Opus jpn present.
  Embedded subs: MP4 `mov_text` selected; MKV `subrip`, MKV `ass`, and WebM
  `webvtt-webm` listed. External VTT: `sub-add … select` produced an external
  `webvtt` subtitle track with title `en.vtt`, selected.
- **Playwright WebKit 27.2 build (supplementary, 11/32 played):** played all 9
  MP4 H.264/HEVC/VP9 × AAC/AC-3/Opus rows, `mp4-h264-multiaudio`, and
  `mp4-h264-aac-embedded` (pixel 144/144). All 3 MP4 AV1 rows, all 3 MKV AV1
  rows, and `webm-av1-opus` failed with `MediaError` code 3 "Media failed to
  decode". All 12 MKV VP9/H.264/HEVC rows, `webm-vp9-opus`,
  `webm-vp9-opus-embedded`, `mkv-h264-multiaudio`, and the two MKV embedded
  rows timed out with no `loadedmetadata` within 6 s. External VTT cues=2 on
  `mp4-h264-aac`. Decoded-byte counters and `requestVideoFrameCallback` are
  absent in this engine, so audio decode could not be measured.

### Sources

- WebM container guidelines: <https://www.webmproject.org/docs/container/>
  (VP8/VP9 video, Vorbis/Opus audio, WebVTT in WebM; page revised 2026-05-07).
- WebM FAQ: <https://www.webmproject.org/about/faq/>.
- WebM multi-track statement (Frank Galligan, WebM Discussion, 2013-07-17):
  <https://groups.google.com/a/webmproject.org/g/webm-discuss/c/v6ojc0Uu7wo>.
- Media3 Maven artifact metadata and AARs for `1.11.2`:
  <https://dl.google.com/dl/android/maven2/androidx/media3/media3-exoplayer/1.11.2/media3-exoplayer-1.11.2.pom>
  (and `media3-common`); class signatures checked with `javap` against
  `androidx.media3.common` and `androidx.media3.exoplayer`.
- `tauri-plugin-libmpv` crate metadata: <https://crates.io/api/v1/crates/tauri-plugin-libmpv>
  (0.3.2, published 2025-11-24).
- mpv dev archive:
  <https://github.com/shinchiro/mpv-winbuild-cmake/releases/tag/20261210>
  (`mpv-dev-x86_64-20261210-git-afd386480c.7z`).
- Playwright Python package (1.66.1) and its WebKit build 2413.
- Repository files: `TASK.md` §3.5; `spikes/playback/README.md`;
  `spikes/playback/tools/make_matrix.py`; `spikes/playback/server/src/main.rs`;
  `spikes/playback/harness/harness.js`; `spikes/playback/webview2/Program.cs`;
  `spikes/playback/android/app/src/main/java/dev/swarm/playbackspike/Media3Activity.java`;
  `spikes/playback/libmpv/src/main.rs`.
