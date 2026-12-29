# ADR-0005: Hand-write a minimal Prowlarr v1 client over recorded fixtures

- **Status:** Accepted
- **Date:** 2026-12-28
- **Deciders:** Engineering agent (spike measurements and recommendation); project
  owner (H4: Prowlarr is user-run, no sidecar in v1)
- **Related tasks:** T0.5; follow-ups in T4.1, T4.2, T4.3, T4.4
- **Related ADRs:** ADR-0001 (rustls/reqwest stack), ADR-0007 (IPC error
  envelope); TASK.md section 3.6 (provider contract)

## Context

T0.5 asks Swarm to treat Prowlarr as an external, user-run HTTP service and to
settle the contract before Phase 4 builds on it:

- capture real responses for `/api/v1/system/status`, `/api/v1/indexer`,
  `/api/v1/search`, `/api/v1/health` and a `.torrent` download through
  Prowlarr's proxy URL, using only legal test indexers or a local Torznab stub;
- decide hand-written client vs generated;
- define a minimal typed model and the error taxonomy (unreachable, auth,
  timeout, partial indexer failure);
- commit recorded fixtures with secrets scrubbed, and plan the contract tests
  for T4.2.

T4.1 will build `swarm-search` with: status, indexers, health, search (query,
categories, indexerIds, limit, offset), `.torrent` fetch through the proxy URL,
`X-Api-Key` auth, timeouts, retries with jitter, cancellation, and distinct
typed errors without API keys in logs or messages. T4.2 adds fixture-based
`wiremock` tests plus SSRF controls on result URLs. User decision H4 keeps
Prowlarr out of the installer: Swarm ships no indexers and never manages a
Prowlarr process in v1.

### Capture environment and the Docker deviation

`TASK.md` specifies running Prowlarr in Docker with a pinned version. This host
has no Docker or Podman binary, no WSL distribution and no administrator rights,
so a container could not be started. The spike ran the official Prowlarr
`3.2.1.5871` Windows core build natively on loopback instead:

- asset `Prowlarr.master.3.2.1.5871.windows-core-x64.zip`, 119,633,232 bytes,
  SHA-256 `4C95884A8786309EBF8205B3519810E29BC3A8D394F2E0F748F5E87D932C71D9`,
  released 2026-12-20, self-contained .NET `10.0.16`;
- fresh data directory, `BindAddress 127.0.0.1`, port `9696`,
  `AuthenticationMethod None` with a throwaway API key, `LaunchBrowser False`;
- `spikes/prowlarr/torznab_stub.py` on `127.0.0.1:47900` serving four synthetic
  releases through three Torznab personalities (healthy, HTTP 500, slow) with
  valid bencoded `.torrent` files, and a `/control?break=` switch for failures.

The HTTP contract is the same ASP.NET Core v1 API regardless of packaging, but
the Docker path is **not verified**. `spikes/prowlarr/compose.yaml` records the
intended Docker equivalent pinned to
`lscr.io/linuxserver/prowlarr:3.2.1.5871-ls174` (tag observed through the Docker
Hub API, 2026-12-22; image never pulled). The committed
`fixtures/prowlarr/system-status.json` truthfully says `"osName": "Windows"`,
`"isDocker": false`, `"runtimeName": "netcore"`.

Prowlarr does not serve an OpenAPI/Swagger document on this build
(`/swagger/v1/swagger.json`, `/swagger.json`, `/api/swagger.json` are 404; its
docs path returns the SPA HTML). The `/api/v1/indexer/schema` response is 6.5 MB
and describes all 658 indexer definitions, not the HTTP client contract.

## Options considered

### Option A - Generate a client from Prowlarr's schema or source

There is no published OpenAPI document to generate from. Generating C#/TS from
Prowlarr source or reverse-engineering its internal resource classes pulls in
UI-only fields, internal enums, the 658-definition indexer schema and unstable
implementation details, and still needs a hand-written error-mapping layer
because Prowlarr mixes RFC 7807 validation objects, `{message, description}`
stack-trace envelopes, XML errors and empty-body 401/404s. Rejected.

