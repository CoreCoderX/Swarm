# ADR-0013: Close Phase 3 engine gaps with small vendored librqbit patches

- **Status:** Accepted (implemented; gate decision recorded in `PROGRESS.md`)
- **Date:** 2026-12-29
- **Deciders:** Engineering agent; project owner gate decision
- **Related tasks:** T3.1, T3.2, T3.3, T3.4, T3.5, T3.6
- **Related ADRs:** ADR-0002 (librqbit 9.1.0 engine evaluation and gap matrix),
  ADR-0007 (IPC contract), ADR-0009 (core actor), ADR-0012 (resume-during-init
  workaround)

## Context

Phase 3 exposes torrent management up to the parity scope in `TASK.md` §5 and
§6. The pinned engine remains **librqbit 9.1.0** (`=9.1.0`, features
`rust-tls` + `http-api-client`, never `http-api`), as required by ADR-0002.
The first Phase 3 cut closed gaps in the adapter and core only and listed
several items as deferred limitations: per-file priority tiers, tracker
announce status/errors, per-peer flags/progress/rates, per-piece peer
availability, the create-torrent private flag, an interface-drop kill switch,
fail-closed proxy handling for UDP trackers/DHT/uTP/LSD/incoming/UPnP, Windows
interface binding, and persistent upload/download totals.

The Phase 3 gate was reopened with a stricter requirement: every deferred item
must be implemented or proven impossible, and a configured SOCKS5 proxy must
never leak around it. `TASK.md` §3.4 permits, in order: (1) core-side
implementation, (2) upstream contribution, (3) a **small documented vendored
patch with a rebase plan**, and (4) replacing the adapter (last resort,
requires human approval). Replacing librqbit was not approved. The pinned
release has no public API for several internals (file priority ordering,
per-peer bitfields/protocol flags, tracker announce state, proxy fail-closed
ownership, Windows bind-device support), so those specific gaps move to
ladder step 3.

## Options considered

### Option A - keep librqbit unpatched and document the gaps

The first Phase 3 implementation. Tracker status, peer flags/progress,
piece availability, priority tiers, the private flag, Windows binding, and
interface-loss handling stayed unavailable or fail-closed only by disabling
features; UDP trackers could not be suppressed per torrent in 9.1.0. Rejected
by the stricter Phase 3 gate: it leaves required items unimplemented even
though small, testable patches exist.

### Option B - close what belongs in core and carry minimal vendored patches for engine internals (chosen)

Split each gap by the ladder:

- **Core/adapter work (step 1):** interface-drop kill switch and persistent
  transfer totals (SQLite migration V3), cumulative upload/download banking
  and per-peer rate derivation, proxy configuration enforcement, tracker edit
  validation, IPC/UI surfaces.
- **Small vendored patches (step 3):** three sibling crates from the same
  librqbit release line (`librqbit` 9.1.0, `librqbit-tracker-comms` 9.1.0,
  `librqbit-dualstack-sockets` 0.7.0) under `vendor/`, wired through
  `[patch.crates-io]`. Versions stay pinned to the published releases so the
  delta is explicit and reviewable.

### Option C - replace librqbit with another engine

Ladder step 4; requires human approval and a new `cxx` bridge (for example
libtorrent-rasterbar), multiplies cross-platform/Android cost, and discards
the verified Phase 1/3 adapter. Rejected.

### Option D - emulate missing data or hide unsupported controls

For example, fabricate peer flags/availability or expose a kill switch that
never triggers. Rejected: silent no-ops violate `AGENTS.md` §0.2 and §5.2.

## Decision

Adopt Option B. The engine stays librqbit 9.1.0; the patched crates are
compiled from `vendor/`, and `swarm-engine`, `swarm-core`, `swarm-store`,
`swarm-ipc`, and the UI consume the new behavior through the existing typed
seams.

### 1. Vendored patch set

`Cargo.toml` excludes `vendor` from the workspace and patches three crates:

```toml
[patch.crates-io]
librqbit = { path = "vendor/librqbit" }
librqbit-tracker-comms = { path = "vendor/librqbit-tracker-comms" }
librqbit-dualstack-sockets = { path = "vendor/librqbit-dualstack-sockets" }
```

