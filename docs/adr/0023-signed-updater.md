# ADR-0023: Signed, user-switchable updater with release channels

- **Status:** Accepted
- **Date:** 2026-12-31
- **Deciders:** Engineering agent (Phase 6 implementation)
- **Related tasks:** T6.3
- **Related ADRs:** ADR-0007, ADR-0021, ADR-0022

## Context

T6.3 requires signed updates that the user can switch off, release-channel
awareness (stable and beta), and rollback guidance. Swarm is a privacy-first
desktop client (`AGENTS.md` §5): update checks must be the only optional
outbound request the app makes on its own, must not send identifying data,
must honor the configured proxy and interface-binding policy, and must fail
closed when no signing key or release endpoint is configured. Release signing
material and hosting are still human-owned decisions (TASK.md H5/H6), so the
updater must be complete and verifiable locally without inventing keys or
production endpoints.

The application is Tauri 2.13.1 with a thin Rust shell (`apps/app/src-tauri`)
and a Svelte 5 UI. The official updater plugin is
`tauri-plugin-updater 2.14.1`. Its JavaScript API would require adding updater
permissions to the Tauri capability; `AGENTS.md` §5.2 item 7 requires least
privilege and the existing capability is intentionally limited to
`core:default`. Its built-in `Update::download` also has no size cap, logs the
download URL on a scheme warning, and cannot be cancelled mid-stream, while its
check path accepts a proxy/interface policy only through shared `reqwest`
builder hooks.

## Options considered

1. **Tauri updater plugin JavaScript API.** Rejected: requires new JS
   capabilities, moves check/install decisions (signature verification,
   channel selection, rollback) into the UI, and bypasses Rust ownership of
   settings and network policy.
2. **Custom updater implementation.** Rejected: reimplementing Tauri bundle
   signature verification (minisign), manifest parsing, and platform
   installation duplicates a maintained security-sensitive crate.
3. **Rust-side plugin for check/verify/install, with Rust-owned download.**
   Chosen: reuse the plugin's manifest parsing, signature verification, and
   platform installers without exposing plugin JS commands; keep download,
   progress, size limits, cancellation, and network policy in a Swarm adapter
   behind a testable seam.

## Decision

### Settings and privacy

- `UpdateSettings { enabled: bool, channel: UpdateChannel }` is persisted as
  `settings.update.v1` (`UpdateChannel::{Stable, Beta}`). Both default to
  `enabled = false`, `channel = Stable`; malformed or unknown stored fields fall
  back to defaults. The UI switch is off until the user opts in.
