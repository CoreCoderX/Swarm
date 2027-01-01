# ADR-0026: Soak and chaos harness

- **Status:** Accepted
- **Date:** 2027-01-01
- **Deciders:** Engineering agent (Phase 9 T9.3 implementation)
- **Related tasks:** T9.3
- **Related ADRs:** ADR-0009, ADR-0025

## Context

T9.3 requires a 72-hour soak with 100+ torrents that exercises process
`kill -9`, disk-full writes, network flaps, and clock changes. A full run is a
multi-day human-verified exercise and cannot be completed in an interactive
implementation session. The repository nevertheless needs a real harness that
drives the production core, engine, store, and recovery paths, plus a short
deterministic verification run that catches harness regressions in normal
`cargo test`/CI runs.

The pre-T9.3 state had no soak tooling. `swarm-cli scenario` proved one
two-file torrent end to end but did not support many torrents, process kills,
storage write failures, peer loss, clock jumps, or drain-and-verify semantics.
The embedded engine also had no test seam for storage write failures, and the
in-process test seeder could host only one torrent.

Two recovery gaps surfaced while exercising the real paths:

1. Pausing a torrent whose librqbit state was `Error` failed in the engine, so
   the core's queue bookkeeping could not cleanly release a failed torrent's
   slot.
2. `Core::resume`/`force_start`/`resume_all` cleared the core's failure flag
   but did not tell the engine to resume an engine-failed torrent, leaving it
   stuck in `Failed` until a full restart.

The harness must remain honest: it may inject faults at well-defined
boundaries, but it must not claim that a simulated fault is a host-level event,
and it must not report a full 72-hour run until that run has actually been
executed.

## Options considered

### Option A - Subprocess supervisor plus worker with test-only fault seams

`swarm-cli soak` is a supervisor that generates a synthetic swarm, runs a
loopback tracker and multi-torrent seeder, and spawns the real `swarm-cli`
binary as a child worker (`swarm-cli soak-worker --workspace DIR`). The worker
opens the real `SqliteStore`, `LibrqbitEngine` (loopback-only configuration),
and `Core`; the supervisor kills the child process at the configured cadence
using `std::process::Child::kill` (SIGKILL on Unix, `TerminateProcess` on
Windows). Disk-full is a test-only storage-factory wrapper that returns
`ErrorKind::StorageFull` on piece writes; the network flap stops the seeder and
empties tracker peers before restoring a fresh seeder; clock changes wrap
`Core`'s `Clock` with a mutable offset. The supervisor drains, verifies every
downloaded file by SHA-256, and requires every fault class to have fired.

Costs: a new internal `soak-worker` subcommand, a test-only storage seam and
config field in `swarm-engine`, and a child-process lifecycle to debug. The
faults are boundary-level simulations (storage errors, peer/tracker flap, core
clock offset, process kill), not physical disk, NIC, or host clock changes.

### Option B - Single-process in-memory chaos loop

Run many fake engines/stores in one process and inject faults through existing
unit-test fakes. This is faster and simpler but does not exercise the real
librqbit storage/session error paths, persistence across a process death,
SQLite recovery, loopback tracker discovery, or file integrity after abrupt
termination. It would provide weak evidence for T9.3.

### Option C - External VM or scripted host chaos

Use host-level disk filling, firewall/network interface toggles, and OS clock
changes from an external orchestrator. This is closest to a production
environment but is non-portable, requires elevated privileges, is unsafe to
run on a developer machine, and is difficult to turn into a deterministic
short verification test. It also cannot run reliably in CI.

## Decision

Adopt Option A.

1. **Supervisor and worker.** `cargo run -p swarm-cli -- soak` defaults to
   259,200 seconds (72 hours) and 120 torrents. The supervisor creates a fresh
   workspace (or uses an explicit empty `--workspace DIR`, which is preserved
   for inspection), generates `soak-0000`...`soak-N` torrents (two files each:
   `data.bin` 96 KiB and `nested/extra.bin` 32 KiB, 8 KiB pieces, deterministic
   pattern data), writes a line-based `manifest.txt`, starts a loopback
   `TestServer` tracker and one `TestSeeder::start_many` session hosting every
   torrent, and spawns `swarm-cli soak-worker --workspace DIR` with inherited
   stdio. Seeder upload is capped at
   `clamp(total_bytes * 3 / duration, 64 KiB/s, 4 MiB/s)` so downloads span the
   run (64 KiB/s for the full 120-torrent run; 104,857 B/s for the 15 s / 4
   torrent verification run).
