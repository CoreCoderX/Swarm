# ADR-0014: Phase 4 search providers - built-in keyless services plus optional Prowlarr and Torznab

- **Status:** Accepted
- **Date:** 2026-12-29
- **Deciders:** Project owner (revised Phase 4 scope); engineering agent
  (research, contract and recommendation)
- **Related tasks:** T4.1, T4.2, T4.3, T4.4, T4.5 (T4.6 remains unapproved)
- **Related ADRs:** ADR-0005 (Prowlarr v1 contract and fixtures), ADR-0007
  (IPC error envelope), ADR-0013 (vendored engine patches), ADR-0015 (BEP 19
  web seeds in vendored librqbit)

## Context

`TASK.md` D5 originally limited search to a user-run Prowlarr instance plus a
generic Torznab endpoint. The Phase 4 gate was revised by the project owner:
search must work out of the box through built-in keyless providers, while
Prowlarr and generic Torznab stay optional for users who already run their own
indexer aggregator.

The revision keeps the original constraints and adds explicit provider rules:

- Search is user-initiated only. There is no background search, feed polling,
  "discover" surface, telemetry or bundled indexer definitions.
- Every provider response is untrusted input. Titles, sizes, hashes, categories,
  result URLs and redirects must be validated before use; the UI renders titles
  as text only.
- All provider, torrent-download and web-seed HTTP requests obey the configured
  SOCKS5 proxy and network-interface binding, fail closed when that binding is
  unavailable, and never fall back to implicit system or environment proxies.
- API keys are stored only in `SecretStore` (`prowlarr.api_key`,
  `torznab.api_key`), never in SQLite settings, logs, errors or IPC payloads.
- The legal posture in `AGENTS.md` section 5.4 applies: no content is hosted or
  promoted, tests use only synthetic/legal content, and provider limitations
  are documented honestly.
- No live Prowlarr URL/key is available for this batch and the owner asked not
  to request one just for verification. Live Prowlarr verification therefore
  remains `Needs human verification`; fixtures and the local Torznab stub are
  the automated contract net.

### Provider research (2026-12-29)

These observations were made live with plain HTTP requests, not inferred from
documentation.

#### Torrents-CSV

- Endpoint: `GET https://torrents-csv.com/service/search?q=<urlencoded>&size=100`.
- Response JSON: `{ "torrents": [ { "infohash", "name", "size_bytes",
"created_unix", "seeders", "leechers", "completed", "scraped_date", "id" } ],
"next": <last-id or null> }`. Responses carried about 25 items even with
  `size=100`; `after=<id>` is the pagination cursor.
- Empty queries and queries shorter than 3 characters returned HTTP 400.
- Malformed tokenization returned HTTP 500: `a  b` (double space),
  `Dolly Parton Live & Well`, `foo & bar` and `mission:impossible` failed,
  while `a b`, `Mission: Impossible`, `foo&bar`, `100%`, `C++` and
  `ubuntu linux` succeeded. Prowlarr's `TorrentsCSV.cs` definition has the same
  three-character minimum and upstream Prowlarr issue #2900 matches the 500
  behavior.
- The site sits behind an Anubis proof-of-work page; `/robots.txt` and
  `/service/new` returned 404; the API sends `Access-Control-Allow-Origin: *`
  and no rate-limit headers. The source host name did not resolve and the
  GitHub mirror `emtee40/torrents-csv-server` is AGPL-3.0. Swarm only calls the
  public HTTP API; no code is copied or linked into Swarm.
- No official API terms, quota or deprecation policy could be found. The
  service is therefore **disabled by default** with an explicit third-party
  notice in settings and an easy disable switch.

#### Internet Archive

- Developer documentation: `https://archive.org/developers/`, including the
  bots guidelines (`https://archive.org/developers/bots.html`): a descriptive
  User-Agent with tool name and version, honor HTTP 429 and `Retry-After`,
  keep request rates low and limit concurrency.