The vendor directories are the published crate sources plus the deltas below.
Upstream librqbit's `webui/` directory (83 files; the React web UI for rqbit's
built-in HTTP server) was removed from `vendor/librqbit` on 2026-12-29: verify
with `git grep webui` and `cargo tree --workspace -e features -i librqbit` that
Swarm enables only `rust-tls` and `http-api-client` and never the `webui`
feature, so no build or target references those files. The `webui` Cargo
feature remains upstream-defined but is intentionally unsupported in the
vendored copy and must not be enabled; Swarm's UI is Svelte 5 under
`apps/app/ui`. This does not change the patched source deltas below.
`Cargo.toml` package versions are unchanged; `Cargo.lock` changes only the
source/checksum entries for these three crates and adds the Windows-only
`windows` 0.62 dependency to `librqbit-dualstack-sockets`. Tooling excludes
`vendor/` from hygiene, secret, Prettier, ESLint, and pre-commit Clippy scans;
the crates are not workspace members, so their own unit-test targets are not
run, but they are compiled into every build and exercised through
`swarm-engine` integration tests and the real desktop verification.

| Crate                        | Version | Changed files                                    | Delta                                          | Purpose                                                                                                                                                                       |
| ---------------------------- | ------- | ------------------------------------------------ | ---------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `librqbit`                   | 9.1.0   | 11 source files                                  | +452 / -81                                     | Proxy fail-closed checks and SOCKS dialing, priority tiers, peer stats/flags, piece availability, tracker status plumbing, create-torrent private flag and piece-boundary fix |
| `librqbit-tracker-comms`     | 9.1.0   | `src/tracker_comms.rs`                           | +224 / -41                                     | Tracker status store, fail-closed UDP disable under proxy, sanitized status errors                                                                                            |
| `librqbit-dualstack-sockets` | 0.7.0   | `src/bind_device.rs`, `src/lib.rs`, `Cargo.toml` | +240 / -10, +1 / -1, plus 9 `Cargo.toml` lines | Windows `BindDevice` and `interface_operational` probe, `primary_ip` accessor                                                                                                 |

#### 1.1 `librqbit` 9.1.0

- **Proxy fail-closed (`session.rs`, `stream_connect.rs`):** `Session::new_with_opts`
  now returns an error if a proxy is configured together with an incoming
  listener, DHT, or local service discovery. The HTTP `reqwest` client keeps
  the proxy and still applies interface binding (`.interface(name)` on Unix,
  `.local_address(primary_ip)` on Windows). `udp_tracker_client` becomes
  `Option<UdpTrackerClient>` and is `None` whenever a proxy is configured.
  The SOCKS connector resolves only the proxy hostname locally, opens the TCP
  socket through `librqbit_dualstack_sockets::tcp_connect` with the configured
  `bind_device`, runs the SOCKS5 handshake on that socket through
  `tokio_socks` (`connect_with_socket` / `connect_with_password_and_socket`),
  and returns before the direct TCP/uTP paths. Peer targets are already
  `SocketAddr` values, so no target hostname is resolved locally. Proxy
  credentials remain rejected by Swarm's validation, so they never enter
  persisted settings.
- **File priority tiers (`session.rs`, `torrent_state/mod.rs`,
  `torrent_state/live/mod.rs`, `session_persistence/*`):** adds
  `FilePriority { Skip, Low, Normal, High }` (serde `snake_case`),
  `AddTorrentOptions::file_priorities`, and `ManagedTorrent` /
  `Session::update_file_priorities`. Selected files are fetched in tier order
  (High, Normal, Low) then relative filename; `Skip` files are removed from
  `only_files`. `update_only_files` keeps tiers consistent (deselected ->
  `Skip`, reselected -> `Normal`), live updates reorder priorities without
  resetting the chunk tracker, and session persistence stores/restores
  `file_priorities` with a serde default for old state files.
- **Tracker status plumbing (`session.rs`, `torrent_state/mod.rs`, `lib.rs`):**
  creates a per-torrent `TrackerStatusStore` and shares it with
  `ManagedTorrentShared` and every tracker-communications instance, exported
  with the tracker status types.
