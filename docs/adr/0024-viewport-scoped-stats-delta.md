# ADR-0024: Viewport-scoped statistics deltas and structural broadcast

- **Status:** Accepted
- **Date:** 2026-12-31
- **Deciders:** Engineering agent (Phase 6 implementation)
- **Related tasks:** T6.4
- **Related ADRs:** ADR-0007, ADR-0009, ADR-0011

## Context

T6.4 (`AGENTS.md` §9) sets the IPC and UI budgets for large libraries:

- statistics events at most 4 per second, with a payload sized to visible rows
  only and a batch at most 64 KiB;
- 60 fps scrolling 2,000 rows, with no frame above 32 ms while coalesced
  statistics updates arrive;
- cold start to an interactive 200-torrent list within 1.5 s and idle CPU
  below 1%.

Before T6.4, `CoreEvent::StatsUpdated` cloned one full `Vec<TorrentStats>`
snapshot per managed torrent, the Tauri forwarder converted and sent every row
to each subscriber on every core tick (up to 4 Hz), and every delta re-sorted
and replaced the full UI projection. With thousands of torrents that exceeds
the 64 KiB batch budget, sends hidden rows the user cannot see, and schedules a
full-table re-render every 250 ms. The statistics tick is the dominant
background cost for an idle desktop client with a large list.

The constraints are: structural changes (state transitions, queue order,
labels, file/rate-limit edits, adds, removals) must reach every subscriber
immediately regardless of scroll position, because they affect ordering,
filtering, and selection; statistics updates may be deferred for rows that are
not rendered because no visible surface displays them, and a row must catch up
with its current values when it scrolls into view. The UI reports its own
viewport, but the shell must not trust it (bounded size, validated hashes,
deduplicated).

## Options considered

1. **Keep sending every row and rely on the UI to discard hidden rows.** Simple,
   but violates the "payload sized to visible rows only" budget, still exceeds
   64 KiB per batch for large libraries, and wastes serialization and WebView
   bridge work at 4 Hz.
2. **Throttle statistics lower (for example 1 Hz) or pause them for hidden
   windows.** Reduces traffic but does not meet the visible-rows/64 KiB budget,
   and lowering the rate makes visible speeds stale.
3. **Viewport-scoped statistics deltas with a per-subscription sent baseline
   and structural broadcast (chosen).** Each subscription keeps the
   authoritative row cache plus the last row sent to that subscriber. The UI
   reports the rendered row range plus selected rows and open overlays; the
   forwarder emits only viewport rows whose state changed, still emits
   structural changes for every row, and splits batches under 64 KiB.
4. **Server-side pagination or a separate stats channel API.** More invasive
   contract change; the virtualized table already knows its range, and the
   existing snapshot + delta projection remains the single source of truth.

## Decision

- **Core:** `CoreEvent::StatsUpdated.stats` is an `Arc<[TorrentStatsSnapshot]>`,
  built once per sample and shared with every subscriber. The core checks
  whether any subscriber is due before taking per-torrent snapshots and
  suppresses unchanged snapshots. Structural mutations (pause/resume/force
  start, file selection and priorities, trackers, rate limits, labels, seed
  goal, seeding defaults, queue order, seed-goal pause) emit
  `CoreEvent::TorrentsChanged { at_ms }`; the forwarder treats it like any
  other non-statistics event that requires a refresh.
- **IPC DTO application:** `swarm_ipc::torrent::apply_torrent_stats(row,
state, stats)` updates only the statistics-derived fields of a row while
  preserving structural fields; a test asserts that applying stats to a row
  matches converting a fresh full snapshot, so a partial update can never
  drift from the authoritative row shape. `TorrentDto::total_bytes` is the
  one statistics-derived field that is also compared structurally (file
  metadata resolves after add).
- **IPC command:** `core_set_viewport(info_hashes)` (69 registered commands in
  total) validates at most 256 entries (`invalid_request`/`info_hashes`/
  `too_many`), rejects malformed info hashes (`info_hashes`/`invalid`),
  collapses case-insensitive duplicates in order, and stores the result in
  `ViewportState` (a `tokio::sync::watch` channel). An empty list is a valid
  viewport distinct from the pre-report all-rows default. `ViewportState::set`
  only notifies when the viewport actually changes.