- Advanced search:
  `GET https://archive.org/advancedsearch.php?q=<escaped>&fl[]=identifier&fl[]=title&fl[]=downloads&fl[]=mediatype&fl[]=item_size&sort[]=downloads+desc&rows=<n>&page=<p>&output=json`
  verified live. The scrape API returned HTTP 400 without required parameters.
  Metadata HEAD is 405; Swarm does not need metadata requests for search or
  download.
- Torrent URL pattern: `https://archive.org/download/<identifier>/<identifier>_archive.torrent`.
  The public-domain sample
  `vietnam-travel-guide-hanoi-ha-long-bay-ho-chi-minh-1_202101_archive.torrent`
  (4,702 bytes, `application/x-bittorrent`) carries HTTP trackers on
  `bt1/bt2.archive.org` and a BEP 19 `url-list` with `https://archive.org/download/`
  plus plain `http://ia600102.us.archive.org/...` and
  `http://ia800102.us.archive.org/...` web seeds.
- Terms page (`https://archive.org/about/terms`, 2014-12-31) permits no-cost
  access for scholarship/research, forbids interference with the service and
  requires users to comply with copyright and fair use. Swarm only sends the
  user's explicit search query and torrent download, with no bulk crawling.
- Internet Archive is a public library/archive with large public-domain and
  openly licensed collections, so the provider may be **enabled by default**
  while remaining one toggle away from off. No seeders/leechers are exposed;
  results carry an identifier, title, item size and downloads only, and the
  infohash is known after the `.torrent` payload is parsed.

#### Prowlarr and generic Torznab

- ADR-0005 remains the Prowlarr v1 contract: status, indexers, health,
  indexerstatus, search, proxy-URL torrent download, header auth, typed error
  taxonomy, redaction and fixture tests.
- Prowlarr and Torznab are optional, disabled by default, and require a
  user-provided URL. The Prowlarr key is needed only when the user enables or
  tests it and lives only in `SecretStore`. Generic Torznab uses the standard
  RSS/Torznab XML response (`torznab:attr`, enclosure) with the same secret
  handling and a local stub/fixture contract suite.
- Prowlarr's proxy download URL contains the API key in its query string.
  Swarm strips `apikey`, sends `X-Api-Key` instead, and never logs raw URLs or
  Prowlarr error descriptions.

### Internet Archive needs engine web seeds

The vendored `librqbit` 9.1.0 stack has no BEP 19 support: `url-list` in
`.torrent` files and `ws=` in magnets are ignored. Upstream rqbit issue #500 is
open and PR #739 (`feat(webseed)`, head
`272a3bfa0e3ca47287d7e62d431948fc4086f6f9`) is unmerged. Internet Archive
torrents rely on `url-list` web seeds, so without engine support an IA download
would not work. ADR-0015 records the separate decision to port the minimal web
seed subset into the vendored engine with fail-closed HTTP policy.

## Options considered

### Option A - keep Prowlarr-only search

Requires every user to install and configure Prowlarr before search shows
anything, and leaves no keyless path. Rejected by the revised scope.

### Option B - built-in providers only

Smaller surface, but removes the user's own indexer aggregator and private
trackers. Rejected: Prowlarr/Torznab remain valuable optional providers.

### Option C - built-in keyless providers plus optional Prowlarr and Torznab (chosen)

Ship a `SearchProvider` trait with two built-in keyless providers and two
optional user-configured providers behind one orchestrator. Each provider has
its own default, notice and validation rules; untrusted-result handling and
the fail-closed HTTP policy are shared.

## Decision

Adopt Option C. The new workspace crate `crates/swarm-search` owns provider
clients, validation and HTTP policy; `swarm-core` owns orchestration,
aggregation, settings and secrets; `swarm-ipc` owns stable DTOs and error
codes; the Svelte UI renders state and dispatches intents only.

### SearchProvider seam and result model

