# ADR-0021: Desktop integration through pinned Tauri plugins behind shell seams

- **Status:** Accepted
- **Date:** 2026-12-31
- **Deciders:** Engineering agent (Phase 6 implementation)
- **Related tasks:** T6.1
- **Related ADRs:** ADR-0007, ADR-0011, ADR-0013, ADR-0020

## Context

T6.1 requires native desktop integration on Windows, macOS, and Linux: a tray
or menu-bar icon, start-on-login, single-instance behavior, `magnet:` and
`.torrent` handling opened through the operating system, completion
notifications, and window state persistence. The shell must stay thin
(`AGENTS.md` §2.2): business behavior belongs to `swarm-core`/`swarm-ipc`, OS
integration belongs in `apps/app/src-tauri`, Android parity work (foreground
service, notification actions, intent handling) is deferred to T7.1/T7.2, and
user-facing shell labels must come from the UI localization catalog rather
than from Rust strings (`AGENTS.md` §11).

The existing desktop shell only registered the Android platform/player and
Windows libmpv plugins. Tauri 2 provides official plugins for each required
capability, but their APIs, threading rules, Linux/Windows/macOS differences,
and required JavaScript capabilities need to be verified for the pinned
versions before wiring them in.

## Options considered

- **Write native platform code for each integration.** Rejected. It would
  duplicate well-maintained platform handling (Windows registry run keys,
  macOS LaunchAgent/Login Items, Linux XDG autostart, tray/icon themes, deep
  link registration, window geometry persistence) in a crate that must remain
  thin, add unsafe/platform-specific code outside the existing ADRs, and
  create unnecessary Windows/macOS/Linux maintenance surface.
- **Expose desktop plugin commands to the WebView through JS capabilities.**
  Rejected. The desktop shell and `swarm-core` already own the behavior; the
  UI only needs typed IPC commands (`app_platform`, `settings_set_desktop`,
  `desktop_set_labels`, `external_sources_subscribe`). Keeping every desktop
  plugin call in Rust preserves the least-privilege capability set
  (`core:default` only) and keeps untrusted arguments out of direct JS plugin
  APIs.
- **Register the official Tauri plugins behind narrow shell seams (chosen).**
  Pin `tauri-plugin-autostart` 2.7.0, `tauri-plugin-deep-link` 2.6.3,
  `tauri-plugin-notification` 2.8.1, `tauri-plugin-single-instance` 2.5.5, and
  `tauri-plugin-window-state` 2.5.1 (all `Apache-2.0 OR MIT`,
  `default-features = false`, compiled only for Windows/macOS/Linux). The
  existing Tauri `tray-icon` feature provides the tray. `apps/app/src-tauri/src/
desktop.rs` holds testable shell state against seam traits
  (`AutostartController`, `Notifier`, `TrayController`, `ActionRunner`), and
  `desktop/platform.rs` is the only file that names Tauri plugin types.

## Decision

### Plugin registration and configuration

- The plugins are target-gated dependencies
  (`cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))`)
  and are registered in `lib.rs` before setup. Single-instance is registered
  first so a second launch forwards its arguments and exits before other
  plugins initialize.
- `tauri.conf.json` declares the `magnet` deep-link scheme
  (`plugins.deep-link.desktop.schemes`) and the `.torrent` file association in
  `bundle.fileAssociations` (`ext: ["torrent"]`, MIME
  `application/x-bittorrent`, role `Viewer`). No plugin JS capabilities are
  added; the capabilities file remains `core:default` only.
- Window-state persistence uses `StateFlags::SIZE | POSITION | MAXIMIZED |
DECORATIONS | FULLSCREEN` and explicitly excludes `VISIBLE`, so a window
  closed to the tray is not restored hidden on the next launch.

### Shell seams and behavior

- **Autostart:** `TauriAutostart` wraps `AutoLaunchManager`. `settings_set_desktop`
  reconciles the OS login item first (via `spawn_blocking`) and persists the
  new core settings; if persistence fails the previous OS registration is
  restored. Startup reconciliation logs failures without failing startup.
  Errors map to `desktop_autostart_failed` with a short `rule` detail
  (`unavailable`, `blocking_failed`, `os_error`); no prose or paths cross IPC.
- **Tray:** `TauriTray` builds the tray lazily on the first `desktop_set_labels`
  call because it needs localized labels. Tauri tray/menu operations wait on
  the main thread, so `ShellDesktop::set_labels` invokes the seam from a
  blocking worker; the main-thread menu/tray handlers never lock that handle
  mutex. Left click or double click restores and focuses the main window;
  "Show" restores/focuses and "Quit" marks quitting and exits. Close requests
  hide to the tray only while the tray exists and `hide_to_tray_on_close` is
  enabled.
- **Labels:** the UI sends `ShellLabelsDto` from the active i18n catalog
  (`shell.tray.*`, `shell.notification.*`). Rust validates non-empty trimmed
  labels, per-field length caps (120 chars for tray labels, 240 for
  notification templates), and rejects control characters. Notification
  `{name}` is rendered single-pass after stripping control characters from the
  torrent name and bounding the rendered line (512 chars).
- **Notifications:** completion notifications wait in a bounded queue
  (capacity 16, newest dropped when full) until labels arrive, then flush;
  delivery failures log a rule token. The notifier checks plugin state before
  calling `NotificationExt` because the plugin panics when its state is absent.
