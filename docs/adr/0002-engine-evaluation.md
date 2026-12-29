# ADR-0002: Adopt librqbit 9.1.0 as the torrent engine, with documented gaps

- **Status:** Accepted
- **Date:** 2026-12-27
- **Deciders:** Engineering agent (spike measurements and recommendation); project owner (D3 fixes librqbit; go/no-go recorded here)
- **Related tasks:** T0.2, T3.1–T3.6
- **Related ADRs:** ADR-0001, ADR-0003 … ADR-0007, ADR-0013

## Context

D3 fixes librqbit as the torrent engine behind the `TorrentEngine` seam (TASK.md
§3.2). The Phase 0 gate needs evidence that the library covers the features in
TASK.md §5, that its performance and crash behaviour are acceptable, and that it
cross-compiles for Android. T0.2 therefore builds a throwaway harness around
librqbit 9.x (`spikes/engine/`, a standalone crate outside the Cargo workspace, not
shipped) and records the results here.

Pinned versions and environment:

- **librqbit 9.1.0** (crates.io, published 2026-10-29; latest at evaluation time),
  with `librqbit-core 9.1.0`, `librqbit-utp 0.7.0` (latest release, 2026-02-14),
  `librqbit-upnp 9.1.0`, `librqbit-dualstack-sockets 0.7.0`, and
  `librqbit-peer-protocol 9.1.0`.
- **Host:** Windows 11 Home 10.0.26300, AMD Ryzen 7 8845HS (8 cores / 16 threads),
  15.3 GB RAM, Rust 1.99.0. Android builds use NDK 28.2.13676358 and Rust target
  `aarch64-linux-android`.
- **Harness dependencies:** `librqbit = { version = "=9.1.0", default-features = false,
features = ["rust-tls", "http-api-client"] }` plus a direct `reqwest 0.13`
  (`default-tls`) for the Debian download. `default-tls` is rejected (see the Android
  section): it selects `sha1-crypto-hash` → `crypto-hash 0.3.4` → `openssl-sys`, which
  fails to cross-compile for Android without an OpenSSL installation for that target.
  `http-api-client` is enabled only to obtain the `http_api_types` module
  (`PeerStatsFilter`, details types) without compiling the `http-api` axum server; the
  HTTP server is never exposed (TASK.md §4).
- **Method:** five scenarios (`local`, `scale`, `persist`, `public`, `seed`) each write
  a JSON report and a log. The numbers below come from the release binary built from
  the final dependency set on 2026-12-27. Reports and logs are gitignored and were
  deleted after transcribing the numbers into this ADR; `spikes/engine/README.md`
  explains how to rebuild and rerun them.
- Paths such as `src/session.rs:700` refer to the `librqbit 9.1.0` source unless
  another crate is named.

## Options considered

### Option A — librqbit 9.1.0 as an embedded library (chosen)

D3 already fixes librqbit. The spike confirms it is a capable embedded engine: DHT,
trackers, magnets with metadata preview, uTP/TCP, IPv6, fastresume, per-torrent
persistence, streaming with cursor read-ahead, global and per-torrent limits, torrent
creation, blocklists, SOCKS5, UPnP forwarding, and an Android cross-compile all work.
The gaps are known and bounded: queueing/scheduling and seeding goals sit above the
engine; protocol features (MSE encryption, v2/web seeds, NAT-PMP, tail-first streaming)
need upstream work or a small patch; a Windows uTP bug already has an unreleased
upstream fix and a safe workaround.

### Option B — libtorrent-rasterbar through a `cxx` bridge (ladder step 4)

Feature-complete on paper (queue manager, encryption, v2, UPnP/NAT-PMP, piece
priorities). Rejected for v1: the Rust bindings are young (0.1.x/1.0, narrow coverage),
it adds a C++ build with Boost/OpenSSL to every target, and cross-compiling to Android
multiplies cost. It remains the last resort if librqbit becomes unviable.

### Option C — another Rust engine or an in-house engine

No other Rust BitTorrent library covers the required surface as completely, and
TASK.md §1.3 lists building an engine as a non-goal. Rejected.

## Decision

**Go on librqbit 9.1.0.** The engine is adopted as an embedded library (never the HTTP
server) with the following rules:

1. `swarm-engine` pins `librqbit = "=9.1.0"` with `default-features = false` and
   `features = ["rust-tls", "http-api-client"]` (add `watch = ["notify"]` only if the
   engine watch-folder is used). Never enable `http-api`; never expose an HTTP server.
2. `rust-tls` (rustls + aws-lc-rs through `sha1-ring`) is mandatory: it is what makes
   the `aarch64-linux-android` build work without OpenSSL. Revisit only if
   `aws-lc-sys` causes trouble on a target.
