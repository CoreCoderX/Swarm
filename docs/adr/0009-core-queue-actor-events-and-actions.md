# ADR-0009: Core queue semantics, actor model, event coalescing, and completion actions

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent (T1.4), per `TASK.md` T1.4 and `AGENTS.md` §2/§3/§5
- **Related tasks:** T1.4 (follow-ups: T3.3, T3.4, T6.1, T7.1)
- **Related ADRs:** ADR-0002, ADR-0007, ADR-0008

## Context

T1.4 requires the headless core to own queue rules, a rate-limit scheduler,
seeding goals, completion actions, a coalescing event bus, settings
persistence, startup restore, and shutdown ordering. Acceptance requires
deterministic tests with an injectable clock and property tests proving queue
rules never exceed the active limits, keep order stable, and honor
force-start. The core sits between the `TorrentEngine` and `Store` seams and
must not leak third-party types or hold locks across `.await`.

## Options considered

### State ownership

- **Shared `Arc<Mutex<...>>` state mutated by engine and UI calls.** Fewer
  moving parts, but every mutation must reason about lock scope and async
  boundaries, and cross-call sequences (validate → persist → apply → emit) are
  not atomic with respect to each other.
- **Single actor task with a bounded command channel (chosen).** `Core` is a
  handle that sends one command over a bounded `mpsc` channel (capacity 64)
  and awaits a oneshot reply. The actor exclusively owns the queue, torrent
  runtimes, settings snapshot, and coalescing buffers, so commands serialize
  naturally and no lock is held across `.await`. The event bus is a bounded
  `broadcast` channel (capacity 64); slow subscribers may lag and recover from
  `list`.

### Queue algorithm

- **Per-class active limits enforced by mutating the queue during command
  handling.** Spreads invariants across commands and makes shrinking limits
  and completion reclassification error-prone.
- **Pure reconciler from desired state and observed facts to a start/pause plan
  (chosen).** `QueueManager` keeps one stable `Vec<InfoHash>` order plus each
  entry's intent (`Active`/`Paused`), force-start flag, and observed class
  facts (downloading, complete/seeding, paused, failed, goal reached, active
  class). `reconcile` grants slots independently for downloads and seeds:
  eligible force-starts are always active and exempt from limits; active
  torrents keep their slot while they remain in the same class; if a class is
  over its limit, the highest queue positions release slots first; free slots
  fill in queue order. A download that completes reclassifies to `Seed`
  without an engine pause; if no seed slot is free it releases its download
  slot and waits. The actor turns the returned `QueuePlan` into engine
  pause/resume calls, assigns `TorrentState::Queued` to eligible waiters, and
  emits state-change events from the result.

### Alternate-speed schedule

- **Cron-like expressions or OS scheduler timers.** Overkill, timezone- and
  platform-sensitive, and hard to test deterministically.
- **Pure weekly local-time windows evaluated on every sample (chosen).**
  `SpeedSchedule` holds a validated 7-day set (`DaySet`), `start_minute`, and
  `end_minute` in local time. Windows are half-open `[start, end)`; when
  `start > end` the window wraps midnight and uses yesterday's selected day
  for the early-morning portion; `start == end` covers all 24 hours on the
  selected days. `Clock` supplies both epoch milliseconds and the local
  weekday/time (`SystemClock` via `jiff` with the system timezone;
  `ManualClock` for deterministic tests). The actor applies a new rate limit
  to the engine only when the selected limits change and emits
  `SpeedLimitsChanged`.

### Seeding goals and completion actions

- **Seed timers based on wall-clock completion time.** Incorrect when the user
  pauses and resumes: paused time would count, and clock changes would skew
  results.
- **Accumulating `SeedTimer` driven by the injected clock (chosen).** The timer
  starts when the torrent is observed seeding and accumulates only while
  running; pausing stops accumulation and resuming continues it. Ratio uses
  integer hundredths math (`uploaded / total` compared against the goal
  fraction). Reaching a goal either pauses the torrent in the engine or
  removes it from management (`engine.remove(hash, false)` then delete the
  store row); files are always kept on goal removal. If the engine already
  forgot the torrent, `TorrentNotFound` is treated as removed so the store row
  can still be cleaned up; failures are collected so other due goals still run
  and a failed removal can be retried on the next sample.
- **Completion actions executed inside `swarm-core`.** Would force UI/platform
  dependencies (notifications, shell open, process launch) into the headless
  library. Instead `CompletionActions` is validated configuration
  (`notify`, `open_folder`, optional `run_program`) and completion is emitted
  once per torrent as `CoreEvent::TorrentCompleted { info_hash, actions,
at_ms }`; the platform shell performs the requested actions. The program
  action is an executable plus argument vector (never a shell string, no
  torrent-controlled substitution), is off by default (`None`), and validates
  bounds and rejects control characters. Pending completion events are flushed
  before goal evaluation so a torrent that completes and is removed by goal in
  the same sample still emits `TorrentCompleted` before `TorrentRemoved`.

### Events and settings

