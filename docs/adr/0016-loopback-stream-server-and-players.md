# ADR-0016: Loopback stream server, playback sessions, and player backend seam

- **Status:** Accepted
- **Date:** 2026-12-30
- **Deciders:** Engineering agent (Phase 5 implementation)
- **Related tasks:** T5.1, T5.3, T5.4, T5.5, T5.6
- **Related ADRs:** ADR-0004, ADR-0013, ADR-0017, ADR-0019, ADR-0020

## Context

Phase 5 streams in-progress torrent files into the UI WebView `<video>`
element and, where supported, into a native Tier 2 player. The threat model
(`AGENTS.md` §5.2) requires a loopback HTTP server that cannot be reached by
arbitrary local web pages, cannot leak data across sessions, and cannot be used
to exhaust memory. The server must support byte ranges and backpressure, and
must cancel pending piece reads when the client disconnects.

The vendored `librqbit` stream queue (see ADR-0013) only prioritises the 32 MiB
after the current cursor. Containers such as MP4 and MKV often keep their
index (`moov`/`cues`) at the end of the file, so opening such a file while
downloading can wait on the tail before playback can start. Piece queues also
shuffle the first piece across streams, delaying the play cursor.

Tier 1 playback is the WebView `<video>` element on Windows, macOS, and Linux.
Tier 2 playback per ADR-0004 is Android Media3; Windows libmpv is conditional on
embedding verification; it is now implemented in `plugins/player-windows` when
its runtime DLL is available (ADR-0020 supersedes ADR-0018). The Rust side
still needs one seam for
native players so `swarm-core` owns session state, resume logic, and playlist
order without depending on Kotlin/Tauri types.

## Options considered

### Stream server: in-process `axum` vs hand-written HTTP

- **`axum` 0.8.9 (chosen).** Already in the workspace lockfile through Tauri,
  handles HTTP/1.1 parsing, `HEAD`, chunked/streaming bodies, and connection
  lifecycle. Our handlers own all security checks before touching a session.
- **Hand-written `TcpListener` parser.** More control over header limits but
  duplicates mature HTTP parsing and risks request-smuggling edge cases.

### Engine prioritization: extend vendored `librqbit` vs wrapper reordering

- **Extend `vendor/librqbit` (chosen).** `StreamState` owns the queue consumed
  by `iter_next_pieces` and web-seed reservation; a wrapper cannot influence
  peer piece acquisition. We add `StreamOptions { read_ahead_bytes, tail_index }`,
  `api_stream_with_options`, and keep `api_stream` as the default wrapper.
  Queue order is current piece → tail window (when requested) → forward
  read-ahead, deduplicated. Interleaving still emits every stream's first
  (current) piece before round-robin continuation.
- **Wrapper seek-to-end pre-read.** Opens a second stream and pollutes peer
  priority; still cannot guarantee the tail arrives first.

### Playback ownership: core actor vs UI

- **Core owns playback session state (chosen).** The actor owns the stream
  server handle, active session, resume/watched persistence, natural-sort
  playlist, and optional `PlayerBackend`. UI renders snapshots and dispatches
  intents; Tier 1 reports playback telemetry back through typed IPC.
- **UI owns state.** Would put sorting, resume rules, and persistence in
  Svelte, violating AGENTS.md §2.1.

### Tier 2 seam

`swarm-stream::PlayerBackend` exposes domain-only types: `load`, `play`,
`pause`, `seek`, `select_audio`, `select_subtitle`, `stop`, `snapshot`, and
`drain_events`. The Android plugin adapts Media3 to this trait via Tauri mobile
plugin commands with no JavaScript command surface. `swarm-core` injects an
optional backend; when absent (desktop) playback uses Tier 1.

### External handoff

`swarm-stream::external` builds a validated `Command` per platform
(`explorer.exe` on Windows, `open` on macOS, `xdg-open` on Linux) with the
target as a separate argument, never through a shell. Targets must be an active
loopback stream URL or a fully downloaded media path under the torrent output
folder; control characters, leading dashes, and relative paths are rejected.

## Decision

