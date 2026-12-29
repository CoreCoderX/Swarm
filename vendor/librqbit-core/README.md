# librqbit-core (vendored 9.1.0)

Published `librqbit-core` 9.1.0 with Swarm's small, documented BEP 19 web-seed
delta ported from the unmerged upstream rqbit PR #739
(`feat(webseed)`, head `272a3bfa0e3ca47287d7e62d431948fc4086f6f9`):

- `src/web_seed.rs`: bounded/validated web-seed URL helpers (http/https only,
  with a host and no userinfo), `url-list`
  deserializer and BEP 19 file URL mapping.
- `src/torrent_metainfo.rs`: `url-list`, `name.utf-8` and `path.utf-8` fields,
  including clone-to-owned support.
- `src/magnet.rs`: `ws=` parsing, bounds and serialization.

See `docs/adr/0015-web-seed-downloads.md` for the policy and rebase plan. Drop
this vendored crate and its `[patch.crates-io]` entry once upstream ships
equivalent web-seed support.
