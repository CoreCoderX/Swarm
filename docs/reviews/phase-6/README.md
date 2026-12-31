# Phase 6 desktop polish review and evidence

Date: 2026-12-31. Scope: Phase 6 (T6.1-T6.4) on branch
`phase/6-desktop-polish`. This is the engineering agent's own evidence and
self-review, not human sign-off.

## Status summary

| Item                                | Status                       | Evidence / reason                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ----------------------------------- | ---------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| T6.1 native desktop integration     | **Needs human verification** | ADR-0021; tray/menu bar, start-on-login reconciliation with rollback, single-instance forwarding, `magnet:`/`.torrent` external source validation, completion notifications/actions, and window-state persistence are implemented with unit/roundtrip tests. Windows 11 real-desktop checks passed on final HEAD `98ef9e3` (tray Show/Quit and left-click, close-to-tray, start-on-login on/off, single instance, `.torrent` ShellExecute and magnet command-line handoff into the Add dialog, completion notification recorded in WPDB, window-state save and exact restore). Residual NHV: macOS/Linux tray/menu bar and handoff, visually rendered toast/click/action, magnet default selection when another handler (qBittorrent) is already registered, multi-monitor/DPI window-state. |
| T6.2 packaging, licensing, and SBOM | **Needs human verification** | ADR-0022; final-HEAD Windows NSIS 8,126,299 bytes and MSI 11,481,088 bytes built with GPL-3.0-or-later and third-party notices, `libmpv-2.dll` excluded, About dialog and deterministic license report (577,424 bytes) + CycloneDX SBOM (744,374 bytes) verified; silent NSIS install/uninstall on Windows 11 verified (files, Start Menu shortcut, uninstall key, licenses, registry cleanup/restore). macOS/Linux/Flatpak installers, signing, and GPLv3 corresponding-source obligations remain open.                                                                                                                                                                                                                                                                                     |
| T6.3 signed updater                 | **Needs human verification** | ADR-0023; desktop-only `tauri-plugin-updater` 2.14.1 wired from Rust with fail-closed provisioning, minisign verification, stable/beta channels without fallback, opt-in default-off setting, proxy/interface policy, bounded channels/caps, six IPC commands, UI section, mock parity, and rollback guidance; no signing keys/endpoints exist (H5/H6), so no live signed update was executed.                                                                                                                                                                                                                                                                                                                                                                                               |
| T6.4 performance pass               | **Needs human verification** | ADR-0024; viewport-scoped statistics deltas, structural broadcast, shared `Arc` stats, 64 KiB delta chunking, in-place UI projection, and performance tests implemented. Budgets measured on the shared Windows 11 host meet the one-core idle, app-process RAM, frame-pacing, search latency, and installer-size targets with the caveats below; other OSes, target hardware, Android battery, live stream/seek benchmarks, and uninstrumented profiling remain human verification.                                                                                                                                                                                                                                                                                                         |
| Phase 6 gate                        | Pending                      | Human approval required after reviewing this evidence and the open items below.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

## Budgets against AGENTS.md §9

