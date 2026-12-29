# ADR-0015: Port minimal BEP 19 web-seed downloads into the vendored librqbit

- **Status:** Accepted (implementation in T4.3)
- **Date:** 2026-12-29
- **Deciders:** Engineering agent (engine gap analysis and port plan);
  project owner (revised Phase 4 scope requiring Internet Archive downloads)
- **Related tasks:** T4.3 (web seeds); T4.2 (Internet Archive provider)
- **Related ADRs:** ADR-0002 (librqbit 9.1.0 engine and gap matrix), ADR-0013
  (existing vendored patches and rebase plan), ADR-0014 (Phase 4 providers)

## Context

ADR-0014 adds Internet Archive as a built-in provider. Its torrents are served
through BEP 19 "GetRight style" web seeds: the `.torrent` carries a `url-list`
key with HTTP(S) URLs that expose the torrent's files as ordinary files, and
the client fetches byte ranges over HTTP and verifies them against the normal
piece hashes. The verified sample
`vietnam-travel-guide-hanoi-ha-long-bay-ho-chi-minh-1_202101_archive.torrent`
has `url-list` entries `https://archive.org/download/` and plain
`http://ia600102.us.archive.org/...` / `http://ia800102.us.archive.org/...`.

The pinned engine `librqbit` 9.1.0 (vendored with the Phase 3 patches from
ADR-0013) has no web-seed support:

- `librqbit-core` 9.1.0 `TorrentMetaV1` has no `url-list` field, and `Magnet`
  ignores `ws=`.
- `librqbit` 9.1.0 has no web-seed worker and no way to feed HTTP ranges into
  the piece tracker, disk writer and hash-check path.

Upstream rqbit issue #500 requests web seeds; PR #739 (`feat(webseed)`, head
`272a3bfa0e3ca47287d7e62d431948fc4086f6f9`, base
`f23bacdddcc5318caa813418b8eb1b1d7307faaa`, 16 commits, 30 files, +4615/-27)
is open and unmerged. It targets a newer upstream tree than 9.1.0 and does not
apply cleanly to the vendored copy. Without web seeds, Internet Archive
search results could be listed but not downloaded, which would be a silent
functional gap and would make any "IA downloads work" claim false.

Security constraints from ADR-0014 and `AGENTS.md` section 5 apply to web
seeds because `url-list` and `ws=` are torrent-controlled untrusted input: a
hostile torrent could otherwise use them as an SSRF primitive against local or
private services or redirect downloads to internal addresses. At the same
time, web-seed HTTP requests must obey the user's proxy and interface settings
and fail closed when those settings cannot be honored.

## Options considered

### Option A - replace librqbit with another engine that supports web seeds

Requires a new engine spike, adapter rewrite, and likely C++/C bindings.
Rejected by ADR-0002 (librqbit stays) and by scope.

### Option B - wait for upstream PR #739 to merge and upgrade librqbit

Blocks Phase 4 indefinitely: the PR has been open, targets a newer tree and
there is no release schedule. Rejected.

### Option C - implement web seeds in `swarm-engine` or a separate HTTP downloader

The engine adapter would have to reserve pieces through librqbit internals,
write into its storage, coordinate with peers/streaming/rate limits and feed
hash verification; none of those internals are public. Duplicating the engine
is error-prone and bypasses its invariants. Rejected.

### Option D - port the minimal BEP 19 subset from PR #739 into vendored librqbit (chosen)

Vendor the published `librqbit-core` 9.1.0 source next to the existing
vendored crates, apply a reviewed minimal port of PR #739's `librqbit-core`
and `librqbit` web-seed machinery, and keep Swarm's Phase 3 patches intact.
The adapters expose no new HTTP API or manual web-seed management surface.
This is ladder step 3 in `TASK.md` section 3.4 and mirrors ADR-0013.

## Decision

Adopt Option D. Keep the pinned version at 9.1.0 and add a small, documented
vendor delta.

### 1. Vendored crates

- Add `vendor/librqbit-core` from the published `librqbit-core` 9.1.0 crate
  and wire `librqbit-core = { path = "vendor/librqbit-core" }` into
  `[patch.crates-io]` in the workspace `Cargo.toml`.
- Keep `vendor/librqbit` at 9.1.0 with the ADR-0013 patches; apply the web-seed
  additions on top. Package versions remain `9.1.0`; `Cargo.lock` changes
  source/checksum entries only.