- **Single instance and external sources:** the single-instance callback
  restores the window and forwards its arguments with the second instance's
  working directory. Startup arguments are parsed on all desktop platforms
  (`magnet:`, `file:` URLs, and paths; `C:` drive prefixes remain paths).
  Deep links are subscribed with `on_open_url`; only Linux calls
  `register_all()` at runtime (Windows installers register schemes/associations
  and macOS uses the bundle metadata), and macOS reads startup URLs once from
  `get_current`.
- **External-source validation and delivery:** arguments are treated as
  untrusted. Magnets are parsed/normalized through `swarm-domain` and
  `ExternalSourceDto::magnet`; `.torrent` files must have the `.torrent`
  extension, be regular non-empty files no larger than
  `MAX_TORRENT_FILE_DTO_BYTES`, and are read on the blocking pool. Sources go
  through a bounded pending queue (capacity 32) and a single subscription
  channel: `external_sources_subscribe` sends a `snapshot` (`seq = 1`) of
  pending sources and then live `source` events (`seq = 2+`); a failed
  delivery resets the sequence and requeues the source. The UI re-queues
  unconsumed sources across reconnects and opens the Add Torrent dialog with
  the source pre-filled.
- **Completion actions:** `TauriActionRunner` opens the containing folder with
  `explorer`/`open`/`xdg-open` and launches the configured program with a
  direct `Command` argument vector (no shell interpolation). Spawned processes
  are reaped on a dedicated short-lived thread so they do not stay zombies and
  the UI thread/commands never block.
- **UI parity surface and settings:** `app_platform` returns `desktop` or
  `android`. The Settings screen shows start-on-login and hide-to-tray
  switches only on desktop (optimistic immediate persist, disabled while
  saving, revert plus localized error on failure) and an explicit platform
  note on Android instead of dead controls. The shell pushes localized labels
  to Rust on layout mount and locale changes.

## Consequences

- **Positive:** desktop integration stays in the thin shell behind fakes and
  seam traits, unit/roundtrip tests run on any OS without a webview, no new
  JavaScript capabilities are granted, and localization remains UI-owned.
- **Negative / costs:** five Tauri plugins plus their transitive crates
  (`auto-launch`, platform registries/DBus dependencies) enlarge the desktop
  build and require `cargo deny`/`cargo audit` coverage. Tray creation blocks
  until the main thread can execute the build and is therefore deferred to
  the first label update. The behavior of tray menus, notifications, autostart
  registration, and deep-link/file-association registration was verified on
  Windows 11 on 2026-12-31, but still needs real-desktop verification on
  macOS and Linux; visual toast rendering/click and user-chosen magnet
  defaults remain human verification.
- **Follow-ups:** T6.2 must ensure installers register the `magnet` scheme and
  `.torrent` association and package the libmpv DLL with GPLv3 notices/source
  offer. T6.3 adds the updater behind the same shell boundaries. T7.1/T7.2
  own Android foreground-service notifications, tray-less parity, and intent
  handling.

## Evidence and sources

- Pinned crates inspected in the local cargo registry (`Cargo.toml` and source
  for `tauri-plugin-autostart-2.7.0`, `tauri-plugin-deep-link-2.6.3`,
  `tauri-plugin-notification-2.8.1`, `tauri-plugin-single-instance-2.5.5`,
  `tauri-plugin-window-state-2.5.1`; all `Apache-2.0 OR MIT`).
- `apps/app/src-tauri/src/desktop.rs` (seams, hub, validation, tests),
  `apps/app/src-tauri/src/desktop/platform.rs` (plugin wiring), `lib.rs`
  (plugin order and startup), `tauri.conf.json` (deep-link config and file
  association), `crates/swarm-ipc/src/desktop.rs` (DTOs/validation).
- Tests run on 2026-12-31 (Windows host): `cargo clippy -p swarm-domain -p
swarm-core -p swarm-ipc -p swarm-app --all-targets -j 2 -- -D warnings`;
  `cargo test -p swarm-domain -p swarm-ipc -p swarm-core --lib -j 2` (40 + 38
  - 88 passed); `cargo test -p swarm-app --lib -j 2` (14 passed);
    `cargo test -p swarm-app --test ipc_roundtrip -j 2` (13 passed); UI
    `pnpm --filter @swarm/app typecheck`, `pnpm exec eslint . --max-warnings=0`,
    `pnpm --filter @swarm/app test` (252 passed, 27 files), and
    `pnpm --filter @swarm/app build`; bindings `--check`.
- Real-desktop Windows 11 verification on 2026-12-31 against final HEAD
  `98ef9e3` (NSIS install): tray Show/Quit menu and left-click restore,
  close-to-tray, start-on-login registry on/off, single-instance forwarding,
  `.torrent` ShellExecute and magnet command-line handoff into the Add
  dialog, completion notification recorded in `wpndatabase.db`, and
  window-state save/exact restore all passed; silent uninstall removed the
  install, shortcut, uninstall entry, and Swarm registry classes and restored
  the prior `.torrent` state. On that host the effective `magnet:` shell
  default remained qBittorrent (user-controlled Windows protocol choice),
  while the registered handler and handoff both worked. Details and the
  Windows gate rerun are in `docs/reviews/phase-6/README.md`.
- Not verified by automated tests or this Windows run: visually displayed
  toast banner and click/actions, macOS/Linux tray/menu bar, login item,
  single-instance/deep-link handoff, associations, notifications, and
  window-state restoration across monitors/DPI. Tracked as **Needs human
  verification**.