3. Default listener: `ListenerMode::TcpOnly` (librqbit's default) or `TcpAndUtp` with
   TCP fallback. Do not ship `UtpOnly` on Windows until a `librqbit-utp` release
   contains PR #4. If uTP-only is needed sooner, pin the patched commit and re-validate
   the Android build and harness scenarios.
4. Use engine primitives directly: pause/start, `only_files` / `update_only_files`,
   `overwrite: true` when resuming or seeding existing data, per-torrent `ratelimits`
   at add time, `Session::ratelimits.set_*_bps` for runtime global limits,
   `SessionPersistenceConfig::Json` with fastresume, `blocklist_url`,
   `bind_device_name` (Linux/macOS only), and the privacy switches `dht: None`,
   session-level `disable_trackers`, `disable_local_service_discovery`, and
   `ListenerMode::TcpOnly`. When the listener is reachable from the public swarm
   (DHT and/or trackers enabled), raise `ListenerOptions.max_pending_incoming_handshake_checks`
   above the default 256 (the harness uses 4096; see Engine findings).
5. `AddTorrentOptions.disable_trackers` is not used: it is a no-op in 9.1.0. Only the
   session-level flag disables trackers.
6. Force recheck is implemented in the adapter by forgetting the torrent while keeping
   files and re-adding it (persistence deletes `<info_hash>.bitv`, so the initial check
   hashes the data again). This is inferred from source and the no-fastresume run, and
   must be covered by a T1.2 integration test; an upstream `force_recheck()` API is the
   alternative if id churn or UI state make the workaround disruptive.
7. Gaps are handled by the ladder as listed in the matrix: queue, seeding goals,
   alt-speed schedule, labels/paths, completion actions, export/import, RSS,
   kill-switch, NAT-PMP, port check, and ipfilter.dat conversion live in `swarm-core`
   (step 1); per-file priorities, tail-piece streaming, runtime per-torrent limits,
   the create-torrent private flag, Windows interface binding, MSE encryption,
   UDP-tracker proxying, tracker inspection, v2/hybrid, web seeds, and super-seeding
   go upstream (step 2 — several already have open PRs). No gap requires step 4.
8. v1.0 scope: the engine covers the P0 engine features once `swarm-core` supplies
   queueing and the uTP workaround ships. Streaming relies on the cursor + 32 MiB
   read-ahead window; tail-piece priority is required before streaming leaves
   prototype (upstream PR first, localized patch as fallback). MSE encryption,
   proxy-complete UDP handling, and Windows interface binding are P1 and
   upstream-dependent; v2/hybrid and web seeds are P2 and not promised.
9. Re-run the harness scenarios at every librqbit upgrade; production regression tests
   belong in `swarm-engine`.
10. Do not rely on librqbit's retry timing for peers added by address. A failed
    outgoing peer is marked `Dead` and retried with exponential backoff (10 s minimum,
    ×6, up to 1 h, 24 h total; `peer/stats/atomic.rs:52-61`, `live/mod.rs:1349-1419`),
    so a single `initial_peers` entry can take minutes to recover. When adding a peer
    by address, raise the pending-handshake cap and re-inject the peer or recreate the
    attempt on timeout (the harness gives each local-seed attempt a fresh leecher
    session).

## Gap matrix

Verdicts: **Y** = works, measured (or explicitly marked source-verified); **Partial**
= part works or is platform-limited; **N** = absent; **core** = not an engine concern.
`?` is the hypothesis in TASK.md §5 that T0.2 had to resolve. Effort: **S** ≤ 1
engineer-day, **M** 2–5 days, **L** = multi-week or external schedule; estimates
include tests but not upstream review latency. Ladder steps refer to TASK.md §3.4.

### 5.1 Torrent management

| Feature (Pri)                                                                       | §5          | Verdict                                                                                                   | Evidence (librqbit 9.1.0)                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Ladder step + effort                                                                                                                                                                                                                                              |
| ----------------------------------------------------------------------------------- | ----------- | --------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Add via .torrent file, magnet link, URL                                             | P0 Y        | **Y**                                                                                                     | `AddTorrent::from_bytes` / `from_url` / `from_file`; URL add 5 ms, complete 69 ms, 3 files SHA-256 verified; local magnet add + verify 46 ms. Drag-drop and clipboard detection are UI/core.                                                                                                                                                                                                                                                                                              | None (UI work later).                                                                                                                                                                                                                                             |
| Magnet metadata preview; choose files/folder before start                           | P0 Y        | **Y**                                                                                                     | `AddTorrentOptions { list_only: true }` resolves metadata without downloading: local 2 ms; public Debian magnet 3,682 ms, 614 peers seen (157 IPv6), info hash + 794,820,608 B file matched. File choice at add (`only_files`, `only_files_regex`, measured) or later (`update_only_files`, measured); `output_folder` / `sub_folder` per add.                                                                                                                                            | None.                                                                                                                                                                                                                                                             |
| Pause / resume / remove (with or without data) / force recheck                      | P0 Y/?      | **Partial** — pause, resume, remove Y; force recheck **N**                                                | Pause froze progress at 786,432 B for 1.2 s; resume completed and verified. `api_torrent_action_forget` kept files, `api_torrent_action_delete` removed them. No recheck/force-hash API in source. Initial check hashes files when `.bitv` is absent: no-fastresume restart read 537,035,205 B (8,209 ops) in 619 ms for 512 MiB; fastresume restart read 492,997 B in 15 ms.                                                                                                             | Recheck: step 1 adapter workaround (forget keep-files + re-add; `json.rs:189-272` deletes `.bitv`), **S** (0.5–1 d incl. T1.2 test). Optional step 2 upstream `force_recheck()`, S–M.                                                                             |
| Per-file select and priority (skip/low/normal/high)                                 | P0/P1 ?     | **Partial** — select Y; priority tiers **N**                                                              | `only_files: [1]` fetched only `b.bin` (24 ms); `Session::update_only_files(&handle, {2})` switched to `c.bin` (126 ms, files verified). `FilePriorities` is a crate-private `Vec<usize>` (`type_aliases.rs:17`); `TorrentStateLive::new` orders it by sorting file paths (`live/mod.rs:246-259`, upstream comment says it should be configurable). Queue walk is `chunk_tracker.rs:236-248`. No tier API. Upstream PRs #744 (priority levels 0–7) and #762 (caller-set file order) open. | Skip/select: none. Tiers: v0.1 ships skip only; P1 via step 1 tiered `update_only_files` best-effort emulation (M, 1–2 d; cannot reorder pieces within a file) or step 2 upstream #744/#762 (review-bound), else step 3 small patch (M, 2–4 d incl. rebase plan). |
| Queue: max active downloads/seeds, order, force-start                               | P0 N → core | **N** → core                                                                                              | No queue/scheduler options; unpausing 500 torrents started all 500 (1,003 ms). `paused: true` at add plus pause/start actions are sufficient primitives.                                                                                                                                                                                                                                                                                                                                  | Step 1 `swarm-core` scheduler, **M** (2–3 d).                                                                                                                                                                                                                     |
| Global and per-torrent rate limits; alternative-speed schedule                      | P0/P1 Y/?   | **Partial** — global runtime Y; per-torrent add-time Y; runtime per-torrent **N**; schedule **N**         | Global `Session::ratelimits` (`Limits`) has `set_download_bps` / `set_upload_bps`: 256 KiB/s → 1 MiB/s at 546 ms (getter returned 1,048,576 immediately, download completed 2,198 ms), cleared to `None`. Per-torrent `AddTorrentOptions.ratelimits` = 512 KiB/s completed in 5,060 ms (0.50 MiB/s measured). Per-torrent `Limits` lives in private `TorrentStateLive.ratelimits` (`live/mod.rs:216,266`), no setter/getter on `ManagedTorrent`.                                          | Schedule: step 1 core, **S–M** (1–2 d) for global limits. Per-torrent runtime changes: step 2 upstream setter (S–M) or step 1 forget + re-add with new limits (fastresume restores pieces, id churn); defer per-torrent alt-speed.                                |
| Seeding goals: ratio and time limit, then pause/remove                              | P1 N → core | **N** → core                                                                                              | No ratio/time goal support. `TorrentStats` exposes `uploaded_bytes`, `total_bytes`, `finished`; pause/forget/delete actions exist.                                                                                                                                                                                                                                                                                                                                                        | Step 1 core, **S–M** (1–2 d) evaluating stats at 2–4 Hz.                                                                                                                                                                                                          |
| Labels / categories / save-path rules; incomplete vs complete dir; move on complete | P1 core     | **core**                                                                                                  | Engine only takes `output_folder` / `sub_folder` per add; no labels or path rules.                                                                                                                                                                                                                                                                                                                                                                                                        | Step 1 core, **M** (2–3 d) orchestration; engine `output_folder` per add and `overwrite: true`.                                                                                                                                                                   |
| Completion actions: notification, open folder, optional run program                 | P1 core     | **core**                                                                                                  | `finished` state, `wait_until_completed`, stats polling.                                                                                                                                                                                                                                                                                                                                                                                                                                  | Step 1 core, **S** (1 d).                                                                                                                                                                                                                                         |
| Create torrent (files/folder, trackers, private flag, piece size)                   | P1 Y        | **Partial** — files/folder, trackers, explicit piece size Y; auto piece size, private flag, comment **N** | `CreateTorrentOptions { name, trackers, piece_length }` (`create_torrent_file.rs:16-21`); harness created single-file, multi-file, and explicit-piece-length torrents and seeded them. `private: false` hardcoded (`:175`), `comment: None` (`:232`), `choose_piece_length` always returns 2 MiB (`:50-52`). Upstream PR #750 (v1/v2/hybrid, tiers, web seeds, private, source, progress, cancellation) open.                                                                             | Auto piece size: step 1 core passes explicit `piece_length` (**S**, 0.5 d). Private flag/comment: step 2 upstream small PR (**S**, 0.5–1 d + review) or step 1 core re-encode of the info dict with new info hash (**M**, 1–2 d).                                 |
| Watch folder for .torrent files (desktop)                                           | P1 Y        | **Y** (source-verified, not exercised)                                                                    | `Session::watch_folder(&Path)` (`watch.rs:189`) behind non-default `watch = ["notify"]` feature (`lib.rs:82`); recursive notify watcher for `.torrent` and `.magnet`, validates and adds with default options.                                                                                                                                                                                                                                                                            | None; enable feature (**S**, 0.5 d) or step 1 core watcher for app options (1 d).                                                                                                                                                                                 |
| Export/import settings and torrent list                                             | P2 core     | **core**                                                                                                  | Engine persistence (session.json + `.bitv`) is internal and not a stable interchange format.                                                                                                                                                                                                                                                                                                                                                                                              | Step 1 core, **S–M** (1–2 d).                                                                                                                                                                                                                                     |
| RSS auto-download rules                                                             | P2 core     | **core**                                                                                                  | —                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | Step 1 core, **M** (2–3 d).                                                                                                                                                                                                                                       |

### 5.2 Network and privacy

| Feature (Pri)                                                            | §5     | Verdict                                                                                                                       | Evidence (librqbit 9.1.0)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Ladder step + effort                                                                                                                                                                                                                                                                                                                |
| ------------------------------------------------------------------------ | ------ | ----------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Listen port (random/fixed), UPnP/NAT-PMP mapping, port-check hint        | P0 Y/? | **Partial** — random Y, fixed Y (source-verified), UPnP Y (source-verified, router untested), NAT-PMP **N**, port check **N** | `ListenerOptions { mode, listen_addr, announce_port, enable_upnp_port_forwarding, ipv4_only, utp_opts, max_pending_incoming_handshake_checks }` (`listen.rs:57-66`); default `[::]:0` and UPnP off (`listen.rs:68-84`); ephemeral ports observed (e.g. 0.0.0.0:54170 public run, 127.0.0.1:49826 local seeder). UPnP: enabling the flag with `announce_port` spawns `task_upnp_port_forwarder` (`session.rs:855-863`) → `librqbit_upnp::UpnpPortForwarder::new(vec![port], None, bind_device)?.run_forever()` (`session.rs:1023-1028`). No NAT-PMP or port-check code anywhere in the librqbit crates. UPnP IGD v2 (WANIPConnection:2) is only in open PR #614 / issue #612.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Fixed port: config only. UPnP: enable flag + human router verification (**S**). NAT-PMP: step 1 core using `Session::announce_port()` (**M**, 2–3 d) or step 2 upstream. Port-check hint: step 1 core, user-triggered only (**S–M**, 1–2 d).                                                                                        |
| DHT, PEX, LSD, uTP, IPv6                                                 | P0 Y/? | **Partial** — DHT Y, PEX Y (no off switch), LSD Y (source-verified), IPv6 Y, uTP Y with Windows defect                        | DHT: `SessionOptions.dht: Option<DhtSessionConfig>` (None disables; `api_dht_stats` / `api_dht_table`); public magnet preview found 614 peers (157 IPv6) in 3.68 s. PEX: `ut_pex` sent every 60 s (`PEX_MESSAGE_INTERVAL`, `live/mod.rs:931`, `:922`, enabled when not private `:1191`; receive `:2037`), no toggle in session/connection/add options. LSD: `disable_local_service_discovery` (default false, `session.rs:481,514`), not live-observed. IPv6: `[::1]` TCP loopback completed 3 MiB in 30 ms; the public metadata preview listed 157 IPv6 peers and the public download session's TCP v6 had 86 successes in 240 attempts (uTP v6 0/145). uTP: loopback UtpOnly completed in 228 ms over `utp`. **Windows bug:** after 2.2 s of a dead UDP peer, a `UtpOnly` leecher never recovered (5 s timeout, 0 B, dead peers only) and logged `error accepting uTP: dispatcher dead`; a `TcpAndUtp` leecher with TCP enabled fell back and completed in 876 ms. Cause: `librqbit-utp 0.7.0` ends the dispatcher on Windows per-datagram `recv_from` errors; fixed by merged, unreleased `librqbit-utp#4` (2026-09-28); DHT equivalent fixed in `rqbit#690`; open follow-ups `rqbit#783`, `#784`. | DHT/PEX/LSD/IPv6: none. uTP: step 2 upstream (already merged; wait for release or pin patched rev — **S**, 0.5–1 d + Android check); default workaround `TcpOnly` / `TcpAndUtp` (**0**). Do not offer UtpOnly on Windows yet.                                                                                                       |
| Protocol encryption (prefer/require/off)                                 | P1 ?   | **N**                                                                                                                         | Case-insensitive search for encrypt/rc4/arc4/obfuscat/MSE/Diffie across all `librqbit*` crates matches only a uTP close-reason string (`librqbit-utp/src/raw/ext_close_reason.rs:38`). No handshake or option. Upstream issue #617 open (2026-06-29); PR #633 "feat(mse): Message Stream Encryption (MSE) support" open since 2026-08-19.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | Step 2 upstream (wait for/review PR #633; protocol feature, not a small vendored patch), **L** / external schedule. v1 UI exposes only "off" with a capability flag until merged.                                                                                                                                                   |
| SOCKS5 proxy (incl. proxy for peers/trackers)                            | P1 Y   | **Partial** (source-verified, not live-tested)                                                                                | `ConnectionOptions.proxy_url` (`stream_connect.rs:36-48`); accepts `socks5://` and `socks5h://` with optional user:password; reqwest client uses `reqwest::Proxy::all` (`session.rs:700-717`) for HTTP (HTTP trackers, URL fetch, blocklist); peer connections use the SOCKS connector (`session.rs:737`, `stream_connect.rs:132-157,230`). Not proxied: DHT UDP and the UDP tracker client (`UdpTrackerClient::new(token, bind_device)`, `session.rs:768`); no SOCKS UDP ASSOCIATE.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | Peers + HTTP trackers: none (live test still needed, **S**). Privacy-complete: step 2 upstream proxy UDP trackers or skip `udp://` under proxy and disable DHT (**M**, 2–4 d + review). Interim step 1: force `dht: None` when proxy is set; UDP-tracker traffic cannot be suppressed per torrent in 9.1.0 (documented limitation). |
| Bind to network interface + "pause if interface drops" (VPN kill-switch) | P1 ?   | **Partial** — Linux/macOS bind Y (not exercised), Windows **N** (measured), kill-switch **N**                                 | `SessionOptions.bind_device_name` (`session.rs:431-432`) applies to DHT, BT sockets, trackers, LSD and reqwest (`session.rs:590-630,722,768,778,859`); Linux `SO_BINDTODEVICE`, macOS `IP(V6)_BOUND_IF`. On Windows: `error creating bind device Ethernet: binding to device is not supported on your OS` (`librqbit-dualstack-sockets 0.7.0`, `error.rs:45`). No interface monitoring or auto-pause.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 | Kill-switch: step 1 core (**M**, 2–3 d per desktop OS; watch interface/route events, pause all torrents when the bound interface disappears). Windows bind: step 2 upstream (**L**, 3–5 d + review) or document as unsupported on Windows in v1.                                                                                    |
| IP blocklist import (ipfilter.dat / PeerGuardian formats)                | P2 ?   | **Partial** — PeerGuardian/eMule Y, ipfilter.dat **N**, peers only                                                            | `SessionOptions.blocklist_url` / `allowlist_url` (`session.rs:468-469,746-762`); `IpRanges::load_from_url` accepts `file://` and HTTP(S), detects gzip magic (`ip_ranges.rs:61-108`), parses `name:start-end` IPv4/IPv6 lines, `#` comments (`:154-168`), interval-tree lookup (`:141`); filters incoming (`session.rs:924-936`) and outgoing peers. Measured with `local-block:127.0.0.1-127.0.0.1` via `file://`: 1 entry, 0 peers, 0 B, state live, tracker announces 11→15 (`tracker_still_contacted: true`). `ipfilter.dat` (`low - high , label`) is not parsed.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                | Step 1 core (**S**, 0.5–1 d): fetch/parse both formats, write a cached PeerGuardian-format file, pass `file://` URL; changing the list requires recreating the session. Optional step 2 upstream native ipfilter.dat + runtime setter (S–M).                                                                                        |
| BitTorrent v2 / hybrid, web seeds                                        | P2 N   | **N** (v2-only N; hybrid only v1 compatibility; web seeds N)                                                                  | `TorrentMetaV1` / `TorrentMetaV1Info` have only v1 fields (`torrent_metainfo.rs:47-120`; no `meta version`, `file tree`, `piece layers`, `pieces root`). Fifteen `V2*` error variants exist (`librqbit-core/src/error.rs:24-56`, from merged PR #562) but are constructed nowhere. Hybrid torrents load through their v1 compat info dict; PR #701 (duplicate `.pad/<length>` filenames) merged 2026-10-27. No `url-list` / web-seed code (grep = 0 hits). Upstream PRs #748 (v2/hybrid), #750 (create v1/v2/hybrid), #739 (BEP 19 web seeds) open since 2026-11-11; issues #70 and #546 open.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Step 2 upstream, **L/XL** (wait for #748 / #739; not a small vendored patch). Deferred beyond v1.0 (P2); core rejects v2-only magnets with a clear error.                                                                                                                                                                           |

### 5.3 Inspect

| Feature (Pri)                                                                                                                             | §5                        | Verdict      | Evidence (librqbit 9.1.0)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | Ladder step + effort                                                                                                                                                                                                                                                                   |
| ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------------- | ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Detail panes: general, files, peers (flags, client, speeds, progress), trackers (status, edit), pieces map and availability, speed graphs | P0 files/general, P1 rest | **Partial**  | **General/files Y:** `api_torrent_details` returns id, info hash, name, output folder, total pieces, files (name, components, length, included, attributes) and stats (`api.rs:531-560`). **Peers Partial:** `api_peer_stats` returns `PeerStats { counters, state, conn_kind, client_name }` (all/live filter); counters give bytes, chunks, pieces, attempts/errors, steal counts, timings — flags, progress % and per-peer availability are absent (rates derivable from counter deltas); issue #643 open. **Trackers Partial/N:** no tracker list, status or edit in `TorrentStats` / `TorrentDetailsResponse`; add-time custom trackers exist (`AddTorrentOptions.trackers`) and session-wide extras (`SessionOptions.trackers`); editing after add means forget-keep-files + re-add; announce status/errors are not exposed. **Pieces map Partial:** `api_dump_haves` returns the have-bitfield + piece count; availability (peer counts per piece) is absent (issue #643; PR #574 open for a piece-bitfield API). **Speed graphs:** not in engine; poll `TorrentStats.live` at 2–4 Hz. | Tracker edit via forget + re-add: step 1 core, **S** (1 d). Tracker status: step 2 upstream (**M**, 2–3 d + review). Peer flags/rates and speed history: step 1 core, **S** each (1 d). Piece availability: step 2 upstream (issue #643, **L**/uncertain); show have-map only in v0.1. |
| Global stats and speed history                                                                                                            | P1                        | **Y** / core | `api_session_stats` returns `SessionStatsSnapshot` (download/upload speeds, peer counts, connection attempts/successes/errors by TCP/uTP/SOCKS × v4/v6, counters, uptime); harness used it in local, public and scale scenarios.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | History: step 1 core ring buffers, **S** (1 d).                                                                                                                                                                                                                                        |
| Peer country (offline GeoIP)                                                                                                              | P2                        | **core**     | Peer IPs are keys of `api_peer_stats`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Step 1 core with a license-checked offline database, **S–M** (1–2 d).                                                                                                                                                                                                                  |

### 5.5 Streaming

| Feature (Pri)                                                                                                              | §5  | Verdict                                                | Evidence (librqbit 9.1.0)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | Ladder step + effort                                                                                                                                                                                                                                                 |
| -------------------------------------------------------------------------------------------------------------------------- | --- | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Stream a video file while downloading, with seeking; prioritizes pieces at the play cursor plus read-ahead and tail pieces | P0  | **Partial** — cursor + read-ahead Y; tail pieces **N** | `Api::api_stream(idx, file_id)` returns `FileStream` (`AsyncRead + AsyncSeek`). `TorrentStreams::queue` yields pieces from the current position over a fixed `PER_STREAM_BUF_DEFAULT = 32 MiB` in order (`streaming.rs:24-56`); `iter_next_pieces` interleaves active streams and shuffles their order (`streaming.rs:73-101`); this becomes `priority_pieces` in the picker (`live/mod.rs:1452-1455`). Measured (48 MiB file, 192 × 256 KiB pieces, 2 MiB/s): TTFB 5 ms, 4 MiB read 1,005 ms, pieces 0–14 arrived in order; seek to 40 MiB (piece 160) TTFB 254 ms, 1 MiB read 620 ms; after the seek pieces arrived strictly 160 → 191 (32/32), with tail piece 191 last (rank 32/32, 4,122 ms after the head at 269 ms); pre-window pieces 128–159 got zero arrivals; `window_tail_prioritized_before_window_others: false`. | Cursor + read-ahead: none. Tail-piece priority: step 2 upstream PR (**S–M**, 1–3 d + review; the harness streaming scenario is the regression test), fallback step 3 small vendored patch in `streaming.rs` + `live/mod.rs` (**M**, 2–3 d incl. CI and rebase plan). |
| Track selection as exposed by the active backend; external SRT/VTT/ASS beside the video                                    | P0  | **core / player**                                      | Out of engine scope. Engine serves file bytes through `FileStream` or the storage layer.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | T0.4 / T4.x.                                                                                                                                                                                                                                                         |
| Resume position, watched state, next-episode autoplay                                                                      | P1  | **core**                                               | Out of engine scope.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | Step 1 core + UI.                                                                                                                                                                                                                                                    |
| Picture-in-picture, casting, chapters, playback speed                                                                      | P2  | **core / player**                                      | Out of engine scope.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | Later.                                                                                                                                                                                                                                                               |
| "Open in external player" everywhere                                                                                       | P0  | **core**                                               | Serve the file from a loopback HTTP Range server in `swarm-core` over `api_stream` (or hand out the completed file path); do not enable librqbit's `http-api` server.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | Step 1 core (T4.x).                                                                                                                                                                                                                                                  |

### Other rows (not engine concerns)

5.4 Search (Prowlarr) is T0.5 and Phase 4; 5.6 App shell (tray, notifications,
foreground service, theming, layout, i18n, updates, log viewer) is core/UI/Tauri. None
of these rows depends on an engine feature.

## Measurements

### Local loopback scenarios (60.8 s, `local`)

All sessions bind to loopback and use an in-process HTTP tracker except where noted;
every completed download is verified with SHA-256.

| Scenario                         | Result                                                                                                                                                                                                                                                              |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Add via URL (`/multi.torrent`)   | Add returned in 5 ms; complete in 69 ms; 3 files matched expected SHA-256; 1 tracker announce.                                                                                                                                                                      |
| Magnet with live preview         | `list_only` preview in 2 ms (file `limited.bin`, 3,145,728 B, info hash matched, 1 peer seen); full magnet add + verified download in 46 ms.                                                                                                                        |
| Pause/resume + per-torrent limit | Per-torrent `ratelimits` 512 KiB/s at add; progress frozen at 786,432 B across 1,202 ms while paused; resumed and completed in 3,524 ms (total 5,060 ms); SHA-256 matched.                                                                                          |
| Global rate limit                | Started at 256 KiB/s; `session.ratelimits.set_download_bps(1 MiB/s)` at 546 ms; getter returned 1,048,576 immediately; completed at 2,198 ms (1,652 ms after change); `set_download_bps(None)` returned `None`. Slow start confirms the 256 KiB/s limit was active. |
| File selection                   | `only_files: [1]` downloaded only `b.bin` (24 ms; `a.bin` and `c.bin` exist at 0 B); `update_only_files({2})` completed `c.bin` in 126 ms with `b.bin` and `c.bin` verified.                                                                                        |
| Blocklist                        | `file://` PeerGuardian line `local-block:127.0.0.1-127.0.0.1` loaded (1 entry); 0 peers, 0 B progress, state live; tracker announces 11 → 15.                                                                                                                       |
| Bind device                      | `bind_device_name = "Ethernet"` failed on Windows: `error creating bind device Ethernet: binding to device is not supported on your OS`.                                                                                                                            |
| IPv6                             | Seeder and leecher on `[::1]`, TCP only, trackers and DHT off; 3,145,728 B verified in 30 ms (31 ms total); sampled connection kind `tcp`.                                                                                                                          |
| uTP live                         | Both sides `UtpOnly`, TCP disabled; 3,145,728 B verified in 228 ms; sampled connection kind `utp`; seeder uploaded 3,145,728 B.                                                                                                                                     |
| uTP dead peer, `UtpOnly`         | Dead loopback UDP peer for 2,205 ms (tracker announces +3); after the tracker switched to the live seeder the leecher stayed live at 0/3,145,728 B for the 5,000 ms timeout; 0 connection kinds sampled; both peers dead.                                           |
| uTP dead peer, `TcpAndUtp`       | Same dead phase (2,209 ms); after the switch completed and verified in 876 ms over TCP; seeder uploaded 3,145,728 B.                                                                                                                                                |
| Delete                           | Forget kept the file (`count_after = 0`, file exists); delete with files removed the file (`count_after = 0`, file gone).                                                                                                                                           |
| Tracker announces                | `limited` 28, `multi` 2, `rare` 11, `stream` 6 (instrumentation counts).                                                                                                                                                                                            |

### Piece selection: sequential, not rarest-first (`piece_order_rare`)

Setup: 24 MiB file (96 × 256 KiB pieces), full seeder has pieces 0–95, partial seeder
has 48–95, so the lower half (0–47) exists on one peer and the upper half (48–95) on
two. Leecher limited to 2 MiB/s; piece arrivals sampled every 10 ms from
`api_dump_haves`.

- Arrival order (first 20): `0, 1, 2, 3, 48, 49, 95, 50, 51, 4, 5, 52, 6, 53, 7, 54, 8, 55, 9, 56`.
- Last piece 95 arrives early (rank 7), matching librqbit's per-file order "first,
  last, then the rest" (`file_info.rs:13-35`); the queue then walks pieces in order
  (`chunk_tracker.rs:236-248`).
- **45 of the 48 upper (common) pieces arrived before the lower (rare) half completed**
  (the lower half finished at 10,654 ms of an 11,013 ms download; `rarest_first_observed: false`).
- Mechanism: both peers pull from the front of the same sequential queue, so the full
  seeder and the partial seeder race through pieces 48–95 in parallel while pieces 0–47
  can only come from the full seeder. The picker (`piece_tracker.rs:113-230`) steals
  from 10×/3× slower peers and prefers stream `priority_pieces`, then walks the queue
  in file/filename order; there is no availability-based choice. Upstream PR #732
  ("rarest-first piece selection with sequential and first/last modes") is open;
  README states sequential is the default and only option.

### Streaming prioritization (`streaming`)

Setup: 48 MiB file (192 × 256 KiB pieces), one seeder, 2 MiB/s limit, file streamed
through `api_stream` and sampled via `api_dump_haves` every 10 ms.

- Start: TTFB 5 ms; reading the first 4 MiB took 1,005 ms and pieces had 0–14
  (`pieces_have_at_4mib = 15`), arriving in ascending order.
- Seek to 40 MiB (piece 160) once 15 pieces were present: TTFB 254 ms; 1 MiB read
  took 620 ms.
- Priority window after the seek: pieces 160–191 arrived strictly in order
  `160, 161, …, 191`; the window head (160) arrived 269 ms after the seek, the tail
  piece (191) arrived **last** (rank 32 of 32), 4,122 ms after the seek.
- Pre-window pieces 128–159 had **zero** arrivals; pieces 0–127 held 17 pieces when
  the tail arrived (the first 15 from the initial read plus 2 more). The file tail
  doubled as the window tail here because the 32 MiB window reached EOF.
- Verdict: cursor + 32 MiB in-order read-ahead works; tail pieces are not prioritized
  (`window_tail_prioritized_before_window_others: false`).

### 500-torrent scale (`scale`, 9.6 s)

500 single-file torrents (1 KiB each, 16,384 B pieces) generated with
`create_torrent`, added paused, then unpaused, stopped, and restored in a new session.

| Step                                                   | Time                                                                               |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------- |
| Generate 500 `.torrent` files                          | 563 ms                                                                             |
| Add 500 paused (including initial check)               | 1,664 ms                                                                           |
| Unpause all → 500 live                                 | 1,003 ms                                                                           |
| All 500 live                                           | 1,004 ms                                                                           |
| Stop session                                           | 1,012 ms                                                                           |
| New session restores 500 torrents (`session_new`)      | 1,199 ms                                                                           |
| Restore ready (`restore_ready_ms` / `restore_live_ms`) | 0 ms after session creation; 500 restored immediately; ids preserved; 500 complete |

Memory (Windows working set via `K32GetProcessMemoryInfo`, pagefile usage):

| State                        | Working set             | Delta vs baseline        | Per torrent |
| ---------------------------- | ----------------------- | ------------------------ | ----------- |
| Baseline (before add)        | 8,175,616 B (7.8 MiB)   | —                        | —           |
| 500 paused                   | 19,529,728 B (18.6 MiB) | +11,354,112 B (10.8 MiB) | 22,708 B    |
| 500 live                     | 32,268,288 B (30.8 MiB) | +24,092,672 B (23.0 MiB) | 48,185 B    |
| Restarted session (500 live) | 34,721,792 B (33.1 MiB) | +26,546,176 B (25.3 MiB) | 53,092 B    |

Pagefile usage was 24,805,376 B (23.7 MiB) with 500 live and 27,095,040 B (25.8 MiB)
after restart. Peak working set matched the sampled values (30.8 / 33.1 MiB).

List timings (20 iterations of `api_torrent_list` / `api_torrent_list_ext` over 500
torrents):

| State     | Plain avg / max | With stats avg / max |
| --------- | --------------- | -------------------- |
| Paused    | 268 / 613 µs    | 263 / 411 µs         |
| Live      | 329 / 1,038 µs  | 283 / 359 µs         |
| Restarted | 240 / 843 µs    | 439 / 576 µs         |

Persisted state after stop and after restart was identical: 500 stored `.torrent`
files, 500 `.bitv` files totalling 500 B with 500 set bits (one 1 KiB piece each),
`session.json` 102,904 B, no other files — 171,904 B (0.16 MiB) total.

### Persistence, restart, and forced kill (`persist`, 26.4 s)

Child processes are hard-killed (exit code 1, `forced_kill: true`) and the parent
measures the restarted process's I/O counters via `GetProcessIoCounters`.

**Part A — completed 512 MiB seed (8,192 × 64 KiB pieces), SHA-256
`b38a582c…8f02275e1c6eb0cf2fc1a3` unchanged after all runs:**

| Run                         | Result                                                                                                                                                                                                                                                       |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 1. Fresh add, fastresume on | Ready/live in 788 ms; read 536,871,936 B (full piece verification), wrote 165,317 B (torrent + `.bitv` + `session.json`). Hard-killed after 1,500 ms. Persisted: `.bitv` 1,024 B with 8,192 set bits, `session.json` 266 B, 1 torrent file, 165,317 B total. |
| 2. Restart, fastresume on   | `session_new` 14 ms, restored + ready in 15 ms; init read 328,704 B, ready read 492,997 B in 24 ops (vs 537 MB full hash); mode `restored`, live/finished/536,870,912 B. Hard-killed. Persisted state unchanged.                                             |
| 3. Restart, fastresume off  | `session_new` 10 ms, ready in 619 ms; init read 536,870,912 B, ready read 537,035,205 B in 8,209 ops — full re-hash of 512 MiB in 0.62 s. Hard-killed. Persisted state unchanged.                                                                            |

**Part B — 512 MiB leecher at 8 MiB/s from a local seeder, killed mid-download and
resumed (SHA-256 `2d417c1c…7fba867a7133`):**

- Leecher started in 7 ms, first progress at 7 ms, first positive progress at 113 ms.
- Hard-killed at 4,087 ms at 42,467,328 B in memory (39 progress events).
- On disk before resume: partial file preallocated to 536,870,912 B; `.bitv` 1,024 B
  with **512 set bits = 33,554,432 B (32 MiB)** persisted; `session.json` 264 B; total
  165,313 B. About 10.4 MiB of in-memory progress had not yet been flushed to `.bitv`
  — progress is lost, nothing is corrupted.
- Resume child: `session_new` 10 ms, initialized in 12 ms, startup read 820,673 B in
  29 ops (`init_read` 656,384 B), no re-hash of data; `stats_after_init.progress_bytes`
  = 33,554,432 B, exactly matching the `.bitv` bits. It then downloaded the remaining
  503,316,480 B, completed at 5,259 ms total, final and completion-event SHA-256 match
  the seed; exit code 0; persisted `.bitv` then had 8,192 set bits.

Conclusion: fastresume eliminates the re-hash storm (15 ms / 0.5 MB read vs 619 ms /
537 MB on 512 MiB) and forced kills leave consistent state, with at most the last
unflushed bitfield window re-downloaded.

### Public network: Debian 13.8.0 netinst ISO (`public`, 386.8 s)

Legal public torrent from `cdimage.debian.org` (`debian-13.8.0-amd64-netinst.iso.torrent`),
fetched over HTTP 200 (61,108 B in 2,485 ms), SHA-256 from Debian's `SHA256SUMS`
(302 B, 376 ms): `3770c7a54890f7574a68a8b402e553806a81d6bccfb379554caad3a9a857931e`.

- **Magnet metadata preview:** real `magnet:?xt=urn:btih:e75a1a6b…` with DHT,
  `list_only: true` — 3,682 ms, info hash `e75a1a6b922815d64cfa9b8904208d3a85143495`
  matched, file `debian-13.8.0-amd64-netinst.iso` 794,820,608 B, piece length
  262,144 B (3,032 pieces), tracker `http://bttracker.debian.org:6969/announce`,
  614 peers seen (157 with IPv6 addresses), metadata 60,864 B.
- **Download:** listener `0.0.0.0:54170` (TCP + uTP, pending handshake cap 4096),
  DHT and trackers enabled. Add returned in 2,760 ms; download took 244,104 ms
  (4 min 04 s), 3,256,073 B/s average (~3.1 MiB/s); **SHA-256 matched**. 3,032 pieces
  checked; `fetched_bytes` 845,545,472 (≈ 6.4 % protocol overhead over 794,820,608 B)
  against `downloaded_and_checked_bytes` 794,820,608. Peer snapshot at completion:
  seen 2,240, live 10 (all TCP), dead 190, connecting 107, queued 1,922, not needed
  11, steals 1,747. Session connection attempts/successes/errors (whole session):
  TCP v4 1,323/437/35, TCP v6 240/86/10, uTP v4 851/32/0, uTP v6 145/0/145.
  49 progress samples (0 B → 8,912,896 B at 5,004 ms → 793,772,032 B at 240,158 ms).
- **Persisted after download:** 61,505 B — `.bitv` 379 B with 3,032 set bits,
  `session.json` 262 B, one stored `.torrent`. Process working set 39 MiB (peak
  44 MiB, pagefile 29 MiB).
- **Seed to a second local instance, with DHT and trackers still active:** a local
  TCP-only leecher (`disable_trackers`, DHT off, `initial_peers` =
  `127.0.0.1:54170`). **Attempt 1 timed out after 120 s at 0 B**: its only peer
  `127.0.0.1:54170` ended `dead` with `connection_attempts: 3, connections: 3, errors: 3`
  (three TCP connects reached the seeder, no BitTorrent handshake completed). A fresh
  leecher session (attempt 2) completed in **7,044 ms** with
  `leecher_sha256_matches: true` and a seeder upload delta of 794,820,608 B. The
  peer snapshot at the end was empty (live-only filter), so no connection kind was
  sampled for the local transfer.
- **Log warnings:** two `WARN librqbit::session: error accepting: error accepting uTP: dispatcher dead`
  entries (one 7 s after start, one during shutdown) — the Windows uTP dispatcher
  defect above, observed on the public session too (TCP and the remaining uTP kept
  the session working).
- **Run history:** public run #1 (before switching librqbit from `default-tls` to
  `rust-tls`) downloaded the ISO in 303,613 ms at 2,617,874 B/s and seeded to the
  local leecher in 122,749 ms. Public run #2 (after the TLS switch, default
  pending-handshake cap 256, one 300 s seed attempt with no retry) downloaded the
  ISO in 241,468 ms at 3,291,618 B/s, but its local seeding step stayed at 0 B for
  300 s and failed. That failure led to the `seed` scenario, the raised handshake cap
  and the retry logic; run #3 above is the final run.

