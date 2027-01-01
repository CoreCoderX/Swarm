# Swarm threat model

> Living document (`AGENTS.md` §5.1). Updated as architecture and features land;
> the Phase 9 security review (T9.1) re-validates it end to end.

## 1. Assets

| Asset                        | Why it matters                                                 | Primary controls                                                                                                                                                           |
| ---------------------------- | -------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| User files on disk           | Torrent data, personal documents in shared folders, save paths | Path sanitization, no traversal outside download root, atomic metadata writes, never delete data without explicit user intent                                              |
| IP address and peer identity | Reveals the user's network location and activity to the swarm  | Minimal default network features (no trackers/indexers preconfigured), proxy support, optional interface binding, no telemetry                                             |
| Settings and secrets         | Prowlarr/Torznab API keys and future credentials               | OS keystore via `SecretStore`, redacted `Secret<T>`, write-only IPC, secrets never in SQLite/config/logs/URLs/errors                                                       |
| Host machine                 | Compromise would affect everything on the device               | Memory-safe Rust, `unsafe` confined to documented vendored/FFI crates (ADR-0013, ADR-0020), bounded resources, least-privilege Tauri capabilities, CSP, self-hosted assets |
| User's Prowlarr instance     | Compromise could expose indexer credentials or the LAN         | Only user-configured origin is contacted, API key only sent to that origin, SSRF checks on result URLs                                                                     |
| App integrity                | Supply-chain tampering                                         | Lockfiles, `cargo-deny`, `cargo-audit`, `pnpm audit`, SHA-pinned CI actions, signed updates (Phase 6)                                                                      |

## 2. Adversaries

1. **Malicious torrent or magnet authors** — hostile bencode, path names, huge
   metadata, deep nesting, symlinks, oversized piece/file counts.
2. **Malicious peers** — crafted protocol messages, fake piece data, malformed
   metadata extensions (BEP 9/10), resource exhaustion, poisoning.
3. **Malicious or compromised indexers / Prowlarr responses** — HTML/JS in titles,
   bogus hashes and sizes, redirects to internal addresses, oversized payloads,
   download URLs pointing off the configured origin.
4. **Local web pages attacking the loopback stream server** — DNS rebinding,
   cross-origin reads, guessing stream URLs, forcing port scans.
5. **Malicious media or subtitle files** — parser exploits in external players or
   subtitle converters, deceptive bidirectional text, path tricks in sidecar
   subtitle lookup.
6. **Network observers** — traffic analysis, cleartext HTTP to Prowlarr on a LAN,
   metadata leakage from diagnostics or logs.
7. **Supply-chain attackers** — malicious npm/crate releases, compromised CI
   actions, typosquatting, unvetted install scripts.

## 3. Trust boundaries and data flows

