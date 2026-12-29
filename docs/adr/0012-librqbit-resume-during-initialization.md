# ADR-0012: Work around librqbit 9.1.0 dropping resumes during initialization

- **Status:** Accepted (implemented; re-reviewed for the Phase 3 gate. The
  workaround accepts no privacy, security, or data-loss risk; Phase 3 gate
  decision recorded in `PROGRESS.md`)
- **Date:** 2026-12-29
- **Deciders:** Engineering agent; project owner gate decision
- **Related tasks:** T1.2 regression fix found during Phase 2 verification
- **Related ADRs:** ADR-0002 (librqbit 9.1.0 engine and documented gaps),
  ADR-0013 (vendored patches to librqbit 9.1.0)

## Context

CI run `52356364286` failed the macOS `swarm-cli` scenario test
(`scenario_command_adds_local_torrent_and_verifies_completion`) with
`wait_completion` timing out, while the same commit passed on rerun
`52360056608`. The same scenario also exercises the engine through `swarm-core`
on every platform, so the failure was intermittent rather than macOS-only.

`swarm-core` adds every torrent with `paused: true` and immediately lets the
queue reconcile (`reconcile_queue` -> `LibrqbitEngine::resume`) so queue limits
decide whether it starts. In librqbit 9.1.0:

- `Session::unpause` (`librqbit-9.1.0/src/session.rs:1624`) creates a fresh
  tracker-communications receiver (`make_peer_rx_managed_torrent`) and passes
  it to `ManagedTorrent::start(peer_rx, false)`.
- `ManagedTorrent::start` / `_start` (`src/torrent_state/mod.rs:338`) sees the
  backend state `Initializing`, calls `init.clear_pause_request()`, and calls
  `init.try_start_check()`.
- `try_start_check` (`src/torrent_state/initializing.rs:76`) only succeeds once:
  the initial add already claimed the check flag. It therefore returns `false`,
  `start` returns `Ok(())`, and the fresh `peer_rx` is dropped.
- When the initialization task finishes it transitions to `Paused` and calls
  `_start` with its originally captured `peer_rx = None` and
  `start_paused = true`, so the torrent stays paused forever.

With no `peer_rx` there are no tracker announces, no peers and no progress.
`swarm-core` maps the active queue slot plus a paused engine state to
`TorrentState::Checking`, so the scenario loop waits the full 60 s
`SCENARIO_WAIT` and times out without any `Failed` state.

## Options considered

1. **Pin a patched librqbit fork or patch the crate.** Rejected for this bug:
   no upstream fix exists in 9.1.0, a vendored patch adds a maintenance and
   supply-chain burden, and the queue path can avoid the race without touching
   the dependency. (Phase 3 later carries small vendored patches for unrelated
   engine gaps under ADR-0013, but they deliberately do not touch the
   `start`/`unpause` initialization path, and the pinned version remains
   9.1.0.)
2. **Retry `unpause` with delays until the state becomes `Live`.** Rejected:
   timing-dependent, fire-and-forget polling, and could still race or mask
   real failures.
3. **Wait for initialization inside the `resume` RPC.** Rejected: `resume`
   would block for the entire initial hash check of a large torrent, stalling
   the core actor and the caller's command.
4. **Defer the unpause until librqbit reports initialization settled, with a
   per-torrent cancellation token (chosen).** `LibrqbitEngine::resume` observes
   `TorrentStatsState::Initializing`, bumps a per-record `AtomicU64`
   `resume_token`, and spawns a task that waits for
   `handle.wait_until_initialized()` (cancelled by the engine shutdown token).
   Only when its token is still current, and the handle is not already `Live`,
   does it call `session.unpause(&handle)`. `pause`, `remove`, and
   `force_recheck` bump the token so a later user action cancels a pending
   resume. Live resumes keep the existing bounded `ADD_TIMEOUT` path.

The spawned task is owned by the engine session: it exits on initialization
completion, a superseding action (token mismatch), or engine shutdown, and
does not outlive the session.

## Decision

Adopt option 4 in `crates/swarm-engine/src/engine.rs`. Because librqbit 9.1.0
is fixed by D3 and the workaround compensates for a reproducible upstream race
that has no error surface, it is recorded here for review. It accepts no
privacy, security, or data-loss risk: it only delays the backend unpause until
the initial check settles and cancels on any later user action or shutdown.

## Consequences

- **Positive:** `add` still returns immediately while the initial check runs;
  the queue's immediate resume reaches `Live`/`Seeding` deterministically and
  tracker communications are never silently dropped. No dependency patch or
  timing retry is needed.
- **Negative / costs:** a deferred unpause that fails after every user-facing
  call has returned can only log a structured warning (no error channel back to
  the caller); a manual pause/recheck cancels it by token. The workaround is
  specific to the librqbit initialization window and should be revisited when
  the dependency is upgraded (remove if upstream fixes the lost-peer-stream
  path).
- **Follow-ups:** remove the deferral once librqbit is upgraded to a version
  whose `start`/`unpause` handles an in-progress initialization; keep a resume,
  pause, and force-recheck regression test until then.

## Evidence and sources

- librqbit 9.1.0 source in `vendor/librqbit/src/` (same upstream code for these
  functions; the ADR-0013 patches do not change them): `session.rs`
  (`unpause`), `torrent_state/mod.rs` (`start`),
  `torrent_state/initializing.rs` (`try_start_check`).
- `crates/swarm-core/src/core.rs`: `handle_add` adds paused (`:1121`) and
  `reconcile_queue` resumes immediately (`:975`).
- `crates/swarm-engine/tests/lifecycle.rs`:
  `resume_while_paused_add_is_still_checking_starts_torrent` reproduces the
  race deterministically. Before the fix it failed with
  `Timeout { label: "live after immediate resume", detail: "state=Paused progress=0/8388608 finished=false" }`;
  after the fix it reaches `Seeding` and verifies the downloaded file.
- CI runs `52356364286` (failed macOS scenario) and `52360056608` (green
  rerun) from the Phase 2 branch history.