- **Peer stats and protocol flags (`torrent_state/live/mod.rs`,
  `torrent_state/live/peer/mod.rs`, `torrent_state/live/peer/stats/snapshot.rs`):**
  `PeerStats` exposes `incoming`, `seeder`, `pieces_have`, `pieces_total`,
  `am_choking` (always false: the client never chokes peers), `am_interested`,
  `peer_choking`, and `peer_interested`. `LivePeerState` records inbound
  direction, interest sent, and choke state; flow control and the snapshot
  share `i_am_choked`, and `NotInterested` is processed instead of ignored.
- **Piece availability (`torrent_state/live/mod.rs`, `torrent_state/mod.rs`):**
  `TorrentStateLive::piece_availability` counts, per piece, how many connected
  peers advertise it in their bitfields; `ManagedTorrent::piece_availability`
  returns `None` when the torrent is not live. Peer bitfields are bit-rounded
  to whole bytes (for example 97 pieces occupy a 104-bit `BitBox`), so the
  count iterates only the first `total_pieces` bits instead of requiring an
  exact bit-length match.
- **In-place per-torrent rate limits (Phase 5 amendment, `session.rs`,
  `torrent_state/mod.rs`, `torrent_state/live/mod.rs`,
  `torrent_state/live/web_seed.rs`):** the per-torrent `Limits` object moved
  from `TorrentStateLive` into `ManagedTorrentShared.ratelimits` so a live
  torrent can be re-limited without re-adding it. `ManagedTorrent` gains
  `set_ratelimits(&self, limits: LimitsConfig)`; `Session::add` seeds the
  shared limits from the add options. Previously `torrent_set_rate_limits`
  called `Engine::readd`, which tore down the active stream and stalled
  streaming playback. `swarm-engine` now stores `TorrentRecord.rate_limits` as
  a `RwLock<RateLimits>` and applies changes in place, while a real re-add
  (tracker edit) still seeds the remounted torrent with the current limits.
  Verified by `swarm-engine` integration test
  `open_stream_survives_per_torrent_rate_limit_change` in
  `crates/swarm-engine/tests/download.rs`.
- **Create-torrent private flag and trailing-piece fix
  (`create_torrent_file.rs`, `http_api/handlers/torrents.rs`):**
  `CreateTorrentOptions::private` is written to the BEP 27 `private` info key
  (`1` when true) instead of hardcoded `false`; the HTTP API option is kept
  consistent. The creator flushes a trailing partial piece only when
  `remaining_piece_length < piece_length`, preventing a phantom empty piece
  when the payload ends exactly on a piece boundary and preserving buffered
  bytes when the last file is empty.

#### 1.2 `librqbit-tracker-comms` 9.1.0

- Adds `TrackerAnnounceState { Disabled, Announcing, Working, Error }`,
  `TrackerStatus { url, state, message, updated_at_ms }`, and
  `TrackerStatusStore` (a `BTreeMap` keyed by URL behind a lock; messages are
  sanitized to at most 240 characters with control characters replaced).
- `TrackerComms::start` takes `Option<UdpTrackerClient>`. HTTP(S) and runnable
  UDP trackers start as `Announcing`; UDP trackers with no client (proxy mode)
  are recorded as `Disabled` with `disabled_for_proxy` **before** DNS or any
  socket work and are not scheduled. HTTP failures map to stable tokens
  (`timeout`, `dns_lookup_failed`, `request_failed`, `http_status_<code>`,
  `tracker_failure: <sanitized reason>`, `invalid_response`), and success
  records `Working`. UDP monitors record `dns_lookup_failed`, `timeout`,
  request failure, and `Working` with the same token vocabulary.
- Because the HTTP client passed into tracker communications is the proxied
  `reqwest` client, tracker HTTP announces follow the proxy.

#### 1.3 `librqbit-dualstack-sockets` 0.7.0

- **Windows bind device:** `BindDevice::new_from_name` resolves the Windows
  interface by friendly name (case-insensitive) through `network-interface`,
  stores the interface index and a primary non-loopback IPv4-preferred (else
  IPv6) address. `BindDevice::primary_ip()` exposes that address for HTTP
  clients that cannot select an interface. `bind_sref` sets `IP_UNICAST_IF`
  (network byte order) and `IPV6_UNICAST_IF` (host byte order) through
  `setsockopt` on the socket, trying the address family first and failing with
  the OS error if neither option applies. The `unsafe` FFI is confined to
  this vendored crate; the Windows-only `windows` dependency supplies the
  Win32 API bindings.
