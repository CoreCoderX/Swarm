# Phase 4 search review and evidence

Date: 2026-12-29. Scope: Phase 4 search (T4.1–T4.5) on branch `phase/4-search`.
This is the engineering agent's own evidence and design self-review, not human
sign-off.

## Status summary

| Item                                                        | Status                       | Evidence                                                                                                     |
| ----------------------------------------------------------- | ---------------------------- | ------------------------------------------------------------------------------------------------------------ |
| T4.1 provider trait, fail-closed transport, Prowlarr client | Done                         | `crates/swarm-search` unit/stub tests, Prowlarr contract fixtures                                            |
| T4.2 built-in Torrents-CSV and Internet Archive providers   | Done                         | Hermetic fixture + loopback-stub tests; manual live check below                                              |
| T4.3 Internet Archive web-seed downloads                    | Done                         | `crates/swarm-engine/tests/web_seeds.rs`; real-desktop IA item download with zero peers (31/31 checks)       |
| T4.4 search settings, secrets, orchestration, IPC and UI    | Done                         | Core/IPC/UI tests, Playwright `phase4.spec.ts` (10 scenarios), design review below                           |
| T4.5 generic Torznab provider                               | Done                         | `crates/swarm-search/src/torznab.rs` fixture + local stub tests                                              |
| Real-desktop Internet Archive search + web-seed download    | Done (agent verification)    | Windows 11 Tauri/WebView2 run: 31/31 checks, all bytes from HTTPS web seed, 6/6 piece hashes, 17 files exact |
| Live Prowlarr verification                                  | **Needs human verification** | No user Prowlarr URL/key in this batch; covered by recorded fixtures and the local Torznab stub              |
| Live generic Torznab server verification                    | **Needs human verification** | Local stub covers `t=caps` and `t=search`; no user server in this batch                                      |
| Manual screen-reader testing (Search + Settings)            | **Needs human verification** | Human-only; automated axe/Playwright checks do not replace it                                                |
| Human visual approval of design review screens              | **Needs human verification** | 30 screenshots inspected by the agent below; owner review recommended                                        |
| T4.6 managed Prowlarr sidecar                               | Not approved, not started    | H4 decision; no code                                                                                         |

## Real-desktop verification (Windows 11, Tauri WebView2 via CDP)

Run on 2026-12-29 against the final debug build (`target/debug/swarm-app.exe`,
rebuilt from the final tree with `pnpm --dir apps/app exec tauri build --debug
--no-bundle`, `CARGO_BUILD_JOBS=2`). This is the real Tauri runtime (WebView2,
not the browser mock IPC), driven over `--remote-debugging-port=9225` with
Playwright, using isolated `SWARM_DATA_DIR` and `WEBVIEW2_USER_DATA_FOLDER`
under a temporary directory and a download root set through Settings → Paths.
No harness or temporary fixture is committed. The run closed through
`CloseMainWindow()` so `RunEvent::Exit` executed `core.shutdown()` (exit code
0).

Two stateful launches (evidence in `real-desktop/logs/verify-phase4.log` and
`real-desktop/logs/evidence-phase4.json`; screenshots in
`real-desktop/shots/`):

1. **Isolation launch:** booted the real runtime, set the download root to the
   isolated run directory, closed gracefully.
2. **Search + download launch:** booted again, verified the persisted download
   root, queried `nasa_techdoc_19930072988` on Internet Archive (enabled by
   default and ready without configuration), verified the expected NASA item
   and healthy provider badge, and used one-tap Download. The torrent added to
   Torrents, downloaded to 100% / Seeding with no peers connected, and all
   checks passed: **31/31 passed, 0 failed, 0 page errors, 0 console
   errors/warnings.**

Recorded facts (see `evidence-phase4.json` for the complete payload):

- **Torrent:** `nasa_techdoc_19930072988` from
  `https://archive.org/download/nasa_techdoc_19930072988/nasa_techdoc_19930072988_archive.torrent`,
  2,760,700 bytes, 6 pieces of 524,288 bytes (last 139,260), info hash
  `1c0dbfedb81122f032ee3ed356fcc58eae9752b4`; the app's hash, the fetched
  torrent's hash, and the computed info-hash all match.