- `SearchProvider` exposes provider identity/capabilities, an async
  `search(query, cancellation)` returning either validated releases or a
  typed `ProviderError`, and (where applicable) torrent download/health/status
  methods. A provider failure never discards results from other providers.
- A search request carries the normalized query text, a result limit clamp and
  an optional cancellation token. The query is trimmed, control characters
  are rejected, and the length is capped (128 characters) before provider
  rules run.
- A validated release contains: provider id, opaque result id, text title
  (control characters removed, capped at 512 characters), optional validated
  infohash (40 lowercase hex characters, 32-character base32 accepted and
  normalized), size in bytes within a sane bound, optional non-negative
  seeders/leechers, category ids, source/indexer label and typed download
  source (magnet or same-origin torrent URL). Invalid titles, hashes, sizes
  or URLs cause that result to be dropped, never rendered raw or passed to the
  engine.
- Result sources for a provider are never accepted from the UI. The core keeps
  the validated releases of the active search and resolves a UI download
  selection by opaque result id, so a hostile renderer cannot inject an
  arbitrary URL. Result download bytes are fetched by the search transport
  (same-origin rule, content-type and size caps, bencode validation and
  infohash match against the advertised hash) and handed to the engine as
  `.torrent` bytes or a validated magnet, never as a raw provider URL.

### Provider rules and defaults

| Provider         | Default | Key / URL                             | Search source                                                  | Download source                                                                                 |
| ---------------- | ------- | ------------------------------------- | -------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| Torrents-CSV     | Off     | Keyless, fixed base URL               | `/service/search` JSON, cursor pagination via `after`          | Constructed `magnet:` from validated infohash and title                                         |
| Internet Archive | On      | Keyless, fixed base URL               | `advancedsearch.php` JSON, Lucene-escaped query, `rows`/`page` | Constructed same-origin `https://archive.org/download/<id>/<id>_archive.torrent` URL            |
| Prowlarr         | Off     | User URL + `prowlarr.api_key` secret  | ADR-0005 v1 endpoints and types                                | Same-origin Prowlarr proxy URL, `apikey` stripped and `X-Api-Key` header sent, infohash checked |
| Torznab          | Off     | User URL + optional `torznab.api_key` | Torznab `t=search` RSS XML (`torznab:attr`)                    | Valid `magneturl`/`magnet:` or same-origin enclosure URL, validated and infohash checked        |

- **Torrents-CSV query normalization:** trim, replace `:` and `&` with spaces,
  collapse all Unicode whitespace to single ASCII spaces, reject if fewer than
  3 characters remain, and URL-encode through typed query pairs. Pages are
  requested with `size=100` and followed through `next` up to 4 pages or the
  requested limit. HTTP 400 maps to a typed invalid-query error; 429/503 honor
  `Retry-After` and surface a rate-limit error without retrying; 5xx/timeouts
  map to retryable typed errors with at most one bounded retry.
- **Internet Archive:** Lucene-escape user text (escape `+ - && || ! ( ) { } [
] ^ " ~ * ? : \ /`), cap `rows` at 50, clamp `page`, request only the
  verified `fl[]` fields and `output=json`. Item identifiers must match
  `^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$` and contain no `..`; titles accept the
  string-or-array form and are normalized as untrusted text. HTTP 429 maps to a
  typed rate-limit error with `Retry-After` seconds; the provider allows one
  in-flight request at a time and does not hammer the service.
- **Prowlarr:** implemented per ADR-0005 (header auth, indexerstatus/health
  applied to partial failures, all-blocked detection, HTML/XML error
  classification, no raw `description` or URLs with `apikey`/`link` in
  errors/logs). Enabling or testing requires a valid `http(s)` base URL with no
  userinfo/query/fragment and a key loaded from `SecretStore`.