### Local seeding from the persisted public download (`seed`)

`public` leaves the session's persistence directory in `out/work/public/`. The `seed`
scenario restores a seeder from it (DHT off, trackers off, TCP-only listener, no
re-hash: `session_new` 9–13 ms, ready 13–16 ms, 794,820,608 B, finished) and serves
the ISO to a fresh local leecher whose only peer is `127.0.0.1:<seeder port>`.

| Run (wall clock)           | Silent connections | Pending cap   | Result                                                                                                                                                                                                           |
| -------------------------- | ------------------ | ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `seed` (11.4 s)            | 0                  | 256 (default) | Leecher completed in **7,031 ms**, SHA-256 matched, fetched 794,820,608 B in 3,032 pieces, seeder upload delta 794,820,608 B.                                                                                    |
| `seed-starve256` (17.2 s)  | 600                | 256 (default) | Leecher stayed at 0/794,820,608 B and timed out after 12,000 ms. Its only peer `127.0.0.1:52532` ended `dead` with `connection_attempts: 1, connections: 0, errors: 1`; the seeder saw 0 peers and uploaded 0 B. |
| `seed-starve4096` (13.3 s) | 600                | 4096          | Leecher completed in **7,226 ms**, SHA-256 matched, seeder upload delta 794,820,608 B.                                                                                                                           |

