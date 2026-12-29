# Phase 3 independent verification (real desktop app)

Date: 2026-12-29. Scope: Phase 3 torrent management (T3.1–T3.6), verified by
the engineering agent in the real Tauri desktop build
(`target/debug/swarm-app.exe`, WebView2 on Windows 11) through WebView2 CDP
with Playwright, plus the browser Playwright suite and Rust/UI gates.

This is the agent's own verification evidence, not human sign-off. Manual
screen-reader testing, human visual approval, macOS/Linux real-desktop smoke,
and explicit sign-off for ADR-0013 and ADR-0012 remain **Needs human
verification** (see the Phase 3 gate report).

## Real-desktop setup

- The debug app was built with `pnpm --dir apps/app exec tauri build` with
  `--debug --no-bundle` so the webview loads the embedded production UI, not
  the Vite dev server or mock IPC.
- Each launch used an isolated profile and data folder:
  `SWARM_DATA_DIR=<temp>/verify-phase3/data` (SQLite store, engine state) and
  `WEBVIEW2_USER_DATA_FOLDER=<temp>/verify-phase3/webview` (fresh WebView2
  profile), with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`.
  No CDP configuration was committed to the repository.
- CDP viewport was fixed at 1440x1000, DPR 1. Each launch was ended gracefully
  through `CloseMainWindow()` so Tauri's `RunEvent::Exit` flushed
  `core.shutdown()` (persisting queue order and engine state) before the next
  launch.
- All fixtures were legal: generated deterministic sample torrents/files
  (`Sample Album`, `Sample Two`, `Sample Three`, `Sample Four`), a local HTTP
  server serving a generated `.torrent` for the URL flow, and the Blender
  Foundation open movie **Sintel** via its real public magnet for the real
  download/swarm flow.

## Launch summary

### Launch 1: fresh profile, settings validation and persistence (34/34 checks)

Screenshots `01`–`06`; logs `evidence-launch1.json`, `settings-launch1.json`,
`verify-launch1.log`. 0 console entries.

- Fresh profile booted to `Torrents - Swarm` at `http://tauri.localhost/`
  with `isTauri=true`, no mock IPC, light/comfortable defaults, navigation
  Torrents/Settings/Gallery/Diagnostics, empty queue, no CSP violations.
- Connection: default port empty (ephemeral); port `70000` rejected inline;
  proxy scheme and proxy credentials rejected inline; interface binding
  rejected with the Windows `platform_unsupported` message; saved port 51413
  with a `socks5h://` proxy persisted, then the proxy was cleared for the next
  launch.
- BitTorrent: UPnP persisted on. Speed: schedule enabled without days rejected,
  start `25:00` rejected inline, session limits 256/64 KiB/s and a Monday
  01:00–08:00 schedule persisted. Queue: zero active downloads rejected; 2/4
  persisted. Seeding: default 1.5 ratio / 60 min persisted. Completion: empty
  program rejected; actions persisted. Paths: relative folder rejected;
  download root persisted. Watch: enabled without folder rejected; folder and
  output folder persisted. Advanced: handshake checks persisted. Labels:
  empty state. Appearance: dark/compact persisted. No CSP violations or
  console errors.

### Launch 2: full torrent flows against the real engine (74/74 checks)

Screenshots `07`–`21`; logs `evidence-launch2.json`, `settings-launch2.json`,
`verify-launch2.log`. Console: 84 warnings, 0 errors; all warnings were
`[TAURI] Couldn't find callback id ...` emitted when the verification harness
reloaded the page after attaching its init script, not application errors or
CSP violations.

- Boot restored launch 1 settings and dark/compact appearance, with an empty
  torrent list; appearance was reset to light/comfortable for the table flows.
- Create torrent: piece length 300 KiB rejected inline by Rust; real
  `Sample Album.torrent` created (3 files, 176.1 KiB, real info hash, output
  path echoed, written to disk, magnet matches hash); adding the result
  produced a row with an isolated default output folder, then removed cleanly.
  Fixtures for `Sample Two`, `Sample Three`, and `Sample Four` were written.
- Add flows: empty file preview rejected inline; file preview listed 3 real
  files and embedded trackers; adding the `.torrent` seeded real files and
  the piece map reached 6/6. URL flow fetched the `.torrent` over local HTTP
  twice (preview and add, both 200/262 bytes) and seeded with force-start.
  Drag-drop of a `.torrent` seeded real files; drag-drop of a magnet and
  clipboard paste each opened the Add dialog prefilled.
- Real magnet (Sintel, 11 files, 987 pieces): metadata preview resolved
  (including `Sintel.mp4`), download progressed under the 256 KiB/s session
  limit (`addMs=1247`, 131,072 bytes initially, +982,903 bytes over 4.5 s).
  Toolbar pause stopped progress and disabled Pause; resume progressed again;
  force-start set `forceStart=true`. Pause/resume preserved progress.