| Boundary                                | Untrusted input                                                                                            | Direction                          | Controls                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| --------------------------------------- | ---------------------------------------------------------------------------------------------------------- | ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Swarm ↔ BitTorrent swarm                | Peer messages, magnets, `.torrent` metadata, tracker responses                                             | Bidirectional                      | librqbit behind `TorrentEngine`, metadata/resource caps (T1.2), validation in `swarm-domain` (T1.1)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Swarm ↔ Prowlarr                        | Status, indexers, search results, health, `.torrent` proxy responses                                       | Outbound request, inbound response | Hand-written client (ADR-0005, ADR-0014), `X-Api-Key` only to configured origin, caps on size/redirects/content type, typed errors (T4.1/T4.4)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| Swarm ↔ built-in providers              | Torrents-CSV and Internet Archive JSON responses, `.torrent` bodies                                        | Outbound request, inbound response | Shared fail-closed transport (explicit SOCKS5 only, interface binding, public-address DNS policy, redirect/size/content-type caps), constructed same-origin Archive URLs, strict validation (T4.2)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Swarm ↔ generic Torznab                 | RSS/XML search responses, `.torrent` bodies                                                                | Outbound request, inbound response | Bounded `quick-xml` parsing (depth/item/attr caps, DTD/DOCTYPE rejection), secret-in-URL rejection, same-origin/magnet download rules, `apikey` only at request time (T4.5)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Swarm ↔ web seeds                       | BEP 19 `url-list`/`ws=` URLs and piece bytes                                                               | Outbound request, inbound response | Fail-closed HTTP client (same proxy/interface/DNS policy), up to 5 revalidated redirects, hash verification, no credential headers, private torrents never contact seeds (T4.3, ADR-0015)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| UI ↔ Rust core                          | Commands from WebView; events to WebView                                                                   | Bidirectional                      | Typed IPC, Rust validation, generated bindings, no business logic in UI, strict CSP, untrusted strings rendered as text                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| OS shell ↔ desktop shell                | Launch arguments, `magnet:` URLs, `.torrent` file paths, menu/tray actions, login-item state, window state | OS → shell / shell → OS            | Desktop plugins called only from Rust (T9.1: desktop capability grants no core/plugin ACL permissions), untrusted args parsed and validated (magnets via `swarm-domain`; `.torrent` extension/regular-file/size cap on blocking pool), bounded queues and channel capacities, shell labels from UI catalog validated for length/control characters before tray/notification use, completion program launched with argument arrays and no shell interpolation, autostart errors/rollback without prose or paths; Flatpak detected via `FLATPAK_ID` (non-Android Linux), start-on-login rejected with rule `flatpak` and disabled in UI, sandbox limits documented (T6.1, T6.2, ADR-0021, ADR-0022) |
| Release packaging and supply chain      | Lockfiles, generated license/SBOM inputs, bundle resources, installer artifacts                            | Repository → release artifacts     | `Cargo.lock`/`pnpm-lock.yaml` committed and used read-only (`cargo-about --locked`, frozen pnpm install); explicit `bundle.resources` map only `licenses/LICENSE` and `licenses/THIRD-PARTY-NOTICES.txt`, build wrapper rejects any `libmpv` resource; license report freshness and SBOM byte-determinism are CI gates; SBOM normalizes away local paths/purls and records `swarm:libmpv:bundled=false`; in-app notices render as plain text (read-only textarea, no HTML); Flatpak finish-args grant only network, home filesystem, display/audio, notifications, secrets, tray; no signing keys in repo (T6.2, ADR-0022)                                                                        |
| Swarm ↔ update endpoint                 | Update manifest JSON, release notes, and installer download bytes                                          | Outbound user-initiated request    | Disabled by default and user-switchable; checks only on explicit user action with fixed plugin user agent and no user/install identifiers; compile-time HTTPS endpoint and minisign pubkey validation fail closed to `Unconfigured`; no channel fallback; `requireSignedVersion`/`allowDowngrades: false`; signatures verified before and during install; 512 MiB cap, bounded timeouts/redirects, explicit proxy/interface policy (Windows interface binding fails closed); release notes rendered as plain text; only Rust invokes the updater plugin (desktop capability grants no core/plugin ACL permissions per T9.1, no JS updater permissions); stable error tokens only (T6.3, ADR-0023) |
| WebView ↔ loopback stream server        | HTTP Range requests from `<video>` or local player                                                         | Loopback HTTP                      | `127.0.0.1` only, random port, unguessable per-session token, strict `Host`/`Origin`/`Sec-Fetch-*`, missing Origin allowed but exact-origin `Access-Control-Allow-Origin` echo only for validated loopback/Tauri origins on media/track fetches (no wildcard/credentials), session-scoped file only (T5.1, ADR-0004, ADR-0016 amendment)                                                                                                                                                                                                                                                                                                                                                          |
| Windows libmpv / Android Media3 players | Untrusted media/subtitle bytes from loopback sessions, sidecar URLs, native intent targets                 | Native decoder process             | Windows: runtime `libmpv-2.dll` loaded only from `SWARM_LIBMPV_PATH`/exe dir/`resources`, client API major 2, loopback-only sidecar allowlist, hit-test-transparent popup; pinned GPLv3 build with release notice/source obligations (ADR-0020). Android: no JS command surface, loopback-only stream/subtitle URLs, plugin-scoped unexported `FileProvider` with per-URI grants, cleartext allowed only for exact `127.0.0.1`/`localhost`, plain-text bounded cue overlay with control/bidi stripping (ADR-0019, T7.2 slice e)                                                                                                                                                                   |
| Swarm ↔ disk                            | Torrent-controlled paths and filenames                                                                     | Inbound metadata → filesystem      | Path sanitizer (T1.1), reject absolute/`..`/NUL/drive/UNC/reserved Windows names/trailing dots or spaces/over-long components, symlink checks, canonicalized containment                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| Swarm ↔ OS keystore                     | API keys                                                                                                   | Read/write                         | `SecretStore` trait, desktop keychain in T1.3, Android Keystore in T7.1; no plaintext fallback                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| Diagnostics export                      | Logs and state for the user                                                                                | Local file                         | Manual only, redacted paths and IPs, previewed before saving (T6/T9)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

