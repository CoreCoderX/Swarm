# Search provider fixtures

Hermetic contract fixtures for `swarm-search` (ADR-0014). Tests serve them
from loopback stub servers only; no test contacts a real provider.

| File                       | Provenance and content                                                                                                                                                                                                                                                                                             |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `torrents_csv_search.json` | Schema-preserving synthetic fixture modeled on the 2026-12-29 probe of `https://torrents-csv.com/service/search?q=ubuntu&size=3` (`torrents` array fields, `next` cursor). Every name, info hash, size, count and identifier is synthetic legal test data, and the `next` cursor mirrors the observed pagination. |
| `internet_archive_search.json` | Scrubbed capture of the 2026-12-29 `https://archive.org/advancedsearch.php` query for `public domain` (`fl[]=identifier,title,downloads,mediatype,item_size`, `sort[]=downloads desc`, `rows=2`, `page=1`, `output=json`). It contains only public collection metadata (two identifiers, titles, download counts and item sizes), no media content. |
| `torznab_search.xml`       | Synthetic RSS 2.0 plus Torznab namespace fixture used for generic Torznab parsing tests. Base URL `http://127.0.0.1:47900` is replaced with the loopback stub origin at test time; item one advertises the infohash of the synthetic legal `.torrent` in `fixtures/prowlarr/download.torrent` (`e518da0db3c42d45b23fcac724077c37b2b1278b`). |

Related Prowlarr v1 fixtures live in `fixtures/prowlarr/` (ADR-0005).