- `vendor/librqbit-core` and `vendor/librqbit` each carry a short
  `README.md` describing the Swarm delta and the upstream PR reference.
- Rebase plan: when upstream ships equivalent web-seed support, drop these
  hunks, adapt `swarm-engine` to the upstream API, and remove the
  `librqbit-core` vendor directory and patch entry. Until then, reapply the
  hunks noted below on the next librqbit upgrade.

### 2. `librqbit-core` delta (from PR #739)

- New `web_seed` module with `MAX_WEB_SEEDS = 64`,
  `MAX_WEB_SEED_URL_LEN = 4096`, `is_web_seed_url` (absolute `http`/`https`
  with a host, bounded length; no other schemes), `push_web_seed`
  (dedupe/bound), `web_seed_file_url` (BEP 19 path mapping: single-file base
  URL is the file itself unless it ends with `/`; multi-file appends
  `name/<path components>`, percent-encoding every non-unreserved byte), and
  `deserialize_url_list` (string or list, skips non-strings/non-UTF-8/unsafe
  URLs, bounds and dedupes, never fails torrent parsing for a malformed
  `url-list`).
- `TorrentMetaV1::url_list` (`url-list`, serde default/skip-empty) plus
  `name.utf-8` / `path.utf-8` fields used for BEP 19 filename mapping;
  `CloneToOwned` copies them so borrowed/owned metadata stays consistent.
- `Magnet::web_seeds` parsed from repeated `ws=` parameters and serialized
  back; a magnet `ws` is bounded and validated with the same rules.

### 3. `librqbit` delta (minimal subset of PR #739)

- `webseed/mod.rs`: `WebSeeds` holds the validated seed URLs for a torrent and
  per-seed state/stats (`Idle`, `Downloading`, `BackingOff`, `Disabled`),
  plus a wakeup `Notify` and per-seed removal token. Only the API needed by
  the worker and session wiring is kept; `add`/`remove` API methods, HTTP API
  handlers and session persistence of mutable web-seed state are omitted.
  Web seeds are derived from the torrent metadata (`url-list`) or resolved
  magnet (`ws=`) each time the torrent is added or restored from persisted
  `.torrent` bytes; IA `.torrent` downloads already persist their bytes.
- `webseed/worker.rs`: one manager per live torrent starts at most 4 active
  seed workers. Each worker reserves a run of up to 8 pieces / 2 MiB through
  the piece tracker, fetches contiguous byte segments with HTTP `Range`
  requests, feeds chunks through the common write/hash path, marks 404/403/
  410/416 files unavailable, backs off on 5xx/429/timeouts honoring
  `Retry-After` (capped at 10 minutes), disables a seed after 2 hash-failed
  pieces or unusable responses (no range support, wrong lengths, bad
  `Content-Range`), handles padding-file zeros without network requests, and
  stops immediately when the torrent pauses, is deleted or the seed is
  removed.
- `torrent_state/live/web_seed.rs`: reserve/release/ownership helpers for web
  seeds using a reserved address range in `100::/64` so handles cannot collide
  with real peers; extends a reserved piece into consecutive queued pieces in
  the same file.
- `chunk_tracker::is_piece_queued` and `piece_tracker::reserve_queued`
  additions; `TorrentStateLive::new` spawns the web-seed manager; peer chunk
  processing is refactored into `TorrentStateLive::process_received_chunk`
  returning `PieceHashFailed` so the worker can distinguish a bad web seed
  from local errors.
- `ManagedTorrentShared` carries the torrent's `WebSeeds`; `Session` builds it
  from `InternalAddResult.web_seeds` (metadata `url-list`, magnet `ws`) and
  keeps a dedicated web-seed HTTP client. No changes to `swarm-engine`'s
  public torrent API are required; the existing add/pause/remove flows control
  web-seed workers through the live-state lifecycle.

### 4. HTTP policy for web seeds

The worker does not use a bare `reqwest::Client`. `swarm-engine` builds a
dedicated client for web seeds and passes it through `SessionOptions`:

- **Proxy/interface:** one explicit `socks5://`/`socks5h://` proxy from
  `NetworkSettings` when configured (credentials rejected as in ADR-0013),
  otherwise no proxy; `.no_proxy()` disables implicit system/environment
  proxies in every case. Unix interface binding uses `.interface(name)`;
  Windows uses `.local_address(primary_ip)` from the vendored `BindDevice`.
  A configured interface that cannot be resolved fails the client build
  (startup or add) rather than connecting directly.