- **Emit one event per stats change.** Violates the ≤ 4 Hz discipline and
  floods slow consumers. Chosen: `StatsUpdated` carries a full ordered batch
  for all managed torrents and is emitted at most once per
  `STATS_MIN_INTERVAL_MS` (250 ms), suppressing unchanged snapshots; state
  transitions, completion, removal, and speed-limit changes are emitted
  immediately. Epoch timestamps are included for ordering/debugging.
- **One JSON settings blob.** Couples schemas and makes partial corruption
  lose every section. Chosen: four independently versioned sections
  (`settings.queue.v1`, `settings.speed.v1`, `settings.seeding.v1`,
  `settings.completion.v1`) serialized with camelCase and
  `deny_unknown_fields`; an invalid stored section logs only the section key
  and falls back to its default, while a store read failure propagates.
  Updates validate first, persist, then apply to runtime state; if persistence
  fails, in-memory settings and engine rate limits are unchanged and the error
  propagates. Per-torrent seed-goal overrides are runtime-only until T3.3.

### Startup restore and shutdown

- **Trust engine state on startup.** The engine may have persisted torrents
  whose store rows are gone, or store rows whose engine state was lost; and
  the engine may auto-start active torrents before the queue knows about them.
  Chosen: load settings; list engine torrents and store rows; prune store rows
  missing from the engine (files untouched, reported in `StartupReport.pruned`);
  adopt engine torrents missing from the store (inserted with queue position
  preserved, reported in `StartupReport.adopted`); rebuild the queue in
  persisted order; pause every engine-active restored torrent so the queue is
  the sole authority; apply the effective speed limits; reconcile queue and
  goals so slots start in persisted order. Already-complete initial torrents
  are marked complete before the first sample so no spurious completion event
  is emitted.
- **Independent shutdowns.** Chosen teardown order: cancel the shared
  `CancellationToken`, await the sampling supervisor, send one shutdown
  command to the actor, which persists queue order via `store.set_queue_order`
  and then shuts the engine down; a store failure is propagated after the
  engine has still been shut down. `shutdown()` is idempotent and serialized
  with an async gate; later commands return `CoreError::Unavailable`. Dropping
  the handle cancels the token but does not block waiting for teardown.

## Decision

1. Implement `swarm-core` with the pure modules `queue`, `scheduler`, `goals`,
   `actions`, `clock`, `settings`, and `events`, and the actor `Core` in
   `core.rs`. Public dependencies stay within `swarm-domain`,
   `swarm-engine`, `swarm-store`, `serde`, `serde_json`, `thiserror`, `tokio`,
   `tokio-util`, `tracing`, and `jiff` (timezone-aware local time); no
   third-party engine/store type appears in a public signature.
2. Queue limits are `QueueLimits { max_active_downloads, max_active_seeds }`
   with defaults 3 and 5 and both values required to be at least 1. Queue
   operations (`insert`, `pause`, `resume`, `force_start`, `remove`, `reorder`,
   `set_limits`, `reconcile`) are pure and property-tested. `set_queue_order`
   validates that the order is an exact permutation of managed torrents and
   persists it atomically through `store.set_queue_order`.
3. Torrent failures are sticky until an explicit `resume` or `force_start`:
   operation errors during add/reconcile/sample and engine-reported
   `TorrentState::Failed` mark the runtime failed, releasing its active slot,
   until the user retries.
4. `Core::add` adds to the engine paused, persists metadata, inserts runtime
   and queue state, reconciles/emits; a store failure rolls back the engine
   add with `engine.remove(hash, false)`. Initial complete torrents do not
   emit completion.
5. Ship the deterministic manual clock behind `cfg(any(test, feature =
"testing"))`, with the `testing` feature exposed for integration tests and
   the `swarm-cli` harness.

## Consequences

- **Positive:** queue and scheduler rules are pure functions verified by
  property tests and exhaustive unit cases; the actor has no lock across
  `.await`; startup and teardown ordering are explicit and testable with fake
  engine/store seams; the event bus enforces the 4 Hz coalescing rule while
  state changes stay immediate; settings corruption is contained per section.
- **Negative / costs:** every core operation is an async message round-trip,
  and the actor processes samples and commands sequentially, so a slow engine
  call delays queued commands (bounded by engine timeouts). The queue
  `reconcile` is O(n) per sample, acceptable at the 2,000-torrent target but
  worth profiling in T6.4. Per-torrent seed-goal overrides are not yet
  persisted.
- **Follow-ups:** T1.5 builds `swarm-cli` on `Core`; T3.3/T3.4 wire queue,
  scheduler, seeding, and completion settings through IPC and add persistent
  per-torrent overrides; T6.1 and T7.1 implement the native completion actions
  (notification, open folder, spawned argument-vector program on desktop;
  Android equivalents via the platform plugin); T6.4 profiles reconcile cost.

## Evidence and sources

- `TASK.md` T1.4; `AGENTS.md` §2.6/§2.7, §3.2, §5.2.8.
- `crates/swarm-core/src/{queue,scheduler,goals,actions,clock,settings,events}.rs`
  unit tests and the queue proptest (`queue_rules_hold_under_arbitrary_operation_sequences`);
  `crates/swarm-core/src/core_tests.rs` fake-engine/fake-store tests;
  `crates/swarm-core/src/core.rs` startup, sampling, and shutdown flow.