The starvation setup opens 600 loopback TCP connections that complete the TCP
handshake, send no BitTorrent handshake, hold for 8 s, then reconnect (synchronised
bursts, not a sustained flood). With the default cap of 256 the accept loop stops
polling while 256 handshake checks are pending, each waiting up to 10 s; the
leecher's connect attempt fails, its single initial peer is retried only on the
exponential backoff schedule (first retry around 10 s later,
`torrent_state/live/mod.rs:1349-1419`), and the run gives up first. With the cap at
4096 (or a fresh leecher session) the transfer completes. The harness therefore sets
4096 for public listeners and allows up to 3 fresh-session attempts for local seeding.

### Android cross-compile (`aarch64-linux-android`)

Final recipe (Windows host, PowerShell, NDK 28.2.13676358, Rust target installed with
`rustup target add aarch64-linux-android`):

- `CC_aarch64_linux_android`, `CXX_aarch64_linux_android`, `AR_aarch64_linux_android`
  = NDK `clang.exe`, `clang++.exe`, `llvm-ar.exe`;
  `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` = NDK `clang.exe`;
  `CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="-C link-arg=--target=aarch64-linux-android24"`.
- `cargo build --release --target aarch64-linux-android --manifest-path spikes/engine/Cargo.toml -j 2`.

