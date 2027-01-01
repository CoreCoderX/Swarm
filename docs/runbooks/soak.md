# Soak and chaos runbook (T9.3)

This runbook describes how to verify and run the T9.3 soak/chaos harness
(ADR-0026). The harness lives in `crates/swarm-cli/src/soak.rs`; it is not part
of the desktop or Android application.

## 1. Short verification (local/CI)

The short run uses the real `Core`, `LibrqbitEngine`, `SqliteStore`, loopback
tracker, and multi-torrent seeder for 15 seconds with 4 torrents. It takes
about 20 seconds plus build time.

```sh
cargo test -p swarm-cli --test soak -j 2
```

The same run is part of `cargo test -p swarm-cli -j 2` and therefore runs in
the normal package test suite (`just check` on CI). To run it directly and
keep the workspace for inspection:

```sh
cargo run -p swarm-cli -j 2 -- soak --duration 15 --torrents 4 --workspace /tmp/swarm-soak-short
```

The workspace must not exist or must be empty; it is preserved when the run
ends. Without `--workspace`, a temporary workspace is used and removed on exit
(including failures).

The short run passes only when all of the following hold:

- Exit code 0 and stdout ends with `soak: PASS`.
- The plan line matches the scaled short plan:
  `soak: plan duration_ms=15000 torrents=4 kill_every_ms=8000 flap_every_ms=4000 flap_down_ms=1000 disk_every_ms=5000 disk_hold_ms=1000 clock_every_ms=2000 pause_every_ms=1000 churn_every_ms=2000 tracker_refresh_ms=1000 drain_timeout_ms=15000 upload_bps=104857`.
- `soak: verified torrents=4 files=8 mismatches=0`.
- `soak: stats` reports `kills=1`, `restarts=1`, `flaps=3`, and every
  cumulative worker counter is at least 1: `disk_faults`, `disk_failures`,
  `disk_recoveries`, `clock_jumps`, `pauses`, `resumes`, and `churn_cycles`.
- The markers `soak: kill seq=1`, `soak: restart seq=1`,
  `soak: flap seq=1 down`, `soak: flap restored`, and
  `soak: drain requested` appear in stdout.

A passing local short run on 2027-01-01 printed:

```text
soak: verified torrents=4 files=8 mismatches=0
soak: stats kills=1 restarts=1 flaps=3 disk_faults=2 disk_failures=6 disk_recoveries=4 clock_jumps=5 pauses=7 resumes=6 churn_cycles=3
soak: PASS
```

Worker counters vary between runs because kills can occur between events and
the last persisted status snapshot; the pass criteria are the minimums above,
not exact counter values.

## 2. Full 72-hour, 120-torrent run

The full soak is **not** part of automated tests and has **not** been executed
in this environment. Run it on a machine that can stay up for at least 72
hours plus drain time (up to 30 minutes) with free disk space for the generated
torrents and two copies of the downloaded data (120 torrents x 128 KiB x 2 is
about 31 MiB, plus SQLite/engine state overhead).

Recommended command with an explicit empty workspace (preserved afterwards):

```sh
cargo run --release -p swarm-cli -j 2 -- soak \
  --duration 259200 --torrents 120 \
  --workspace /absolute/path/to/empty-swarm-soak
```

or, with the default short recipe overridden:

```sh
just soak 259200 120
```

Without `--workspace`, the workspace is temporary and is deleted when the
command returns (use this only when stdout logs are being captured elsewhere).

Full-run plan (printed as the first `soak: plan ...` line):

```text
duration_ms=259200000 torrents=120 kill_every_ms=7200000 flap_every_ms=7200000 flap_down_ms=20000 disk_every_ms=10800000 disk_hold_ms=10000 clock_every_ms=3600000 pause_every_ms=900000 churn_every_ms=1800000 tracker_refresh_ms=30000 drain_timeout_ms=1800000 upload_bps=65536
```

### Full-run pass criteria

The run passes only if every item below holds:

1. The process exits with code 0 and prints `soak: PASS`.
2. The final `soak: verified torrents=120 files=240 mismatches=0` line is
   printed. Each of the 120 torrents has two expected files (`data.bin` and
   `nested/extra.bin`), and every downloaded file matches the seed file's
   SHA-256 digest.
3. `soak: stats` contains:
   - `kills=35` (at least the expected 35 process kills) and `restarts=35`;
   - `flaps=35` (at least the expected 35 network flaps);
   - `disk_faults`, `disk_failures`, `disk_recoveries`, `clock_jumps`,
     `pauses`, `resumes`, and `churn_cycles` each at least 1.