## 4. Mandatory controls (mapped to `AGENTS.md` §5.2)

| #   | Control                                                                                                                                                                                                                                                                                                                                                                                                                       | Owner / phase                    |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------- |
| 1   | Path safety, property tests, fuzzing (all nine §5.3 targets in `fuzz/`, nightly 1 h/target matrix + PR subtitle smoke)                                                                                                                                                                                                                                                                                                        | T1.1, T5.2, T9.1, `fuzz/`        |
| 2   | Resource limits (metadata, files, depth, trackers, peers, buffers, hashing; free-space check)                                                                                                                                                                                                                                                                                                                                 | T1.1, T1.2, T5.1                 |
| 3   | Loopback server: 127.0.0.1, random port, per-session token, exact Host check, missing Origin allowed, single validated Origin only (duplicate/bad `403`), Sec-Fetch-* checked only when present, exact-origin CORS echo with `Vary: Origin` for media/track only (no wildcard/credentials, `GET`/`HEAD` only), close on session end                                                                                           | T5.1, ADR-0004, ADR-0016         |
| 4   | Do not expose librqbit's HTTP API/admin surface                                                                                                                                                                                                                                                                                                                                                                               | T1.2, ADR-0002                   |
| 5   | Validate/normalize indexer results; same-origin download links or `magnet:`; cap redirects/size; refuse redirects into private/loopback ranges unless matching the configured Prowlarr origin; never render result HTML                                                                                                                                                                                                       | T4.1, T4.2, T4.4, T4.5           |
| 6   | Secrets in OS keystore; `Secret<T>` redaction; write-only key IPC; never in DB/config/logs/errors/UI URLs                                                                                                                                                                                                                                                                                                                     | T1.3, T4.1, T4.4                 |
| 7   | Tauri least privilege: per-window capabilities, no blanket fs/shell/http, scoped paths, argument arrays for external players; desktop plugins invoked only from Rust with zero desktop ACL permissions and Android-only explicit `core:app` allow-list; external launch arguments validated and bounded; `xtask policy` gate                                                                                                  | T0.3, T2.3, T5.6, T6.1, T9.1     |
| 8   | "Run program on completion" off by default, explicit opt-in warning, no shell interpolation of torrent text                                                                                                                                                                                                                                                                                                                   | T1.4 / T3.3                      |
| 9   | Network leak control: interface binding and fail-closed pause; proxy for DNS and trackers where the engine allows; explicit SOCKS5 proxy only with no system/environment fallback for engine, search providers, torrent fetches, and web seeds; document coverage                                                                                                                                                             | ADR-0002, T3.4, T4.1, T4.3, T4.4 |
| 10  | Signature-verified updates, switchable, no identifying data: off by default, explicit user-initiated check only, fixed User-Agent, HTTPS-only fail-closed provisioning (missing/invalid pubkey or channel endpoint → `Unconfigured`), minisign signature verified before install, `requireSignedVersion: true` and no downgrades, no JS updater permissions, proxy/interface policy honored, errors expose only stable tokens | T6.3, ADR-0023                   |
| 11  | Supply chain: lockfiles, `cargo deny`/`cargo audit`/`pnpm audit` (both audit recipes wired into `just check`), SHA-pinned actions enforced by `xtask policy`, minimal top-level tokens, no unvetted install scripts, SBOM per release                                                                                                                                                                                         | T0.1, T6.2, T9.1                 |
| 12  | No telemetry; manual redacted diagnostics export                                                                                                                                                                                                                                                                                                                                                                              | All phases                       |