Results:

- **Exit 0 in 427.4 s** (7 min 07 s). Output
  `spikes/engine/target/aarch64-linux-android/release/engine-spike`: 20,353,424 B,
  ELF64 AArch64 DYN (PIE), `NEEDED` `libdl.so`, `libm.so`, `libc.so`, SHA-256
  `b70f55b3a5b90e6477ae61b292427251c9fc910b7116e4710ed2f32cf1450ee1`.
- **TLS feature is decisive:** with librqbit's default `default-tls`, the build failed
  after 139.6 s in `openssl-sys 0.9.119` with `Could not find directory of OpenSSL
installation`. `cargo tree -i openssl-sys --target aarch64-linux-android` traced
  `openssl-sys ← openssl 0.10.83 ← crypto-hash 0.3.4 ← librqbit-sha1-wrapper 9.1.0 ← librqbit`.
  Switching librqbit to `default-features = false, features = ["rust-tls", "http-api-client"]`
  uses `reqwest/rustls` and `sha1-ring` (aws-lc-rs: `aws-lc-rs 1.20.0`, `aws-lc-sys 0.48.0`),
  which compiles with the NDK clang; OpenSSL and crypto-hash disappear from the tree.
- **API level 24 is required:** linking with
  `--target=aarch64-linux-android21` failed after 315.7 s with undefined symbols
  `getifaddrs`, `freeifaddrs`, `stderr`, `pwritev`; all are exported at API 24
  (`getifaddrs@@LIBC_N`, `pwritev@@LIBC_N`, `stderr@@LIBC`). Tauri 2's minimum
  supported Android version is also Android 7.0 / SDK 24, so API 24 aligns with the
  app shell.