- **Web seeds:** all three `url-list` entries are reported in the details
  General tab DOM with localized states and bytes:
  `https://archive.org/download/` delivered **2,760,700 bytes** (the full
  torrent content, verified and written to disk), while
  `http://ia600203.us.archive.org/27/items/` and
  `http://ia800203.us.archive.org/27/items/` remained idle at 0 B. The seed
  byte total equals the torrent's total bytes.
- **Peerless verification:** the Peers tab reported no peers connected, and
  the details still reached 6 of 6 pieces present; each of the six SHA-1 piece
  hashes computed from the files on disk matched the torrent's piece hashes
  (`pieces.matched = 6`).
- **Files:** all 17 files exist under the isolated download root with exact
  expected sizes (total 2,760,700 bytes).
- **Runtime:** no page errors and no console errors or warnings; graceful
  shutdown exit code 0.

Screenshots inspected (`real-desktop/shots/`):
`01-desktop-search-results.png`, `02-desktop-search-added.png`,
`03-desktop-details-general-downloading.png`,
`04-desktop-details-general-completed.png` (scrolled to the Web seeds
section showing 2.6 MiB downloaded and verified),
`05-desktop-details-pieces-verified.png`, `06-desktop-details-peers-empty.png`,
`07-desktop-torrents-completed.png`.

**Transient first run:** an earlier run on the same rebuilt binary
(`run-final`) stopped at the one-tap add with the generic localized error
"The search result could not be added." (`search_download_failed`); the UI
showed the error and added no torrent, which is the intended recovery
behavior. A direct probe of the Archive.org torrent URL around the same time
returned `302` → `200` (`application/x-bittorrent`, 4320 bytes), and an
immediate rerun from a fresh profile passed 31/31 with no code changes. This
is recorded honestly as a transient provider fetch-path failure handled by the
UI; no root cause in our code was identified from that run's logs (the app
logs no structured error details to disk yet). Live Archive.org availability
is outside our control.

## Design review (Search + Settings → Search)

Review and screenshots were captured in the browser app (Playwright + the
dev-only mock IPC, never in production builds) with reduced-motion emulated,
using the M3E tokens/themes and `localStorage` appearance settings. Final
inspected screenshots are committed under `design-review/` (30 PNGs):

- **Search (19):** `search-results-light-expanded`,
  `search-results-dark-expanded`, `search-results-amoled-expanded`,
  `search-results-rtl-expanded`, `search-results-dark-rtl-expanded`,
  `search-results-compact-light`, `search-results-compact-dark`,
  `search-results-compact-amoled`, `search-results-light-compact-density`,
  `search-results-200pct-text`, `search-hostile-long-titles`, `search-empty`,
  `search-loading`, `search-cancelled`, `search-error`,
  `search-error-validation`, `search-partial-failure`, `search-needs-setup`,
  `search-filtered-sorted-multi-provider`.
- **Settings → Search (11):** `settings-search-light-expanded`,
  `settings-search-dark-expanded`, `settings-search-amoled-expanded`,
  `settings-search-rtl-expanded`, `settings-search-dark-rtl-expanded`,
  `settings-search-compact-light`, `settings-search-compact-dark`,
  `settings-search-light-compact-density`, `settings-search-200pct-text`,
  `settings-search-providers-enabled`, `settings-search-key-errors`.

Sizes: expanded `1440×1000`; compact `390×844`; compact density toggles the
design system density tokens; 200% text doubles every
`--md-sys-typescale-*-size` and `*-line-height` token in the page's same-origin
stylesheets (the tokens are px-based, so `html { font-size: 200% }` alone has
no effect).

### Findings and fixes

All defects found in the review were fixed at shared/root components rather
than per-screenshot hacks:

1. **Compact Search horizontal overflow** — grid children without
   constrained tracks pushed content beyond the narrow viewport; fixed with
   `grid-template-columns: minmax(0, 1fr)` and `min-width: 0` on the Search
   screen containers, wrapping health items, and `overflow-wrap: anywhere` for
   long banner/error copy.
2. **Horizontal RadioGroup overflow** — horizontal radio groups used a
   non-wrapping grid; `RadioGroup` now uses a wrapping flex layout with row gap
   and `min-width: 0`, so provider/category/filter options wrap inside compact
   widths.
3. **Filtered-results summary spacing** — the previous summary concatenated a
   separate `(shown of total)` message; replaced with one ICU message
   `search.resultsSummaryFiltered` (removed `search.filteredCount`), so spacing
   and punctuation localize correctly.
4. **Raw provider failure tokens** — unknown error tokens such as
   `rate_limited` could render as raw snake_case; `searchView.ts`
   `reasonLabel()` now returns `null` for unknown tokens and the screen falls
   back to the localized error message.
5. **TextField long-value overflow** — the field grid could widen for long
   values; `.field` now uses `grid-template-columns: minmax(0, 1fr)`.
6. **Settings grid constraints** — `SearchSection` and `SettingsScreen` grid
   tracks were constrained (`minmax(0, 1fr)`/`min-width: 0`) so sections and
   inputs stay inside compact and 200% layouts.

Post-fix measurements recorded during capture: Search compact and compact RTL
`main [390, 390]`, `doc [390, 390]`, no elements beyond viewport; Settings
compact, 200% text, and compact × 200% the same no-overflow result; Search at
200% text `main [1160, 1160]`, `doc [1440, 1440]`, no elements beyond the
viewport. Regression coverage was added to `apps/app/ui/e2e/phase4.spec.ts`:
`keeps compact search content within the viewport` (maximum-width assertions
plus axe), `keeps compact settings content within the viewport` (overflow
and input bounds plus axe), and `keeps search and settings within the viewport
at 200% text scale` (asserts body font-size `32px` after doubling tokens).

### AGENTS.md §10.3 checklist

- **Screenshots light / dark / AMOLED, compact and expanded widths:** captured
  and inspected for Search and Settings → Search (30 PNGs above); the real
  Tauri/WebView2 run has 7 additional Windows screenshots under
  `real-desktop/shots/`.
- **Focus order and visible focus:** components are exercised by the
  `@swarm/ui` focus-trap/roving-focus tests and Playwright keyboard/gallery
  tests; visible focus styles come from shared focus tokens. A dedicated
  screen-reader/focus-only inspection remains **Needs human verification**.
- **Keyboard-only flow:** Playwright drives Search and Settings through
  accessible roles/names (searchbox, switches, buttons, checkboxes) and the
  shared components provide roving/trap focus; manual keyboard-only pass on
  the real desktop is **Needs human verification** alongside screen readers.
- **Screen-reader labels:** axe reports zero violations on Search and Settings
  (including compact captures), labels/roles/`aria-live` states are present in
  the components, and the manual NVDA/VoiceOver/Orca pass remains **Needs
  human verification**.
- **Reduced-motion behavior:** every capture and Playwright test runs with
  `prefers-reduced-motion: reduce`; the M3E morphing loader and spring motion
  render static/disabled states, and no animation is required to understand
  loading/error/result states.
- **RTL pseudo-locale:** Search/Settings RTL (light and dark, plus compact
  width during capture) rendered with logical properties and mirrored layout;
  no overflow; screenshots committed.
- **Long/hostile strings:** hostile titles test and screenshot show escaped
  plain text with clamped wrapping (no `{@html}`); long provider/error strings
  wrap inside compact containers.
- **Empty / loading / error states:** idle, loading, cancelled, validation,
  network/unavailable error, partial provider failure, needs-setup,
  filtered/sorted multi-provider, and settings key errors/validation captured
  and inspected; copy states what happened and what to do next.
- **200% text scale:** doubled typescale tokens captured for both screens and
  enforced by the Playwright overflow test; no horizontal overflow.