- **SSRF filtering:** direct connections use a custom `reqwest` DNS resolver
  that rejects non-public addresses (loopback, private, link-local, CGNAT,
  unspecified, multicast, broadcast, IPv4-mapped, documentation ranges).
  Literal-IP URLs are rejected by the same predicate before the request.
  Redirects are capped at 5 hops; each hop is revalidated for scheme
  (`http`/`https`), absence of userinfo and public literal IP, and hostname
  resolution goes through the filtering resolver. Web-seed redirects may move
  to another public host (CDNs and Archive.org's `archive.org` ->
  `ia*.us.archive.org` flow), unlike Prowlarr result downloads which are
  same-origin only.
- **Plain HTTP:** `http://` web seeds are allowed because BEP 19 and the
  Archive.org `url-list` include them, and piece SHA-1 verification protects
  integrity. No cookies, referrer or credentials are sent. With a proxy, the
  request goes through the proxy; without one, HTTP web-seed URLs are visible
  to the network like plain HTTP trackers. This is recorded in the threat
  model and docs instead of silently upgrading or dropping HTTP seeds.
- **Limits:** the worker requests bounded ranges (max 2 MiB per run), reads
  only the requested length even if a server returns a larger body, caps
  `Content-Length`/`Content-Range` against the torrent file length, verifies
  `206 Partial Content` ranges (or a whole-file `200` from offset 0), and
  applies per-send/per-read timeouts (30 s default) and per-seed backoff.
- **Test seam:** unit tests in `swarm-engine` that exercise a loopback HTTP
  web seed use a `#[cfg(test)]`-only engine flag and matching session option
  that relaxes the private-address filter for that test client only.
  Production builds never set the flag; the SSRF predicate itself has
  positive/negative unit tests for literal and resolved addresses, and an
  adapter test asserts that a private `url-list` seed is not contacted.

## Consequences

- **Positive:** Internet Archive `.torrent` downloads can complete from web
  seeds alongside peers; BEP 19 `url-list` and magnet `ws=` parse safely and
  are bounded; proxy/interface settings and SSRF protections cover the new
  network path; pause/delete cancellation follows the existing live-state
  cancellation token.
- **Negative / costs:** one more vendored crate and roughly 1,500 lines of
  ported engine code to maintain and rebase (technical cost, no accepted
  privacy/security/data-loss risk); web-seed tests inside vendored crates are
  not run by workspace CI, so `swarm-engine` tests are the regression net;
  magnet `ws=` values are not persisted across restarts in v1 (IA downloads
  use `.torrent` bytes, which are persisted); the client supports only BEP 19
  HTTP(S) seeds, not BEP 17 `httpseeds`.
- **Risk posture:** no privacy, security or data-loss risk is accepted. The
  plain-HTTP allowance is an explicit protocol limitation mitigated by piece
  hashes, SSRF filtering, proxy support and no credential headers; it is
  documented in the threat model. Manual archive.org verification is recorded
  in `docs/reviews/phase-4/`; live third-party behavior can change and is not
  a CI dependency.

## Evidence and sources

- Upstream PR #739: `https://github.com/ikatson/rqbit/pull/739` (head
  `272a3bfa0e3ca47287d7e62d431948fc4086f6f9`, base
  `f23bacdddcc5318caa813418b8eb1b1d7307faaa`); issue #500.
- Upstream files ported: `crates/librqbit_core/src/{web_seed.rs,magnet.rs,torrent_metainfo.rs,lib.rs}`,
  `crates/librqbit/src/{webseed/mod.rs,webseed/worker.rs,torrent_state/live/web_seed.rs,chunk_tracker.rs,piece_tracker.rs,session.rs,torrent_state/mod.rs,torrent_state/live/mod.rs}`.
- Local vendored baseline: `vendor/librqbit`, `vendor/librqbit-core` (9.1.0),
  `docs/adr/0013-phase3-engine-gap-closures.md`.
- Sample torrent: `vietnam-travel-guide-hanoi-ha-long-bay-ho-chi-minh-1_202101_archive.torrent`
  (4,702 bytes, `application/x-bittorrent`) with `url-list` entries noted in
  ADR-0014.
- Engine HTTP policy sites: `crates/swarm-engine/src/{config.rs,engine.rs}`,
  `vendor/librqbit/src/session.rs`.