- **Operational probe:** `interface_operational(name)` uses
  `GetAdaptersAddresses` + `IfOperStatusUp` on Windows and `getifaddrs`
  (`IFF_UP` and `IFF_RUNNING`) on Unix. Unknown interfaces and OS errors return
  `Err`; `swarm-engine` maps any error to `false` so the kill switch fails
  closed.

### 2. Adapter, core, IPC, and UI behavior

- **Proxy:** `swarm-engine` validates proxy URLs (only `socks5://` or
  `socks5h://`, explicit host and port, no credentials, no path/query/fragment,
  at most 2,048 bytes, no whitespace/control characters) and, when one is set,
  forces `listen: None` (so TCP, uTP, incoming connections, and UPnP are off),
  `dht: None`, and `disable_local_service_discovery: true`. The vendored
  session rejects any regression that leaves one of those enabled. HTTP(S)
  trackers and URL metadata fetches use proxied `reqwest` clients (the
  `reqwest` `socks` feature is enabled); `socks5h://` resolves target names at
  the proxy, while plain `socks5://` resolves them locally by URL-scheme
  definition. UDP trackers report `Disabled`/`disabled_for_proxy` and are
  never contacted. The UI supporting text recommends `socks5h://` for
  proxy-side DNS.
- **File priorities:** `AddOptions::file_priorities` conflicts with an
  explicit `FileSelection::Selected` (`priority_conflict`) and must match the
  file count (`priority_count`). Runtime `set_file_priorities` validates count,
  updates engine selection/tiers, and persists through the handle and session
  persistence; tracker edits, rate-limit re-adds, force rechecks, and restarts
  preserve the tiers. `TorrentFile.priority` is exposed through the engine,
  core, IPC, and UI (Add dialog and Files tab); `Skip` files are unselected.
- **Tracker status:** the adapter exposes `tracker_statuses`; the core and
  Tauri command return `TrackerStatusDto { url, state, message,
updated_at_ms }` alongside tracker URLs. The UI renders per-tracker state
  and maps the stable message tokens to localized text (falling back to a
  generic failure sentence, never showing raw tracker prose). A tracker edit
  re-adds the torrent and therefore starts a fresh status store.
- **Peers and pieces:** `PeerSnapshot`/`PeerDto` include connection direction,
  seeder flag, pieces have/total, the four BEP 3 interest/choke flags, and
  per-peer down/up rates derived in the adapter from successive counter
  snapshots (minimum 250 ms sampling interval, counter reset/reuse restarts at
  zero, stale peers pruned). `PieceMap`/`PieceMapDto` include a per-piece
  availability count vector. The details sheet shows flags, progress, rates,
  availability shading/text/legend.
- **Persistent totals:** SQLite migration V3 adds
  `torrents.uploaded_bytes` and `torrents.downloaded_bytes` (NOT NULL,
  default 0, non-negative check); `Store::set_transfer_totals` updates them.
  The adapter banks live uploaded bytes and downloaded bytes
  (`live.snapshot.downloaded_and_checked_bytes`) into per-record bases across
  pause/re-add/recheck boundaries. The core restores persisted bases on
  startup, adds them to engine counters, persists changed totals during each
  finalize and on shutdown (sampling first), and uses cumulative
  `downloaded_bytes` as the ratio denominator and global downloaded total. The
  Downloaded detail value comes from the cumulative counter. Existing rows
  start at zero because earlier builds did not record totals. Selected
  progress is recomputed from the have-piece bitfield per selected file so a
  piece straddling a selected and a skipped file cannot count the skipped tail
  or push progress past 100%; cumulative downloaded bytes still count the
  payload actually transferred, so `downloaded_bytes` can legitimately exceed
  the selected total by the skipped tail of a shared boundary piece.
- **Kill switch:** `NetworkSettings.kill_switch` requires
  `bind_device_name` (`InvalidInput { field: "kill_switch", rule:
"interface_required" }`); empty/whitespace interface values normalize to
  `None`. On every core sample while enabled, `interface_operational` is
  queried; unknown interfaces or errors count as down. When down, the core
  pauses every active torrent (a pause failure marks the torrent failed),
  suppresses queue/goal reconciliation and any pending resume, and reports
  active rows as paused. When the interface returns, the kill switch clears,
  queue reconciliation runs, and torrents that were active and paused by the
  kill switch resume; torrents the user paused stay paused. Toggling settings
  triggers an immediate finalize.