## 5. Phase 0 status

- T0.1 adds the supply-chain baseline: committed lockfiles, `cargo-deny`
  allowlist, `cargo-audit`, SHA-pinned GitHub Actions, hygiene and secret scanners.
- T0.2 (ADR-0002) records which network-privacy controls the engine provides and
  which gaps move to `swarm-core`.
- T0.4 (ADR-0004) validates the loopback streaming design against hostile web
  pages before T5.1 implements it.
- T0.5 (ADR-0005) defines the Prowlarr response model and SSRF/secret rules before
  T4.1 implements the client.

### Phase 4 implementation status (2026-12-29)

- `swarm-search` implements the `SearchProvider` seam and one fail-closed HTTP
  transport shared by Prowlarr, Torznab, Torrents-CSV, and Internet Archive
  (explicit SOCKS5 proxy only via `no_proxy()`, interface binding, filtered
  DNS/public-address policy, redirect revalidation, size/content-type caps,
  timeouts, bounded retries, cancellation). Prowlarr sends `X-Api-Key` only to
  its configured origin; Torznab XML parsing is bounded and rejects
  DTD/DOCTYPE and stored credentials in result URLs.
- Provider settings persist as non-secret `settings.search.v1`; Prowlarr and
  Torznab API keys live only in `SecretStore` (`prowlarr.api_key`,
  `torznab.api_key`), cross IPC only as write-only set/clear arguments, and are
  exposed as a boolean `keyConfigured` status. Core stores only validated
  releases from the latest completed search and resolves downloads by opaque
  `(provider, result_id)` pairs; the UI renders provider titles as plain text.
- BEP 19 web-seed downloads use a vendored `librqbit` delta plus a fail-closed
  `swarm-engine` HTTP client with the same proxy/interface/DNS/redirect policy,
  hash verification, and no credential headers; private torrents never contact
  web seeds (ADR-0015).
- Automated evidence is recorded in `docs/reviews/phase-4/README.md`. Live
  Prowlarr/Torznab checks, a full live Archive.org web-seed content download,
  and manual screen-reader testing remain **Needs human verification**.

### Phase 5 implementation status (2026-12-30)

- `swarm-stream` implements the loopback Range server (`127.0.0.1`, random
  port, 64-hex per-session tokens, session cap 32, exact `Host`, missing
  `Origin` allowed, single loopback/Tauri `Origin` validated, `Sec-Fetch-*`
  checked only when present, exact-origin CORS echo with `Vary: Origin` on
  media/track fetches only, `GET`/`HEAD` only, no-store/nosniff headers,
  single-Range 200/206/416/HEAD, bounded 64 KiB streaming bodies with
  disconnect cancellation), the subtitle pipeline (sidecar detection,
  encoding detection, bounded SRT/ASS → WebVTT conversion, WebVTT validation,
  same-origin subtitle sessions, hostile-size/binary tests and the
  `subtitle_convert` `cargo-fuzz` target wired into a bounded CI smoke job with
  a committed `fuzz/Cargo.lock`), playlist/resume/watched rules, the
  `PlayerBackend` seam, and validated external-player command construction
  using direct `Command` argument arrays with no shell interpolation.
- `swarm-core` owns the lazy stream server, one active playback session,
  resume/watched persistence, sidecar subtitle registration, backend polling,
  autoplay-next, and external handoff validation (active loopback stream URL
  or fully downloaded media path under the torrent output root; active session
  is not closed on a successful external launch). Local paths and loopback
  URLs never cross back to the WebView; `playback_external` validates before
  spawning any OS handler. Per-torrent rate-limit changes now apply in place on
  the live torrent rather than re-adding it, so playback streams are not torn
  down (ADR-0013 Phase 5 amendment).