- `cc-rs 1.16.0` compiles C with `--target=aarch64-linux-android` (no API suffix), so
  the API level must come from the linker argument above.
- This is a build/link proof only; running on an Android emulator or device is T0.3.

## Engine findings that shape the adapter

- **`AddTorrentOptions.disable_trackers` is a no-op.** The flag is copied into
  per-torrent options (`session.rs:813`) but tracker selection only checks the
  session-level flag (`session.rs:1567-1577`). Use `SessionOptions.disable_trackers`;
  per-torrent tracker suppression is not available in 9.1.0.
- **Private torrents use only the first tracker.** When the BEP 27 private flag is set
  and more than one tracker is present, librqbit warns that private trackers are not
  fully implemented and truncates the list to one (`session.rs:1571-1576`).
- **`overwrite: true` is required when resuming or seeding existing files**
  (`session.rs:260-266`); the default `false` rejects writing over existing data.
- **No super-seeding** (BEP 16; upstream PR #749 open), **no rarest-first** (PR #732
  open), **no caller-controlled file order** (PR #762 open).
- **PEX cannot be disabled**; LSD, DHT, trackers (session-wide), and uTP (via
  `ListenerMode::TcpOnly`) can.
- **Pending incoming handshakes are capped at 256 by default.** The limit is
  `ListenerOptions.max_pending_incoming_handshake_checks` (`listen.rs:31,72`), and
  `Session::task_listener` only polls `accept()` while fewer than that many handshake
  checks are in flight (`session.rs:977-1000`). Each check reads the BitTorrent
  handshake with a 10 s timeout (`session.rs:918-928`, `read_buf.rs:56-85`), and a
  failed `accept()` (including the Windows uTP `dispatcher dead` error) makes that
  listener sleep for 10 s (`session.rs:1003-1008`). While the limit is reached, new TCP
  connections wait in the kernel backlog (1024,
  `librqbit-dualstack-sockets-0.7.0/src/socket.rs:253-257`). On a public swarm this
  starves legitimate inbound peers: in `seed-starve256` (600 silent loopback
  connections, default 256) the fresh leecher stayed at 0 B, its only peer
  `127.0.0.1:52532` ended `dead` (`connection_attempts: 1, connections: 0, errors: 1`),
  and the run timed out after 12 s; `seed-starve4096` (same flood, limit 4096)
  completed in 7,226 ms. Raising the limit helps but does not remove the risk: public
  run #2 (limit 256, no retry) timed out its single 300 s seed attempt at 0 B, and
  public run #3 (limit 4096) still failed attempt 1 after 120 s (`127.0.0.1:54170`
  `dead`, `connection_attempts: 3, connections: 3, errors: 3`) before a fresh leecher
  session completed in 7,044 ms. Pending-check counts are not exposed by the API, so
  whether saturation at 4096 caused those three failures is inferred, not proven. The
  adapter should raise the cap and retry with a fresh peer injection or attempt on
  timeout.