2. **Real worker stack.** The worker uses a loopback-only `EngineConfig`
   (`127.0.0.1:0`, TCP-only listener, DHT/UPnP/local discovery off, trackers
   on, unlimited rate limits), `SqliteStore` under `state/`, engine persistence
   under `state/engine/`, downloads under `state/downloads/<name>/`, and
   `Core` with default options plus unrestricted mobile transfer conditions. A
   test-only `force_tracker_interval` (`EngineConfig` -> librqbit
   `AddTorrentOptions`) makes the worker re-announce at `tracker_refresh` so it
   rediscovers the restored seeder after a flap. The `testing` feature gains
   an optional `anyhow` dependency and `LibrqbitEngine::start_with_write_fault`
   wraps `FilesystemStorageFactory` with a `WriteFault` switch that fails
   `pwrite_all`/`pwrite_all_vectored` with `StorageFull` while active.
3. **Fault schedule.** The plan derives every interval from duration and
   torrent count and clamps to full-run caps:
   - Process kill (`kill -9`): every `clamp(D/8, 8 s, 2 h)`; full = 2 h
     (expected 35 kills). The supervisor accumulates worker status counters
     before each kill, kills and waits for the child, clears `status.txt`,
     and respawns the worker.
   - Network flap: every `clamp(D/10, 4 s, 2 h)`; down for
     `clamp(flap_every/4, 300 ms, 20 s)`; full = every 2 h for 20 s (35 flaps).
     Down stops the seeder and sets tracker peers to empty; restore starts a
     new seeder and repopulates tracker peers. The tracker stays reachable so
     librqbit does not enter its minimum-10-second error backoff.
   - Disk-full: every `clamp(D/12, 5 s, 3 h)`, held for
     `clamp(disk_every/5, 600 ms, 10 s)`; full = every 3 h for 10 s. The fault
     is activated after ensuring at least one torrent is downloading/checking
     (churning a completed torrent if necessary), counts failed torrents seen
     while active, then clears the fault and resumes failed torrents.
   - Clock changes: every `clamp(D/20, 2 s, 1 h)`; full = every 1 h. Offsets
     rotate through `+37 min`, `-11 h`, `+26 h`, `-45 min`, `-2 days`,
     `+5 min`, `0`; epoch time is floored at 0 and local time rotates
     weekday/minute-of-week modulo seven days.
   - Pause/resume churn: every `clamp(D/30, 1 s, 15 min)`; full = every
     15 min. Alternates pausing an active torrent and resuming a
     chaos-paused torrent.
   - Remove/re-add churn: every `clamp(D/12, 2 s, 30 min)`; full = every
     30 min. Removes a completed torrent with `delete_files = true` and
     re-adds it from the manifest torrent with its explicit output folder.
4. **Recovery and drain.** On every worker start, existing `Paused` torrents are
   resumed (counted as resumes), `Failed` torrents are resumed (counted as disk
   recoveries), and manifest torrents missing from the core are re-added from
   their `.torrent` files. The engine now treats pausing an `Error` torrent as
   a no-op, and core resume/force-start/resume-all re-initialize engine-failed
   torrents, so this recovery converges. After the supervisor writes the
   `drain` file, the worker clears the write fault, resets the clock offset to
   zero, repeatedly resumes `Paused`/`Failed` torrents, and waits until every
   manifest torrent is complete and neither paused nor failed (bounded by
   `clamp(D/2, 15 s, 30 min)`). It writes `phase=done` before exiting 0;
   timeout writes `phase=drain_timeout` and fails the run.
5. **Verification and pass criteria.** The supervisor waits for child exit after
   drain and requires exit success, `phase=done`, `managed == complete == N`,
   and SHA-256 equality for every expected file (2 files per torrent). It then
   requires `kills >= expected_kills`, `flaps >= expected_flaps`, and every
   cumulative worker counter (`disk_faults`, `disk_failures`, `disk_recoveries`,
   `clock_jumps`, `pauses`, `resumes`, `churn_cycles`) to be at least 1. Only
   then does it print `soak: PASS` and exit 0. Any failure returns a
   `soak failed during <stage> (<kind>)` error with stable tokens only.