- Native players: the Windows libmpv plugin runtime-loads the pinned
  `libmpv-2.dll` (API major 2) from `SWARM_LIBMPV_PATH`, the executable
  directory, or `resources/`, falls back to Tier 1 when absent/incompatible,
  passes only loopback HTTP sidecar URLs (bounded, no separators/whitespace)
  to mpv, and embeds video in an owned `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`
  popup that is hit-test transparent. The pinned shinchiro build is
  GPLv3-covered and compatible with Swarm's GPL-3.0-or-later; a release that
  bundles the DLL must ship GPLv3 text/notices and a source offer (ADR-0020).
  The Android Media3 plugin has no JavaScript command surface, accepts only
  loopback stream/subtitle URLs, keeps its `FileProvider` unexported with
  per-URI read grants, and restricts cleartext traffic to exact
  `127.0.0.1`/`localhost` via `swarm_player_network_security_config.xml`
  (base cleartext disabled) so release builds that set
  `usesCleartextTraffic="false"` still reach loopback (ADR-0019).
- Tier 1 `<video>` playback is sandboxed by the Tauri CSP and WebView origin;
  untrusted titles/tracks/subtitle text render as plain text, backend track
  labels are sanitized and capped. Real Windows desktop verification passed
  (Tier 1 14/14, libmpv 33/33, streaming 12/12), Android emulator Media3
  passed 24/24 checks, Playwright Phase 5 passed 2/2, and the design review
  captured 21 screenshots with a Dialog title-clamp fix; evidence is in
  `docs/reviews/phase-5/README.md`. Remaining **Needs human verification**:
  macOS/Linux Tier 1 playback, physical Android devices, local/CI fuzz result
  confirmation, external OS launch on macOS/Linux, manual screen-reader
  passes, and release installer bundling/signing with GPLv3 notices.

### Phase 6 implementation status (2026-12-31)

- **T6.4 viewport-scoped stats deltas (ADR-0024):** `core_set_viewport` (IPC)
  accepts at most 256 entries, rejects malformed info hashes with stable
  `invalid_request` tokens, and collapses case-insensitive duplicates before
  updating the shared watch viewport; an empty list is distinct from the
  pre-report all-rows default. Per-subscription caches compare rows against the
  last sent baseline; statistics-only deltas are limited to the reported
  viewport (rendered table range plus selected rows and open overlays), while
  structural changes still broadcast for every row. Delta batches are split at
  64 KiB preserving order (oversized single rows are isolated, never
  truncated), the core shares one immutable `Arc` statistics batch across
  subscribers, and stale/lagged streams refresh from the authoritative list.
  Rendering untrusted names remains plain text.
- **T6.3 signed updater (ADR-0023):** `tauri-plugin-updater` 2.14.1 is
  registered from Rust on desktop only; the desktop capability grants no
  core/plugin ACL permissions (T9.1) and no JavaScript updater permissions
  exist. Provisioning (`SWARM_UPDATER_PUBKEY`,
  `SWARM_UPDATER_STABLE_ENDPOINT`, `SWARM_UPDATER_BETA_ENDPOINT`) is compile
  time and validated fail-closed (trimmed bounded pubkey, HTTPS endpoint with a
  host, no credentials/fragment/whitespace; no channel fallback); missing or
  invalid values log only fixed `*_missing`/`*_invalid` tokens and the app shows
  `Unconfigured` with commands failing as `update_unconfigured`. Updates are
  off by default (`settings.update.v1`); checks run only on explicit user action
  with the plugin's fixed user agent, downloads send
  `User-Agent: Swarm/<version>`, and no user or install identifiers are sent.
  Downloads are capped at 512 MiB, use bounded timeouts/redirects, require
  HTTPS, honor the configured explicit SOCKS5 proxy (no system/env fallback)
  and Unix interface binding, while Windows interface binding fails closed with
  `update_unsupported`/`interface_unsupported`. Signatures are verified after
  download and before install (`Update::verify`, `Update::install` on blocking
  threads), `requireSignedVersion` is true and downgrades are rejected. Release
  notes render as plain text, errors carry stable codes/message keys and short
  rule tokens only, cancellation discards partial bytes, and rollback guidance
  is manual reinstall of the previous signed release. Real signed release
  verification, key/endpoint provisioning, endpoint hosting, and channel
  manifests require H5/H6 and remain **Needs human verification**.