- **Failed outgoing peers are retried only with exponential backoff.** `on_peer_died`
  sets the peer to `Dead` and requeues it after the next `ExponentialBackoff` delay
  (10 s minimum, factor 6, jitter, max 1 h, total delay 24 h, no attempt limit;
  `torrent_state/live/mod.rs:1349-1419`,
  `torrent_state/live/peer/stats/atomic.rs:52-61`). Incoming peers are not retried
  (`live/mod.rs:1351-1358`). `initial_peers` are fed once from a stream
  (`session.rs:1596-1604`, `torrent_state/mod.rs:684-720`), so with a single initial
  peer the first retry waits around the 10 s minimum (jittered) and later retries back
  off to minutes: measured 3 attempts in 120 s in public run #3 and 1 attempt in the
  12 s `seed-starve256` run. Callers that must reach a specific peer quickly have to
  re-inject it or start a fresh attempt.
- **Persistence** is `session.json` plus one `<info_hash>.bitv` per torrent
  (`session_persistence/json.rs:44,121`); `.bitv` writes lag in-memory progress by a
  small window (measured ~10 MiB at 8 MiB/s), so a forced kill loses at most recent
  unflushed progress, never completed pieces or corrupts data.
- **Streaming window** is a fixed 32 MiB per stream, not bitrate- or file-size-aware,
  and is not configurable through the public API.
- **HTTP API stays off.** The embedded library API is the only surface; enabling
  `http-api` would add an unauthenticated HTTP server by default (TASK.md §4).
- **Spike-only `unsafe`:** `spikes/engine/src/util.rs` contains a small Windows-only
  `unsafe extern "system"` FFI block (`GetCurrentProcess`,
  `K32GetProcessMemoryInfo`, `GetProcessIoCounters`) used solely for memory and I/O
  sampling, with a zero-stub fallback on other OSes. It is not shipped; production
  crates keep `unsafe_code = "forbid"` (AGENTS.md §8).
- **Harness scope:** `spikes/engine` is a separate Cargo workspace (not a member of
  the root workspace), licensed GPL-3.0-or-later, and gitignores `out/` and `target/`.

## Limitations and not verified

- All runtime measurements are from one Windows 11 x64 host. Local, scale, persist and
  seed were run once each on the final binary; `public` was run three times in total
  (run #1 before the TLS switch, runs #2 and #3 after) and its throughput, peer counts
  and seeding success vary with public-swarm conditions. Linux and macOS were not run
  in T0.2 (uTP error semantics differ by OS per upstream PR #4; Android build is
  link-only).
- The cause of the failed first seed attempt in public run #3 (three TCP connects,
  three handshake errors at cap 4096) cannot be confirmed because pending-check counts
  are not exposed; a fresh leecher session succeeded immediately. The `seed` starve
  test uses 600 synchronised silent connections held for 8 s, not a sustained flood,
  so the cap 4096 is a measured mitigation, not a proven upper bound.
- UPnP was not exercised against a real router (source-verified only). SOCKS5 was not
  exercised against a live proxy (source-verified only). Interface binding was only
  observed failing on Windows.
- PEX, LSD, watch-folder, `api_dump_haves`, `AddTorrentOptions.trackers`, and
  `SessionOptions.trackers` were verified in source, not all exercised at runtime.
- v2/hybrid and web-seed behaviour comes from source inspection and upstream PRs; no
  v2 torrent was downloaded.
- The force-recheck workaround (forget + re-add) is inferred from source and the
  no-fastresume run; it is not yet exercised end-to-end (planned for T1.2).
- Streaming tail-piece priority is not implemented; the 48 MiB test file has its tail
  inside the 32 MiB window at the 40 MiB seek position. Larger files and MKV cue
  behaviour will be tested in T0.4/T4.x.

## Consequences

- **Positive:** the engine choice is validated with measured evidence; the P0 feature
  set is covered once core supplies queueing; Android cross-compilation works with
  `rust-tls` and API 24; fastresume avoids re-hash storms after forced kills; 500
  torrents fit in ~25 MiB of working-set delta with sub-millisecond list calls;
  persistence is crash-consistent.
- **Negative / costs:** several §5 items are engine gaps that must be built in
  `swarm-core` (queue, seeding goals, alt-speed schedule, labels/paths, completion
  actions, export/import, RSS, kill-switch, NAT-PMP, port check, ipfilter.dat
  conversion); P1 privacy features (MSE, proxy-complete UDP, Windows bind) depend on
  upstream; P2 v2/web seeds are unavailable; Windows uTP-only must wait for a
  `librqbit-utp` release; the 32 MiB streaming window is fixed and tail pieces need an
  upstream patch or a small vendored patch; public-swarm listeners need a raised
  pending-handshake cap and a fresh-session retry for peers added by address
  (handshake starvation, plus backoff-only retries of failed outgoing peers).
- **Follow-ups:** T1.2 implements the adapter rules above (including the recheck
  workaround and the `disable_trackers`/`overwrite`/listener defaults) and the T1.2
  integration test (shutdown during download resumes without re-hash); T0.4 decides
  playback tiers knowing the streaming tail gap; T4.x implements loopback Range server
  over `FileStream`; T0.3 validates the engine on a real Android device/emulator;
  revisit upstream PRs #633 (MSE), #732/#744/#762 (picker/priorities), #748/#750/#739
  (v2/web seeds/create), and the next `librqbit-utp` release at each upgrade.

## T1.2 implementation follow-up

- The adapter lives in `crates/swarm-engine` (the only crate importing
  `librqbit`): `LibrqbitEngine` implements `TorrentEngine` with the pinned
  `rust-tls` + `http-api-client` feature set (never `http-api`), `fastresume:
true`, JSON session persistence when a persistence directory is configured,
  DHT/UPnP/LSD/tracker switches, the raised pending-handshake cap, and the
  `TcpOnly`/`TcpAndUtp` listener modes above. Public signatures use
  `swarm-domain` and engine types only; backend failures become typed
  `EngineError` values with stable operation/rule tokens.
- Force recheck implements rule 6 (delete keeping files, then re-add with
  `overwrite: true`). `tests/persistence.rs` corrupts the first 192 KiB of a
  downloaded 640 KiB file, calls `force_recheck`, and verifies the repaired
  file against the seed pattern and SHA-256. Json persistence deletes the
  `.bitv` file on delete, so the re-add performs a full initial check.
