# T0.5 Prowlarr contract spike

Recorded, scrubbed responses from a real Prowlarr `3.2.1.5871` instance for the
endpoints Swarm uses, plus the local Torznab stub that produced legal synthetic
releases. The decision and the contract are in
[`docs/adr/0005-prowlarr-contract.md`](../../docs/adr/0005-prowlarr-contract.md);
committed fixtures live in [`fixtures/prowlarr/`](../../fixtures/prowlarr/).

## Files

- `torznab_stub.py` - loopback Torznab stub with four synthetic releases and
  three personalities on one port: `/api` (healthy), `/fail/api` (search returns
  HTTP 500) and `/slow/api` (search sleeps `--slow-delay`). It also serves
  valid `.torrent` files whose infohash matches the `infohash` attribute.
  `GET /control?break=slow,fail,ok,torrents` toggles injected failures without
  restarting the stub.
- `capture.py` - drives a fresh Prowlarr instance through healthy, slow-timeout,
  failing-indexer, all-broken and proxy-download scenarios, scrubs secrets and
  writes `fixtures/prowlarr/` plus `capture.json`.
- `compose.yaml` - **unverified** Docker equivalent pinned to
  `lscr.io/linuxserver/prowlarr:3.2.1.5871-ls174`. The capture host had no
  Docker/Podman, no WSL distro and no admin rights, so T0.5 ran the official
  Prowlarr Windows core build natively instead (see below).

## How the committed fixtures were captured

Host: Windows 11, loopback only (`127.0.0.1`).

1. Official GitHub release asset
   `Prowlarr.master.3.2.1.5871.windows-core-x64.zip` (119,633,232 bytes,
   SHA-256 `4C95884A8786309EBF8205B3519810E29BC3A8D394F2E0F748F5E87D932C71D9`,
   self-contained .NET 10.0.16), started with
   `Prowlarr.Console.exe -data=<fresh-dir> -nobrowser`.
2. `config.xml`: `BindAddress 127.0.0.1`, `Port 9696`,
   `LaunchBrowser False`, `AuthenticationMethod None`, throwaway
   `ApiKey` (not committed).
3. `python spikes/prowlarr/torznab_stub.py --port 47900 --slow-delay 12`.
4. Fresh Prowlarr data directory, then:

   ```powershell
   python spikes/prowlarr/capture.py `
     --prowlarr http://127.0.0.1:9696 --prowlarr-key <test-key> `
     --stub http://127.0.0.1:47900 --stub-key local-torznab-key `
     --out fixtures/prowlarr
   ```

   `capture.py` refuses to run unless `GET /api/v1/indexer` is `[]`; it adds
   the three Torznab indexers (ids 1-3) and records 32 requests. The indexer
   test-failure capture runs last because Prowlarr records that failed test
   against provider 1 and blocks it for a minute. The test failure is
   deterministic only in the sense of error category: the message embeds the
   upstream stub URL with the scrubbed key.

The run is reproducible: two clean runs produced the same statuses, bodies and
torrent infohash (`e518da0db3c42d45b23fcac724077c37b2b1278b`, 299 bytes). Only
age fields, timestamps, trace ids and stack-frame method numbers differ.

## Docker equivalent (not run on the spike host)

A host with Docker can run the pinned image and use the same capture script:

```bash
docker compose -f spikes/prowlarr/compose.yaml up -d
docker compose -f spikes/prowlarr/compose.yaml ps
# First boot generates /config/config.xml with a random <ApiKey>:
docker compose -f spikes/prowlarr/compose.yaml exec prowlarr \
  sed -n 's:.*<ApiKey>\(.*\)</ApiKey>.*:\1:p' /config/config.xml