- **T6.1 desktop integration (ADR-0021):** macOS/Windows/Linux desktop shell
  plugins are pinned and invoked only from Rust behind shell seams; the desktop
  capability grants no core/plugin ACL permissions (T9.1). Untrusted OS launch input (`magnet:` URLs, `.torrent`
  paths, command-line arguments) is validated in the shell and in
  `swarm-ipc`/`swarm-domain` before entering the bounded external-source queue
  (32 sources; 8-entry path channel). `.torrent` files must have the extension,
  be regular non-empty files within `MAX_TORRENT_FILE_DTO_BYTES`, and are read
  off the async runtime. Shell labels from the UI catalog are length-checked and
  rejected on control characters; notification names strip control characters
  and are capped. Completion actions use direct argument arrays and a child
  reaper thread; "run program" remains off by default from T1.4/T3.3. Tray,
  notification, login-item, single-instance, file-association/deep-link, and
  window-state behavior still need real-desktop verification on each OS
  (**Needs human verification**). Android tray/notification/intent parity is
  T7.1/T7.2.

### Phase 7 implementation status (2026-12-31)

- **T7.3 slice (e) APK/AAB size budget (ADR-0003):** A dedicated CI job builds
  unsigned x86_64 release APK/AAB artifacts and runs
  `scripts/android-size-budget.mjs`, which only reads artifact file sizes
  against measured baselines plus a 10% allowance. No signing keys are used or
  produced, no release artifact is uploaded or published, and no new actions,
  dependencies, commands, or JavaScript surface are added; the job prints only
  artifact sizes and pass/fail status.
- **T7.3 slice (d) emulator smoke tests (ADR-0003):** The CI Android job boots
  a headless API 36 `google_apis` x86_64 emulator and runs
  `scripts/android-smoke.mjs` using adb only. The script installs only the
  debug APK, clears app data, sends a fixed synthetic `magnet:` URI, simulates
  process death with `run-as ... kill -9` (debug build only), and toggles
  Doze/battery state, restoring it in a `finally` block. No release artifact is
  published, no new actions or dependencies are added, and failure artifacts
  contain only logcat and emulator logs (no signing keys or user data). The
  emulator smoke test complements, not replaces, physical-device verification.
- **T7.3 slice (c) low-storage handling (ADR-0003):** Unknown free space is
  now treated as low storage (`TransferBlocker::LowStorage`) instead of
  bypassing the storage guard, so a failed Android storage query
  (`StorageInfo::default()`) or pre-refresh startup cannot let transfers write
  past a nearly full volume. Desktop uses `MobileConditions::unrestricted()`
  with `Some(u64::MAX)` and is unaffected. `MobileStatusDto.storage.low` marks
  unknown storage as an active guard; no new command, JavaScript surface, or
  user-text logging is added. Real-device low-storage behavior remains
  **Needs human verification**.
- **T7.3 slice (b) Doze behavior (ADR-0003):** `getBatteryStatus` reads
  `PowerManager.isDeviceIdleMode` and reports `deviceIdle` (default `false`);
  the core always blocks active transfers during Doze regardless of user
  toggles, pauses active torrents, and releases transfer wake/Wi-Fi locks
  through the existing empty-`waitingReason` rule while the notification says
  the device is waiting to wake. No broadcast receiver, permission, wake lock,
  command, or JavaScript surface is added; the existing controller refresh
  clears the blocker after the device leaves Doze. Real-device Doze transitions
  remain **Needs human verification**.