- Graceful shutdown resumes from persisted fastresume state:
  `tests/persistence.rs` downloads a throttled 48 MiB single-file torrent,
  waits until the `.bitv` file contains at least 16 persisted pieces (librqbit
  flushes every 16 MiB, `FLUSH_BITV_EVERY_BYTES`), calls `shutdown()`, restarts
  a new engine over the same persistence directory without re-adding, and
  verifies the torrent, trackers, output folder, progress at least equal to the
  persisted pieces, and final SHA-256 after completion.
  - librqbit's `validate_fastresume` (`torrent_state/initializing.rs:86-199`)
    samples at most 64 claimed pieces and skips `FileOps::initial_check` when
    the bitfield validates, so a restart does not re-hash the whole file.
  - `Session::stop()` does not force-flush the live bitfield; pieces completed
    since the last 16 MiB flush are re-downloaded (not re-hashed) after a
    graceful restart. If Phase 3 needs a tighter shutdown checkpoint it must
    add an upstream flush hook or accept up to 15 MiB of re-download.
- Embedded `announce`/`announce-list` URLs from torrent metadata pass through
  the same scheme/port/length/character/credential validation as
  user-supplied trackers; invalid embedded URLs are ignored.
- Initial file selection uses `only_files`; `set_file_selection` uses
  `update_only_files`. Partial selections report completion for the selected
  set. `open_stream` exposes librqbit's `FileStream` through the public
  `TorrentStream` wrapper (`AsyncRead + AsyncSeek`).
- The `testing` feature ships the loopback harness (`TestServer`,
  `TestSeeder`, torrent builders, deterministic pattern files, bounded polling
  helpers) used by `crates/swarm-engine/tests/{download,lifecycle,persistence,
safety}.rs` and reused by the T1.5 CLI scenario.

## Phase 3 implementation follow-up (final)

Phase 3 (T3.1–T3.6) keeps librqbit 9.1.0 pinned. Core-side gaps are closed in
`swarm-core`/the adapter; engine-internal gaps use small documented vendored
patches to librqbit 9.1.0, librqbit-tracker-comms 9.1.0, and
librqbit-dualstack-sockets 0.7.0 with a rebase plan (ADR-0013). The engine is
not replaced.

- **Tracker editing and runtime per-torrent limits:** both use the existing
  force-recheck-style forget/re-add primitive while keeping files. Tracker
  edits first rewrite only the top-level `announce`/`announce-list` entries
  (`crates/swarm-engine/src/tracker_edit.rs`), leaving the `info` dictionary
  byte-identical so the info hash is unchanged. Paused state, `only_files`
  selection, priority tiers, output folder, and limits survive the re-add; a
  failed re-add restores the previous options.
- **Preview and piece map:** `preview` reuses the magnet/torrent preparation
  paths without adding; `piece_map` reads the have-bitfield via
  `api_dump_haves` plus per-piece peer availability from the ADR-0013 patch.
- **File priorities:** per-file tiers (`skip`/`low`/`normal`/`high`) are
  accepted at add and runtime, ordered by tier then relative filename, and
  persisted in the handle/session persistence; `skip` files are unselected
  (ADR-0013).
- **Create torrent:** `create_torrent` calls librqbit's creator with
  `BlockingSpawner::new(2)` and an explicit power-of-two piece length
  (16 KiB–16 MiB). The BEP 27 private flag is supported through the ADR-0013
  patch, which also fixes trailing-piece flushing on exact piece multiples.
- **Accounting:** the adapter banks live uploaded and downloaded bytes across
  pause/re-add/recheck boundaries; `swarm-core` persists cumulative totals in
  SQLite schema V3 and derives ratios/global stats/seed goals from cumulative
  downloaded bytes (ADR-0013).
- **Proxy and binding:** SOCKS5 URLs (`socks5://`/`socks5h://`, host:port, no
  credentials) fail closed: listener/incoming/uTP/UPnP, DHT, LSD, and UDP
  trackers are disabled, peer connections use the patched SOCKS connector,
  and HTTP(S) tracker/metadata requests use the proxied client. Interface
  binding works on Linux, macOS, and Windows; an interface-drop kill switch
  pauses active torrents when the bound interface is down and resumes them
  when it returns (ADR-0013). `socks5://` resolves target hostnames locally;
  `socks5h://` resolves them at the proxy.
- **Watch folder:** implemented as a core poll (at most one scan per 2 s)
  instead of enabling librqbit's `watch`/`notify` feature, so watched torrents
  honour Swarm's output folder and queue rules; the dropped `.torrent` remains
  in the watch folder.
- **UI and settings:** all Phase 3 management and settings surfaces are wired
  through the generated IPC contract; settings are validated in Rust before
  persistence and mapped to localized inline errors via `details.field` and
  `details.rule`. Per-torrent seed goals and limits persist in versioned JSON
  maps; labels use the existing store schema.
- **Still open from the matrix (out of Phase 3 scope):** MSE/PE encryption
  (#633), v2/hybrid torrents (#748), web seeds (#739), rarest-first (#732),
  and proxy UDP support (no SOCKS5 UDP ASSOCIATE; UDP trackers are disabled
  under a proxy). These remain upstream/later-phase items.

## Evidence and sources

- `TASK.md` §3.4 (ladder), §5 (feature requirements), §6 T0.2; `AGENTS.md` §8, §12, §16.
- Harness: `spikes/engine/Cargo.toml`, `Cargo.lock`, `src/{main,util,local,scale,persist,public}.rs`,
  `spikes/engine/README.md`; reports `local-report.json`, `scale-report.json`,
  `persist-report.json`, `public-report.json`, `seed-report.json`,
  `seed-starve256-report.json`, `seed-starve4096-report.json` and logs
  `*-run-utf8.log`, `android-build-utf8.log` (generated under `spikes/engine/out/`,
  not committed).
- librqbit 9.1.0 registry source: `src/session.rs` (options, proxy, UPnP, persistence,
  trackers, `update_only_files`), `src/listen.rs`, `src/stream_connect.rs`,
  `src/limits.rs`, `src/api.rs`, `src/ip_ranges.rs`, `src/create_torrent_file.rs`,
  `src/watch.rs`, `src/torrent_state/{mod,streaming,stats}.rs`,
  `src/torrent_state/live/mod.rs`,
  `src/torrent_state/live/peer/stats/{atomic,snapshot}.rs`, `src/piece_tracker.rs`,
  `src/chunk_tracker.rs`, `src/file_info.rs`,
  `src/session_persistence/json.rs`, `src/read_buf.rs`, `Cargo.toml` features;
  `librqbit-core-9.1.0/src/{error.rs,torrent_metainfo.rs}`;
  `librqbit-dualstack-sockets-0.7.0/src/{error.rs,socket.rs}`;
  `librqbit-utp-0.7.0/src/raw/ext_close_reason.rs`.
- crates.io API: `librqbit` 9.1.0 published 2026-10-29; `librqbit-utp` 0.7.0 (latest)
  published 2026-02-14; `librqbit-upnp` 9.1.0 published 2026-10-29.
- Upstream GitHub (`ikatson/rqbit`, `ikatson/librqbit-utp`), checked 2026-12-27:
  PR #633 (MSE, open, created 2026-08-19), issue #617 (encryption, open);
  PR #732 (rarest-first, open), PR #744 (priority levels 0–7, open), PR #762 (file
  order, open), issue #643 (per-peer availability, open), PR #574 (piece bitfield
  API, open), PR #749 (super-seeding, open);
  PR #748 (v2/hybrid, open), PR #750 (create v1/v2/hybrid, open), PR #739 (web seeds,
  open), PR #562 (SHA-256 foundation + BEP 52 errors, merged 2026-02-11), PR #701
  (duplicate `.pad` filenames, merged 2026-10-27), issues #70 and #546 (v2, open);
  issue #664 and PR #690 (DHT Windows UDP error, merged 2026-09-28); PR #783 and
  PR #784 (DHT/tracker Unix/Windows recv errors, open); PR #614 / issue #612
  (UPnP IGD v2, open);
  `ikatson/librqbit-utp` PR #4 (Windows dispatcher fix, merged 2026-09-28, not in
  0.7.0).
- `rqbit` README (`https://github.com/ikatson/rqbit`): sequential downloading is the
  default and only option; supported BEPs list; SOCKS proxy and watch-folder CLI flags.
- Tauri 2 Google Play guide (`https://v2.tauri.app/distribute/google-play/`):
  minimum supported Android version is Android 7.0 (SDK 24).
- Android NDK 28.2.13676358 `llvm-readelf`/`llvm-nm` symbol checks for API 21 vs 24;
  `cargo tree -i openssl-sys --target aarch64-linux-android`.
