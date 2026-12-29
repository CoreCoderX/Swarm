# Phase 3 independent verification (real desktop app, gap-closure rerun)

Date: 2026-12-29. Scope: Phase 3 torrent management (T3.1–T3.6) after closing
every previously deferred engine gap (ADR-0013) and re-verifying proxy
fail-closed behavior, the interface-drop kill switch, Windows interface
binding, priority tiers, tracker status, peer flags/rates, piece availability,
private torrents, and persistent totals.

Verified by the engineering agent in the real Tauri desktop build
(`target/debug/swarm-app.exe`, WebView2 on Windows 11) through WebView2 CDP
with Playwright, plus the browser Playwright suite and Rust/UI gates. The
debug binary was rebuilt with `pnpm --dir apps/app exec tauri build --debug
--no-bundle` from the final tree (rustfmt/clippy/workspace tests/MSRV were
rerun afterward; they do not change application source). All four launches
were repeated on that rebuilt binary at commit `283c81a`, passed 75/75 again,
and the screenshots and logs in this folder are from that final-tree run. This
is the agent's own verification evidence, not human sign-off. Manual screen-reader testing,
human visual approval, macOS/Linux real-desktop smoke, and the earlier Phase
0/1 carryovers remain **Needs human verification**.

## Real-desktop setup

- Four stateful launches used one isolated profile and data folder:
  `SWARM_DATA_DIR=<temp>/phase3-gap-verify/run/data` (SQLite store, engine
  state) and `WEBVIEW2_USER_DATA_FOLDER=<temp>/phase3-gap-verify/run/webview`
  (fresh WebView2 profile), with
  `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`. No CDP
  configuration was committed to the repository.
- CDP viewport was fixed at 1440x1000, DPR 1. Each launch ended gracefully
  through `CloseMainWindow()` so Tauri's `RunEvent::Exit` ran
  `core.shutdown()` and persisted engine/torrent state before the next launch.
- A temporary Rust helper (`verify_peer`, a temporary
  `swarm-engine/examples` program compiled to `target/debug/examples/` and
  deleted from the repository after verification) provided a deterministic
  local seeder/leecher, loopback tracker, and proxied-torrent peer. The
  harness also ran a local SOCKS5 proxy with fake domain/IP mapping
  (`verify-tracker.swarm.test` → `127.0.0.1`, `198.51.100.10` → local seeder),
  a loopback HTTP tracker, and a UDP trap on port 18082. All fixtures were
  generated sample data on localhost; no public tracker or external service
  was contacted in this rerun.
- No console entries and no page errors were recorded in any launch. All
  fixtures and temporary helper sources stayed under the temp directory and
  are not committed.

## Launch summary

### Launch 1: fresh profile, settings, private torrent, priorities, totals (38/38 checks)

Screenshots `01`–`13`; logs `evidence-launch1.json` and
`verify-launch1.log`.

- Booted to `Torrents - Swarm` at `http://tauri.localhost/` with
  `isTauri=true`, light/comfortable defaults, navigation
  Torrents/Settings/Gallery/Diagnostics, and an empty queue.
- Settings validation in Rust: port `70000` rejected inline; proxy scheme and
  proxy credentials rejected inline; kill switch without an interface rejected
  inline (a valid proxy is accepted); saved port `51414`, Windows interface
  `Wi-Fi`, proxy cleared, DHT/LSD/UPnP off, trackers on, session download limit
  256 KiB/s, and the default download root under the isolated profile. The
  expected validation error toast was dismissible.
- Create torrent: private result `Sample` (`64 KiB`, 2 files, info hash
  `91104b00…`) carries BEP 27 `private=1`; the public result carries no
  `private=1` and has a different info hash (`d2822f52…`).
- Add with priority tiers: chose high/low/skip before adding (2 of 3 files,
  3 MiB, notes skipped). Files tab showed tiers `high`/`low`/`skip`; a runtime
  change of part 2 from low to normal saved through the real engine.