- **Subscription cache and forwarder (`core_stream.rs`):**
  - `CoreStreamCache` owns the authoritative ordered rows/hashes plus
    `sent: BTreeMap<InfoHash, TorrentDto>` (the last row sent to that
    subscriber). The initial snapshot is recorded as already sent.
  - `apply_stats` accepts a batch only when the row count, hashes, and queue
    order match the cached list exactly; otherwise the forwarder reloads the
    authoritative list. This prevents a stale batch from corrupting rows after
    a structural change.
  - `catch_up(viewport)` emits viewport rows whose cached row differs from
    `sent` and updates the baseline; hidden rows keep their older baseline so
    they catch up when scrolled into view. Unchanged visible rows are
    suppressed.
  - `refresh(entries, viewport)` lists removals and additions immediately.
    Visible changed rows are sent in full; hidden rows are sent only when one
    of the structural fields (`info_hash`, `name`, `output_folder`,
    `queue_position`, `state`, `force_start`, `total_bytes`, `seed_goal`,
    `seed_goal_reached`, `labels`, `added_at_ms`, `rate_limits`) changed;
    hidden statistics-only changes are skipped.
  - `chunk_delta` reserves 512 bytes of envelope overhead, measures each row's
    serialized size (+1 byte separator) and each removed hash (+3 bytes), and
    splits into multiple delta envelopes at `MAX_DELTA_CHUNK_BYTES = 64 KiB`
    while preserving order. An individual item larger than the budget is
    emitted alone in its own batch rather than dropped or truncated.
  - `run_forwarder` subscribes to `ViewportState`; statistics flushes are
    throttled to 250 ms (coalescing bursts), events are drained from the
    broadcast receiver, lagged receivers refresh from `core.list()`, and a
    failed `apply_stats` forces a refresh. `CoreEvent::PlaybackChanged`,
    `PlaybackProgress`, and `SpeedLimitsChanged` do not trigger torrent
    refreshes; every other non-statistics event does.
- **UI:** `DataTable` computes the visible data-row range `[start, end)` from
  its scroll viewport (excluding overscan and the active row) and reports
  range changes through `onrangechange` only when the range changes.
  `TorrentsScreen` combines the rendered range with the selected row, details
  hash, label overlay, and remove overlay, and passes the deduplicated list to
  `TorrentsStore.setViewport`. The store normalizes and deduplicates hashes
  without reactive collection allocation, skips identical viewports, throttles
  reports to 250 ms, keeps one invocation in flight, resends the latest
  viewport after every fresh snapshot, and tracks an epoch so stale responses
  are ignored. `applyTorrentEnvelope` takes an in-place fast path for deltas
  with no removals whose upserts keep each row's `queuePosition`, replacing
  only changed rows in a shallow-copied array so untouched row identities stay
  stable and the virtualized table does not re-render every row per tick.
- **Mock IPC:** the dev-only mock mirrors the same semantics (viewport
  tracking, hidden-row statistics stride budget of 32, structural dirty
  flags, catch-up on scroll, and chunking) so Playwright tests exercise the
  contract without Tauri.

## Consequences

- Statistics traffic is proportional to rendered rows (typically tens), not the
  library size; each coalesced tick fits far below the 64 KiB batch budget and
  the hidden-row work at 4 Hz is a cheap equality check over cached rows.
- Hidden rows show stale statistics until they scroll into view, at which point
  they catch up from the cached authoritative row; the cache always holds the
  latest statistics because `apply_stats` updates every row. The global
  statistics query and visible rows remain current.
- Structural changes continue to reach every subscriber immediately, and
  unknown or future non-statistics core events default to a refresh so a new
  event cannot be silently dropped.
- Any subscriber that never reports a viewport keeps the all-rows default for
  compatibility; only the app's torrent stream reports a viewport.
- `core_set_viewport` is additive and does not bump `IPC_PROTOCOL_VERSION`.
  Generated bindings include `coreSetViewport`.
- In-place projection updates preserve row identity for unchanged rows and
  fall back to the full reconcile whenever removals or queue-position changes
  are present.
