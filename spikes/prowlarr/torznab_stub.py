#!/usr/bin/env python3
"""Legal local Torznab stub for the T0.5 Prowlarr contract spike.

Serves synthetic torrent releases (text payloads, no copyrighted content) and
three indexer personalities on one loopback port:

- ``/api``        a healthy Torznab indexer
- ``/fail/api``   caps work, search returns HTTP 500 (partial-failure probe)
- ``/slow/api``   caps work, search sleeps ``--slow-delay`` seconds (timeout probe)

The generated ``.torrent`` files are valid bencoded single-file torrents whose
info-hash matches the ``infohash`` attribute advertised in search results.

Usage: python torznab_stub.py [--port 47900] [--out <dir>] [--slow-delay 8]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import time
import urllib.parse
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from xml.sax.saxutils import escape

API_KEY = "local-torznab-key"
BASE_PORT_DEFAULT = 47900
CREATED = 1798286400  # 2026-12-26T12:00:00Z, fixed so torrents are reproducible


def bencode(value: object) -> bytes:
    if isinstance(value, int):
        return b"i" + str(value).encode("ascii") + b"e"
    if isinstance(value, bytes):
        return str(len(value)).encode("ascii") + b":" + value
    if isinstance(value, str):
        return bencode(value.encode("utf-8"))
    if isinstance(value, list):
        return b"l" + b"".join(bencode(item) for item in value) + b"e"
    if isinstance(value, dict):
        parts = []
        for key in sorted(value):
            parts.append(bencode(key))
            parts.append(bencode(value[key]))
        return b"d" + b"".join(parts) + b"e"
    raise TypeError(f"unsupported bencode type: {type(value)!r}")


@dataclass(frozen=True)
class TorrentFile:
    slug: str
    name: str
    payload: bytes
    data: bytes
    infohash: str


def make_torrent(slug: str, name: str, payload: bytes, port: int) -> TorrentFile:
    pieces = hashlib.sha1(payload).digest()
    info = {
        b"length": len(payload),
        b"name": name,
        b"piece length": 16384,
        b"pieces": pieces,
    }
    infohash = hashlib.sha1(bencode(info)).hexdigest()
    data = bencode(
        {
            b"announce": f"http://127.0.0.1:{port}/announce".encode(),
            b"comment": b"Synthetic legal test torrent for the Swarm T0.5 Prowlarr spike",
            b"created by": b"Swarm T0.5 Torznab stub",
            b"creation date": CREATED,
            b"info": info,
        }
    )
    return TorrentFile(slug=slug, name=name, payload=payload, data=data, infohash=infohash)


@dataclass(frozen=True)
class Item:
    ident: str
    title: str
    torrent: TorrentFile
    categories: tuple[int, ...]
    size: int | None
    seeders: int
    leechers: int
    grabs: int
    files: int
    pub_date: str
    extra_attrs: tuple[tuple[str, str], ...] = ()


def build_catalog(port: int) -> list[Item]:
    t1 = make_torrent(
        "swarm-legal-test-1",
        "Swarm Legal Test Clip 2026.txt",
        b"Swarm legal test payload, clip one.\n",
        port,
    )
    t2 = make_torrent(
        "swarm-legal-test-2",
        "Swarm Legal Test Movie 2026.txt",
        b"Swarm legal test payload, movie two.\n",
        port,
    )
    t3 = make_torrent(
        "swarm-legal-test-show-s01e01",
        "Swarm Legal Test Show S01E01.txt",
        b"Swarm legal test payload, show episode one.\n",
        port,
    )
    t4 = make_torrent(
        "swarm-legal-test-anime-s02e03",
        "Swarm Legal Test Anime S02E03.txt",
        b"Swarm legal test payload, anime episode three.\n",
        port,
    )
    return [
        Item(
            ident="swarm-legal-test-1",
            title="Swarm Legal Test Clip 2026 1080p WEB-DL x264",
            torrent=t1,
            categories=(2040,),
            size=734003200,
            seeders=42,
            leechers=5,
            grabs=120,
            files=1,
            pub_date="Sat, 26 Dec 2026 12:00:00 +0000",
            extra_attrs=(
                ("rageid", "12345"),
                ("imdb", "0123456"),
                ("tmdb", "7654321"),
                ("genre", "Documentary"),
                ("year", "2026"),
            ),
        ),
        Item(
            ident="swarm-legal-test-2",
            title="Swarm Legal Test Movie 2026 2160p UHD BluRay",
            torrent=t2,
            categories=(2045, 2000),
            size=1610612736,
            seeders=7,
            leechers=1,
            grabs=15,
            files=2,
            pub_date="Fri, 25 Dec 2026 08:30:00 +0000",
        ),
        Item(
            ident="swarm-legal-test-show",
            title="Swarm Legal Test Show S01E01 1080p WEB-DL",
            torrent=t3,
            categories=(5040,),
            size=805306368,
            seeders=18,
            leechers=3,
            grabs=44,
            files=1,
            pub_date="Thu, 24 Dec 2026 18:45:00 +0000",
            extra_attrs=(
                ("tvdbid", "424242"),
                ("rageid", "54321"),
                ("season", "1"),
                ("episode", "1"),
            ),
        ),
        Item(
            ident="swarm-legal-test-anime",
            title="Swarm Legal Test Anime S02E03 1080p \u65e5\u672c\u8a9e",
            torrent=t4,
            categories=(5070, 5000),
            size=402653184,
            seeders=3,
            leechers=0,
            grabs=2,
            files=1,
            pub_date="Wed, 23 Dec 2026 03:15:00 +0000",
            extra_attrs=(("tvdbid", "424243"), ("season", "2"), ("episode", "3")),
        ),
    ]


def caps_xml() -> str:
    return (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        "<caps>\n"
        '  <server title="Swarm Legal Torznab Stub" version="1.0"/>\n'
        '  <limits max="100" default="100"/>\n'
        "  <searching>\n"
        '    <search available="yes" supportedParams="q"/>\n'
        '    <tv-search available="yes" supportedParams="q,season,ep"/>\n'
        '    <movie-search available="yes" supportedParams="q,imdbid"/>\n'
        '    <music-search available="no"/>\n'
        '    <book-search available="no"/>\n'
        "  </searching>\n"
        "  <categories>\n"
        '    <category id="2000" name="Movies">\n'
        '      <subcat id="2040" name="Movies/HD"/>\n'
        '      <subcat id="2045" name="Movies/UHD"/>\n'
        "    </category>\n"
        '    <category id="5000" name="TV">\n'
        '      <subcat id="5040" name="TV/HD"/>\n'
        '      <subcat id="5070" name="TV/Anime"/>\n'
        "    </category>\n"
        '    <category id="8000" name="Other"/>\n'
        "  </categories>\n"
        "</caps>\n"
    )


def magnet_for(item: Item, port: int) -> str:
    dn = urllib.parse.quote_plus(item.title)
    return (
        f"magnet:?xt=urn:btih:{item.torrent.infohash}&dn={dn}"
        f"&tr={urllib.parse.quote('http://127.0.0.1:' + str(port) + '/announce', safe='')}"
    )


def rss_xml(items: list[Item], port: int) -> str:
    base = f"http://127.0.0.1:{port}"
    parts = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        '<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom"'
        ' xmlns:torznab="http://torznab.com/schemas/2015/feed">',
        "<channel>",
        "<title>Swarm Legal Torznab Stub</title>",
        "<description>Synthetic legal releases for contract tests</description>",
        f"<link>{base}/</link>",
        "<language>en-us</language>",
        "<category>search</category>",
    ]
    for item in items:
        link = f"{base}/torrents/{item.torrent.slug}.torrent"
        attrs: list[tuple[str, str]] = []
        for cat in item.categories:
            attrs.append(("category", str(cat)))
        attrs.extend(
            [
                ("seeders", str(item.seeders)),
                ("leechers", str(item.leechers)),
                ("peers", str(item.seeders + item.leechers)),
                ("grabs", str(item.grabs)),
                ("files", str(item.files)),
                ("infohash", item.torrent.infohash),
                ("magneturl", magnet_for(item, port)),
            ]
        )
        attrs.extend(item.extra_attrs)
        parts.extend(
            [
                "<item>",
                f"<title>{escape(item.title)}</title>",
                f'<guid isPermaLink="true">{base}/details/{item.ident}</guid>',
                f"<link>{escape(link)}</link>",
                f"<comments>{base}/details/{item.ident}</comments>",
                f"<pubDate>{item.pub_date}</pubDate>",
                f"<description>{escape(item.title)}</description>",
            ]
        )
        if item.size is not None:
            parts.append(
                f'<enclosure url="{escape(link)}" length="{item.size}" '
                'type="application/x-bittorrent"/>'
            )
        for name, value in attrs:
            parts.append(
                f'<torznab:attr name="{name}" value="{escape(value, {chr(34): "&quot;"})}"/>'
            )
        parts.append("</item>")
    parts.extend(["</channel>", "</rss>", ""])
    return "\n".join(parts)


def category_matches(item: Item, requested: set[int]) -> bool:
    if not requested:
        return True
    for cat in item.categories:
        if cat in requested or (cat // 1000) * 1000 in requested:
            return True
        parent = (cat // 1000) * 100 + 1000
        if parent in requested:
            return True
    return False


def filter_items(
    items: list[Item],
    query: str,
    requested_cats: set[int],
    limit: int | None,
    offset: int,
) -> list[Item]:
    terms = [term for term in query.lower().split() if term]
    matched = []
    for item in items:
        haystack = item.title.lower()
        if any(term not in haystack for term in terms):
            continue
        if not category_matches(item, requested_cats):
            continue
        matched.append(item)
    if offset:
        matched = matched[offset:]
    if limit is not None and limit >= 0:
        matched = matched[:limit]
    return matched


class StubState:
    def __init__(self, port: int, out: Path | None, slow_delay: float) -> None:
        self.port = port
        self.items = build_catalog(port)
        self.by_slug = {item.torrent.slug: item.torrent for item in self.items}
        self.by_id = {item.ident: item for item in self.items}
        self.slow_delay = slow_delay
        self.broken: set[str] = set()
        self.log_path = out / "stub-requests.log" if out else None
        if out:
            torrent_dir = out / "torrents"
            torrent_dir.mkdir(parents=True, exist_ok=True)
            for torrent in self.by_slug.values():
                (torrent_dir / f"{torrent.slug}.torrent").write_bytes(torrent.data)
            manifest = {
                item.ident: {
                    "title": item.title,
                    "infohash": item.torrent.infohash,
                    "categories": list(item.categories),
                    "torrent": f"torrents/{item.torrent.slug}.torrent",
                }
                for item in self.items
            }
            (out / "stub-manifest.json").write_text(
                json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
            )

    def log(self, line: str) -> None:
        if self.log_path:
            with self.log_path.open("a", encoding="utf-8") as handle:
                handle.write(line + "\n")


class Handler(BaseHTTPRequestHandler):
    server_version = "SwarmTorznabStub/1.0"
    state: StubState

    def log_message(self, fmt: str, *args: object) -> None:
        self.state.log(f"{time.strftime('%H:%M:%S')} {fmt % args}")

    def send_bytes(
        self, status: int, body: bytes, content_type: str, extra: dict[str, str] | None = None
    ) -> None:
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        if extra:
            for key, value in extra.items():
                self.send_header(key, value)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self) -> None:  # noqa: N802 - BaseHTTPRequestHandler API
        parsed = urllib.parse.urlsplit(self.path)
        path = parsed.path
        params = urllib.parse.parse_qs(parsed.query, keep_blank_values=True)
        flat = {key: values[-1] for key, values in params.items()}
        self.state.log(f"GET {self.path} from {self.client_address[0]}")

        if path.startswith("/torrents/") and path.endswith(".torrent"):
            if "torrents" in self.state.broken:
                self.send_bytes(500, b"simulated torrent failure\n", "text/plain; charset=utf-8")
                return
            slug = path[len("/torrents/") : -len(".torrent")]
            torrent = self.state.by_slug.get(slug)
            if torrent is None:
                self.send_bytes(404, b"not found\n", "text/plain")
                return
            self.send_bytes(
                200,
                torrent.data,
                "application/x-bittorrent",
                {"Content-Disposition": f'attachment; filename="{slug}.torrent"'},
            )
            return

        if path == "/healthz":
            self.send_bytes(200, b"ok\n", "text/plain")
            return

        if path == "/control":
            requested = flat.get("break", "")
            self.state.broken = {part.strip() for part in requested.split(",") if part.strip()}
            state = json.dumps({"broken": sorted(self.state.broken)}).encode("utf-8")
            self.send_bytes(200, state + b"\n", "application/json")
            return

        mode = "ok"
        api_path = "/api"
        if path == "/fail/api":
            mode = "fail"
            api_path = "/fail/api"
        elif path == "/slow/api":
            mode = "slow"
            api_path = "/slow/api"
        if path != api_path:
            self.send_bytes(404, b"not found\n", "text/plain")
            return

        if flat.get("apikey") != API_KEY:
            body = (
                '<?xml version="1.0" encoding="UTF-8"?>\n'
                '<error code="100" description="Incorrect user credentials"/>\n'
            ).encode()
            self.send_bytes(401, body, "application/xml; charset=utf-8")
            return

        kind = flat.get("t", "")
        if kind == "caps":
            self.send_bytes(200, caps_xml().encode("utf-8"), "application/xml; charset=utf-8")
            return

        if mode == "ok" and "ok" in self.state.broken:
            self.send_bytes(500, b"simulated indexer failure\n", "text/plain; charset=utf-8")
            return
        if mode == "fail" and "fail" in self.state.broken:
            self.send_bytes(500, b"simulated indexer failure\n", "text/plain; charset=utf-8")
            return
        if mode == "slow" and "slow" in self.state.broken:
            time.sleep(self.state.slow_delay)

        if kind == "get":
            item = self.state.by_id.get(flat.get("id", ""))
            if item is None:
                self.send_bytes(404, b"not found\n", "text/plain")
                return
            self.send_bytes(200, item.torrent.data, "application/x-bittorrent")
            return

        if kind not in ("search", "tvsearch", "movie", "music", "book"):
            self.send_bytes(400, b"unsupported t\n", "text/plain")
            return

        requested_cats: set[int] = set()
        for chunk in flat.get("cat", "").split(","):
            chunk = chunk.strip()
            if chunk.isdigit():
                requested_cats.add(int(chunk))
        limit = int(flat["limit"]) if flat.get("limit", "").isdigit() else None
        offset = int(flat["offset"]) if flat.get("offset", "").isdigit() else 0
        if kind == "tvsearch" and "season" in flat and "episode" in flat:
            wanted = f"s{int(flat['season']):02d}e{int(flat['episode']):02d}"
            candidates = [item for item in self.state.items if wanted in item.title.lower()]
        else:
            candidates = list(self.state.items)
        selected = filter_items(candidates, flat.get("q", ""), requested_cats, limit, offset)
        body = rss_xml(selected, self.state.port).encode("utf-8")
        self.send_bytes(200, body, "application/rss+xml; charset=utf-8")


def main() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=BASE_PORT_DEFAULT)
    parser.add_argument("--out", type=Path, default=None)
    parser.add_argument("--slow-delay", type=float, default=8.0)
    args = parser.parse_args()
    state = StubState(args.port, args.out, args.slow_delay)
    handler = type("BoundHandler", (Handler,), {"state": state})
    httpd = ThreadingHTTPServer(("127.0.0.1", args.port), handler)
    httpd.daemon_threads = True
    print(f"torznab stub listening on http://127.0.0.1:{args.port}", flush=True)
    for item in state.items:
        print(f"  {item.ident}: {item.title} [{item.torrent.infohash}]", flush=True)
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        httpd.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