- Real download from the local helper seeder via the loopback HTTP tracker:
  General tab hash matched, explicit save path used, downloaded counter
  advanced, state reached Seeding. Trackers tab reported `Status: Working`;
  Peers showed the seeder row with direction/liveness/client and flags
  (`Outbound, Seeder, We do not choke, We are interested, Peer does not choke
us, Peer is not interested`), pieces `97 / 97 (100%)`, and non-zero down
  rate. Pieces tab reported `97 of 97 pieces are available from connected
peers (up to 1 peers per piece).` and a live present-piece summary.
- Completion and upload: progress clamped at 100% (`progressBytes=3145728`,
  `totalBytes=3145728`), selected progress not inflated by the skipped file,
  while cumulative `downloadedBytes` is `3153920` (the shared boundary piece
  includes the skipped tail). The app listened on ephemeral port `58667` before
  the saved port applied. The helper leecher connected to the desktop app,
  completed, and the UI showed Downloaded `3 MiB`, Uploaded `3 MiB`, Ratio
  `1.00`; raw IPC showed `uploadedBytes=3153920`, `downloadedBytes=3153920`,
  `ratio=1`. No error toast remained.
- Graceful close persisted state.

### Launch 2: restart persistence, Windows binding, cumulative totals (16/16 checks)

Screenshots `14`–`17`; logs `evidence-launch2.json` and
`verify-launch2.log`.

- App booted with the persisted port `51414` and Windows interface `Wi-Fi`
  binding (engine startup resolved the interface and primary IP), no proxy,
  kill switch off, speed limit 256 KiB/s, and the saved download root.
- The torrent restored in Seeding with cumulative
  `downloadedBytes=3153920`, `uploadedBytes=3153920`, ratio `1.00`; General
  showed Downloaded `3 MiB`, Uploaded `3 MiB`, Ratio `1.00`.
- Files tab and raw details restored priorities `part-1.bin` high,
  `part-2.bin` normal, `notes.txt` skip.
- Saved `socks5h://127.0.0.1:18080` for the proxy launch and closed gracefully.

### Launch 3: SOCKS5 proxy fail-closed, proxied traffic, UDP disabled, kill switch (16/16 checks)

Screenshots `18`–`20`; logs `evidence-launch3.json` and
`verify-launch3.log`.

- Booted with the persisted proxy and `Wi-Fi` cleared; Settings showed DHT
  forced off with the "Disabled automatically while a proxy is configured."
  hint.
- Port `51414` was not listening (no incoming listener while proxied).
- Added `Proxied Peer` (2 MiB) with an HTTP tracker and a UDP tracker. The
  HTTP tracker reported `Status: Working`; the UDP tracker reported `Status:
Disabled · UDP trackers are disabled while a SOCKS5 proxy is configured.`
  (fail-closed before DNS/socket work; the UDP trap received 0 datagrams).
- Download completed via the SOCKS5 proxy (downloadedBytes `2097152`, state
  Seeding) using the default download root for the new torrent. The SOCKS log
  showed the proxy received `domain:verify-tracker.swarm.test:18081` requests
  (remote DNS via `socks5h://`) and the peer destination
  `ip:198.51.100.10:50325`; the loopback tracker received all announces through
  the proxy; the listener stayed closed after the transfer.
- Cleared the proxy, set interface `Ethernet` and enabled the kill switch,
  then saved. With Windows `Ethernet` disconnected, the active seeding torrent
  was paused at runtime by the kill switch (`state=paused`). Closed gracefully.

### Launch 4: restart with kill switch on a disconnected interface (5/5 checks)

Screenshots `21`–`22`; logs `evidence-launch4.json` and
`verify-launch4.log`.

- Booted despite the persisted Windows binding to disconnected `Ethernet`
  (adapter has an APIPA primary address; engine startup resolved the interface
  rather than aborting).