4. The supervisor observed the worker reach drain and exit cleanly with
   `phase=done`, `managed=120`, and `complete=120` in `status.txt`; a drain
   timeout (`soak failed during drain (drain_timeout)`), unexpected worker
   exit, missing file, or hash mismatch fails the run.
5. The run duration is at least 72 hours; the drain phase after the 72-hour
   fault window is bounded by `drain_timeout` (30 minutes) plus a 30-second
   shutdown grace, so allow up to 72 hours 30 minutes (plus 30 seconds) of wall
   time.

The run exercises these injected faults (short-run / full-run cadence):

| Fault                               | Short (15 s, 4)             | Full (72 h, 120)              | Mechanism                                                                                                                                                                                           |
| ----------------------------------- | --------------------------- | ----------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Process kill (`kill -9` equivalent) | every 8 s, 1 kill           | every 2 h, 35 kills           | Supervisor kills the child worker (`Child::kill`: SIGKILL on Unix, `TerminateProcess` on Windows), accumulates its last status counters, clears status, and respawns.                               |
| Network flap                        | every 4 s down 1 s, 3 flaps | every 2 h down 20 s, 35 flaps | Seeder session stops and tracker returns no peers; a new seeder starts after the down window and tracker peer list is refreshed. The worker's test-only tracker refresh interval rediscovers peers. |
| Disk-full write fault               | every 5 s held 1 s          | every 3 h held 10 s           | Test-only storage factory returns `ErrorKind::StorageFull` on piece writes while active; failed torrents are resumed after clearing.                                                                |
| Clock jump                          | every 2 s                   | every 1 h                     | `Core` clock offset rotates through `+37 min`, `-11 h`, `+26 h`, `-45 min`, `-2 days`, `+5 min`, `0`; epoch is floored at 0 and local time wraps across the week.                                   |
| Pause/resume churn                  | every 1 s                   | every 15 min                  | Alternates pausing an active torrent and resuming a chaos-paused torrent.                                                                                                                           |
| Remove/re-add churn                 | every 2 s                   | every 30 min                  | Removes a completed torrent with file deletion and re-adds it from the manifest.                                                                                                                    |
| Drain                               | up to 15 s after 15 s       | up to 30 min after 72 h       | Supervisor writes `drain`; worker clears fault/clock offset, resumes paused/failed torrents, and waits for all torrents complete.                                                                   |

### What the harness does and does not simulate

- It drives the real `swarm-core` actor, `swarm-engine`/librqbit session,
  `SqliteStore`, loopback tracker/seeder, and filesystem storage, and verifies
  files with SHA-256 after the worker exits.
- Disk-full is an injected `StorageFull` error at the storage factory boundary,
  not physical exhaustion of the host volume.
- The network flap stops the seeder and empties tracker peers; it does not
  toggle an OS network interface or firewall rule.
- Clock changes affect the `Core` `Clock` abstraction (wall time and local
  time), not the operating system clock.
- Process kill terminates the worker process abruptly; it is not a host power
  loss or container/VM kill.
- Each worker writes `status.txt` atomically (temp file then replace). The
  supervisor sums the last observed status counters before each kill plus the
  final worker's counters. Events that occur after the last persisted snapshot
  can be lost from the printed counters, so stats are conservative lower
  bounds; the minimum-one checks and expected kill/flap counts still gate
  whether each fault class fired.

### Workspace layout for inspection

With `--workspace`:

- `manifest.txt` - versioned run manifest (tracker URL/route, duration,
  refresh interval, piece length, and `torrent <name> <hash> <relative path>`
  lines).
- `torrents/<hash>.torrent` - generated torrent metadata.
- `seed/<name>/data.bin`, `seed/<name>/nested/extra.bin` - deterministic seed
  files.
- `state/swarm.sqlite3` - SQLite store.
- `state/engine/` - engine persistence.
- `state/downloads/<name>/` - worker downloads verified at the end.
- `status.txt` - last worker status snapshot (18 keys: phase, ticks, managed,
  complete, state counts, cumulative counters, clock offset).
- `drain` - marker written by the supervisor to start the drain phase.

## 3. Limitations and verification status

- The short 15 s / 4 torrent run and package/engine/core test suites passed
  locally on Windows on 2027-01-01. CI execution of the short run is pending
  the push of this commit.
- **The full 72-hour / 120-torrent run has not been executed.** The results
  above are harness/verification evidence only; T9.3 remains **Needs human
  verification** until a human runs the full command on suitable hardware and
  records the passing output/workspace.
- No release, tag, signing key, application-name change, or version change is
  part of T9.3; version remains 0.1.0 and application ID `dev.swarm.client`.