- **Windows interface binding:** `bind_device_name` is accepted on Linux,
  macOS, and Windows (the old `platform_unsupported` rule is gone). The engine
  passes it to librqbit, which applies the vendored `BindDevice` to peer/uTP,
  tracker, UPnP, and DNS sockets. On Windows the engine also builds the HTTP
  clients (tracker/URL fetch and engine HTTP) bound to the interface's primary
  address and fails startup with `bind_device_name`/`unavailable` or
  `no_primary_ip` when the interface or address is missing.
- **Private torrents:** `CreateTorrentRequest.private` flows through IPC to
  the patched creator and the Create Torrent dialog exposes a Private torrent
  checkbox (BEP 27; changes the info hash and disables DHT/PEX/LSD for that
  torrent in the engine).

### 3. Rebase plan and upstream links

The patch surface is kept deliberately small and tracked per gap. To upgrade
librqbit (or a sibling crate):

1. Pick the target published version and replace the corresponding `vendor/`
   directory with that release's crate source. Keep package versions in
   `vendor/*/Cargo.toml` equal to the upstream release.
2. Re-apply only the patch hunks whose feature is still missing upstream
   (linked below). Drop each patch once upstream provides an equivalent API
   and adapt `swarm-engine` to it in the same change.
3. For any new dependency added to a vendored crate, keep it target-specific
   and minimal (as with the Windows-only `windows` crate), and confirm
   `cargo deny --offline check` and `cargo audit --no-fetch` (online in CI)
   remain clean.
4. Run the full gate: workspace fmt/clippy/tests, `swarm-engine` tests
   `proxy`, `phase3_gaps`, `management`, `download`, `lifecycle`, `persistence`,
   `safety`; core tests (kill switch, totals, priorities, trackers);
   bindings check; hygiene/secrets; UI tests/e2e; then the real Windows
   desktop proxy/kill-switch/binding checks. Update the delta table in this ADR
   and `Cargo.lock`.

Upstream references (checked for ADR-0002 on 2026-12-27):

- File priorities: https://github.com/ikatson/rqbit/pull/744 and
  https://github.com/ikatson/rqbit/pull/762 (open at the time of ADR-0002).
- Peer stats/progress and piece availability:
  https://github.com/ikatson/rqbit/issues/643 and
  https://github.com/ikatson/rqbit/pull/574 (open).
- Create-torrent options, including the private flag:
  https://github.com/ikatson/rqbit/pull/750 (open).
- Tracker announce status and Windows bind device had no upstream PR number
  recorded in ADR-0002; both are small candidates to submit upstream.