docker compose -f spikes/prowlarr/compose.yaml down
docker compose -f spikes/prowlarr/compose.yaml rm -f
```

Then run the stub and `capture.py` with that API key and remove
`spikes/prowlarr/data` afterwards. This path is documented but unverified; the
fixtures came from the native Windows build and honestly keep
`"osName": "Windows"`, `"isDocker": false` in `system-status.json`.

## Fixtures

All files under `fixtures/prowlarr/`; `capture.json` lists every recorded
request (method, URL, status, content type, `X-Application-Version`, elapsed
time, body length/SHA-256, body file, notes).

| File                                              | Purpose                                                                                         |
| ------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `system-status.json`                              | `/api/v1/system/status` 200; version, runtime, host fields                                      |
| `indexers.json`, `indexer-1.json`                 | `/api/v1/indexer` and `/api/v1/indexer/1`; Torznab capabilities and fields (API key masked)     |
| `search.json`                                     | `/api/v1/search?query=swarm&indexerIds=-2...` 200; four releases incl. Unicode title            |
| `search-category.json`                            | `categories=2000` 200; two movie releases                                                       |
| `search-empty.json`                               | non-matching query 200 `[]`                                                                     |
| `search-page.json`                                | `limit=2&offset=2` 200; two releases                                                            |
| `health-ok.json`                                  | `/api/v1/health` 200 `[]`                                                                       |
| `health-warning-slow.json`, `health-warning.json` | warnings naming unavailable indexers                                                            |
| `health-all-blocked.json`                         | error "All indexers are unavailable due to failures"                                            |
| indexer-status-*.json                             | /api/v1/indexerstatus 200; blocked providers with disabledTill (ok, slow, two, all)             |
| `search-partial-timeout.json`                     | slow indexer times out server-side (>10 s); 200 with only the healthy indexer's results         |
| `search-partial-failure.json`                     | failing indexer HTTP 500 swallowed; 200 with only the healthy indexer's results                 |
| `search-all-failing.json`                         | only non-blocked indexer fails during search; 200 `[]` (indistinguishable from empty by itself) |
| `download.torrent`                                | `.torrent` via proxy URL; 200 `application/x-bittorrent`, infohash matches search result        |
| `errors/search-validation-400.json`               | RFC 7807 validation errors for `categories=abc`                                                 |
| `errors/search-no-indexers-400.json`              | 400 "Search failed due to all selected indexers being unavailable" (`indexerIds=-1`)            |
| `errors/search-all-blocked-400.json`              | same 400 envelope when every torrent indexer is in backoff                                      |
| `errors/download-unknown-indexer-404.json`        | proxy download on indexer 99; 404 JSON                                                          |
| `errors/download-invalid-link-500.json`           | tampered `link`; 500 JSON "Failed to normalize provided link"                                   |
| `errors/download-indexer-backoff-429.xml`         | proxy download for a blocked indexer; 429 XML + `Retry-After`                                   |
| `errors/indexer-test-failure-400.json`            | `POST /api/v1/indexer/test` failure; upstream URL in message with API key scrubbed              |

Metadata-only entries in `capture.json` cover empty-body cases: unknown-route
404, 401 without/with wrong key, download without key, download with header auth,
and blocked-selection 400.

### Scrubbing

- Prowlarr API key and stub indexer key -> `SCRUBBED_API_KEY` (also inside the
  indexer-test error message, where Prowlarr embeds the upstream URL).
- Proxy `link` query values -> `SCRUBBED_LINK` (Prowlarr encrypts the upstream
  URL there; the query's `apikey` is scrubbed as well).
- `system-status.json` `startupPath` and `appData` -> `SCRUBBED_HOST_PATH`.
- `indexer(s).json` already masks `fields[].apiKey` as `"********"` server-side.
- `download.torrent` is synthetic, generated by the stub (payload is a sentence
  of plain text).

`capture.py` fails if either key still appears anywhere under the output
directory.

## Behaviour worth remembering

- Prowlarr swallows per-indexer failures: a 200 result can silently omit one or
  more indexers. Cross-check `/api/v1/indexerstatus` (currently blocked ids)
  and `/api/v1/health`. If the only queried non-blocked indexer fails during the
  request, the result is 200 `[]`; once every selected indexer is blocked,
  search returns HTTP 400 with `message: "Search failed due to all selected
indexers being unavailable"` and a .NET stack trace in `description`.
- `indexerIds=-1` means Usenet indexers and `-2` means torrent indexers; the
  message above is also what you get when selecting `-1` on a torrent-only
  instance. Swarm sends `indexerIds=-2` (or omits the parameter).
- Healthy Torznab searches took about 2 s per indexer in this setup; a slow
  indexer holds the whole search until its Prowlarr query timeout (10 s minimum
  in the UI validation; captured timeout took 13.97 s end-to-end).
- Proxy download accepts `X-Api-Key` instead of the `apikey` query parameter
  (verified 200 with identical bytes), fails fast with 401/empty body, returns
  429 XML plus `Retry-After` for a blocked indexer, and 404/500 JSON for an
  unknown indexer or invalid link.
- Health results are cached and refreshed on provider status events; poll for a
  moment after failures before asserting on them.

## Updating the fixtures (runbook seed for T4.2)

1. Start a fresh disposable Prowlarr (Docker compose above, or a native build
   with a clean data directory) on loopback.
2. Start `torznab_stub.py` with `--slow-delay 12`.
3. Run `capture.py` with the throwaway API key and stub key.
4. Review `git diff fixtures/prowlarr` and `capture.json`; confirm the scrub
   check passes and no real keys, user names or host paths remain.
5. Run the contract tests (T4.2) and update `docs/runbooks/` once those exist.