- Settings restored interface `Ethernet`, no proxy, kill switch on. The
  restored torrent was paused while the interface was down (`state=paused`,
  `interface=Ethernet`) and its Details General tab showed State `Paused`.
  Graceful close completed. (Returning-interface resume is covered by the
  `swarm-core` kill-switch tests, not by physically reconnecting the adapter.)

Total real-desktop checks: **75/75** (38 + 16 + 16 + 5), 0 console entries,
0 page errors.

## Evidence index

| Files                                  | Launch | Contents                                                       |
| -------------------------------------- | ------ | -------------------------------------------------------------- |
| `01-torrents-empty.png`                | 1      | Fresh empty Torrents screen                                    |
| `02-settings-connection-errors.png`    | 1      | Connection inline validation errors (incl. kill switch)        |
| `03-settings-connection-saved.png`     | 1      | Connection saved: port 51414, interface Wi-Fi, proxy cleared   |
| `04-settings-speed.png`                | 1      | Session speed limit persisted                                  |
| `05-create-private-dialog.png`         | 1      | Create Torrent dialog with Private torrent checked             |
| `06-create-private-result.png`         | 1      | Created private torrent result (hash, path, magnet)            |
| `07-add-priorities-preview.png`        | 1      | Add preview with high/low/skip per-file priority selects       |
| `08-torrents-downloading.png`          | 1      | Downloading Verify Peer with local seeder                      |
| `09-details-files-priorities.png`      | 1      | Files tab priorities (incl. runtime update)                    |
| `10-details-tracker-working.png`       | 1      | Trackers tab: HTTP tracker Working                             |
| `11-details-peers.png`                 | 1      | Peers tab: flags, pieces, rates                                |
| `12-details-pieces-availability.png`   | 1      | Pieces tab: availability shading/text and legend               |
| `13-details-general-upload.png`        | 1      | General tab after upload: 3 MiB up/down, ratio 1.00            |
| `14-settings-restored.png`             | 2      | Restart restored connection/speed/path settings                |
| `15-restart-details-general.png`       | 2      | Restart General tab with persisted cumulative totals           |
| `16-restart-details-files.png`         | 2      | Restart Files tab with persisted priority tiers                |
| `17-settings-proxy-saved.png`          | 2      | SOCKS5 proxy saved for the next launch                         |
| `18-proxy-trackers.png`                | 3      | HTTP tracker Working + UDP tracker Disabled fail-closed        |
| `19-proxy-details-general.png`         | 3      | Proxied download completed in Seeding                          |
| `20-settings-kill-switch-saved.png`    | 3      | Ethernet + kill switch saved; active torrent paused at runtime |
| `21-settings-kill-switch-restored.png` | 4      | Restart restored Ethernet + kill switch on                     |
| `22-kill-switch-torrent-paused.png`    | 4      | Restored torrent Paused while Ethernet is down                 |

Logs under `logs/`: `evidence-launch{1,2,3,4}.json` (every check result,
failures array, captured console entries/page errors, and extra telemetry such
as SOCKS/tracker logs, UDP datagram count, and raw IPC rows) and
`verify-launch{1,2,3,4}.log` (raw run logs).

## Automated gates (final tree)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets --all-features -j 2 -- -D warnings`:
  exit 0 (workspace packages; vendored crates excluded from the workspace but
  compiled into every build).
- `cargo test --workspace --all-features -j 2`: exit 0; includes
  `swarm-engine` `phase3_gaps` (5: private flag, priority tiers
  persist/restart, skipped boundary-piece progress, peer
  flags/rates/availability, tracker status working/errors/reset) and `proxy`
  (3: proxy with listener/DHT/LSD refused, proxied URL fetch, live loopback
  SOCKS5 proxy flow with trackers/UDP trap/no listener), `swarm-core` tests
  for kill switch pause/resume/failure and persistent totals/priority/tracker
  forwarding, `phase3_e2e` real Core lifecycle, `management`, store V3
  migration, IPC/Tauri roundtrips, xtask hygiene (9) and secrets (7).