- **T7.3 slice (a) process-death recovery (ADR-0003):** When Android recreates
  the activity from saved state after killing the background process, the
  original launch intent is still attached; `SwarmLaunchState` consumes a
  saved-state sentinel and `SwarmExternalIntents.captureCold` suppresses that
  replay (marking it consumed for the process) instead of resubmitting a
  previously handled `magnet:` link or shared file. Saved-state failures fall
  back to a fresh launch, and warm `onNewIntent` delivery plus the
  `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY` recents check are unchanged. No user
  text is logged and no new command or JavaScript surface is added.
- **T7.2 slice (e) on-screen Media3 subtitle cues (ADR-0003, ADR-0019
  amendment):** Selected subtitle cues are drawn in a caption `TextView`
  layered above the video `TextureView` inside the top 45% native stage. Cue
  text is treated as untrusted: `SwarmSubtitleText` converts it to plain text
  (never `Spanned`/HTML), strips ISO control characters and bidi
  override/isolate marks, normalizes line endings, and caps output at 8 cues,
  4 lines, and 512 characters after inspecting at most 2,048 input characters
  per cue. The overlay is not clickable or focusable, so input falls through to
  the WebView controls below; it is cleared on track selection changes, load,
  and stop, and `stop` removes the stage. No `media3-ui` dependency, plugin
  command, or JavaScript surface is added. Real-device cue rendering and
  texture compositing above the WebView remain **Needs human verification**.
- **T7.2 slice (d) system dynamic color (ADR-0003):** Android 14+ system
  Material role colors are read read-only through `SwarmDynamicColor` and
  returned by the Rust-only `getDynamicColor` plugin command as opaque
  `#RRGGBB` strings; no user text, wallpaper image, or device identifier is
  read or logged, and failures log only the stable token
  `system_color_unavailable`. Rust validates that all 37 roles in both light
  and dark schemes are well-formed `#rrggbb` values and lowercases them,
  discarding the whole palette on any gap so malformed platform data can
  never reach the DOM. `mobile_dynamic_color` (IPC command 74) returns an
  unavailable DTO on desktop, on Android below 14, and on failure, and only
  `apps/app/ui/src/lib/ipc/index.ts` calls it. The UI re-validates every
  design-system role, writes only the `--md-sys-color-*` custom properties on
  the document root (AMOLED surface roles use the generated token values),
  and keeps the generated seed palette when unavailable. Real-device
  wallpaper-driven palette changes and the Android 12-13 fallback remain
  **Needs human verification**.
- **T7.2 slice (c) share-sheet and `magnet:` intents (ADR-0003):** The
  generated activity accepts `VIEW` `magnet:` links and `SEND` `text/plain`
  shares alongside the existing `.torrent` file associations. Native intake
  (`SwarmExternalIntents`) bounds itself to 8 in-flight/ready entries, 4 MiB per
  streamed file, 16,384 magnet chars, and 8 MiB of queued payload characters;
  it parses on a private background thread, ignores
  `FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY` replays, requires a `.torrent` display
  name or the BitTorrent MIME fallback, rejects empty/oversized streams and
  unknown shapes with stable log tokens only (never user text, names, or
  URIs), and is drained solely by Rust through the `takeExternalIntents`
  plugin command with no JavaScript exposure. Rust re-validates the intent kind,
  field shape, and strict canonical padded Base64 with a 16 MiB decoded cap,
  then passes only normalized `ExternalSourceDto` values into the existing
  bounded external-source hub and UI stream; malformed intents are dropped
  with stable rule tokens. Platform errors never include payload text and do
  not stop the mobile controller. Real-device delivery, recents behavior,
  content-provider streams, and the on-device Add Torrent flow remain **Needs
  human verification**.
- **T7.2 slice (b) predictive back (ADR-0003):** Android opts into
  `android:enableOnBackInvokedCallback`; the UI root layout registers a
  `back-button` listener only after `app_platform` reports `android` and
  unregisters on teardown. The Android-only capability `android-back`
  (`capabilities/android.json`) grants exactly `core:app:allow-exit`,
  `core:app:allow-register-listener`, and `core:app:allow-remove-listener`
  (T9.1 tightened the capability to these explicit permissions); the desktop
  capability grants no core or plugin permissions, and no filesystem, shell,
  http, or desktop plugin permission is added. Back dismisses the topmost overlay, returns other routes
  to torrents, and exits only from `/` with no overlay via the stock app
  plugin's `finishAffinity`; errors render as ordinary localized toasts.
  Real-device gesture handling, prediction animation, and activity finish
  remain **Needs human verification**.