- Details: save path shown; labels canonicalized/sorted and persisted in the
  real store; seed-goal ratio 0 rejected inline, per-torrent override
  2.5 ratio / 120 min saved, cleared, and re-applied; file selection unchecked
  files, real engine applied partial selection, then re-selecting all files
  returned to Seeding; peers empty state shown when idle and real Sintel peers
  listed (10 UI rows from 15 RPC rows, TCP/uTP, clients); trackers listed,
  credential/unsupported-scheme values rejected inline, tracker add and remove
  saved through the real readd/bencode rewrite; pieces canvas drawn (Sintel
  20 of 987 present, 2%); per-torrent speed graph visible, non-integer limit
  rejected inline, per-torrent and session limits restored.
- Force recheck returned the seeded torrent to Seeding with 6/6 pieces. Queue
  order: Move up/Move down round-trip persisted across the four managed
  torrents. Search filtered to Sintel; label filter `1080p` showed only
  Sample Album; state filters Seeding (3) and Paused (Sintel) worked; resumed
  Sintel returned to Downloading.
- Labels: Settings showed both labels with 1 torrent each; deleting one label
  kept the other and propagated to the torrent row via SPA navigation.
- Watch folder: dropping a `.torrent` into the configured watch folder added
  it automatically after 1,255 ms, seeding from the watch output folder, with
  the source `.torrent` left in place.
- Pre-restart: proxy (`socks5h://127.0.0.1:1080`) and dark/compact persisted.
  No CSP violations, console errors, or page errors.

### Launch 3: restart, persistence, remove flows (31/31 checks)

Screenshots `22`–`26`; logs `evidence-launch3.json`,
`settings-launch3-before.json`, `verify-launch3.log`. Console: 4 warnings, 0
errors (same reload callback warnings as launch 2).

- Boot restored dark/compact appearance and five torrents: Sample Album
  Seeding with label `1080p`, per-torrent goal 2.5/120, and its output folder;
  Sample Two and Sample Three Seeding; Sintel Downloading (8,585,079 bytes at
  capture) with its custom save path; Sample Four Seeding from `watch-out`.
  Only the undeleted label `1080p` remained. Proxy config was restored at
  engine start and Sintel resumed Downloading; Sintel's piece map showed the
  persisted partial progress.
- Settings UI confirmed persisted values for port 51413 + proxy, UPnP, speed
  limits/schedule, queue 2/4, seeding 1.5/60, completion actions, paths/watch,
  dark/compact radios, advanced handshake checks 2048, labels list, and the
  backend object. Proxy was then cleared and appearance restored to
  light/comfortable.
- Details restored label `1080p` and ratio 2.5 / time 120 goal. Remove dialog
  named the torrent and offered keep/delete choices; Cancel kept the torrent.
  Remove-keep left source files on disk; remove-and-delete removed Sintel's 11
  partial files from disk, deleted watch-folder torrent data, and deleted
  seed-source data. Only Sample Album remained, still Seeding.
- No CSP violations, console errors, or page errors.

## Evidence index

| Files                               | Launch | Contents                                                     |
| ----------------------------------- | ------ | ------------------------------------------------------------ |
| `01-torrents-empty.png`             | 1      | Fresh empty Torrents screen (light/comfortable)              |
| `02-settings-connection-errors.png` | 1      | Connection inline validation errors (port, proxy, interface) |
| `03-settings-connection-saved.png`  | 1      | Connection saved with port + SOCKS5 proxy                    |
| `04-settings-speed.png`             | 1      | Speed limits + weekly alternate-speed schedule               |
| `05-settings-paths-watch.png`       | 1      | Paths and watch-folder settings                              |
| `06-appearance-dark-compact.png`    | 1      | Dark theme + compact density applied                         |
| `07-create-torrent-result.png`      | 2      | Create Torrent result (hash, path, magnet)                   |
| `08-add-preview-file.png`           | 2      | Add dialog file preview + selection                          |
| `09-torrents-seeding.png`           | 2      | Seeded fixture rows + piece map state                        |
| `10-add-preview-url.png`            | 2      | Add dialog URL preview                                       |
| `11-add-preview-magnet.png`         | 2      | Add dialog magnet preview (Sintel metadata)                  |
| `12-torrents-multi.png`             | 2      | Multi-torrent queue with active download                     |
| `13-details-general.png`            | 2      | Details: General tab                                         |
| `14-details-trackers.png`           | 2      | Details: Trackers edit/add/remove                            |
| `15-details-pieces.png`             | 2      | Details: Pieces map (6/6 fixture)                            |
| `16-details-speed.png`              | 2      | Details: Speed graph + per-torrent limits                    |
| `17-details-sintel-peers.png`       | 2      | Details: real Sintel peers                                   |
| `18-details-sintel-pieces.png`      | 2      | Details: Sintel partial piece map                            |
| `19-settings-labels.png`            | 2      | Settings: labels with torrent counts                         |
| `20-torrents-labeled.png`           | 2      | Torrents list filtered/labeled                               |
| `21-watch-added.png`                | 2      | Watch-folder torrent added automatically                     |
| `22-restart-restored-dark.png`      | 3      | Restart restored torrents + dark/compact                     |
| `23-settings-persisted.png`         | 3      | Restored settings screen                                     |
| `24-details-restored.png`           | 3      | Restored label and seed goal in details                      |
| `25-remove-confirm.png`             | 3      | Remove confirmation (keep vs delete data)                    |
| `26-torrents-final.png`             | 3      | Final list (Sample Album seeding)                            |