- `export_bindings --check`: exit 0.
- `cargo +1.95.0 check --workspace --all-targets --all-features --locked -j 2`:
  exit 0 (declared MSRV).
- `xtask hygiene` / `xtask secrets`: clean on the repository tree.
- `cargo deny check bans licenses sources`: exit 0. `cargo deny check
advisories` could not fetch the RustSec database in this sandbox (GitHub
  fetch through the environment proxy returned HTTP 502); `cargo audit
--no-fetch` scanned `Cargo.lock` against the cached advisory database and
  exited 0 with the two allowed warnings. CI runs the full online `cargo deny
check` and `cargo audit`.
- UI: `pnpm --dir apps/app/ui typecheck` 0 errors/0 warnings; `pnpm --dir
apps/app/ui test` 17 files / 117 tests passed; root `pnpm typecheck` and
  `pnpm test` (`@swarm/ui` 13 files / 169 tests, `@swarm/app` 17 files / 117
  tests); `pnpm exec eslint . --max-warnings=0` clean; `pnpm format:check`
  clean; `pnpm --dir apps/app/ui build` passed with no mock IPC markers.
- `PLAYWRIGHT_CHANNEL=chrome pnpm --dir apps/app/ui test:e2e`: 38 functional
  tests (gallery + shell + `phase3.spec.ts`, including axe checks and the
  kill-switch-requires-interface validation replacing the old
  platform-unsupported case) and 2 performance tests (2,000 synthetic
  torrents: 143 samples, 18 rows in DOM, average scroll frame 13.9979 ms under
  the 17.5 ms cap, p95 20.9 ms under the 21 ms cap) passed.
- Remote CI (final code head `ebe2bf0`): PR run
  `https://github.com/CoreCoderX/Swarm/actions/runs/52496841471` is green on
  all six jobs: gallery (axe + visual), android (x86_64 debug APK), msrv
  (1.95.0), check (windows-latest), check (ubuntu-latest), and check
  (macos-latest). Push run
  `https://github.com/CoreCoderX/Swarm/actions/runs/52496834465` covers the
  same head; recorded in the Phase 3 gate report in `PROGRESS.md` / `TASK.md`.
  Earlier run `52494821137` (PR, head `1a45e90`) had the old boundary-piece
  ordering failure on Ubuntu/macOS, fixed in `ebe2bf0`.

## Defects found and fixed during gap closure and verification

1. **Piece availability reported 0 from a live peer.** Peer bitfields are
   byte-rounded (97 pieces occupy a 104-bit `BitBox`); the count required an
   exact bit-length match and skipped every peer. Fixed in vendored
   `TorrentStateLive::piece_availability` to iterate the first `total_pieces`
   bits; `phase3_gaps` and the real desktop Pieces tab now report availability.
2. **Selected progress could exceed 100% when a skipped file shared a boundary
   piece.** The adapter counted the full piece bytes against selected total.
   Fixed by computing selected progress per selected file from the have-piece
   bitfield (clamped to selected bytes), while keeping cumulative
   `downloaded_bytes` as payload actually transferred (may exceed the selected
   total by the skipped tail of a shared boundary piece). Covered by the new
   `skipped_file_sharing_a_boundary_piece_keeps_progress_consistent` test and
   launch 1 raw IPC checks.
3. **Harness-only corrections (not product defects):** discovered the app
   listens on an ephemeral port until saved network settings apply on next
   launch (rewrote the leecher trigger to read the actual listening port);
   dismissed the intentional settings validation toast before later checks;
   read priority tiers from `torrent_details.files` rather than the list row;
   and targeted the DHT hint inside the BitTorrent settings section.
4. **Tauri verification binary pitfall:** running `cargo test --workspace`
   rebuilt `target/debug/swarm-app.exe` without the Tauri build environment, so
   it loaded `http://localhost:1420` instead of the embedded production UI.
   Rebuilt with `pnpm --dir apps/app exec tauri build --debug --no-bundle`
   after all Cargo checks and reran all four launches on that binary.

