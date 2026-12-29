# ADR-0013: Close Phase 3 engine gaps in the adapter and core, without patching librqbit

- **Status:** Accepted (implemented; flagged for human approval at the Phase 3
  gate per `AGENT.md` §0.4 because it records backend workarounds and remaining
  engine limitations)
- **Date:** 2026-12-29
- **Deciders:** Engineering agent; project owner approval pending
- **Related tasks:** T3.1, T3.2, T3.3, T3.4, T3.5, T3.6
- **Related ADRs:** ADR-0002 (librqbit 9.1.0 engine and gap matrix), ADR-0007
  (IPC contract), ADR-0009 (core actor), ADR-0012 (resume-during-init workaround)

## Context

Phase 3 exposes torrent management up to the parity scope in `TASK.md` §5 and
§6. The pinned engine remains **librqbit 9.1.0** (`=9.1.0`, features
`rust-tls` + `http-api-client`, never `http-api`) as required by ADR-0002.
Several features needed by T3.2–T3.6 are absent or constrained in that
release (all verified in the vendored crate sources and the ADR-0002 harness):

- **Tracker editing:** the public API has no tracker setter or status query.
  `AddTorrentOptions::trackers` is merged with trackers embedded in the
  torrent, so passing a new list cannot remove an old tracker.
- **Per-torrent limits at runtime:** `AddTorrentOptions::ratelimits` is
  accepted only at add time; no runtime setter exists.