| Budget                                                             | Result on final code                                                                                                                                                                                                                                                                                                                                                                                                                                                           | Status / caveat                                                                                                                                                                                                                                                                              |
| ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Cold start to interactive 200-torrent list ≤ 1.5 s                 | Windows 11 release exe, 200 synthetic persisted torrents: wall time 1.772 s, 1.227 s, 1.102 s (median 1.227 s) with CDP/Playwright attached; WebView page-to-ready 0.879 s, 0.666 s, 0.637 s. `[data-stat=total]` read `200`, 9 rows in DOM.                                                                                                                                                                                                                                   | Met on this host by median wall and every page-to-ready sample; the first run exceeded 1.5 s with CDP overhead and cold file cache. This is a shared Windows host and synthetic tiny local torrents, not a mid-range laptop baseline. Target-hardware and uninstrumented startup remain NHV. |
| Idle RAM, 100 paused torrents ≤ 150 MB excluding WebView baseline  | Detached CDP, 100/100 rows paused: app process 40,349,696 bytes working set / 11,776,000 bytes private (38.48 / 11.23 MiB). Total process tree (7 processes, 6 WebView2) 463,319,040 bytes working set / 242,388,992 bytes private (441.86 / 231.16 MiB); WebView2 alone 422,969,344 bytes working set / 230,612,992 bytes private (403.38 / 219.93 MiB). 200 paused reference: total 478,048,256 / 256,790,528 bytes.                                                         | Excluding WebView baseline: met (app process well under 150 MB). Total tree including the WebView2 baseline is reported separately and exceeds 150 MB on this host; WebView2 baseline is excluded by the budget. NHV on other OS/runtime baselines.                                          |
| 60 fps scrolling 2,000 rows, no frame > 32 ms during stats updates | Final `pnpm --dir apps/app/ui test:e2e` passed: scroll samples 121, average 16.666 ms, p95 16.8 ms, max 16.8 ms, 18 rows in DOM, 38,400 px scrolled; stats samples 253, average 16.666 ms, p95 16.7 ms, max 16.8 ms, 4 stats updates observed, 13 rows in DOM, `changedAfterBaseline=true`.                                                                                                                                                                                    | Met in the Playwright Chromium mock-IPC performance project; threshold kept at ≤17.5 ms average / ≤21 ms p95 / ≤32 ms max. Real WebView2 frame pacing on target hardware was not profiled and is NHV.                                                                                        |
| IPC stats ≤ 4 events/s, visible rows only, batch ≤ 64 KiB          | Core coalesces stats to 250 ms and shares one immutable `Arc<[TorrentStatsSnapshot]>`; forwarder flushes at 250 ms and catches up viewport rows; structural changes broadcast; delta batches split at 64 KiB (512-byte envelope reserve, serialized row costs, removed-hash costs) preserving order. Rust tests cover chunk splitting, viewport catch-up, structural-only hidden updates, and validation; UI tests cover throttled viewport reporting and in-place projection. | Met by design and unit/roundtrip tests; no byte-level capture of a real WebView bridge session was taken, so live wire payload verification is NHV.                                                                                                                                          |
| Stream first frame ≤ 5 s warm swarm; seek downloaded ranges ≤ 2 s  | Phase 5 Windows real-desktop `streaming` 12/12 confirmed playback while downloading, buffering on a missing range, and recovery; T6.4 did not add wall-clock benchmarks for the 5 s/2 s budgets on the final code.                                                                                                                                                                                                                                                             | Functional behavior verified in Phase 5; explicit final-code timing benchmarks are NHV.                                                                                                                                                                                                      |
| Idle CPU < 1%                                                      | Detached CDP, 100/100 rows paused, 11.036 s sample: total 0.991% of one core (app 0.14%, WebView2 0.85%). 200 paused reference: total 1.41% (app 0.42%, WebView2 0.99%). With Playwright CDP attached the 100-paused tree measured 4.24% (app 0.85%, WebView2 3.39%), showing instrumentation overhead.                                                                                                                                                                        | Met narrowly on the detached 100-paused host run; total includes WebView2. Uninstrumented idle CPU and other OS measurements remain NHV.                                                                                                                                                     |
| Android battery: no wake locks outside transfers                   | Phase 7 not started; no Android device/battery measurement was made.                                                                                                                                                                                                                                                                                                                                                                                                           | Deferred to T7.1/T7.2 and NHV.                                                                                                                                                                                                                                                               |
| Installer size tracking; regressions > 10% justified               | Versus T6.2 baseline: `swarm-app.exe` 30,612,480 vs 28,945,408 bytes (+1,667,072, +5.76%); MSI 11,481,088 vs 10,817,536 bytes (+663,552, +6.13%); NSIS 8,127,003 vs 7,775,374 bytes (+351,629, +4.52%).                                                                                                                                                                                                                                                                        | All Windows artifacts below the 10% threshold, so no regression justification is needed. macOS/Linux installer sizes are not measured on this Windows host (NHV).                                                                                                                            |

