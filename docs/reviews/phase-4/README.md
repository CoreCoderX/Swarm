# Phase 4 search review and evidence

Date: 2026-12-29. Scope: Phase 4 search (T4.1–T4.5) on branch `phase/4-search`.
This is the engineering agent's own evidence, not human sign-off.

## Status summary

| Item                                                        | Status                       | Evidence                                                                                                |
| ----------------------------------------------------------- | ---------------------------- | ------------------------------------------------------------------------------------------------------- |
| T4.1 provider trait, fail-closed transport, Prowlarr client | Done                         | `crates/swarm-search` unit/stub tests, Prowlarr contract fixtures                                       |
| T4.2 built-in Torrents-CSV and Internet Archive providers   | Done                         | Hermetic fixture + loopback-stub tests; manual live check below                                         |
| T4.3 Internet Archive web-seed downloads                    | Done (engine)                | `crates/swarm-engine/tests/web_seeds.rs` synthetic web-seed downloads                                   |
| T4.4 search settings, secrets, orchestration, IPC and UI    | Done                         | Core/IPC/UI tests and Playwright `phase4.spec.ts` below (7 scenarios + axe)                             |
| T4.5 generic Torznab provider                               | Done                         | `crates/swarm-search/src/torznab.rs` fixture + local stub tests                                         |
| Live Prowlarr verification                                  | **Needs human verification** | No user Prowlarr URL/key in this batch; covered by recorded fixtures and the local Torznab stub         |
| Live generic Torznab server verification                    | **Needs human verification** | Local stub covers `t=caps` and `t=search`; no user server in this batch                                 |
| Live Internet Archive web-seed content download             | **Needs human verification** | Live search and `.torrent` download/validation ran (below); full content transfer not run in automation |
| Manual screen-reader testing (Search + Settings)            | **Needs human verification** | Human-only; automated axe/Playwright checks do not replace it                                           |
| T4.6 managed Prowlarr sidecar                               | Not approved, not started    | H4 decision; no code                                                                                    |

## Automated evidence (hermetic)

All automated tests use loopback stub servers or committed fixtures; no test
contacts a real provider.

- `cargo test -p swarm-search --all-features -j 2`: 35 unit tests pass in
  `crates/swarm-search/src`:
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
- `cargo test -p swarm-engine -j 2`: 31 lib tests plus integration suites,
  including the four web-seed tests (single-file and multi-file web-seed-only
  downloads, private seed never contacted, malformed/unsafe `url-list`
  ignored) and `EngineConfig::allow_private_test_network` keeping production
  defaults fail-closed.
- `cargo clippy -p swarm-search --all-targets --all-features -j 2 -- -D
warnings` and `cargo clippy -p swarm-engine --all-targets -j 2 -- -D
warnings`: clean.

### T4.4 search settings, secrets, orchestration, IPC, and UI

- `cargo test -p swarm-search -p swarm-core -p swarm-ipc -p swarm-app
--all-features -j 2`: `swarm-search` 35 passed; `swarm-core` 70 unit tests
  (search orchestration, infohash dedupe, cancellation/supersede, opaque
  download resolution, search settings validation, key store/clear/secret
  errors, connection tests) plus `phase3_e2e` 1 passed; `swarm-ipc` 18 unit
  tests (search DTO validation and stable error mapping that never echoes key
  values); `swarm-app` 5 `ipc_roundtrip` tests (search commands, write-only key
  status, key redaction in errors/responses/serialized settings, provider
  readiness).
- Rust gates: `cargo fmt --all -- --check`; `cargo clippy -p swarm-core -p
swarm-ipc -p swarm-search -p swarm-app --all-targets --all-features -j 2 --
-D warnings`; `cargo run -p swarm-app --bin export_bindings -j 2 -- --check`;
  `cargo run -p xtask -j 2 -- hygiene` (341 files); `cargo run -p xtask -j 2 --
secrets` (451 files); `cargo deny check`; `cargo audit` (exit 0 with two
  configured allowed warnings) — all pass.
- UI: `pnpm lint` (0 warnings), `pnpm format:check`, `pnpm typecheck`
  (0 errors / 0 warnings across workspaces), `pnpm test` (`@swarm/ui` 169 tests
  in 13 files; `@swarm/app` 150 tests in 19 files, including search view/store,
  settings, error mapping, and mock IPC), and `pnpm --dir apps/app/ui build`
  with `production-bundle: OK (29 files checked, no mock IPC markers)`.
- Playwright: `e2e/phase4.spec.ts` 7 scenarios pass (default Internet Archive
  search and download into Torrents, Torrents-CSV notice and partial failures,
  empty/validation/unavailable/recovery states, hostile titles rendered as
  escaped text with clamped wrapping plus axe, write-only Prowlarr/Torznab keys
  and connection tests, all-providers-disabled needs-setup, dedupe/filters/
  sort/in-flight cancel plus axe); full `playwright test --project=chromium`
  45 passed; `playwright test --project=performance` 2 passed.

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
- A full content download from Archive.org web seeds was not run live; the
  web-seed data path is verified by the loopback integration tests in
  `crates/swarm-engine/tests/web_seeds.rs` and remains **Needs human
  verification** for a real Archive.org item.

## Human verification checklist

- [ ] Live Prowlarr: set URL + API key, run "Test connection" and a search,
      confirm key configured indicator and redaction.
- [ ] Live Torznab server: set URL (+ key if required), run "Test
      connection" and a search.
- [ ] Search and Settings screens with a screen reader (NVDA/VoiceOver/Orca):
      search field, result list, provider failure banner, key fields, test
      connection.
- [ ] Download one Archive.org item through web seeds with no peers.