6. **Short verification, full run documented honestly.** The automated test
   `crates/swarm-cli/tests/soak.rs` runs the compiled binary for 15 s with 4
   torrents (1 kill, 3 flaps, 8 verified files) and asserts the pass markers
   and exact kill/flap counts. The full 72-hour/120-torrent command and pass
   criteria live in `docs/runbooks/soak.md` and `just soak 259200 120`. The full
   run has not been executed in this environment and remains **Needs human
   verification**.

## Consequences

- **Positive:** the harness drives the real core/engine/store and real child
  process death; short verification runs in normal package tests/CI; every
  fault class is counted and gated; every downloaded byte is verified; the
  workspace is preserved with `--workspace` for post-mortem inspection; the
  core recovery fixes benefit the shipped app, not just the harness.
- **Negative / costs:** the full run takes 72 hours plus up to 30 minutes of
  drain, so it is not part of CI; fault injection is limited to defined
  boundaries; worker counters are read from atomic `status.txt` snapshots, so
  a kill can omit events that occurred after the last persisted snapshot and
  the printed counts are conservative lower bounds; `swarm-engine` gains a
  test-only `anyhow` optional dependency and storage/config seams; `swarm-cli`
  gains an internal `soak-worker` subcommand.
- **Not physical host faults:** disk-full returns `StorageFull` from a storage
  wrapper rather than exhausting a volume; the network flap removes seeder
  peers at the swarm/tracker boundary rather than toggling an OS interface;
  clock jumps change the `Core` clock view, not the OS system clock; process
  kill uses the child-process kill primitive, not a power loss or container
  kill. These choices make the harness portable, privilege-free, and
  repeatable while still exercising application recovery code paths.
- **Not verified in this environment:** the full 72-hour 120-torrent run
  (including its expected 35 kills and 35 flaps) and nightly fuzzing remain
  **Needs human verification**. The short 15 s / 4 torrent run passed locally
  on Windows; T9.2/T9.4 remain Blocked on T7.5 UI refinement, and the Phase 9
  gate remains Pending.

## Evidence and sources

- `crates/swarm-cli/src/soak.rs` (plan, supervisor, worker, manifest/status,
  clock, unit tests), `crates/swarm-cli/src/main.rs` (`soak`/`soak-worker`
  parsing and dispatch), `crates/swarm-cli/tests/soak.rs`.
- `crates/swarm-engine/src/testing.rs` (`WriteFault`, faulting storage
  factory, `TestSeeder::start_many`), `crates/swarm-engine/src/config.rs`
  (`force_tracker_interval`), `crates/swarm-engine/src/engine.rs`
  (`start_with_write_fault`, failed-torrent pause no-op),
  `crates/swarm-engine/tests/soak_faults.rs`.
- `crates/swarm-core/src/core.rs` (`resume_failed_engine` for resume,
  force-start, resume-all), the extended
  `stats_failure_marks_failed_and_explicit_resume_recovers` test covering all
  three paths, and the full `swarm-core` library suite (105 tests).
- Vendored `vendor/librqbit/src/session.rs`,
  `vendor/librqbit/src/torrent_state/mod.rs`,
  `vendor/librqbit-tracker-comms/src/tracker_comms.rs` (pause/unpause,
  `force_tracker_interval`, tracker error backoff).
- Commands and observed results on 2027-01-01 (Windows):
  `cargo test -p swarm-cli -j 2` (10 unit, 3 scenario, 1 short-soak test pass);
  manual `cargo run -p swarm-cli -j 2 -- soak --duration 15 --torrents 4 --workspace <empty>`
  printed `soak: verified torrents=4 files=8 mismatches=0` and
  `soak: stats kills=1 restarts=1 flaps=3 disk_faults=2 disk_failures=6 disk_recoveries=4 clock_jumps=5 pauses=7 resumes=6 churn_cycles=3`
  then `soak: PASS`; `cargo test -p swarm-core --lib -j 2` (105 pass);
  `cargo test -p swarm-engine --all-features -j 2` (all suites pass,
  including `soak_faults` 2/2); clippy `-D warnings` on `swarm-cli`,
  `swarm-core`, and `swarm-engine` (default and all features); `cargo check -p
swarm-app --lib -j 2`.