## Release build artifacts

`just build` exited 0 on the final T6.4 code (release profile with `lto = "thin"`,
`codegen-units = 1`, `strip = "symbols"`, Rust compile 11m38s). The UI production
bundle check passed earlier in T6.4: 30 files, no mock IPC markers. On final
HEAD `98ef9e3` the bundles were rebuilt with `CARGO_BUILD_JOBS=2`: MSI
11,481,088 bytes, NSIS `Swarm_0.1.0_x64-setup.exe` 8,126,299 bytes (704 bytes
smaller than the T6.4 build, +4.51% vs T6.2), and installed `swarm-app.exe`
30,612,480 bytes. Artifacts are unsigned until H6 signing credentials exist,
and exclude `libmpv-2.dll` (ADR-0022, ADR-0020 deferred).

| Artifact                                               | T6.2 baseline (bytes) | T6.4 (bytes) | Delta (bytes) | Delta (%) |
| ------------------------------------------------------ | --------------------: | -----------: | ------------: | --------: |
| `target/release/swarm-app.exe`                         |            28,945,408 |   30,612,480 |      +1667072 |    +5.76% |
| `target/release/bundle/msi/Swarm_0.1.0_x64_en-US.msi`  |            10,817,536 |   11,481,088 |      +663,552 |    +6.13% |
| `target/release/bundle/nsis/Swarm_0.1.0_x64-setup.exe` |             7,775,374 |    8,127,003 |      +351,629 |    +4.52% |

## Real-application measurements

Method: Windows 11 shared host, `target/release/swarm-app.exe`, isolated
`SWARM_DATA_DIR` synthetic fixtures built by a temporary helper that was
deleted before commit. The fixtures contain 200/100 tiny 4 KiB local files
with one 16 KiB piece, no trackers or peers, and DHT/LSD/UPnP disabled; store
restored rows as desired-active. Startup was measured by launching the app with
WebView2 CDP enabled and waiting for `[data-stat=total]` to equal the persisted
count with at least one table row. Wall time includes process launch and
CDP/Playwright attach overhead; page-to-ready is WebView `performance.now()` at
readiness. Idle was measured after invoking `torrent_pause` on every row via
IPC and confirming all 100/200 rows were `paused`; the measurement script used
PowerShell `Win32_Process` working set/private bytes and CPU time over ~10-11 s
after settling, with one-core CPU percentages.

### Startup with 200 persisted torrents

| Run (order) | Wall ms | CDP attach overhead ms | Page-to-ready ms | Rows in DOM | Total text |
| ----------- | ------: | ---------------------: | ---------------: | ----------: | ---------: |
| 1           |    1772 |                  895.2 |            878.8 |           9 |        200 |
| 2           |    1227 |                  562.5 |            666.3 |           9 |        200 |
| 3           |    1102 |                  467.6 |            636.8 |           9 |        200 |
| Median      |    1227 |                  562.5 |            666.3 |           9 |        200 |

Caveats: CDP/Playwright instrumentation is included in wall time; the first run
was cold; this is not a mid-range laptop baseline; restored rows are treated
as desired-active, so a few queue slots may be active but have no peers or
trackers. All fixture/measurement scripts and data lived outside the repo and
were removed.

### Idle with all rows paused via IPC

Detached raw CDP (paused all rows, closed the debugging WebSocket, waited 8 s,
sampled ~10 s; remote-debugging port still enabled by launch environment, no
debugger attached):

| Rows paused | Processes | App WS / private (MiB) | WebView2 WS / private (MiB) | Total WS / private (MiB) | Total CPU % one core |
| ----------: | --------: | ---------------------: | --------------------------: | -----------------------: | -------------------: |
|     100/100 |         7 |          38.48 / 11.23 |             403.38 / 219.93 |          441.86 / 231.16 |               0.991% |
|     200/200 |         7 |          41.64 / 14.14 |             414.26 / 230.74 |          455.90 / 244.89 |                1.41% |