- Out of scope here and still governed by ADR-0002: MSE/PE encryption
  (https://github.com/ikatson/rqbit/pull/633), v2/hybrid torrents
  (https://github.com/ikatson/rqbit/pull/748), web seeds
  (https://github.com/ikatson/rqbit/pull/739), rarest-first
  (https://github.com/ikatson/rqbit/pull/732), and proxy UDP support (SOCKS5
  UDP ASSOCIATE is not implemented in the pinned release; UDP trackers are
  disabled fail-closed instead).

### 4. Risks, costs, and explicit risk assessment

- **No privacy, security, or data-loss risk is accepted.** Proxy mode fails
  closed before DNS/socket creation for every transport that cannot traverse
  the proxy, the vendored session enforces the invariant, proxy credentials
  are rejected, tracker error text is sanitized to bounded tokens, the kill
  switch treats unknown/error interface state as down, and `swarm-core` keeps
  `unsafe_code = "forbid"` with the only new `unsafe` FFI isolated to the
  vendored Windows socket binding.
- **Maintenance cost (technical, not privacy/security/data loss):** three
  vendored crates must be rebased at each upgrade (about 1,060 changed lines
  across them) and are not covered by workspace lint/test jobs. The adapter
  integration tests, the proxy/gap suites, and the real desktop pass are the
  regression net; the rebase plan above bounds the effort.
- **Bounded accounting lag (not data loss):** transfer totals are persisted
  each sampling tick and at shutdown; an abrupt process kill can lose at most
  the unpersisted final sample of byte counters. Files, torrent rows, and all
  previously persisted totals are unaffected. Pre-V3 rows start at zero
  because earlier builds did not record totals.
- **Platform notes:** Linux/macOS use the existing `SO_BINDTODEVICE` /
  `IP_BOUND_IF` path; Windows uses `IP_UNICAST_IF`/`IPV6_UNICAST_IF` plus
  primary-address HTTP binding because Windows has no `SO_BINDTODEVICE`
  equivalent. The kill switch runs on the core sampling loop (250 ms) and
  relies on the OS interface binding for hard containment between samples.
  `socks5://` resolves tracker/metadata hostnames locally by definition; users
  who need proxy-side DNS choose `socks5h://` (recommended in the UI).
- **Behavioral changes:** the private flag changes a created torrent's info
  hash; `Downloaded` and ratio now use cumulative payload bytes rather than
  selected-size progress; tracker status messages are stable tokens rather
  than raw tracker prose; session persistence files gain an optional
  `file_priorities` field and old files restore as all-`Normal`/`Skip` from
  `only_files`.
- **Positive:** every deferred Phase 3 item is implemented or explicitly
  disabled fail-closed, the info hash of created torrents honours BEP 27,
  tracker edits and per-torrent limit changes still preserve progress/tiers,
  per-torrent limit changes apply in place without interrupting active streams
  (Phase 5 amendment), and the proxy/interface controls have executable proofs
  rather than documentation-only caveats.

## Evidence and sources

- Vendored patches: `vendor/librqbit/src/{create_torrent_file.rs,lib.rs,session.rs,stream_connect.rs,http_api/handlers/torrents.rs,session_persistence/{json.rs,mod.rs},torrent_state/{mod.rs,live/mod.rs,live/peer/mod.rs,live/peer/stats/snapshot.rs}}`,
  `vendor/librqbit-tracker-comms/src/tracker_comms.rs`,
  `vendor/librqbit-dualstack-sockets/{Cargo.toml,src/{bind_device.rs,lib.rs}}`.
- Adapter/core/store/ipc/UI:
  `crates/swarm-engine/src/{config.rs,engine.rs,error.rs,lib.rs,types.rs}`,
  `crates/swarm-engine/tests/{phase3_gaps.rs,proxy.rs,management.rs}`,
  `crates/swarm-core/src/{core.rs,core_tests.rs,events.rs,goals.rs,lib.rs,settings.rs}`,
  `crates/swarm-core/tests/phase3_e2e.rs`,
  `crates/swarm-store/src/{migrations.rs,model.rs,sqlite.rs,store.rs}`,
  `crates/swarm-ipc/src/torrent.rs`,
  `apps/app/src-tauri/src/ipc.rs`, `apps/app/src-tauri/tests/ipc_roundtrip.rs`,
  `apps/app/ui/src/lib/{features/torrents,features/settings,ipc,i18n}/`,
  `apps/app/ui/e2e/phase3.spec.ts`.
- Proxy proof: `crates/swarm-engine/tests/proxy.rs` (live loopback SOCKS5
  proxy, proxy-only DNS suffix, UDP trap asserting zero datagrams, no listener,
  proxied tracker/peer/URL flows, and direct backend refusal tests for
  proxy + listener/DHT/LSD).
- Gap proofs: `crates/swarm-engine/tests/phase3_gaps.rs` (private flag,
  priority tiers initial/runtime/persist/restart, skipped boundary-piece
  progress consistency, peer flags/rates/availability, tracker status
  working/error/reset), plus `swarm-core` tests for kill switch,
  persistent totals, priority/tracker forwarding, and `swarm-store` V3
  migration tests.
- Real desktop evidence: `docs/reviews/phase-3/README.md` and logged
  launches under `docs/reviews/phase-3/logs/`.
- Phase 4 extension: ADR-0015 adds the BEP 19 web-seed port from upstream PR
  #739 on top of these patches and vendors `librqbit-core` 9.1.0 for the
  `url-list`/`ws=` metadata fields. Follow its rebase plan together with this
  one.