- Update checks happen only after an explicit user action ("Check for
  updates") while enabled. There is no background polling and no telemetry.
  The check request sends only the plugin's fixed user agent
  (`tauri-plugin-updater/2.14.1`) and standard update-check headers; the
  download request sends `Accept: application/octet-stream` and
  `User-Agent: Swarm/<currentVersion>`. The check endpoint is selected by
  channel (`SWARM_UPDATER_STABLE_ENDPOINT` / `SWARM_UPDATER_BETA_ENDPOINT` at
  compile time, see below); no user identity, install id, or local path is
  appended.
- The update endpoint and public key are compile-time provisioning values:
  `SWARM_UPDATER_PUBKEY`, `SWARM_UPDATER_STABLE_ENDPOINT`, and
  `SWARM_UPDATER_BETA_ENDPOINT` are read with `option_env!` when the shell is
  built and trimmed. The backend reports `Ready` only when a valid public key
  and at least one valid channel endpoint are provisioned; otherwise it reports
  `Unconfigured` and refuses network work with the stable error
  `update_unconfigured` (message key `error.update.unconfigured`). Stable
  requires a stable endpoint and beta requires a beta endpoint; there is no
  fallback between channels, so a build with only one channel configured still
  fails closed when the other channel is selected. Changing provisioning
  requires rebuilding the app. Missing or whitespace-only values emit a debug
  token (`*_missing`); invalid values emit a warning token (`*_invalid`), never
  the supplied value.
- The public key must be a trimmed, non-empty, printable ASCII (no whitespace)
  minisign key string within 256 bytes. Endpoints must be trimmed, at most 2048
  bytes, contain no control characters or internal whitespace, and parse as
  absolute `https` URLs with a host, no username/password, and no fragment.
  Invalid configuration is fail-closed, not corrected silently.

### Architecture and Tauri boundary

- The shell's `UpdateController` actor (`apps/app/src-tauri/src/update.rs`)
  owns mutable update state, settings, network policy, operation cancellation,
  subscribers, and progress coalescing. Commands arrive over a bounded channel
  (capacity 64); progress callbacks use `try_send` and coalesce to at most one
  status update per 250 ms (≤ 4 Hz), consistent with `AGENTS.md` §2.6.
- The controller talks to a `UpdateBackend` seam trait: `support()`,
  `current_version()`, `check(channel, network, cancel)`, `download(progress,
cancel)`, `install()`, and `clear()`. Tests use a deterministic fake backend;
  Android/tests use `UnsupportedBackend`. Tauri, plugin, and `reqwest` types
  never cross this seam and live only in `desktop/updater.rs`.
- The desktop adapter registers `tauri-plugin-updater` (2.14.1, default features
  disabled, `rustls-tls`; no `system-proxy`, no v1 `zip`) only on desktop target
  platforms in `lib.rs`. The base `tauri.conf.json` carries the plugin's
  required configuration (`pubkey: ""`, `endpoints: []`,
  `requireSignedVersion: true`, `allowDowngrades: false`) so plugin setup
  validates; no `dangerous*` flags are enabled.
- No updater JS plugin commands or permissions are exposed. All update
  operations go through typed Swarm IPC commands (`update_status`,
  `update_subscribe`, `update_check`, `update_download_and_install`,
  `update_cancel`) and `settings_set_update`; capabilities remain
  `core:default`.
- `createUpdaterArtifacts` stays absent from the base `tauri.conf.json` so
  unsigned development builds (`just build`) do not require
  `TAURI_SIGNING_PRIVATE_KEY`. Signed release builds opt in via an explicit
  config override and existing release runbook; see `docs/runbooks/release.md`.

### Network policy, download, and installation

- Update check uses `AppHandle::updater_builder()` (plugin config already
  validated) with the compile-time pubkey override, the selected channel's
  single endpoint, a 30 s timeout, 5 redirects, HTTPS-only, and the persisted
  `NetworkSettings` policy:
  - `proxy_url` set: a `socks5`/`socks5h` `reqwest::Proxy` is configured.
    Requests never fall back to system or environment proxies.
  - `proxy_url` unset: `no_proxy()` clears system/environment proxy discovery.
  - `bind_device_name` set: Unix targets pass the interface to the HTTP client.
    Windows cannot bind outbound sockets to an interface with the pinned
    `reqwest`; with an interface configured the updater fails closed with
    `update_unsupported`/`interface_unsupported` instead of bypassing the
    policy (`AGENTS.md` §5.2 item 9).
- Download never uses the plugin's uncapped `Update::download`. The adapter
  streams the manifest's download URL with `reqwest` using the same network
  policy, HTTPS-only, redirect limit 5, 15 s connect timeout, 30 s read timeout
  (no fixed total timeout; cancellation drops the request), and a 512 MiB
  hard cap checked against `Content-Length` and accumulated chunks. Progress is
  reported as downloaded/total bytes. A non-HTTPS URL or malformed size is
  rejected as an invalid response. Cancellation drops the stream; the
  controller returns to `Available` (retaining metadata) or `Idle` for a check.
- After download, bytes are verified with `Update::verify` on a blocking
  thread; install (`Update::install`) runs on a blocking thread and verifies
  again. The pending payload is cleared on errors, new checks, settings or
  network changes, and check cancellation; cancelling a download keeps the
  announced release so the user can retry, while discarding any partial bytes.
  On Windows the installer exits the process; on macOS/Linux success calls
  `app.request_restart()` and the controller stays in `Installing` until the
  process restarts or exits.
- Errors cross IPC only as stable codes/message keys plus machine rule tokens
  (`unconfigured`, `unsupported`, `disabled`, `network`, `timeout`, `http`,
  `invalid_response`, `signature`, `unsupported_format`, `download_size`,
  `interface_unsupported`, `install`, `busy`, `not_ready`, `cancelled`). Plugin,
  `reqwest`, or OS error prose never reaches the UI or logs with URLs/paths.

### State machine, cancellation, and rollback

- Phase precedence: `Disabled` (settings off) > `Unsupported` (platform) >
  `Unconfigured` (missing/invalid build config) > runtime phase. Runtime
  phases: `Idle`, `Checking`, `UpToDate`, `Available`, `Downloading`, `Ready`,
  `Installing`, `Error`.
- `update_check` is accepted in `Idle`, `UpToDate`, `Available`, `Error`, and
  `Ready`; it clears any pending payload and metadata. `update_download_and_install`
  requires `Available`. `update_cancel` is accepted only while `Checking`
  (returns to `Idle`) or `Downloading` (returns to `Available` with metadata);
  `Installing` is not cancellable. A second operation while one is active
  returns `update_busy`; a wrong-phase action returns `update_not_ready`;
  disabled/unconfigured/unsupported commands return the matching stable error.
- Changing update settings or network settings to a different value cancels
  any active operation, clears the pending payload, resets to `Idle`,
  persists in core before reaching the controller, and publishes immediately.
  Setting the same value is a no-op that returns the current status without
  clearing a pending update.
- `update_subscribe` registers a single UI channel: the first envelope is a
  `Snapshot` at sequence 1, later state transitions publish `Status`
  immediately with incremented sequence, and progress is coalesced to ≤ 4 Hz.
  A missed or failed send clears the subscriber so the next subscribe obtains
  a fresh snapshot; the UI also calls `update_status` on load.
- Rollback is intentionally manual: `allowDowngrades` is `false` and
  downgrades are rejected. The UI documents that the user can reinstall the
  previous signed release from the releases page and that downloaded data and
  settings are preserved; a failed install never deletes user data. Automatic
  rollback is out of scope because the plugin verifies only the downloaded
  payload's signature and the endpoint's version ordering.

### Testing and verification

- Core tests cover update settings persistence/defaults and malformed stored
  values. IPC tests cover DTO conversions, text sanitization, error factories,
  and settings round-trip. Controller unit tests use a fake backend for
  disabled/unconfigured/unsupported states, check/up-to-date/available, download
  progress and install, cancellation in checking/downloading, busy/not-ready,
  settings/network reset, subscribe snapshot + sequence, and progress
  coalescing. Desktop adapter tests cover compile-time config validation and
  error mapping without network access.
- Real signed release verification, endpoint hosting, channel manifests,
  macOS/Linux installers, and signing keys require human provisioning
  (TASK.md H5/H6) and are reported as Needs human verification.

## Consequences

- Users get opt-in, channel-aware updates with truthful fail-closed states when
  the build is not provisioned for updates. Unsigned development installers
  remain buildable without signing secrets.
- Release engineering must supply a minisign keypair, publish signed artifacts
  and channel manifests, and build with the compile-time environment variables
  and `createUpdaterArtifacts` override. The steps live in
  `docs/runbooks/release.md`.
- Windows interface-bound update checks fail closed instead of silently
  ignoring the user's binding policy until `reqwest` exposes interface binding
  there.
- No JS updater permission is added; update behavior stays testable through the
  Rust seam and mock IPC fixtures.

## Sources

- `tauri-plugin-updater` 2.14.1 source (`src/lib.rs`, `src/updater.rs`,
  `src/config.rs`, `src/error.rs`), cargo registry copy and downloaded crate
  source.
- Tauri 2.13.1 `AppHandle::request_restart` / plugin setup source.
- `reqwest` 0.13.5 source (`src/async_impl/client.rs`, `src/proxy.rs`,
  `src/redirect.rs`) for `https_only`, `no_proxy`, `proxy`, `interface`, and
  redirect behavior.
- `AGENTS.md` §2, §3.2, §5.2, §9; `TASK.md` T6.3; ADR-0007, ADR-0021, ADR-0022.