### Option B - Hand-write a full Prowlarr client

Covering every endpoint and resource (indexers CRUD, applications, download
clients, history, tasks, config) is far beyond Swarm's needs. H4 makes Swarm a
reader of search/health state, not a Prowlarr manager. Rejected.

### Option C - Hand-write a minimal typed client over captured fixtures

Use `reqwest` (rustls, no OpenSSL; librqbit already pulls in rustls through its
`rust-tls` feature) with `serde` in `swarm-search` for the five endpoints Swarm
needs plus `indexerstatus`, with a small subset of fields, tolerant
deserialization (ignore unknown fields, defaults for absent optional fields),
and an explicit error enum. Fixtures recorded from a real Prowlarr instance
drive `wiremock` contract tests in T4.2. Chosen.

## Decision

### Client approach

Hand-write a minimal asynchronous client in `swarm-search` (T4.1). The
transport is `reqwest` with rustls (no OpenSSL), keeping one TLS stack alongside
librqbit's `rust-tls`; T4.1 adds the dependency with the AGENTS.md section 3.2
note (purpose, alternatives, maintenance, license, weight, minimal features).
Every request carries `X-Api-Key: <key>` in a header; the key is never placed in
URLs sent by Swarm and must be redacted from logs and error values. Prowlarr
`3.2.1.5871` accepts the header on both the API and the proxy download URL
(verified: stripping `apikey` from `downloadUrl` and sending `X-Api-Key`
returned 200 with identical bytes). Base URL is user-configured in T4.4; paths
below are appended to it (a configured `urlBase` is the user's responsibility,
Prowlarr reports it as `urlBase` in system status).

### Endpoints and request rules