An earlier 100-paused run with Playwright CDP attached measured app 0.85% /
WebView2 3.39% / total 4.24% CPU, which shows the instrumentation overhead and
was not used as the budget result. WebView2 process count is 6 in all runs.
The true uninstrumented Tauri idle measurement on target hardware remains NHV.

## E2E performance evidence on the final code

`pnpm --dir apps/app/ui test:e2e` exited 0 on the final code:

- Chromium project: **50 passed** (55.9 s), including `phase5.spec.ts` 2/2 and
  the axe/visual accessibility specs.
- Performance project: **3 passed** (22.9 s):
  - scroll: `sampleCount=121`, `averageMs=16.666`, `p95Ms=16.8`,
    `maxMs=16.8`, `rowsInDom=18`, `scrolledDistance=38400`;
  - stats frames: `sampleCount=253`, `averageMs=16.666`, `p95Ms=16.7`,
    `maxMs=16.8`, `updatesObserved=4`, `rowsInDom=13`,
    `changedAfterBaseline=true`;
  - search/filter: `filterMs=35.6` (budget <150 ms).

An earlier shared-host run had the scroll test fail once with average
18.50 ms / p95 33.4 ms due to host jitter while the rest of the suite passed;
the threshold was not weakened, and the final full rerun above passed both
projects. Performance specs use the dev mock IPC, not the real WebView2
bridge.

## Automated verification on the final code

Commands were run from the repository root on Windows 11 with `-j 2` on every
Cargo invocation. The release build and artifact measurements were run on the
same final T6.4 code before documentation-only edits.

- `cargo fmt --all -- --check` -> exit 0.
- `cargo clippy -p swarm-core -p swarm-ipc -p swarm-app --all-targets --all-features -j 2 -- -D warnings` -> exit 0 (23.11 s).
- `cargo test -p swarm-core -p swarm-ipc --all-features -j 2` -> `swarm-core` 90 lib + 1 integration test passed, `swarm-ipc` 45 lib tests passed, doc-tests 0; 0 failed/ignored.
- `cargo test -p swarm-app --all-features -j 2` -> 43 lib + 17 `ipc_roundtrip` tests passed, 0 doc tests; 0 failed/ignored.
- `cargo run -p swarm-app --features bindings --bin export_bindings -j 2 -- --check` -> exit 0 (includes generated `coreSetViewport`; 69 commands total).
- `cargo run -q -p xtask -j 2 -- hygiene` -> `hygiene: OK (412 files scanned)`.
- `cargo run -q -p xtask -j 2 -- secrets` -> `secrets: OK (547 files scanned)`.
- `pnpm lint` -> exit 0 (ESLint with zero warnings).
- `pnpm typecheck` -> 0 errors / 0 warnings.
- `pnpm test` -> `@swarm/ui` 13 files / 172 tests passed; `@swarm/app/ui` 32 files / 292 tests passed (45 files / 464 tests total, 0 failed).
- `pnpm --dir apps/app/ui test:e2e` -> 50 Chromium + 3 performance passed.
- `pnpm format:check` -> exit 0 (`All matched files use Prettier code style!`).
- `just build` -> exit 0; artifact sizes recorded above. UI production
  bundle check -> 30 files, no mock IPC markers.

Final-HEAD gate rerun on 2026-12-31 (`CARGO_BUILD_JOBS=2`):
`just check` exited 0 (fmt, workspace clippy `-D warnings`, workspace tests,
bindings check, hygiene 413 files, secrets 549 files, licenses 577,424 bytes,
SBOM deterministic 744,374 bytes, `cargo deny check` advisories/bans/licenses/
sources ok, `cargo audit` exit 0 with 5 allowed unmaintained/yanked warnings,
Prettier, tokens, ESLint, typecheck, `@swarm/ui` 13 files/172 tests, app UI
32 files/292 tests, production bundle 30 files no mock IPC). Explicit
`cargo deny check`, `cargo audit`, `just licenses-check`, and `just sbom-check`
were then run individually and all exited 0. The temporary seeder example
(`crates/swarm-cli/examples/p6_seed.rs`) was deleted before this run; workspace
clippy had failed on it first, and was rerun clean after deletion.