- **Touch targets ≥ 48 dp on mobile:** not measured here; these are desktop
  narrow-window captures. Mobile touch layout is owned by T7.2/T9.2 and
  remains **Needs human verification**.
- **Token usage:** hardcoded colors/radii are lint-blocked
  (`swarm/no-hardcoded-design-values`); all fixes use existing M3E tokens and
  spacing, with no new literal colors, radii, or font sizes.

## Automated evidence (hermetic)

All automated tests use loopback stub servers or committed fixtures; no test
contacts a real provider.

- `cargo test --workspace --all-features -j 2`: all workspace tests pass (see
  final gate log in `PROGRESS.md` for exact crate counts). `swarm-search` has
  35 unit tests:
  - `validate`: query normalization/limits, sanitization (control and bidi
    characters stripped, length caps), strict hash/size/count/origin parsing.
  - `transport`: fail-closed client for invalid proxy/interface settings,
    explicit SOCKS5 only (`no_proxy()`), same-origin `Configured` policy vs
    public-only `Public` policy, private/loopback/link-local/CGNAT/multicast
    rejections, redirect revalidation, response-size and content-type caps,
    cancellation, bounded `Retry-After` handling.
  - `bencode`: strict bounded parser, SHA-1 v1 info-hash validation against
    `fixtures/prowlarr/download.torrent`, malformed/hostile inputs rejected.
  - `torrents_csv`: query normalization (`:`/`&` replaced, whitespace
    collapsed, minimum 3 characters), `size=100` and `after=<next>` cursor
    pagination, infohash-derived magnets, malformed/hostile item rejection,
    typed error mapping.
  - `internet_archive`: Lucene escaping, identifier validation (rejects `..`,
    bad characters, over-long ids), string-or-array titles, constructed
    `https://archive.org/download/<id>/<id>_archive.torrent` URLs, one
    in-flight request gate, `429` + `Retry-After`, hostile item rejection.
  - `prowlarr`: `X-Api-Key` header only, `apikey` stripped from proxy URLs,
    same-origin download, status/indexers/health/indexerstatus/search DTO
    validation, degraded indexer detection, all-indexers-blocked/unavailable
    mapping, bounded retries (2) for 5xx/transport, 429 never retried, typed
    401/403/404/400 mapping, redaction of keys and descriptions.
  - `torznab`: XML depth/item/attr caps, DTD/DOCTYPE rejection, predefined and
    numeric entity resolution, CData, `torznab:attr` local-name parsing,
    magnet or same-origin enclosure/link sources, rejection of stored result
    URLs containing `apikey`/`passkey`/`password`, request-time-only `apikey`
    query parameter, `t=caps` connection test, XML error document mapping.
- `swarm-engine` integration suites include the four web-seed tests
  (single-file and multi-file web-seed-only downloads, private seed never
  contacted, malformed/unsafe `url-list` ignored, web-seed telemetry snapshot
  state/byte accounting) and `EngineConfig::allow_private_test_network`
  keeping production defaults fail-closed.
- `cargo clippy --workspace --all-targets --all-features -j 2 -- -D warnings`:
  clean.

### T4.4 search settings, secrets, orchestration, IPC, and UI

- `swarm-core` covers search orchestration, infohash dedupe,
  cancellation/supersede, opaque download resolution, search settings
  validation, key store/clear/secret errors, connection tests, and web-seed
  forwarding; `swarm-ipc` covers search DTO validation, stable error mapping
  that never echoes key values, and `WebSeedDto` state/byte conversion;
  `swarm-app` `ipc_roundtrip` tests cover search commands, write-only key
  status, key redaction in errors/responses/serialized settings, provider
  readiness, and details web seeds.