- **Piece maps:** `api_dump_haves` returns a have-bitfield, not per-peer piece
  availability (upstream issue #643).
- **Create torrent:** `create_torrent` hardcodes `private: false`, offers no
  comment field, and defaults to a fixed 2 MiB piece length unless the caller
  supplies one (upstream PR #750).
- **Upload accounting:** librqbit reports `uploaded_bytes` only while a
  torrent's live state exists; pausing or re-adding discards the live counter.
  Ratio goals need a stable per-session counter across those transitions.
- **Proxy and interface binding:** librqbit proxies peer connections and
  HTTP(S) requests, but DHT UDP and UDP tracker announces are not proxied;
  `bind_device_name` is supported on Linux/macOS and returns an error on
  Windows; there is no interface-drop kill switch.
- **Peers and trackers:** peer snapshots expose counters/state/connection kind
  but not per-peer flags, progress percentages, or rates; tracker announce
  status/errors are not exposed.
- **Watch folder:** librqbit's `watch` feature is behind a non-default `notify`
  dependency and adds tracks with default options, not the app's configured
  output folder or queue behaviour.
- **Per-file priorities:** only select/deselect is available (upstream
  PRs #744/#762); ADR-0002 already scoped v0.1 to skip/select only.

## Options considered

### Option A — keep librqbit 9.1.0 and close gaps in the adapter/core (chosen)

Use engine forget/re-add primitives, a minimal bencode rewrite of tracker
fields, core-side accounting/history/watch polling, and explicit validation
for unsupported configurations. No new dependency, no vendored patch, no
engine swap, and no API surface that pretends an unsupported feature works.
Cost: tracker edits and runtime per-torrent limit changes briefly re-add the
torrent; some P1/P2 features remain unsupported and are documented as such.

### Option B — vendor a librqbit patch, wait for upstream, or replace the engine

Upstream PRs for priorities (#744/#762), tracker status, piece availability
(#574/#643), MSE (#633), v2/web seeds (#748/#739), create-torrent options
(#750), and the Windows interface binding are open or not released. Carrying
a patch would create a rebase obligation; switching engines is ladder step 4
and requires human approval (ADR-0002). Rejected for Phase 3.

### Option C — emulate or hide unsupported controls

For example, expose a private-torrent checkbox that does nothing, report piece
availability without data, or show a proxy "kill switch" that never triggers.
Rejected: silent no-ops violate `AGENT.md` §0.2 and §5.2.

## Decision

Adopt Option A. Phase 3 keeps librqbit 9.1.0 unchanged and implements the
following rules.

### 1. Tracker edits use a tracker-preserving re-add

`TorrentEngine::set_trackers` validates every tracker with the existing
`validate_trackers` rules before touching the torrent. It then rewrites the
torrent's top-level `announce` and `announce-list` entries using
`crates/swarm-engine/src/tracker_edit.rs`: the replacement `announce` is the
first tracker and `announce-list` is one tier containing every tracker. Every
other top-level dictionary entry, **including the raw `info` dictionary**, is
copied byte-for-byte, so the v1 info hash and piece geometry are unchanged.

The adapter then uses the existing forget/re-add primitive:

1. `snapshot_for_readd` waits for initialization, records paused state, the
   `only_files` selection, the output folder, and the current trackers, and
   banks upload bytes.
2. `delete_for_readd` removes the torrent from the session while keeping files.
3. `add_after_readd` re-adds the rewritten torrent bytes with `overwrite:
true`, the saved output folder and file selection, the saved paused state,
   and the current rate limits. An active torrent is re-added active.
4. If the re-add fails, the adapter best-effort restores the previous
   torrent bytes, trackers, and limits and logs the token `readd_restored`.

Files are re-verified on re-add; progress on disk is preserved. The UI and IPC
layer treat tracker updates as asynchronous and refresh details afterward.
Tracker announce status/errors remain unavailable; the UI lists the configured
trackers only.

### 2. Per-torrent rate limits use the same re-add path

`TorrentEngine::set_torrent_rate_limits` validates limits, returns early when
unchanged, and otherwise re-adds the torrent with the new limits while
preserving bytes, trackers, file selection, output folder, and paused state.
Clearing limits restores unlimited transfer. Session-wide limits continue to
use librqbit's runtime rate-limit setter and the alternate-speed schedule in
`swarm-core`.

### 3. Upload accounting is banked across live-session boundaries

`TorrentRecord` keeps `uploaded_base` (bytes banked from finished live
sessions) plus `session_harvested` (live bytes already banked). Before pause,
force recheck, re-add, and force recheck teardown, `harvest_uploaded` folds
only the unharvested live delta into `uploaded_base`; while live, stats report
`uploaded_base + (raw - session_harvested)`, and in every other state they
report `uploaded_base`. Resume resets `session_harvested` so the backend's new
live counter starts at zero. The counter is **session-scoped**: it survives
pause/resume, recheck, tracker edits, and limit edits while the process runs,
and resets when the application restarts. Seeding goals and ratios in
`swarm-core` use this counter.

### 4. Proxy and interface binding fail closed within librqbit's limits

- Proxy URLs accept only `socks5://` or `socks5h://` with an explicit host and
  port, no credentials (librqbit would embed them in connection options),
  no path/query/fragment, at most 2,048 bytes, and no whitespace or control
  characters. Credentials are rejected rather than stored or logged.
- Whenever a proxy is configured, the adapter omits DHT from the session
  options even if the persisted `enable_dht` flag is true. The UI explains that
  DHT is disabled automatically while a proxy is configured.
- Proxied traffic is what librqbit 9.1.0 supports: peer connections, HTTP(S)
  trackers, and HTTP(S) requests made by the engine. **UDP trackers are not
  proxied** (no SOCKS UDP ASSOCIATE in 9.1.0); users who need to avoid that
  leak can disable trackers. Local service discovery is local-network traffic
  and is not proxied.
- Network, proxy, interface, and advanced settings are persisted by the core
  and applied through `engine_config_from_settings` at the **next application
  start**; the settings UI shows "Restart required to take effect."
- Interface names are non-empty, at most 64 bytes, without leading/trailing
  whitespace or control characters. Windows rejects any interface binding with
  the stable `bind_device_name` / `platform_unsupported` rule, which the UI
  localizes inline ("Interface binding is only supported on Linux and macOS.").
  Linux/macOS values are passed to librqbit's `bind_device_name`. There is no
  interface-drop auto-pause (kill switch) in Phase 3; interface binding is not
  a guaranteed VPN kill switch.

### 5. Torrent creation uses librqbit's creator with explicit validated options

`create_torrent` runs librqbit's creator on `BlockingSpawner::new(2)` with a
600 s timeout. The source and output paths must be absolute; the output parent
must exist; optional name must be a single safe path component up to 1,024
characters; trackers pass the normal validation (at most 32); an explicit
piece length must be a power of two between 16 KiB and 16 MiB. The created
bytes are parsed and validated through the same safe-torrent pipeline as any
other torrent, written to the requested `.torrent` path, and returned with
info hash, magnet link, name, size, and file count.

The **private flag is not supported**: librqbit 9.1.0 hardcodes
`private: false`; rewriting the info dictionary post-hoc would alter the info
hash and is not done. The UI does not offer the control. Upstream PR #750 is
the follow-up.

### 6. Watch folder is polled by the core

Instead of enabling librqbit's `notify` watch feature, `swarm-core` scans the
configured watch folder while sampling, at most once every 2,000 ms (supervisor
cadence 250 ms). It accepts only regular top-level `.torrent` files between 1
byte and 16 MiB, adds at most 16 per scan in path order, ignores temporary
extensions, and keys seen files by `path|length|mtime` so a file is added once
until it changes or is removed and recreated. Added torrents use the configured
watch output folder (or the default download root) with all files selected and
normal queue/force-start behaviour. The source `.torrent` remains in the watch
folder. Per-file read/add failures are logged with tokens and do not fail the
sample; duplicate info hashes are ignored. Watch folder UI is presented as a
desktop setting, and the core implementation itself is platform-neutral.

### 7. Piece maps, peers, history, labels, and speed data

- **Piece map:** uses librqbit's have-bitfield via `api_dump_haves`
  (`piece_length`, `total_pieces`, one byte per piece, `have_count`). No
  per-peer availability is shown.
- **Peers:** shows address, client name, TCP/uTP/SOCKS connection kind, state,
  downloaded/uploaded bytes, and error count from `PeerStats`. No per-peer
  flags, progress percentage, or independent rate fields are fabricated.
- **Speed history:** the core records per-torrent and global samples at most
  once per second, retaining 120 samples per series (oldest evicted); graphs
  plot speed in bytes per second with text summaries and accessible labels.
- **Labels:** use the existing store schema and canonical label rules
  (trimmed, bounded, case-insensitive deduplication, sorted); labels are
  assigned per torrent, filter the list, and can be deleted globally from
  Settings while keeping torrents.
- **Queue, limits, seeding goals, scheduler:** all rules stay in `swarm-core`;
  per-torrent seed-goal and rate-limit overrides are persisted as versioned
  JSON maps (`settings.torrent_seed_goals.v1`, `settings.torrent_limits.v1`)
  and invalid entries are ignored on startup rather than blocking it.

### 8. Settings and validation

All settings sections are typed Rust structs validated before persistence and
application. Persisted keys are `settings.queue.v1`, `settings.speed.v1`,
`settings.seeding.v1`, `settings.completion.v1`, `settings.network.v1`,
`settings.paths.v1`, `settings.advanced.v1`, `settings.ui.v1`,
`settings.watch.v1`, plus the two per-torrent override maps above. Invalid
stored sections fall back to defaults without failing startup.

Engine-level rules (proxy/interface, piece length, trackers, paths) are owned
by the only crate allowed to apply them, and the core maps them to
`CoreError::InvalidInput { field, rule }`. The UI receives the canonical
`AppError` envelope (`details.field`, `details.rule`) and resolves localized
inline text from the catalog; Rust never sends prose. Settings that change
engine construction (network/proxy/interface/advanced/download root) are
documented as next-start settings; queue, speed, seeding, completion, UI, and
watch settings take effect in the running core.

## Consequences

- **Positive:** no engine fork or extra dependency; tracker edits keep the
  info hash byte-identical; active/paused state, file selection, output
  folder, and per-torrent limits survive re-add; upload ratio no longer resets
  at pause; proxy use disables DHT and rejects credentials; Windows interface
  binding fails with a clear inline error; torrent creation, watch folders,
  labels, queue overrides, detail panes, and settings are end-to-end wired and
  covered by loopback, unit, mock, and real-desktop tests.
- **Negative / costs:** tracker edits and runtime per-torrent limit changes
  interrupt the torrent briefly and re-verify existing data on disk. Upload
  totals and ratio are not persisted across app restarts. UDP trackers are
  still not proxied when a proxy is configured; interface binding is
  Linux/macOS-only and does not monitor interface loss; the private flag,
  per-file priority tiers, tracker announce status, per-peer flags/progress,
  and piece availability remain unsupported at librqbit 9.1.0. The watch
  folder adds files with the core's normal add rules rather than the engine's
  magnet-file watcher and does not move or delete the dropped `.torrent`.
- **Follow-ups:** revisit upstream PRs #750 (create torrent options incl.
  private flag), #744/#762 (file priorities/order), #643/#574 (peer stats and
  availability), #633 (MSE), proxy UDP support, and Windows interface binding
  at each librqbit upgrade. A persistent upload counter or interface-drop
  kill switch is separate core work outside Phase 3. Human sign-off on this
  ADR is requested at the Phase 3 gate together with ADR-0002 and ADR-0012.

## Evidence and sources

- Source: `crates/swarm-engine/src/{engine.rs,config.rs,tracker_edit.rs}`,
  `crates/swarm-engine/tests/{management.rs,persistence.rs}`,
  `crates/swarm-core/src/{core.rs,settings.rs,queue.rs,goals.rs,scheduler.rs}`,
  `crates/swarm-core/tests/phase3_e2e.rs`, `crates/swarm-ipc/src/torrent.rs`,
  `apps/app/src-tauri/src/{ipc.rs,state.rs,lib.rs}`,
  `apps/app/ui/src/lib/features/{torrents,settings}/`,
  `apps/app/ui/src/lib/state/{torrents.svelte.ts,settings.svelte.ts}`.
- Tests: `cargo test -p swarm-engine --all-features --test management -j 2`
  (create/preview, magnet resolution, piece map, tracker rewrite, per-torrent
  limits), `cargo test -p swarm-core --all-features --test phase3_e2e -j 2`
  (add → download → pause → resume → restart → seed to ratio → remove with
  data), and the Phase 3 UI Vitest/Playwright suites (including 2,000-row
  virtualization performance).
- Real desktop evidence: `docs/reviews/phase-3/README.md` and
  `docs/reviews/phase-3/logs/evidence-launch{1,2,3}.json` (Windows 11
  WebView2 CDP + Playwright against the debug Tauri build, 34 + 74 + 31
  checks passing).
- Upstream references: ADR-0002 sources for librqbit 9.1.0
  (`session.rs`, `create_torrent_file.rs`, `stream_connect.rs`,
  `torrent_state/live/mod.rs`), PRs #750, #744, #762, #643, #574, #633, and
  the `librqbit-utp` Windows dispatcher fix.