Logs under `logs/`: `evidence-launch{1,2,3}.json` (every check result, failures
array, captured console entries, extra telemetry such as Sintel bytes/peers),
`settings-launch{1,2,3-before}.json` (persisted backend settings snapshots),
and `verify-launch{1,2,3}.log` (raw run logs).

## Automated gates (final tree)

- `pnpm --dir apps/app/ui typecheck`: 0 errors, 0 warnings.
- `pnpm --dir apps/app/ui test`: 17 files / 115 tests passed, including
  `format.test.ts`, `errors.test.ts`, `torrentProjection.test.ts`,
  `uiAppearance.test.ts`, `settingsForm.test.ts`, `settingsStore.test.ts`,
  `torrentView.test.ts`.
- `pnpm typecheck` and `pnpm test`: `@swarm/ui` 13 files / 169 tests and
  `@swarm/app` 17 files / 115 tests passed.
- `pnpm exec eslint . --max-warnings=0`: clean.
- `pnpm --dir apps/app/ui build`: production build passed with no mock IPC
  markers.
- `PLAYWRIGHT_CHANNEL=chrome pnpm --dir apps/app/ui test:e2e`: 37 functional
  tests passed (gallery + shell + `phase3.spec.ts` 8 tests incl. 2 axe checks)
  and 2 performance tests passed. The performance project reported a 2,000-row
  virtualized scroll average of ~12.4 ms/frame under the 17.5 ms average and
  21 ms p95 caps.
- Rust: workspace fmt/clippy/tests/bindings-check/hygiene/secrets/cargo-deny/
  cargo-audit passed on the Phase 3 code, including
  `crates/swarm-core/tests/phase3_e2e.rs` (real `Core` add → download → pause →
  resume → restart → seed-to-ratio → remove-with-data over loopback),
  `crates/swarm-engine/tests/management.rs` (create/preview/piece-map/tracker
  rewrite/limit round-trip and validation-before-network), and the existing
  engine/core/ipc/Tauri test suites.
- Remote CI: recorded in the Phase 3 gate report in `PROGRESS.md` / `TASK.md`.

## Defects found and fixed during verification

1. Torrent table columns clipped at real window widths; fixed at the root
   cause by moving Phase 3 column widths/overflow rules into
   `TorrentsScreen.svelte` instead of overriding `DataTable`'s layout. The
   `DataTable` change for Phase 3 is limited to optional single-row selection
   (`selectedIndex`/`onrowselect`/`aria-selected`).
2. Re-checking visual/behavioral defects during the three real-desktop
   launches also verified queue ordering, toast/error rendering, and the
   settings validation paths; no defect remains open in the verified Windows
   flows.

## Explicit limitations (not defects; ADR-0013)

- No per-file priority tiers (select/skip only), no tracker announce
  status/errors, no per-peer flags/progress/rates, no per-peer piece
  availability, no create-torrent private flag, no interface-drop kill switch,
  UDP trackers unproxied when a SOCKS5 proxy is set (DHT is forced off), and
  interface binding is unsupported on Windows.
- Upload bytes/ratio persist only for the app session (banked across pause,
  recheck, tracker/limit re-add), resetting on restart.
- Network/proxy/interface/advanced settings apply on next app start; the UI
  shows "Restart required to take effect."

## Left for human verification

- Manual screen-reader pass (NVDA/VoiceOver/Orca) on Torrents, Add/Create/
  Label dialogs, details sheet, and Settings.
- Human visual approval of the Phase 3 screens (the agent's screenshots are
  evidence, not user approval).
- Real-desktop smoke on macOS and Linux (CI runs the full workspace checks,
  loopback core e2e, and Linux gallery baselines; Windows real-desktop CDP was
  run locally).
- Explicit human approval of ADR-0013 (Phase 3 engine-gap workarounds and
  limitations) and ADR-0012 (librqbit resume-during-initialization workaround)
  at the Phase 3 gate.
- Earlier Phase 0/1 carryovers listed in the Phase 2 gate report.
