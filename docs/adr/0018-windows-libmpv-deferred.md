# ADR-0018: Windows libmpv Tier 2 deferred; Tier 1 plus external fallback

- **Status:** Superseded by ADR-0020
- **Date:** 2026-12-30
- **Deciders:** Engineering agent (Phase 5 implementation)
- **Related tasks:** T5.4, T5.6
- **Related ADRs:** ADR-0004, ADR-0016, ADR-0020

> **Superseded:** the embedding spike, pinned DLL, and license review were
> completed in the same phase; Windows libmpv Tier 2 is now implemented in
> `plugins/player-windows` (see ADR-0020). This record is kept for history.

## Context

ADR-0004 makes Windows libmpv Tier 2 conditional: it is added only if embedded
playback passes the verification matrix locally; otherwise Windows uses Tier 1
WebView playback plus "Open externally". The implementation environment has no
`libmpv-2.dll`, no `mpv` installation, and no verified Windows embedding spike;
shipping an unverified native embedding or a half-wired DLL loader would fail
the ADR-0004 gate and could crash or hang the shell.

## Options considered

- **Ship Windows Tier 1 + external fallback now; defer libmpv (chosen).**
  Matches ADR-0004's "only if embedding passes" rule, keeps installers free of
  an unverified native dependency, and preserves a clean seam
  (`PlayerBackend`) for a later libmpv backend once an embedding spike passes.
- **Implement libmpv embedding without local verification.** Would violate
  AGENTS.md §0.3 (no false claims) and ADR-0004. Risk of shipping a
  non-functional or unsafe native integration.
- **Use libmpv only when an external `mpv` binary is present.** The binary
  would be launched as an external player anyway; this is covered by the
  external handoff path instead of a second in-app backend.

## Decision

Windows ships Tier 1 (`<video>` over the loopback server) and the validated
external-player handoff (`explorer.exe <target>` with direct arguments). No
libmpv backend is compiled, loaded, or shipped in Phase 5. `PlayerBackend`
remains implemented by the Android Media3 plugin; Windows can add a libmpv
implementation later without changing core playback state or IPC.

## Consequences

- **Positive:** no unverified native code or DLL discovery path; consistent
  Tier 1 behavior and external fallback; Windows tests cover Tier 1 server,
  controls, and external command construction.
- **Negative / costs:** codecs unsupported by the Windows WebView (per the
  ADR-0004 matrix gaps) rely on "Open externally" rather than in-app libmpv.
  Multi-audio and embedded subtitle switching on Windows are limited to what
  `<video>` exposes; sidecar WebVTT tracks still switch.
- **Follow-ups:** a future Windows libmpv task must include an embedding spike,
  DLL bundling/licensing plan, crash isolation, and the ADR-0004 matrix run
  before enabling the backend. Recorded as **Needs human verification** in the
  Phase 5 review evidence because no Windows machine with libmpv was available.

## Evidence and sources

- `docs/adr/0004-playback-capabilities.md` (Windows Tier 2 conditional rule).
- Phase 5 environment check: `Get-Command mpv` not found and no
  `libmpv-2.dll` present in the workspace or toolchain directories; recorded in
  `PROGRESS.md` and `docs/reviews/phase-5/README.md`.