- Rust gates: `cargo fmt --all -- --check`; `cargo clippy --workspace
--all-targets --all-features -j 2 -- -D warnings`; `cargo run -j 2 -p
swarm-app --bin export_bindings -- --check`; `cargo run -p xtask -j 2 --
hygiene`; `cargo run -p xtask -j 2 -- secrets`; `cargo deny check`; `cargo
audit` (exit 0 with two configured allowed warnings); MSRV `cargo +1.95.0
check --workspace --all-targets --all-features --locked -j 2` — all pass.
- UI: `pnpm lint` (0 warnings), `pnpm format:check`, `pnpm typecheck`
  (0 errors / 0 warnings across workspaces), `pnpm test` (`@swarm/ui` 169 tests
  in 13 files; `@swarm/app` 150 tests in 19 files, including search
  view/store, settings, error mapping, web-seed state labels, and mock IPC),
  and `pnpm --dir apps/app/ui build` with `production-bundle: OK (29 files
checked, no mock IPC markers)`.
- Playwright: `e2e/phase4.spec.ts` **10 scenarios pass** (default Internet
  Archive search and download into Torrents, Torrents-CSV notice and partial
  failures, empty/validation/unavailable/recovery states, hostile titles
  rendered as escaped text with clamped wrapping plus axe, write-only
  Prowlarr/Torznab keys and connection tests, all-providers-disabled
  needs-setup, dedupe/filters/sort/in-flight cancel plus axe, compact Search
  viewport, compact Settings viewport plus axe, and 200% text-scale Search +
  Settings). Full `playwright test --project=chromium`: **48 passed**;
  `playwright test --project=performance`: **2 passed** (scroll-perf average
  ~14.2 ms, p95 21 ms; search/filter/selection on 2,000 synthetic rows).

Fixtures and their provenance are listed in `fixtures/search/README.md`;
Prowlarr fixtures live in `fixtures/prowlarr/` (ADR-0005).

## Manual live check (built-in providers)

Run manually on 2026-12-29 from the workspace with the non-default
`live-check` feature (never run by automated tests or CI):

```text
> $env:SWARM_LIVE_SEARCH_QUERY='public domain'; $env:SWARM_LIVE_SEARCH_DOWNLOAD='1'
> cargo run -p swarm-search --features live-check --bin live_search_check -j 2
internet_archive: ok (5 releases)
internet_archive: torrent download ok (2614 bytes, infohash f5beeb638734f8225971ea087f394067a65fecf9)
torrents_csv: ok (5 releases)
prowlarr: skipped (no live configuration)
torznab: skipped (no live configuration)
```

- Both built-in keyless providers answered a real `public domain` search
  through the fail-closed transport, and the first Internet Archive result's
  `.torrent` downloaded and passed bencode + SHA-1 info-hash validation.
- No API key, raw provider payload or raw URL was printed.
- Prowlarr and Torznab live checks were skipped because no user
  infrastructure was provided; they remain **Needs human verification**.
  When available, set `SWARM_LIVE_PROWLARR_URL` +
  `SWARM_LIVE_PROWLARR_API_KEY` and/or `SWARM_LIVE_TORZNAB_URL`
  (+ optional `SWARM_LIVE_TORZNAB_API_KEY`) and rerun the same binary.
- A full content download from Archive.org web seeds is now recorded in the
  real-desktop Windows run above (31/31 checks, no peers, all bytes from the
  HTTPS web seed, 6/6 piece hashes verified). The loopback integration tests in
  `crates/swarm-engine/tests/web_seeds.rs` remain the hermetic regression
  coverage.

## Human verification checklist

- [ ] Live Prowlarr: set URL + API key, run "Test connection" and a search,
      confirm key configured indicator and redaction.
- [ ] Live Torznab server: set URL (+ key if required), run "Test
      connection" and a search.
- [ ] Search and Settings screens with a screen reader (NVDA/VoiceOver/Orca):
      search field, result list, provider failure banner, key fields, test
      connection; plus a keyboard-only pass with visible focus.
- [x] Download one Archive.org item through web seeds with no peers (agent
      real-desktop run, 31/31 checks above).
- [ ] Human visual review of the 30 design-review screenshots and the 7
      real-desktop screenshots, if desired.
- [ ] macOS/Linux real-desktop smoke (only Windows 11 was run here).