- **Torznab:** standard RSS 2.0 + Torznab namespace XML parsed with
  `quick-xml` under size/depth caps; `torznab:attr` keys are case-folded;
  seeders/leechers/peers, infohash, magneturl, category and size are
  validated/clamped; title is untrusted text. Secrets are rejected in the
  configured URL (no `apikey`, `passkey`, `password` query/fragment or
  userinfo) and read from `SecretStore`; if present, `apikey` is added only to
  the outgoing request query and redacted from every error. Only magnets or
  links whose scheme/host/port equal the configured Torznab origin are
  accepted.
- **Result limit and dedupe:** the orchestrator caps the aggregated result set
  (200 releases) and dedupes by validated infohash, keeping the entry with the
  most seeders (or first provider order) and merging provider/source labels.
  Internet Archive releases have no infohash until download and are not merged
  with infohash releases.

### Fail-closed HTTP policy

Every `swarm-search` request (search, health/indexers, torrent download,
Torznab XML) is sent through a client built from the current
`NetworkSettings`:

- If `proxy_url` is set, it is validated with the engine's SOCKS5 rules and
  added explicitly as the only proxy. System/environment proxies are disabled
  with `no_proxy()` first, so there is no implicit third path.
- If `bind_device_name` is set, the client is bound to that interface (Unix
  `interface(name)`, Windows `.local_address(primary_ip)`); unknown interface
  or missing primary address fails the request with a typed network-policy
  error instead of connecting directly.
- DNS resolution for direct connections filters out non-public addresses
  (loopback, private, link-local, CGNAT, unspecified, multicast, broadcast,
  IPv4-mapped, documentation ranges) through a custom `reqwest` resolver, and
  literal-IP URLs are checked against the same predicate.
- Redirects: at most 5 hops for downloads; each hop must be `http`/`https`
  with no userinfo and a public address. For Prowlarr and Torznab results,
  redirects to a different origin are rejected, not followed. The Prowlarr
  `X-Api-Key` header is only sent to the configured origin.
- Response caps: provider JSON/XML bodies are capped (for example 2 MiB,
  streamed and counted rather than trusting `Content-Length`); `.torrent`
  bodies are capped at 5 MiB, require an `application/x-bittorrent` (or
  `application/x-bittorrent; charset=...` / `application/octet-stream` where
  documented) content type, and must parse to a valid v1 info dictionary whose
  SHA-1 matches the advertised infohash when one is present.
- Timeouts: connect 5 s; provider search 15-30 s (Prowlarr search 60 s per
  ADR-0005); torrent download 60 s. Every call is cancellable; dropping or
  cancelling a search aborts in-flight requests and prevents stale results
  from replacing the current query.
- Errors are typed tokens mapped to stable IPC codes and i18n message keys.
  No response body text, URL query containing a secret, or third-party error
  description is included in errors or logs.

### Settings and secrets

- `SearchSettings` is a new persisted `settings.search.v1` section:
  `torrents_csv_enabled` (default `false`), `internet_archive_enabled`
  (default `true`), `prowlarr_enabled` (default `false`), `prowlarr_url`
  (optional), `torznab_enabled` (default `false`), `torznab_url` (optional).
  URLs are validated on save: `http(s)`, host present, no userinfo, query,
  fragment, or embedded secret parameter names; length caps apply. Enabling
  Prowlarr/Torznab requires a URL; key presence is checked when searching or
  testing, with a typed "API key not configured" error.
- Secrets are stored through `SecretStore`, never in settings or SQLite:
  `prowlarr.api_key` and `torznab.api_key`. IPC exposes only write-only key
  setters/clear commands and a boolean "key configured" status; keys never
  cross IPC back to the UI.
- Search settings and network policy changes take effect for the next search
  command; API keys are loaded from `SecretStore` per operation and kept only
  in memory for the request. Existing tests keep working with a core start
  path that does not require a secret store; desktop wiring injects
  `DesktopSecretStore`.

### Orchestration, IPC and UI

- Core executes all enabled providers concurrently for one search, with a
  per-search cancellation token; a new search cancels the previous one. It
  returns a typed outcome with deduped releases plus per-provider status
  (ok / partial / failed / disabled / not-configured, typed error token,
  retry-after seconds where applicable). Empty results while a provider failed
  or is blocked are never shown as a plain "no results" state.