### Phase 9 hardening status (2027-01-01)

- **T9.1 security review (ADR-0025):** re-validated the threat model against
  the implemented code. **Capabilities:** desktop `default.json` now grants
  `permissions: []` (the WebView calls only Swarm's own IPC commands plus
  `@tauri-apps/api` `Channel`/`isTauri`; all desktop plugins are Rust-only);
  the Android-only `android-back` capability grants exactly
  `core:app:allow-exit`, `core:app:allow-register-listener`, and
  `core:app:allow-remove-listener`, covering predictive back without
  `core:app:default`. **CSP:** kept the strict `default-src`/`script-src`
  `'self'` baseline (no `unsafe-inline`/`unsafe-eval` in scripts), retained
  `style-src-attr 'unsafe-inline'` for dynamic style attributes,
  `media-src http://127.0.0.1:*` for loopback playback, and `connect-src ipc:
http://ipc.localhost`, and added `form-action 'none'`, `frame-src 'none'`,
  and `worker-src 'none'` (UI forms `preventDefault()` and no web workers
  exist). **Dependencies:** `cargo deny check` passes all checks, `cargo audit`
  reports no vulnerability advisories and only the five documented allowed
  warnings (unmaintained `chrono`, `zbus_names`, `zvariant`,
  `zvariant_derive`; yanked `field-offset`), `pnpm audit --audit-level high`
  reports no known vulnerabilities, and license/SBOM checks pass;
  `pnpm-audit` is now part of `just check`. **Fuzzing:** nine targets cover
  every parser in `AGENTS.md` §5.3 (`magnet_parse`, `torrent_bencode`,
  `path_sanitize`, `subtitle_convert`, `prowlarr_response`,
  `torznab_response`, `torrents_csv_response`, `internet_archive_response`,
  `http_range`) with fixture/minimal seeds and per-provider malformed/oversized
  negative tests; `.github/workflows/nightly-fuzz.yml` runs every target for
  3,600 seconds daily with `fail-fast: false` and artifact upload, while the PR
  smoke job stays bounded to `subtitle_convert`. `xtask policy` (`just policy`)
  fails `just check` on capability, CSP, workflow-pinning, `pnpm-audit`, or
  fuzz-coverage drift. Nightly fuzz run `53138423579` on `main` commit
  `ee88698` passed all nine targets for 3,600 s each (job durations
  3,773-3,889 s; `magnet_parse` 11,551,230 runs in 3,601 s) with no failure
  artifacts, and post-merge main CI run `53138411806` passed all 11 jobs.
  Earlier nightly runs found a wrong canonical-prefix assertion in the
  `magnet_parse` target (fixed in `6d010ee`) and a tracker normalized-length
  bug: a decoded `tr` value within 2,048 bytes could expand past the limit
  during `Url` normalization, so canonical `to_uri()` output failed to reparse
  with `InvalidTracker`; `validate_tracker` now enforces the cap after
  normalization (`ee88698`). T9.1 is Done. T9.3's full 72 h / 120 torrent soak
  remains **Needs human verification** and the Phase 9 gate remains Pending.

## 6. Explicit non-goals and residual risks

- **Organisation-level DoS against the user's Prowlarr**: Swarm cannot protect a
  Prowlarr instance the user exposes to the internet; it only talks to the
  configured origin.
- **Compromised local machine**: local malware can read files and keystrokes
  regardless of Swarm's controls.
- **Traffic correlation by an observer who sees both ends**: mitigated only by
  optional proxy/interface binding and protocol encryption where the engine
  supports it (ADR-0002 records actual support).
- **Content legality**: the app ships with no indexers or content links; users are
  responsible for what they download (`AGENTS.md` §5.4).