- `crates/swarm-stream` owns the loopback server, subtitle pipeline, playback
  pure logic, `PlayerBackend` seam, and external launch construction.
- The HTTP server binds `127.0.0.1:0`, uses 64-hex CSPRNG path tokens, caps
  active sessions at 32, validates exact `Host`, accepts requests without an
  `Origin` header, accepts a single present `Origin` only when it equals the
  loopback origin or a known Tauri application origin, rejects hostile or
  duplicate `Origin` values with `403`, validates `Sec-Fetch-*` only when any
  such header is present, rejects methods other than `GET`/`HEAD` with `405`
  (so `OPTIONS` is never granted), and supports only single byte ranges
  (`200`/`206`/`416`, `HEAD`, `Accept-Ranges: bytes`,
  `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`).
- When `Sec-Fetch-*` metadata is present it must describe a media subresource
  fetch: `Sec-Fetch-Mode: no-cors` with `Sec-Fetch-Dest`
  `video`/`audio`/`track`/`empty`, or `Sec-Fetch-Mode: cors` with
  `Sec-Fetch-Dest` `video`/`audio`/`track` and a validated `Origin`. The
  `cors` path exists because HTML requires the CORS opt-in on the parent media
  element for cross-origin `<track>` children: a validated origin is echoed in
  `Access-Control-Allow-Origin` with `Vary: Origin` (no wildcard and no
  credentials header). Requests with an unvalidated origin, `fetch()`
  (`Sec-Fetch-Dest: empty` in CORS mode), script destinations, duplicate
  origins, or a non-`GET`/`HEAD` method receive no grant (`403`/`405`). The
  Tier 1 player renders `<video crossorigin="anonymous">` so WebView2 loads
  both the loopback media source and its `<track>` children; the `<track>`
  element itself has no `crossorigin` attribute in HTML. (Amended 2026-12-30
  after real-desktop verification found cross-origin `<track>` loads were
  blocked with `blockedReason: origin`.)
- Bodies stream from the session reader with backpressure (64 KiB
  `ReaderStream`) and are dropped on disconnect, dropping the engine stream.
- `swarm-engine::open_stream` detects index-at-end extensions
  (`.mp4`, `.m4v`, `.mov`, `.mkv`, `.webm`) and requests the tail window.
- `swarm-core` owns `PlaybackState`, lazy-starts the server, persists positions
  through the existing `Store` playback methods, marks watched at ≥ 90% of a
  known duration, collects sidecar subtitles from torrent metadata siblings,
  and exposes typed IPC commands plus a coalesced playback broadcast.
- UI Tier 1 uses a custom M3E control surface over `<video>`, reports
  status/position/tracks, and offers "Open externally" on unsupported errors.

## Consequences

- **Positive:** one security boundary in Rust, testable without a WebView;
  no third-party types cross seams; engine streaming works for end-index
  containers and slow swarms; Android Media3 plugs into the same session state.
- **Negative / costs:** vendored `librqbit` gains an options API that must be
  carried across upgrades (documented in ADR-0013/0015 follow-ups). Loopback
  playback depends on WebView codec support per ADR-0004; unsupported files
  fall back to external players.
- **Follow-ups:** T9.1 security review audits the server handler and CSP; CI
  runs a bounded 60 s `cargo-fuzz` smoke run for `subtitle_convert`
  (`fuzz/fuzz_targets/subtitle_convert.rs`), while dedicated fuzz targets for
  Range/header parsing remain planned.

## Evidence and sources

- `TASK.md` Phase 5; `docs/adr/0004-playback-capabilities.md`.
- `vendor/librqbit/src/torrent_state/streaming.rs`,
  `vendor/librqbit/src/torrent_state/live/mod.rs` (`iter_next_pieces` feed into
  peer piece selection and web-seed reservation),
  `vendor/librqbit/src/api.rs` (`api_stream`).
- `crates/swarm-engine/src/engine.rs` (`open_stream`), `src/stream.rs`.
- `crates/swarm-store/src/model.rs` (`PlaybackPosition` with `duration_ms` and
  `watched`).
- Loopback server and engine verification commands are recorded in
  `PROGRESS.md` and `docs/reviews/phase-5/`.