## ADR-0012 and ADR-0013 in plain language

- **ADR-0012 (resume during initialization):** librqbit 9.1.0 can drop a
  resume request if it arrives while a torrent is still doing its initial
  check, leaving the torrent idle forever. Swarm keeps the resume request
  pending until the check finishes (cancelled by pause/remove/recheck or
  shutdown) and then starts the torrent. Plain-language risk: none accepted
  for privacy, security, or data loss; the only cost is a deferred unpause
  that, if it fails after the caller returned, logs a warning, and this
  workaround should be removed when librqbit is upgraded.
- **ADR-0013 (engine gap closures):** instead of replacing librqbit, Swarm
  carries small documented patches to three pinned librqbit crates (11 files
  in `librqbit`, 1 in `librqbit-tracker-comms`, 3 in
  `librqbit-dualstack-sockets`) under `vendor/`, with a rebase/upstream plan.
  They add fail-closed proxy checks and SOCKS dialing, tracker status,
  priority tiers, peer flags/rates, piece availability, the private-torrent
  flag (plus a trailing-piece fix), and Windows interface binding. Plain-
  language risk: **no privacy, security, or data-loss risk is accepted** –
  when a proxy is set, everything that cannot go through it (listener/DHT/
  uTP/LSD/incoming/UPnP/UDP trackers) is disabled fail-closed before DNS or
  socket work; proxy credentials are rejected; tracker error text is reduced
  to bounded tokens; the kill switch treats unknown/error interface state as
  down. Accepted **technical costs/limits** (not privacy/security/data-loss
  risks): about 1,060 lines of vendored patches must be rebased at each
  librqbit upgrade; transfer counters persist every sampling tick and at
  shutdown, so an abrupt process kill can lose at most the final unpersisted
  byte sample (files, rows, and prior totals are unaffected); Windows binding
  selects the outgoing interface and pins HTTP clients to the interface's
  primary address (no claim of inbound interface filtering), and the kill
  switch polls every 250 ms on top of OS interface binding; plain `socks5://`
  resolves names locally by protocol definition while `socks5h://` (the UI
  recommendation) resolves at the proxy; the private flag changes a created
  torrent's info hash; cumulative Downloaded can exceed selected size by the
  skipped tail of a shared boundary piece; network/proxy/interface/advanced
  settings apply on next app start.
- Neither ADR accepts a privacy, security, or data-loss risk, so the gate
  rule includes approval of both ADRs with the Phase 3 gate decision.

## Explicit limitations (not defects)

- Network/proxy/interface/advanced settings apply on next app start; the UI
  shows "Restart required to take effect."
- SOCKS5 UDP ASSOCIATE is not implemented in the pinned librqbit/tokio-socks
  path; UDP trackers are reported Disabled and never contacted under a proxy,
  and DHT/LSD are off in proxy mode.
- `socks5://` allows local DNS resolution; `socks5h://` is recommended and
  verified in the desktop proxy launch.
- Returning-interface kill-switch resume and pause-failure handling are
  verified by `swarm-core` tests, not by a physical adapter reconnect in this
  desktop run. Windows Ethernet was disconnected with an APIPA address; the
  app booted with the persisted binding and the kill switch paused the torrent.

## Left for human verification

- Manual screen-reader pass (NVDA/VoiceOver/Orca) on Torrents, Add/Create/Label
  dialogs, the details sheet, and Settings — **Needs human verification**.
- Human visual approval of the Phase 3 screens (the agent's screenshots are
  evidence, not user approval).
- Real-desktop smoke on macOS and Linux (CI runs the full workspace checks,
  loopback core e2e, and Linux Playwright/performance baselines; Windows
  real-desktop CDP was run locally).
- Earlier Phase 0/1/2 carryovers listed in the Phase 2 gate report (e.g.
  branch protection/bad-PR check, physical low-end 60 fps, real-router UPnP,
  public-swarm manual checks, installer/signing checks).