| Operation        | Request                                                                                                       | Notes                                                                                                                                                                                                                                                                |
| ---------------- | ------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Connection test  | `GET /api/v1/system/status`                                                                                   | 200; parse `version`, `appName`, `instanceName`, `runtimeName`, `runtimeVersion`, `urlBase`, `authentication`. Use for T4.4 "test connection" and version display.                                                                                                   |
| List indexers    | `GET /api/v1/indexer`                                                                                         | 200 array. `fields[].apiKey` is masked as `"********"` by Prowlarr; Swarm never reads or stores `fields` values. Indexers are user-configured; Swarm never calls create/update/delete.                                                                               |
| Health           | `GET /api/v1/health`                                                                                          | 200 array; `[]` when healthy, otherwise checks with `type` `warning` or `error`. Cached by Prowlarr and refreshed on provider events, so treat it as advisory.                                                                                                       |
| Indexer status   | `GET /api/v1/indexerstatus`                                                                                   | 200 array of currently blocked providers with `disabledTill` timestamps. Not listed in T0.5 but required to detect partial failure; captured as part of the contract.                                                                                                |
| Search           | `GET /api/v1/search?query=<q>&type=search&indexerIds=-2&categories=<id>&categories=<id>&limit=<n>&offset=<n>` | Torrent-only searches always send `indexerIds=-2` (Prowlarr's "all torrent indexers" selector; `-1` means Usenet and yields the all-unavailable 400 on a torrent-only instance). List parameters use repeated keys; `type=search` is basic search.                   |
| Torrent download | `GET <downloadUrl>`                                                                                           | `downloadUrl` is the Prowlarr proxy URL from a search result (`/{indexerId}/download?apikey=...&link=...&file=...`). Swarm accepts it only if it is same-origin with the configured Prowlarr base URL, strips `apikey` from the query and sends `X-Api-Key` instead. |

Search parameters in v1: `query` (free text, may be empty for browse), `type`
fixed to `search`, `indexerIds` repeated (fixed `-2` in the UI; the client API
accepts an explicit list for tests), `categories` repeated Torznab/Newznab ids
(Prowlarr expands parents to children), `limit` and `offset` (Prowlarr
capabilities advertise limits; Swarm clamps to 100 per page and pages with
`offset`). `indexerIds=1&indexerIds=2` and single `categories=2000` were
verified on the live capture; repeated `categories` uses the same ASP.NET Core
`List<int>` binder and is part of the T4.2 contract tests.

Do not call `POST /api/v1/indexer`, `PUT`, `DELETE` or
`POST /api/v1/indexer/test` in v1: Prowlarr mutates provider state and failed
tests block the provider (observed: testing provider 1 with a bad URL caused
its proxy downloads to return 429 for a minute). `POST /api/v1/search` (grab)
is also out of scope; Swarm fetches `.torrent` bytes from the proxy link itself.

### Minimal typed model

Rust definitions for `swarm-search` (wire names are camelCase; unknown fields
are ignored; optional numeric fields default to absent/`0`; timestamps stay as
validated strings in v1 because `age*` fields are computed relative to capture
time and are not part of the contract):

```rust
pub struct SystemStatus {
    pub app_name: String,          // "Prowlarr"
    pub version: String,           // "3.2.1.5871"
    pub instance_name: Option<String>,
    pub runtime_name: Option<String>,
    pub runtime_version: Option<String>,
    pub url_base: Option<String>,
    pub authentication: Option<String>,
}

pub struct Indexer {
    pub id: i64,
    pub name: String,
    pub enable: bool,
    pub protocol: String,          // "torrent"
    pub privacy: Option<String>,
    pub priority: Option<i32>,
    pub implementation: Option<String>,
    pub implementation_name: Option<String>,
    pub app_profile_id: Option<i64>,
    pub supports_search: Option<bool>,
    pub supports_rss: Option<bool>,
    pub capabilities: Option<IndexerCapabilities>,
    // fields / tags / timestamps are intentionally not modeled
}

pub struct IndexerCapabilities {
    pub limits_max: Option<i64>,
    pub limits_default: Option<i64>,
    pub categories: Vec<Category>,
    pub search_params: Vec<String>,
    pub tv_search_params: Vec<String>,
    pub movie_search_params: Vec<String>,
    pub supports_raw_search: Option<bool>,
}

pub struct Category {
    pub id: i32,
    pub name: Option<String>,
    pub sub_categories: Vec<Category>,
}

pub struct SearchQuery {
    pub query: String,
    pub indexer_ids: Vec<i64>,     // default vec![-2]
    pub categories: Vec<i32>,
    pub limit: u32,                // 1..=100
    pub offset: u32,
    // type is always "search" in v1
}

pub struct SearchRelease {
    pub guid: String,
    pub title: String,
    pub indexer_id: i64,
    pub indexer: String,
    pub size: i64,                 // bytes; u64-friendly i64
    pub files: Option<i64>,
    pub grabs: Option<i64>,
    pub seeders: Option<i64>,
    pub leechers: Option<i64>,
    pub publish_date: Option<String>, // RFC 3339 UTC, e.g. "2026-12-26T12:00:00Z"
    pub info_hash: Option<String>,    // 40-char hex (or 32-char base32 in the wild)
    pub magnet_url: Option<String>,   // Prowlarr rewrites non-empty magnets through the proxy link
    pub download_url: Option<String>, // Prowlarr proxy URL
    pub info_url: Option<String>,
    pub comment_url: Option<String>,
    pub file_name: Option<String>,
    pub protocol: String,             // "torrent"
    pub categories: Vec<ReleaseCategory>,
    pub imdb_id: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub tv_maze_id: Option<i64>,
}

pub struct ReleaseCategory {
    pub id: i32,
    pub name: Option<String>,
    pub sub_categories: Vec<Category>,
}

pub struct HealthCheck {
    pub source: String,            // "IndexerStatusCheck", ...
    #[serde(rename = "type")]
    pub kind: String,              // "warning" | "error" (kept as string for forward compatibility)
    pub message: String,
    pub wiki_url: Option<String>,
}

pub struct IndexerStatus {
    pub indexer_id: i64,
    pub disabled_till: Option<String>,     // RFC 3339 UTC
    pub most_recent_failure: Option<String>,
    pub initial_failure: Option<String>,
}
```

`ReleaseCategory.id` and `Category.id` are `i32`; real Prowlarr output mixes
standard ids (`2040`, `2000`, `5000`, `5070`) with custom `1xxxxx` ids
(`102040`) derived from tracker category mappings. The `age`, `ageHours`,
`ageMinutes`, `sortTitle`, `indexerFlags` and `commentUrl`-adjacent fields are
ignored or optional.

`downloadUrl` and `magnetUrl` are **untrusted strings** from the UI's point of
view. Prowlarr rewrites both through its proxy link when non-empty, so a
"magnet" in a real response is often `http://<prowlarr>/<id>/download?...`, not
`magnet:`. T4.2 enforces: only URLs whose scheme+host+port equal the configured
Prowlarr origin, or `magnet:` URIs, are followed; response size is capped
(e.g. 5 MiB), redirects are capped and any redirect to another host or private
range is rejected, content type must be `application/x-bittorrent`, and the
bencoded payload must contain an `info` dict whose SHA-1 matches `infoHash`
when present.

### Error taxonomy

`ProwlarrError` in `swarm-search` maps one-to-one onto the IPC error codes that
T0.7/ADR-0007 will use in `{ code, message_key, details }`:

| Variant                                                      | Trigger (captured evidence)                                                                                                                                                                                                   | IPC `code`                                                  | UI behaviour (T4.3/T4.4)                                                       |
| ------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- | ------------------------------------------------------------------------------ |
| `Unreachable { detail }`                                     | DNS, TCP connect, TLS or reset with no HTTP response, e.g. connection refused on a closed loopback port                                                                                                                       | `prowlarr_unreachable`                                      | "Can't reach Prowlarr" with the configured URL; retry allowed                  |
| `Unauthorized`                                               | HTTP 401 (empty body, no content type) for missing/invalid key, or 403                                                                                                                                                        | `prowlarr_unauthorized`                                     | "Prowlarr rejected the API key"                                                |
| `Timeout { phase }`                                          | Connect timeout or total request timeout in Swarm; server-side slow indexers instead surface as `PartialIndexerFailure` because Prowlarr waits for its own query timeout (10 s min; 13.97 s observed for a 10 s config)       | `prowlarr_timeout`                                          | "Prowlarr took too long"; retry allowed                                        |
| `AllIndexersUnavailable { message }`                         | HTTP 400 JSON with `message == "Search failed due to all selected indexers being unavailable"` (also returned when `indexerIds=-1` selects nothing), or `/api/v1/health` error "All indexers are unavailable due to failures" | `prowlarr_indexers_unavailable`                             | "No indexers available"; link to Prowlarr health, not a generic search failure |
| `PartialIndexerFailure { blocked }`                          | Search returns 200, but `/api/v1/indexerstatus` lists blocked requested indexers (failed or timed-out during the request) and/or `/api/v1/health` has warnings; results from healthy indexers are kept                        | `prowlarr_partial_failure` (result state, not a hard error) | Per-indexer failure banner (T4.3); results remain usable                       |
| `NoHealthyResults` / all-failing                             | Search returns 200 `[]` while every torrent indexer is in `indexerstatus` (`disabledTill` in the future); indistinguishable from a genuinely empty result without `indexerstatus`                                             | `prowlarr_indexers_unavailable`                             | Treat as unavailable rather than "no results found"                            |
| `IndexerBackoff { retry_after_secs }`                        | Proxy download HTTP 429 `application/rss+xml` `<error code="429" description="Indexer is disabled till ... due to recent failures." />` with `Retry-After`                                                                    | `prowlarr_indexer_backoff`                                  | "Indexer is cooling down"; show retry delay, offer another result              |
| `DownloadRejected { reason }`                                | Proxy download 404 JSON unknown indexer, 500 JSON "Failed to normalize provided link", 500 XML "Download failed" (observed during probing), oversized/HTML/non-torrent body, infohash mismatch                                | `prowlarr_download_failed`                                  | "Couldn't fetch torrent"; show Prowlarr health hint, never the raw stack trace |
| `InvalidRequest { errors }`                                  | HTTP 400 `application/json; charset=utf-8` RFC 7807 validation body (e.g. `categories=abc`); 400 with `errors` map                                                                                                            | `prowlarr_invalid_request`                                  | Programming/contract bug; surfaced generically                                 |
| `NotFound`                                                   | HTTP 404 with empty body (unknown route, `/api/v1/search/{id}`)                                                                                                                                                               | `prowlarr_not_found` / protocol error                       | Contract mismatch; treated like invalid response                               |
| `UnexpectedStatus { status }` / `InvalidResponse { detail }` | Any other non-200, non-JSON body when JSON is expected, malformed JSON, missing required field, invalid torrent payload                                                                                                       | `prowlarr_invalid_response`                                 | "Prowlarr returned an unexpected response"; suggest checking version           |

Rules:

- **Never log or return raw Prowlarr `description` strings.** They are .NET stack
  traces and can embed upstream URLs containing indexer API keys. The captured
  `errors/indexer-test-failure-400.json` shows Prowlarr echoing
  `...?t=caps&apikey=...` in its error message. Details stored for diagnostics
  are status, content type, byte count, request path (with `apikey`/`link`
  redacted) and the Prowlarr `message` field only after truncation.
- Redact `apikey` and `link` from every URL before logging (the proxy URL Prowlarr
  returns contains the key in its query string; Swarm strips it and uses the
  header).
- `SearchOutcome { releases, degraded: Vec<IndexerStatus>, all_blocked: bool }`:
  T4.1 fetches `/api/v1/indexerstatus` alongside search (or reuses a short-TTL
  cached copy) so the UI can distinguish empty, partial and all-unavailable
  states. A search that yields 200 `[]` while all torrent indexers are blocked is
  never presented as "no results".
- HTTP errors with an HTML/XML body (proxy 429/500) are classified by status and
  content type before any JSON parsing.
- Version skew: compare `system/status.version` against the captured
  `3.2.1.5871`. Unknown JSON fields are ignored; missing optional fields fall
  back to `None`/0; missing required fields are `InvalidResponse`. The API prefix
  is fixed to `/api/v1` in v1; T4.4 shows the detected version on the settings
  page.

### Timeouts, retries, cancellation

- Starting defaults (T4.1 may tune with measurements): connect timeout 5 s;
  total request timeout 15 s for status/indexers/health/indexerstatus, 60 s for
  search (Prowlarr waits for the slowest indexer's own timeout, minimum 10 s),
  and 60 s for torrent download.
- Retries with exponential backoff and jitter: at most 2 retries for idempotent
  GETs on `Unreachable`, connect timeout and HTTP 5xx; never retry 400, 401, 403
  or 404; on 429 honor `Retry-After` and surface `IndexerBackoff` instead of
  hammering Prowlarr.
- Every call takes a cancellation token/abort handle; the UI's in-flight cancel
  (T4.3) aborts the HTTP request. Torrent downloads stream into a size-capped
  buffer rather than trusting `Content-Length`.

### Contract tests planned for T4.2

Fixture-driven `wiremock` tests in `swarm-search` (no live Prowlarr needed),
plus an optional live test behind a non-default Cargo feature (not an ignored
test):

| Area                 | Fixture(s)                                                                                                                        | Expected                                                                                                                                                    |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Status               | `system-status.json`                                                                                                              | 200 parsed; version `3.2.1.5871`, `isDocker` false ignored; request carried `X-Api-Key`, no key in logs/errors                                              |
| Indexers             | `indexers.json`, `indexer-1.json`                                                                                                 | 3 Torznab indexers parsed, capabilities/categories incl. `102040`, masked `"********"` key never surfaced                                                   |
| Search happy path    | `search.json`, `search-category.json`, `search-page.json`, `search-empty.json`                                                    | Query string includes `query`, `type=search`, `indexerIds=-2`, `categories`, `limit`, `offset`; 4/2/2/0 results; Unicode title preserved; `infoHash` parsed |
| Health               | `health-ok.json`, `health-warning-slow.json`, `health-warning.json`, `health-all-blocked.json`                                    | Empty healthy list; warnings parsed; all-blocked error recognized as `AllIndexersUnavailable`                                                               |
| Indexer status       | `indexer-status-*.json`                                                                                                           | Blocked ids and RFC 3339 `disabledTill` parsed; timestamps in the future mark degraded indexers                                                             |
| Auth and errors      | `capture.json` 401/404 metadata, `errors/search-validation-400.json`                                                              | 401 empty body -> `Unauthorized`; RFC 7807 400 -> `InvalidRequest` with `errors.categories`; 404 empty -> `NotFound`                                        |
| All unavailable      | `errors/search-no-indexers-400.json`, `errors/search-all-blocked-400.json`, `search-all-failing.json` + `indexer-status-all.json` | 400 message AND 200 `[]` with all blocked -> `AllIndexersUnavailable` / `NoHealthyResults`, never empty-results UX                                          |
| Partial failure      | `search-partial-timeout.json`, `search-partial-failure.json` (+ `indexer-status-*.json`)                                          | 200 results returned; degraded indexers reported; timeout/HTTP 500 of one indexer does not fail the search                                                  |
| Torrent download     | `download.torrent`, `capture.json` download metadata                                                                              | 299 bytes, infohash `e518da0d...`, `application/x-bittorrent`, `apikey` stripped and header sent; upstream bytes identical                                  |
| Download errors      | `errors/download-indexer-backoff-429.xml`, `errors/download-unknown-indexer-404.json`, `errors/download-invalid-link-500.json`    | 429 XML + `Retry-After` -> `IndexerBackoff`; JSON 404/500 -> `DownloadRejected`; no stack trace/API key exposed                                             |
| Indexer test failure | `errors/indexer-test-failure-400.json`                                                                                            | Never called in v1; if parsed, confirms URL API key never reaches errors/logs                                                                               |
| Malicious results    | synthetic additions on top of fixtures                                                                                            | T4.2 SSRF suite: off-origin `downloadUrl`/`magnetUrl`, `magnet:` acceptance, redirect to private range, oversized/HTML body, bogus infohash rejected        |
| Transport failure    | wiremock fault / closed port, delayed response with short timeout                                                                 | `Unreachable`, `Timeout`; retry counts and jitter bounded; cancellation aborts request                                                                      |
| Live (optional)      | feature `live-prowlarr` + env vars for URL/key + `torznab_stub.py`                                                                | Same assertions against a real Prowlarr instance; can be run in Docker when available                                                                       |

### Fixture provenance and scrubbing

`fixtures/prowlarr/` holds 32 recorded requests (24 JSON response bodies, one
binary `.torrent`, one XML error body, 6 metadata-only entries for empty-body
responses) plus `capture.json` with request/response metadata.
The capture was produced by `spikes/prowlarr/capture.py` against a fresh
Prowlarr data directory; two clean runs gave identical statuses, bodies and
torrent infohash. Scrubbing rules and the full fixture table are in
`spikes/prowlarr/README.md`; the raw Prowlarr key, stub key, proxy `link`
values and host-specific paths do not appear in any committed fixture
(`capture.py` asserts the key check).

## Consequences

- **Positive:** small, auditable client surface; no generated-code churn from
  Prowlarr's 658 indexer definitions; fixtures from a real Prowlarr instance
  capture the awkward parts (swallowed indexer failures, 200-empty vs 400,
  XML 429, stack-trace `description`, proxy link rewriting) before any product
  code depends on them; header-based auth removes the API key from URLs Swarm
  sends.
- **Negative / costs:** hand-maintained types and error mapping; T4.2 tests
  must be updated when Prowlarr changes its wire format; `health` and
  `indexerstatus` have a short cache/backoff window, so "partial failure" is
  inferred rather than reported per-release; Prowlarr's error bodies are not
  localized or stable and must not be shown verbatim.
- **Not verified yet:** Docker container run and compose file; repeated
  `categories` query keys (same ASP.NET Core `List<int>` binder as verified
  repeated `indexerIds`, but not captured); upstream-500 proxy download body
  (seen during probing as `500 application/rss+xml <error code="500"
description="Download failed" />`, not in the committed fixture set);
  Prowlarr versions other than `3.2.1.5871`; HTTPS/self-signed Prowlarr setups.
- **Follow-ups:** T4.1 implements `swarm-search` + error enum; T4.2 wiremock
  contract, SSRF/malicious-result and optional Docker live tests; T4.3 uses
  `SearchOutcome` for per-indexer failure banners and empty/error states; T4.4
  connection test surfaces detected Prowlarr version; docs runbook for updating
  fixtures; human verification of `compose.yaml` on a Docker host.

## Evidence and sources

- Captured fixtures and manifest: `fixtures/prowlarr/capture.json` (32 requests,
  2026-12-27T20:40Z) plus bodies under `fixtures/prowlarr/`.
- Capture tooling and run instructions: `spikes/prowlarr/{README.md,capture.py,
torznab_stub.py,compose.yaml}`.
- Prowlarr `3.2.1.5871` Windows core build:
  `https://github.com/Prowlarr/Prowlarr/releases` (asset SHA-256 recorded above).
- Prowlarr source consulted on `develop` (2026-12-28):
  `src/Prowlarr.Api.V1/Search/SearchController.cs`,
  `src/Prowlarr.Api.V1/Search/SearchResource.cs`,
  `src/NzbDrone.Core/IndexerSearch/ReleaseSearchService.cs`,
  `src/Prowlarr.Api.V1/Indexers/NewznabController.cs`,
  `src/NzbDrone.Core/Download/DownloadMappingService.cs`,
  `src/NzbDrone.Core/Indexers/Definitions/Torznab/TorznabRssParser.cs`,
  `src/NzbDrone.Core/Indexers/Definitions/Newznab/NewznabCapabilitiesProvider.cs`,
  `src/NzbDrone.Core/Indexers/IndexerCapabilitiesCategories.cs`,
  `src/Prowlarr.Api.V1/Health/HealthController.cs`,
  `src/Prowlarr.Api.V1/Indexers/IndexerStatusController.cs`,
  `src/NzbDrone.Core/HealthCheck/Checks/{IndexerStatusCheck.cs,IndexerCheck.cs}`.
- Torznab feed example used to shape the stub:
  `src/NzbDrone.Core.Test/Files/Indexers/Torznab/torznab_tpb.xml`.
- Docker image tag metadata:
  `https://hub.docker.com/v2/repositories/linuxserver/prowlarr/tags?name=3.2.1`
  (`3.2.1.5871-ls174`, updated 2026-12-22; multi-arch digest
  `sha256:e89b1e7cabe90c1764742170febaaf01bb8feb2e59c1bbcdb76a3db20fd33c3f`).
- Live observations recorded in `capture.json`: slow-indexer search 13.965 s;
  proxy download 1.925 s; header-auth download 200 (299 bytes); 429 with
  `Retry-After: 55`; `health-all-blocked` error message; indexer-test 400 with
  scrubbed upstream URL.