Earlier T6.4 narrow checks were not rerun separately because the workspace-wide
`just check` above superseded them on the same final code.

Test additions in T6.4: viewport cache/chunking/forwarder unit tests in
`core_stream.rs` (8), core `Arc`/structural event tests, `apply_torrent_stats`
round-trip test, `core_set_viewport` validation/roundtrip test, UI
viewport reporting store tests (7), in-place projection fast-path tests, mock
viewport/chunking/structural tests (19 mock suite total), and `DataTable`
range-reporting tests. The updated Phase 5 `phase5.spec.ts` pause assertion
polls the pause range before reading the slider so async telemetry cannot make
the test racy.

## Security and capability review

- **T6.4:** no new dependencies, network calls, telemetry, Tauri plugins, or
  capabilities. Capabilities remain `core:default`; no new CSP exceptions. The
  only new IPC surface is `core_set_viewport`, validated in Rust: at most 256
  info hashes (`invalid_request`/`info_hashes`/`too_many`), malformed hashes
  rejected (`info_hashes`/`invalid`), case-insensitive dedupe, and an empty
  list distinct from the pre-report all-rows default. The UI viewport is
  treated as untrusted input. Delta batches are chunked at 64 KiB preserving
  order, and oversized individual rows are isolated rather than truncated.
  Hidden rows only receive statistics deltas when they catch up or scroll into
  view; structural changes broadcast for every row. `CoreEvent::StatsUpdated`
  shares an immutable `Arc` snapshot; stale/lagged streams refresh from
  `core.list()`. Untrusted names remain plain text. Test fixtures are legal
  synthetic files generated in a temp directory; no secrets, no real content.
- **Carry-over T6.1-T6.3:** desktop plugins are registered from Rust with
  `core:default` only; updater plugin has no JavaScript permissions,
  compile-time fail-closed provisioning, minisign verification before install,
  no downgrades, opt-in default-off, no identifiers, and bounded channels and
  payload size; release installers exclude `libmpv-2.dll` and include GPL and
  third-party notices. No capability or CSP changes in T6.4.
- **Release hygiene:** temporary fixture/measurement scripts and data were
  removed from the repo and temp directory before commit; no signing keys
  exist or were committed.

## Decisions recorded

- ADR-0021: native desktop integration plugins and seams (tray, autostart,
  single instance, deep links/file association, notifications, window state).
- ADR-0022: packaging, GPL/third-party notices, SBOM, `libmpv-2.dll`
  exclusion from official installers pending GPLv3 source-offer approval.
- ADR-0023: signed, opt-in, channel-aware updater with fail-closed
  provisioning, minisign verification, no channel fallback, and rollback
  guidance.
- ADR-0024: viewport-scoped statistics deltas with per-subscription sent
  baseline, structural broadcast, 64 KiB chunking, shared `Arc` stats, and
  in-place UI projection.
- No change to earlier ADRs (including ADR-0020 libmpv deferral/source
  obligations and ADR-0007 IPC contract beyond the additive command).

## Windows 11 real-desktop verification on final HEAD (98ef9e3)

Run on the shared Windows 11 host against the freshly rebuilt NSIS/MSI from
HEAD `98ef9e3` (`CARGO_BUILD_JOBS=2`; NSIS 8,126,299 bytes, MSI 11,481,088
bytes). Test fixtures were synthetic: a 921,600-byte file served by a
temporary local seeder; appdata and download directories were fresh and
outside the repo. Temporary scripts/fixtures were removed after the run.