- Core stores the validated result set for the active search (bounded memory)
  and exposes a download command keyed by provider and opaque result id. It
  resolves the stored release, fetches/validates `.torrent` bytes or builds
  the validated magnet, then adds the torrent through the existing core add
  path.
- IPC adds `search`, `search_cancel`, `search_download`, `search_providers`
  (status), `search_set_prowlarr_key`, `search_clear_prowlarr_key`,
  `search_set_torznab_key`, `search_clear_torznab_key`,
  `search_test_prowlarr`, and `settings_set_search` commands with stable DTOs
  and error codes (`search_invalid_query`, `search_unavailable`,
  `search_rate_limited`, `search_provider_failed`, `search_download_failed`,
  `secret_unavailable`, and the existing `invalid_request` / `internal`).
- The Svelte UI adds a Search route with debounced search, in-flight cancel,
  filters (provider/category), sort (seeders/size/age), dedupe by infohash,
  health badges, per-provider failure banner, empty/loading/error/needs-setup
  states using the M3E loading indicator, and a one-tap Download action (no
  Stream action before Phase 5). Settings gains a Search section with
  provider toggles, the Torrents-CSV third-party notice, optional Prowlarr/
  Torznab URL + write-only key fields and one "Test connection" action.
  Titles render as text only; hostile/long titles are clamped/wrapped.

## Consequences

- **Positive:** search works with zero configuration through Internet
  Archive, Torrents-CSV is available with informed opt-in, and Prowlarr/
  Torznab users keep their workflows. Provider failures are isolated and
  visible; untrusted result handling and fail-closed HTTP policy are shared
  and testable without a live network.
- **Negative / costs:** one new crate and provider surface to maintain; the
  Torrents-CSV service is undocumented/community-run and can change or fail;
  Internet Archive has no swarm health metrics and its torrents need web seeds
  (ADR-0015); Prowlarr live verification and real Torznab server verification
  depend on user infrastructure and remain `Needs human verification` for this
  batch (fixtures + local stub cover the contract); manual screen-reader
  testing remains `Needs human verification`.
- **Legal / privacy limits (not accepted risks):** Swarm ships no indexers or
  content, sends queries only on explicit user action, documents what each
  provider sends, and keeps Torrents-CSV off by default. Users remain
  responsible for complying with provider terms and copyright law.
- **Follow-ups:** T4.1 provider trait + Prowlarr client; T4.2 built-in
  providers + contract/security tests; T4.3 web-seed engine support
  (ADR-0015); T4.4 search UX/settings/IPC; T4.5 generic Torznab. T4.6
  managed Prowlarr sidecar remains unapproved and not started.

## Evidence and sources

- Research probes (2026-12-29): Torrents-CSV
  `https://torrents-csv.com/service/search`, Prowlarr `TorrentsCSV.cs` and
  issue #2900, mirror `https://github.com/emtee40/torrents-csv-server`;
  Internet Archive `https://archive.org/developers/`,
  `https://archive.org/developers/bots.html`,
  `https://archive.org/advancedsearch.php`, `https://archive.org/about/terms`,
  and torrent
  `https://archive.org/download/vietnam-travel-guide-hanoi-ha-long-bay-ho-chi-minh-1_202101/vietnam-travel-guide-hanoi-ha-long-bay-ho-chi-minh-1_202101_archive.torrent`.
- Contract and fixtures: `docs/adr/0005-prowlarr-contract.md`,
  `fixtures/prowlarr/`, `spikes/prowlarr/torznab_stub.py`.
- Costs: `AGENTS.md` sections 3.5, 5, 6, 16; `TASK.md` sections 1.3, 2.1,
  5.4, 6 (Phase 4), 7.
- Engine gap: vendored `librqbit` 9.1.0 source and upstream rqbit PR #739
  (`feat(webseed)`, unmerged), recorded in ADR-0015.
