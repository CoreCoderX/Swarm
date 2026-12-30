# ADR-0017: Subtitle pipeline and sidecar WebVTT conversion

- **Status:** Accepted
- **Date:** 2026-12-30
- **Deciders:** Engineering agent (Phase 5 implementation)
- **Related tasks:** T5.2
- **Related ADRs:** ADR-0004, ADR-0016

## Context

Torrent metadata can carry sidecar subtitle files (`.srt`, `.vtt`, `.ass`) next
to video files. Subtitle bytes are hostile input (`AGENTS.md` §5.2): they may be
huge, malformed, binary, use unknown encodings, contain cue text that looks
like HTML, or carry ASS override tags. Tier 1 `<video>` accepts WebVTT text
tracks only, so SRT and ASS must be converted in Rust (§2.1: no parsing in
Svelte). Android Media3 consumes WebVTT via `SubtitleConfiguration`.

## Options considered

- **Convert in Rust with strict bounds (chosen).** Input, decoded text, cue
  count, and output are capped; cue text is escaped for WebVTT; ASS override
  blocks are stripped; timestamps are parsed by our code and normalized.
- **Convert in JavaScript or a WebView library.** Violates §2.1 and would make
  hostile input run in the renderer with no shared cap enforcement.
- **Pass SRT/ASS bytes to the WebView.** Browsers do not render them, and
  passing user files to a blob URL expands the renderer attack surface.

## Decision

`swarm_stream::subtitle` provides:

- Format detection by case-insensitive extension (`.srt`, `.vtt`, `.ass`).
- Sidecar discovery among known sibling torrent file paths: same parent
  directory and same file stem, optionally with a language suffix
  (`stem.<lang>.ext`), case-insensitive; at most 16 tracks for one media file.
- Decoding with BOM support (UTF-8, UTF-16LE/BE), strict UTF-8 fast path, then
  `chardetng` + `encoding_rs` replacement decoding. Binary NUL-heavy input is
  rejected.
- Caps: 4 MiB encoded input, 8 MiB output, 20 000 cues, 1 000 characters per
  cue payload, 8 MiB decoded text.
- SRT → WebVTT: parse optional numeric index, `hh:mm:ss,mmm --> hh:mm:ss,mmm`
  timestamps, drop invalid/negative/end-before-start cues, merge multi-line
  payload, escape `&`, `<`, `>`, and strip control characters.
- ASS → WebVTT: read `[Events]` `Dialogue:` lines (bounded field split), convert
  `h:mm:ss.cc` times, replace `\N`/`\n` with a line break, strip `{...}`
  override blocks and drawing commands, and escape payload text.
- VTT validation: require a `WEBVTT` header, normalize CRLF, reject NUL, cap
  sizes/cues, and serve as `text/vtt; charset=utf-8`.
- A `cargo-fuzz` target (`fuzz/fuzz_targets/subtitle_convert.rs`) plus proptest
  and fixed regression tests covering malformed, oversized, and hostile input.

Converted tracks are registered as token-protected subtitle sessions on the
same loopback server (`/subtitle/{token}`) and exposed in playback state.
Tier 1 loads them as `<track>` children of a `<video crossorigin="anonymous">`
element so WebView2 fetches both the media source and its text tracks in
anonymous CORS mode; the loopback routes serve them with an exact-origin
`Access-Control-Allow-Origin` echo for validated application origins (see
ADR-0016). libmpv and Android Media3 fetch the same URLs server-side without
an `Origin` header.

## Consequences

- **Positive:** deterministic, testable conversion; no HTML/script execution
  from subtitle content; strict memory bounds; one WebVTT format for Tier 1 and
  Media3.
- **Negative / costs:** advanced ASS styling/positioning is intentionally
  dropped; complex ASS features (karaoke timing, drawings) degrade to plain
  cue text. Unknown encodings may decode with replacement characters.
- **Follow-ups:** extend the fuzz corpus with real-world SRT/ASS samples under
  legal licenses; T9.1 reviews subtitle CSP and serving headers.

## Evidence and sources

- Pinned crates in `Cargo.lock`: `chardetng` 1.0.0, `encoding_rs` 0.8.44,
  `proptest` 1.12.0.
- `crates/swarm-stream/src/subtitle.rs`; `fuzz/fuzz_targets/subtitle_convert.rs`.
- `docs/reviews/phase-5/` records converter tests and fuzz harness status.