- **Install/uninstall:** silent per-user NSIS install (`/S`) placed
  `swarm-app.exe` (30,612,480 bytes) and `licenses/` in
  `%LOCALAPPDATA%\Swarm`, created Start Menu `Swarm.lnk`, and registered HKCU
  uninstall entry `Swarm` 0.1.0. Silent uninstall exited 0, removed the
  install directory, shortcut, and uninstall entry, deleted the Swarm
  `magnet`/`BitTorrent metainfo` classes, restored the saved `.torrent`
  default, and left no Swarm Run value. Pre-install `.torrent` registry state
  was restored from backup; the test `%APPDATA%\dev.swarm.client` directory
  was removed while `%LOCALAPPDATA%\dev.swarm.client\EBWebView` was kept.
- **Download and completion notification:** adding `p6-fixture`
  (`772daf43b4b0af1d93be433117052f62b1904f8b`) through the UI reached
  `Checking 100%` then `Seeding 100%`; the downloaded `fixture.bin` was
  921,600 bytes with SHA-256
  `5c0008aed5740e1813c62b5dad74a6ba6a86ebaf2579fe6e19e1c0b87f6bdfee`,
  matching the seed. Windows notification platform recorded the completion
  toast in `wpndatabase.db` (`HandlerId` 800 -> `PrimaryId`
  `dev.swarm.client`, `HandlerType` `app:desktop`, payload
  `<toast duration="short">` with `Download complete` and
  `p6-fixture finished downloading.`, arrival
  2026-12-31T13:44:25Z). The composited banner was not captured visually and
  click/actions were not exercised.
- **Start on login:** enabling wrote
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Swarm =
"C:\Users\sivap\AppData\Local\Swarm\swarm-app.exe"`; disabling removed it.
- **Close-to-tray and single instance:** enabling hide-to-tray saved
  `hide_to_tray_on_close=true`; `WM_CLOSE` hid the window and kept the
  process alive. A second instance without arguments exited 0, restored the
  hidden window, and the process count stayed 1. A second instance with a
  magnet exited 0 and left the first instance running.
- **Tray and menu:** the tray icon was reachable as `Swarm` in the Windows 11
  overflow; left-click Show restored the hidden window. Right-click opened the
  native Win32 `#32768` menu with `Show Swarm` and `Quit Swarm`; the menu
  stayed open across hiding (the window became invisible) and `Show Swarm`
  restored it; `Quit Swarm` exited gracefully with code 0.
- **Window state:** moving the window to outer rect `160,120,1160,780`
  (1000x660) and quitting gracefully wrote
  `%APPDATA%\dev.swarm.client\.window-state.json` (`width` 982, `height` 613,
  `x` 160, `y` 120); relaunch restored the exact outer rect
  `160,120,1160,780`. Kill without graceful exit did not write the file.
- **Associations and handoff:** installer registration writes
  `HKCU\Software\Classes\magnet` (`URL Protocol`, `DefaultIcon`,
  `shell\open\command = "...\swarm-app.exe" "%1"`) and points
  `HKCU\Software\Classes\.torrent` at `BitTorrent metainfo` (with backup value
  for restore). On this PC `AssocQueryString` resolved `.torrent` to
  `swarm-app.exe "%1"` (friendly `Swarm`) but `magnet` to
  `qBittorrent.Url.Magnet` (`qBittorrent - A Bittorrent Client`), because
  qBittorrent is already registered/selected as the system magnet handler;
  Windows 10+ keeps protocol default selection user-controlled. Handoff
  itself worked: `ShellExecute` on `p6-handoff.torrent` showed the Add dialog
  File tab with `p6-handoff.torrent (486 B)`, and launching the registered
  command shape with a magnet URL opened the Add dialog Magnet tab prefilled
  with the canonical `magnet:?xt=urn%3Abtih%3A...&dn=Handoff+Probe`.
  After uninstall, `.torrent` fell back to Windows `OpenWith.exe` (the
  pre-install state) and `magnet` remained qBittorrent.

## Not verified and exact human steps

1. **T6.1 native desktop integration (macOS/Linux and residual Windows).**
   Windows tray/menu, close-to-tray, start-on-login, single instance,
   `.torrent` ShellExecute handoff, magnet argument handoff, notification
   platform delivery, and window-state restore were verified as above. Still
   human verification: visually displayed toast banner and click/action
   buttons; manually selecting Swarm as the default `magnet:` handler when
   another handler already owns it (Windows requires user choice); tray/menu
   bar Show/Quit, login item, single-instance args, deep-link/association
   open flow, and window-state restore across monitors/DPI on macOS and Linux;
   MSI install/uninstall (NSIS was exercised); Android parity is Phase 7.
2. **T6.2 packaging and legal (macOS/Linux/Flatpak + signing).** Windows MSI
   and NSIS builds are green in CI and NSIS clean install/uninstall was
   verified on Windows 11. Build macOS app/DMG and Linux
   deb/rpm/AppImage/Flatpak on those OSes or CI; install on clean VMs, confirm
   GPL/third-party notices are present in the installer and About dialog,
   confirm no `libmpv-2.dll`, run Flatpak builder/lint and AppStream
   validation, and obtain human legal approval and H2/H5/H6 decisions.
   Resolve GPLv3 corresponding-source obligations for the exact pinned libmpv
   build before shipping Tier 2; official installers stay Tier 1 until then.
3. **T6.3 signed updater (H5/H6).** Provision real `SWARM_UPDATER_PUBKEY`,
   `SWARM_UPDATER_STABLE_ENDPOINT`, `SWARM_UPDATER_BETA_ENDPOINT`, hosting, and
   sign installers/Tauri updater artifacts; test check, download, signature
   tamper rejection, cancel/resume, restart/exit into install, channel switch
   without fallback, rollback to the previous release, and proxy/interface
   behavior on Windows and macOS/Linux. Confirm no user/install identifiers are
   sent and that release notes render as plain text.
4. **T6.4 performance on target hardware/OS.** Measure cold start to
   interactive list on a mid-range laptop with 200 real persisted torrents
   without CDP instrumentation; measure uninstrumented idle CPU and RAM for
   100 paused torrents and report the WebView baseline separately; profile
   real WebView2/WebKitGTK frame pacing during Tauri stats updates; capture
   actual IPC event rate and serialized payload bytes on the bridge with
   hundreds/thousands of torrents; run warm-swarm first-frame ≤ 5 s and
   downloaded-range seek ≤ 2 s benchmarks; measure Android battery/wake locks
   when T7.1 implements them; verify macOS/Linux behavior.
5. **Carry-over human verification.** Phase 4 live Prowlarr/Torznab and
   manual NVDA/VoiceOver/Orca passes; Phase 5 physical Android device,
   non-x86_64, external intents, macOS/Linux external-player handoff, and
   manual screen-reader/keyboard passes remain open as listed in
   `docs/reviews/phase-5/README.md`. Phase 7 Android work is tracked
   separately.
6. **Phase gate.** Review this evidence, the T6.1-T6.3 ADRs/runbooks, and the
   open human decisions (H2 name/bundle ID, H5 distribution, H6 signing,
   GPLv3 source offer) before approving Phase 6.

## v0.1 release blockers (Needs human verification)

These cannot be completed on this Windows host and remain open as release
blockers:

- Signed updater provisioning and live signed update testing (H5/H6 keys,
  endpoints, hosting, signed installers); see T6.3.
- macOS and Linux desktop runtime/installer verification (tray/menu bar,
  autostart, deep links/associations, notifications, window state, packages,
  Flatpak build/lint and AppStream validation).
- On-device Android verification (emulator smoke is CI-covered; physical
  device, non-x86_64, intents, on-screen subtitle rendering) and Android
  battery/wake-lock measurement.
- Manual screen-reader and keyboard passes on all platforms.
- Visually rendered Windows toast banner and click/action buttons (WPDB
  delivery evidence only so far).
- `magnet:` default association on systems where another protocol handler
  (here qBittorrent) is already selected; Windows requires user choice.
- GPLv3 corresponding-source offer/archive approval for the pinned libmpv
  build, OS code signing/notarization, and MSI install/uninstall on a clean
  Windows machine.
