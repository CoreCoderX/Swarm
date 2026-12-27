#!/usr/bin/env python3
"""Capture scrubbed Prowlarr API fixtures for the T0.5 contract spike.

Run against a FRESH, disposable Prowlarr instance plus ``torznab_stub.py`` on
loopback (see spikes/prowlarr/README.md). The script refuses to run when the
Prowlarr instance already has indexers, because the failure scenarios depend on
clean provider state and stable ids 1-3.

Outputs (under --out, default fixtures/prowlarr):
- recorded API responses, scrubbed of API keys, proxy links, and host paths
- errors/ error bodies (metadata-only entries when the body is empty)
- capture.json manifest with request/response metadata and scrub notes
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable

LOCAL_INDEXER_NAME = "Swarm Local Torznab"
FAILING_INDEXER_NAME = "Swarm Failing Torznab"
SLOW_INDEXER_NAME = "Swarm Slow Torznab"
INDEXER_TIMEOUT_SECONDS = 10
SLOW_DELAY_SECONDS = 12
UNAVAILABLE_MESSAGE = "Search failed due to all selected indexers being unavailable"


@dataclass
class Response:
    status: int | None
    headers: dict[str, str]
    body: bytes
    seconds: float
    error: str | None = None
    url: str = ""

    @property
    def text(self) -> str:
        return self.body.decode("utf-8", "replace")


@dataclass
class Recorder:
    out: Path
    api_key: str
    stub_key: str
    base: str = ""
    scrub_paths: list[str] = field(default_factory=list)
    requests: list[dict[str, Any]] = field(default_factory=list)

    def __post_init__(self) -> None:
        self.out.mkdir(parents=True, exist_ok=True)
        (self.out / "errors").mkdir(parents=True, exist_ok=True)

    def scrub(self, text: str) -> str:
        for secret in (self.api_key, self.stub_key):
            if secret:
                text = text.replace(secret, "SCRUBBED_API_KEY")
        text = re.sub(r"([?&]link=)[A-Za-z0-9_%-]+", r"\1SCRUBBED_LINK", text)
        text = re.sub(r"([?&]apikey=)[A-Za-z0-9_%-]+", r"\1SCRUBBED_API_KEY", text)
        for path in self.scrub_paths:
            text = text.replace(json.dumps(path)[1:-1], "SCRUBBED_HOST_PATH")
            text = text.replace(path, "SCRUBBED_HOST_PATH")
        return text

    def record(
        self,
        name: str,
        method: str,
        url: str,
        response: Response,
        *,
        body_file: str | None = None,
        note: str = "",
        request_note: str = "",
    ) -> None:
        headers = {key.lower(): value for key, value in response.headers.items()}
        absolute_url = self.base.rstrip("/") + url if url.startswith("/") and self.base else url
        entry: dict[str, Any] = {
            "name": name,
            "method": method,
            "url": self.scrub(absolute_url),
            "status": response.status,
            "content_type": headers.get("content-type"),
            "x_application_version": headers.get("x-application-version"),
            "elapsed_seconds": round(response.seconds, 3),
            "body_bytes": len(response.body),
            "body_sha256": hashlib.sha256(response.body).hexdigest(),
            "body_file": body_file,
        }
        if "retry-after" in headers:
            entry["retry_after"] = headers["retry-after"]
        if "content-disposition" in headers:
            entry["content_disposition"] = self.scrub(headers["content-disposition"])
        if "location" in headers:
            entry["location"] = self.scrub(headers["location"])
        if note:
            entry["note"] = note
        if request_note:
            entry["request_note"] = request_note
        if response.error:
            entry["client_error"] = response.error
        self.requests.append(entry)

    def save_response(
        self,
        name: str,
        response: Response,
        *,
        method: str = "GET",
        expected_status: int | None = None,
        parse_json: bool = True,
        url: str | None = None,
        note: str = "",
        request_note: str = "",
        record: bool = True,
    ) -> Any:
        if expected_status is not None and response.status != expected_status:
            raise RuntimeError(
                f"{name}: expected HTTP {expected_status}, got {response.status}: {response.text[:300]}"
            )
        body = self.scrub(response.text)
        path = self.out / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body.rstrip("\n") + "\n", encoding="utf-8", newline="\n")
        if record:
            self.record(
                name, method, url if url is not None else response.url, response,
                body_file=name, note=note, request_note=request_note,
            )
        if not parse_json:
            return body
        return json.loads(body) if body.strip() else None


def http_request(
    method: str,
    url: str,
    *,
    headers: dict[str, str] | None = None,
    body: bytes | None = None,
    timeout: float = 40,
) -> Response:
    request = urllib.request.Request(url, method=method, data=body)
    for key, value in (headers or {}).items():
        request.add_header(key, value)
    started = time.monotonic()
    try:
        with urllib.request.urlopen(request, timeout=timeout) as raw:
            payload = raw.read()
            return Response(raw.status, dict(raw.headers.items()), payload, time.monotonic() - started, url=url)
    except urllib.error.HTTPError as error:
        return Response(error.code, dict(error.headers.items()), error.read(), time.monotonic() - started, url=url)
    except Exception as error:  # noqa: BLE001 - recorded verbatim for the manifest
        return Response(None, {}, b"", time.monotonic() - started, error=repr(error), url=url)


class Prowlarr:
    def __init__(self, base: str, api_key: str) -> None:
        self.base = base.rstrip("/")
        self.api_key = api_key

    def request(
        self,
        method: str,
        path: str,
        *,
        headers: dict[str, str] | None = None,
        body: bytes | None = None,
        auth: bool = True,
        timeout: float = 40,
    ) -> Response:
        merged = dict(headers or {})
        if auth:
            merged["X-Api-Key"] = self.api_key
        return http_request(method, self.base + path, headers=merged, body=body, timeout=timeout)

    def get(self, path: str, **kwargs: Any) -> Response:
        return self.request("GET", path, **kwargs)

    def wait_ready(self, timeout: float = 90) -> Response:
        deadline = time.monotonic() + timeout
        last = Response(None, {}, b"", 0.0, error="not attempted")
        while time.monotonic() < deadline:
            last = self.get("/api/v1/system/status", timeout=5)
            if last.status == 200:
                return last
            time.sleep(1.0)
        raise RuntimeError(f"Prowlarr did not become ready: {last.status} {last.error or last.text[:200]}")

    def add_torznab(self, name: str, base_url: str, api_key: str, api_path: str = "/api") -> dict[str, Any]:
        payload = {
            "name": name,
            "implementation": "Torznab",
            "implementationName": "Torznab",
            "configContract": "TorznabSettings",
            "priority": 25,
            "protocol": "torrent",
            "privacy": "private",
            "enable": True,
            "appProfileId": 1,
            "tags": [],
            "fields": [
                {"name": "baseUrl", "value": base_url},
                {"name": "apiPath", "value": api_path},
                {"name": "apiKey", "value": api_key},
                {"name": "baseSettings.queryTimeout", "value": INDEXER_TIMEOUT_SECONDS},
            ],
        }
        response = self.request(
            "POST",
            "/api/v1/indexer",
            headers={"Content-Type": "application/json"},
            body=json.dumps(payload).encode("utf-8"),
            timeout=90,
        )
        if response.status != 201:
            raise RuntimeError(f"failed to add indexer {name!r}: HTTP {response.status} {response.text[:500]}")
        return json.loads(response.text)


class Stub:
    def __init__(self, base: str) -> None:
        self.base = base.rstrip("/")

    def wait_ready(self, timeout: float = 15) -> None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if http_request("GET", self.base + "/healthz", timeout=3).status == 200:
                return
            time.sleep(0.25)
        raise RuntimeError("Torznab stub is not reachable")

    def control(self, broken: str) -> None:
        query = urllib.parse.urlencode({"break": broken})
        response = http_request("GET", f"{self.base}/control?{query}", timeout=5)
        if response.status != 200:
            raise RuntimeError(f"stub control failed: {response.status} {response.text[:200]}")


def wait_for(
    description: str,
    fetch: Callable[[], Response],
    predicate: Callable[[Any], bool],
    *,
    timeout: float = 15.0,
) -> Response:
    deadline = time.monotonic() + timeout
    last: Response | None = None
    last_body = ""
    while time.monotonic() < deadline:
        response = fetch()
        last = response
        if response.status == 200:
            try:
                parsed = json.loads(response.text)
            except json.JSONDecodeError:
                parsed = None
            if parsed is not None and predicate(parsed):
                return response
            last_body = response.text[:400]
        time.sleep(0.5)
    raise RuntimeError(f"timed out waiting for {description}: last={last_body or (last.status if last else None)}")


def bencode_decode(data: bytes) -> Any:
    def parse(index: int) -> tuple[Any, int]:
        byte = data[index : index + 1]
        if byte == b"i":
            end = data.index(b"e", index)
            return int(data[index + 1 : end]), end + 1
        if byte == b"l":
            index += 1
            items = []
            while data[index : index + 1] != b"e":
                item, index = parse(index)
                items.append(item)
            return items, index + 1
        if byte == b"d":
            index += 1
            result = {}
            while data[index : index + 1] != b"e":
                key, index = parse(index)
                value, index = parse(index)
                result[key] = value
            return result, index + 1
        colon = data.index(b":", index)
        length = int(data[index:colon])
        start = colon + 1
        end = start + length
        return data[start:end], end

    value, consumed = parse(0)
    if consumed != len(data):
        raise ValueError("trailing bytes after bencoded data")
    return value


def bencode_encode(value: Any) -> bytes:
    if isinstance(value, int):
        return b"i" + str(value).encode("ascii") + b"e"
    if isinstance(value, bytes):
        return str(len(value)).encode("ascii") + b":" + value
    if isinstance(value, str):
        return bencode_encode(value.encode("utf-8"))
    if isinstance(value, list):
        return b"l" + b"".join(bencode_encode(item) for item in value) + b"e"
    if isinstance(value, dict):
        encoded = []
        for key in sorted(value):
            encoded.append(bencode_encode(key))
            encoded.append(bencode_encode(value[key]))
        return b"d" + b"".join(encoded) + b"e"
    raise TypeError(f"unsupported bencode value: {type(value)!r}")


def torrent_info_hash(data: bytes) -> str:
    decoded = bencode_decode(data)
    info = decoded.get(b"info")
    if not isinstance(info, dict):
        raise ValueError("torrent has no info dictionary")
    return hashlib.sha1(bencode_encode(info)).hexdigest()


def strip_query_param(url: str, name: str) -> str:
    parsed = urllib.parse.urlsplit(url)
    pairs = [(key, value) for key, value in urllib.parse.parse_qsl(parsed.query, keep_blank_values=True) if key != name]
    return urllib.parse.urlunsplit(parsed._replace(query=urllib.parse.urlencode(pairs)))


def replace_link(url: str, value: str) -> str:
    parsed = urllib.parse.urlsplit(url)
    pairs = [
        (key, value if key == "link" else current)
        for key, current in urllib.parse.parse_qsl(parsed.query, keep_blank_values=True)
    ]
    return urllib.parse.urlunsplit(parsed._replace(query=urllib.parse.urlencode(pairs)))


def replace_indexer_in_download(url: str, indexer_id: int) -> str:
    parsed = urllib.parse.urlsplit(url)
    path = re.sub(r"^/\d+/download$", f"/{indexer_id}/download", parsed.path)
    return urllib.parse.urlunsplit(parsed._replace(path=path))


def main() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prowlarr", default="http://127.0.0.1:9696")
    parser.add_argument("--prowlarr-key", required=True)
    parser.add_argument("--stub", default="http://127.0.0.1:47900")
    parser.add_argument("--stub-key", required=True)
    parser.add_argument("--out", type=Path, default=Path("fixtures/prowlarr"))
    args = parser.parse_args()

    prowlarr = Prowlarr(args.prowlarr, args.prowlarr_key)
    stub = Stub(args.stub)
    out = args.out.resolve()
    if out.exists():
        for child in sorted(out.rglob("*"), reverse=True):
            if child.is_file():
                child.unlink()
            elif child.is_dir():
                child.rmdir()
    recorder = Recorder(out, args.prowlarr_key, args.stub_key, base=args.prowlarr)

    status_response = prowlarr.wait_ready()
    status = json.loads(status_response.text)
    recorder.scrub_paths = [
        value for key, value in status.items() if key in ("startupPath", "appData") and isinstance(value, str) and value
    ]
    stub.wait_ready()
    stub.control("")

    existing = prowlarr.get("/api/v1/indexer")
    if existing.status != 200 or json.loads(existing.text) != []:
        raise SystemExit(
            "Prowlarr must be a fresh disposable instance with no indexers; "
            f"GET /api/v1/indexer returned HTTP {existing.status}: {existing.text[:200]}"
        )

    ids = {
        "local": prowlarr.add_torznab(LOCAL_INDEXER_NAME, args.stub, args.stub_key)["id"],
        "failing": prowlarr.add_torznab(FAILING_INDEXER_NAME, args.stub + "/fail", args.stub_key)["id"],
        "slow": prowlarr.add_torznab(SLOW_INDEXER_NAME, args.stub + "/slow", args.stub_key)["id"],
    }
    if ids != {"local": 1, "failing": 2, "slow": 3}:
        raise SystemExit(f"expected indexer ids 1, 2, 3 but got {ids}; start from a fresh data directory")

    print("capturing healthy instance...")
    recorder.save_response("system-status.json", status_response, expected_status=200)

    indexers = recorder.save_response("indexers.json", prowlarr.get("/api/v1/indexer"), expected_status=200)
    if len(indexers) != 3:
        raise RuntimeError(f"expected 3 indexers, got {len(indexers)}")
    indexer_one = recorder.save_response("indexer-1.json", prowlarr.get("/api/v1/indexer/1"), expected_status=200)

    health_ok = wait_for(
        "healthy /api/v1/health to be empty",
        lambda: prowlarr.get("/api/v1/health"),
        lambda value: value == [],
    )
    recorder.save_response("health-ok.json", health_ok, expected_status=200)

    status_ok = recorder.save_response("indexer-status-ok.json", prowlarr.get("/api/v1/indexerstatus"), expected_status=200)
    if status_ok != []:
        raise RuntimeError(f"expected empty indexerstatus, got {status_ok}")

    search_response = prowlarr.get("/api/v1/search?query=swarm&indexerIds=-2&limit=100&offset=0")
    search = recorder.save_response("search.json", search_response, expected_status=200)
    if len(search) != 4 or [item["indexerId"] for item in search] != [1, 1, 1, 1]:
        raise RuntimeError(f"unexpected search result set: {[(item['indexerId'], item['title']) for item in search]}")
    search_raw = json.loads(search_response.text)

    category = recorder.save_response(
        "search-category.json",
        prowlarr.get("/api/v1/search?query=swarm&indexerIds=-2&categories=2000&limit=100&offset=0"),
        expected_status=200,
    )
    if len(category) != 2:
        raise RuntimeError(f"expected 2 category-filtered results, got {len(category)}")

    empty = recorder.save_response(
        "search-empty.json",
        prowlarr.get("/api/v1/search?query=no-such-release-xyz&indexerIds=-2&limit=100&offset=0"),
        expected_status=200,
    )
    if empty != []:
        raise RuntimeError(f"expected empty search results, got {empty}")

    page = recorder.save_response(
        "search-page.json",
        prowlarr.get("/api/v1/search?query=swarm&indexerIds=-2&limit=2&offset=2"),
        expected_status=200,
    )
    if len(page) != 2:
        raise RuntimeError(f"expected 2 paged results, got {len(page)}")

    print("capturing error responses...")
    validation = recorder.save_response(
        "errors/search-validation-400.json",
        prowlarr.get("/api/v1/search?query=swarm&indexerIds=1&categories=abc&limit=100"),
        expected_status=400,
    )
    if validation.get("status") != 400 or "categories" not in validation.get("errors", {}):
        raise RuntimeError(f"unexpected validation error: {validation}")

    no_indexers = prowlarr.get("/api/v1/search?query=swarm&indexerIds=-1&limit=100&offset=0")
    no_indexer_body = recorder.save_response(
        "errors/search-no-indexers-400.json", no_indexers, expected_status=400
    )
    if no_indexer_body.get("message") != UNAVAILABLE_MESSAGE:
        raise RuntimeError(f"unexpected no-indexer error: {no_indexer_body.get('message')}")

    not_found = prowlarr.get("/api/v1/definitely-not-a-route")
    if not_found.status != 404 or not_found.body:
        raise RuntimeError(f"unexpected unknown-route response: {not_found.status} {not_found.text[:200]}")
    recorder.record(
        "unknown-route-404", "GET", "/api/v1/definitely-not-a-route", not_found,
        note="empty body; 404 for an unknown API route",
    )

    unauthorized_no_key = http_request("GET", args.prowlarr.rstrip("/") + "/api/v1/system/status")
    if unauthorized_no_key.status != 401:
        raise RuntimeError(f"expected 401 without key, got {unauthorized_no_key.status}")
    recorder.record(
        "unauthorized-no-key-401", "GET", "/api/v1/system/status", unauthorized_no_key,
        note="empty body; request sent without X-Api-Key",
    )

    unauthorized_wrong_key = prowlarr.get("/api/v1/system/status", auth=False, headers={"X-Api-Key": "wrong-key"})
    if unauthorized_wrong_key.status != 401:
        raise RuntimeError(f"expected 401 with wrong key, got {unauthorized_wrong_key.status}")
    recorder.record(
        "unauthorized-wrong-key-401", "GET", "/api/v1/system/status", unauthorized_wrong_key,
        note="empty body; request sent with an incorrect X-Api-Key",
    )

    print("capturing proxy download...")
    download_url = search_raw[0]["downloadUrl"]
    if "apikey=" not in download_url or "/1/download?" not in download_url:
        raise RuntimeError(f"unexpected downloadUrl: {download_url[:120]}")
    download_response = http_request("GET", download_url, timeout=40)
    if download_response.status != 200:
        raise RuntimeError(f"proxy download failed: {download_response.status} {download_response.text[:200]}")
    if download_response.body != download_response.body.strip():
        raise RuntimeError("unexpected whitespace in torrent payload")
    (out / "download.torrent").write_bytes(download_response.body)
    recorder.record(
        "download.torrent", "GET", download_url, download_response, body_file="download.torrent",
        note="binary .torrent fetched through Prowlarr proxy URL; link and apikey scrubbed in manifest URL",
    )
    upstream = http_request("GET", args.stub + "/torrents/swarm-legal-test-1.torrent", timeout=10)
    if upstream.status != 200 or upstream.body != download_response.body:
        raise RuntimeError("proxy .torrent is not byte-identical to the stub torrent")
    info_hash = torrent_info_hash(download_response.body)
    if info_hash != search[0]["infoHash"]:
        raise RuntimeError(f"torrent infohash {info_hash} does not match search infoHash {search[0]['infoHash']}")

    header_auth_url = strip_query_param(download_url, "apikey")
    header_auth = http_request("GET", header_auth_url, headers={"X-Api-Key": args.prowlarr_key}, timeout=40)
    if header_auth.status != 200 or header_auth.body != download_response.body:
        raise RuntimeError(f"header-authenticated proxy download failed: {header_auth.status}")
    recorder.record(
        "download-header-auth", "GET", header_auth_url, header_auth,
        note="apikey query removed; X-Api-Key header supplied instead; body omitted (same bytes as download.torrent)",
    )

    no_key_url = strip_query_param(download_url, "apikey")
    no_key = http_request("GET", no_key_url, timeout=10)
    if no_key.status != 401:
        raise RuntimeError(f"expected 401 for download without key, got {no_key.status}")
    recorder.record(
        "download-no-key-401", "GET", no_key_url, no_key,
        note="apikey query removed and no header; empty 401 body",
    )

    unknown_indexer_url = replace_indexer_in_download(download_url, 99)
    unknown_indexer = http_request("GET", unknown_indexer_url, timeout=10)
    unknown_indexer_body = recorder.save_response(
        "errors/download-unknown-indexer-404.json", unknown_indexer, expected_status=404
    )
    if "IndexerDefinition with ID 99 does not exist" not in unknown_indexer_body.get("message", ""):
        raise RuntimeError(f"unexpected unknown-indexer error: {unknown_indexer_body.get('message')}")

    bad_link_url = replace_link(download_url, "AAAA")
    bad_link = http_request("GET", bad_link_url, timeout=10)
    bad_link_body = recorder.save_response(
        "errors/download-invalid-link-500.json", bad_link, expected_status=500
    )
    if bad_link_body.get("message") != "Failed to normalize provided link":
        raise RuntimeError(f"unexpected invalid-link error: {bad_link_body.get('message')}")

    print("capturing timeout and partial-failure behavior...")
    stub.control("slow")
    slow_search_path = "/api/v1/search?query=swarm&indexerIds=1&indexerIds=3&limit=100&offset=0"
    slow_search_response = prowlarr.get(slow_search_path, timeout=60)
    slow_search = recorder.save_response(
        "search-partial-timeout.json", slow_search_response, expected_status=200
    )
    if len(slow_search) != 4 or any(item["indexerId"] != ids["local"] for item in slow_search):
        raise RuntimeError("timeout partial search did not return only the healthy indexer's results")
    if slow_search_response.seconds < INDEXER_TIMEOUT_SECONDS:
        raise RuntimeError(
            f"timeout partial search returned in {slow_search_response.seconds:.1f}s; "
            f"expected >= {INDEXER_TIMEOUT_SECONDS}s"
        )

    slow_status = wait_for(
        "indexerstatus to include the slow indexer",
        lambda: prowlarr.get("/api/v1/indexerstatus"),
        lambda value: any(entry.get("indexerId") == ids["slow"] for entry in value),
    )
    recorder.save_response("indexer-status-slow.json", slow_status, expected_status=200)

    slow_health = wait_for(
        "health warning for the slow indexer",
        lambda: prowlarr.get("/api/v1/health"),
        lambda value: any(SLOW_INDEXER_NAME in item.get("message", "") for item in value),
    )
    recorder.save_response("health-warning-slow.json", slow_health, expected_status=200)
    stub.control("")

    stub.control("fail")
    fail_search_response = prowlarr.get(
        "/api/v1/search?query=swarm&indexerIds=1&indexerIds=2&limit=100&offset=0", timeout=60
    )
    fail_search = recorder.save_response(
        "search-partial-failure.json", fail_search_response, expected_status=200
    )
    if len(fail_search) != 4 or any(item["indexerId"] != ids["local"] for item in fail_search):
        raise RuntimeError("partial failure search did not return only the healthy indexer's results")

    two_blocked = wait_for(
        "indexerstatus to include failing and slow indexers",
        lambda: prowlarr.get("/api/v1/indexerstatus"),
        lambda value: {ids["failing"], ids["slow"]}.issubset({entry.get("indexerId") for entry in value}),
    )
    recorder.save_response("indexer-status-two-blocked.json", two_blocked, expected_status=200)

    health_warning = wait_for(
        "health warning for both failing and slow indexers",
        lambda: prowlarr.get("/api/v1/health"),
        lambda value: any(
            FAILING_INDEXER_NAME in item.get("message", "") and SLOW_INDEXER_NAME in item.get("message", "")
            for item in value
        ),
    )
    recorder.save_response("health-warning.json", health_warning, expected_status=200)

    blocked_download = http_request(
        "GET", replace_indexer_in_download(download_url, ids["failing"]), timeout=10
    )
    recorder.save_response(
        "errors/download-indexer-backoff-429.xml", blocked_download, expected_status=429, parse_json=False
    )
    if "disabled till" not in blocked_download.text:
        raise RuntimeError(f"unexpected blocked download body: {blocked_download.text[:200]}")
    if "retry-after" not in {key.lower() for key in blocked_download.headers}:
        raise RuntimeError("blocked download response is missing Retry-After")

    blocked_search = prowlarr.get("/api/v1/search?query=swarm&indexerIds=2&indexerIds=3&limit=100&offset=0")
    blocked_search_body = json.loads(blocked_search.text)
    if blocked_search.status != 400 or blocked_search_body.get("message") != UNAVAILABLE_MESSAGE:
        raise RuntimeError(f"unexpected all-blocked search: {blocked_search.status} {blocked_search.text[:200]}")
    recorder.record(
        "search-blocked-selection-400", "GET",
        "/api/v1/search?query=swarm&indexerIds=2&indexerIds=3&limit=100&offset=0",
        blocked_search,
        note="same error envelope as errors/search-no-indexers-400.json; selection held only backoff-blocked indexers",
    )

    print("capturing all-broken behavior...")
    stub.control("ok,fail,slow")
    all_failing_response = prowlarr.get(
        "/api/v1/search?query=swarm&indexerIds=-2&limit=100&offset=0", timeout=60
    )
    all_failing = recorder.save_response(
        "search-all-failing.json", all_failing_response, expected_status=200
    )
    if all_failing != []:
        raise RuntimeError(f"expected empty list when the only queried indexer fails, got {all_failing}")

    all_blocked_status = wait_for(
        "indexerstatus to include all three indexers",
        lambda: prowlarr.get("/api/v1/indexerstatus"),
        lambda value: {ids["local"], ids["failing"], ids["slow"]}.issubset(
            {entry.get("indexerId") for entry in value}
        ),
    )
    recorder.save_response("indexer-status-all.json", all_blocked_status, expected_status=200)

    all_blocked_search = prowlarr.get(
        "/api/v1/search?query=swarm&indexerIds=-2&limit=100&offset=0", timeout=20
    )
    all_blocked_body = recorder.save_response(
        "errors/search-all-blocked-400.json", all_blocked_search, expected_status=400
    )
    if all_blocked_body.get("message") != UNAVAILABLE_MESSAGE:
        raise RuntimeError(f"unexpected all-blocked error: {all_blocked_body.get('message')}")
    if all_blocked_search.seconds > 3:
        raise RuntimeError("all-blocked search should fail fast without querying indexers")

    health_all = wait_for(
        "health message for all blocked indexers",
        lambda: prowlarr.get("/api/v1/health"),
        lambda value: any(
            item.get("type") == "error" and "unavailable" in item.get("message", "").lower()
            for item in value
        )
        or any(
            LOCAL_INDEXER_NAME in item.get("message", "")
            and FAILING_INDEXER_NAME in item.get("message", "")
            and SLOW_INDEXER_NAME in item.get("message", "")
            for item in value
        ),
        timeout=15,
    )
    recorder.save_response("health-all-blocked.json", health_all, expected_status=200)

    stub.control("")

    print("capturing indexer test failure (mutates provider 1 block state; must run last)...")
    bad_test_body = json.loads(json.dumps(indexer_one))
    for indexer_field in bad_test_body.get("fields", []):
        if indexer_field.get("name") == "baseUrl":
            indexer_field["value"] = args.stub + "/nope"
        elif indexer_field.get("name") == "apiKey":
            indexer_field["value"] = args.stub_key
    test_response = prowlarr.request(
        "POST",
        "/api/v1/indexer/test",
        headers={"Content-Type": "application/json"},
        body=json.dumps(bad_test_body).encode("utf-8"),
    )
    test_errors = recorder.save_response(
        "errors/indexer-test-failure-400.json", test_response, method="POST", expected_status=400,
        note="POST body was indexer-1 with baseUrl pointing at a missing stub path; Prowlarr's "
        "message embeds the upstream URL (api key scrubbed). Prowlarr records this failed test "
        "against provider 1, which is why this capture runs last.",
    )
    if (
        not isinstance(test_errors, list)
        or not test_errors
        or "Unable to connect to indexer" not in test_errors[0].get("errorMessage", "")
    ):
        raise RuntimeError(f"unexpected indexer test error: {test_errors}")

    manifest = {
        "capture_version": 1,
        "captured_at_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "prowlarr": {
            "version": status.get("version"),
            "build_time": status.get("buildTime"),
            "runtime": f"{status.get('runtimeName')} {status.get('runtimeVersion')}",
            "capture_host_os": status.get("osName"),
            "capture_host_docker": status.get("isDocker"),
            "api_base": args.prowlarr,
        },
        "stub": {
            "api_base": args.stub,
            "slow_delay_seconds": SLOW_DELAY_SECONDS,
            "indexer_query_timeout_seconds": INDEXER_TIMEOUT_SECONDS,
        },
        "indexer_ids": ids,
        "scrubbing": {
            "api_keys": "Prowlarr API key and stub indexer key replaced with SCRUBBED_API_KEY",
            "proxy_links": "link query values in recorded URLs replaced with SCRUBBED_LINK",
            "host_paths": "system/status startupPath and appData replaced with SCRUBBED_HOST_PATH",
            "binary": "download.torrent is a synthetic torrent from the local Torznab stub",
            "note": "system/status is otherwise verbatim, including osName=Windows and isDocker=false",
        },
        "torrent": {
            "info_hash": info_hash,
            "bytes": len(download_response.body),
            "sha256": hashlib.sha256(download_response.body).hexdigest(),
            "matches_stub_upstream": True,
            "matches_search_infohash": True,
        },
        "requests": recorder.requests,
    }
    (out / "capture.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n"
    )

    leaks: list[str] = []
    for path in out.rglob("*"):
        if not path.is_file():
            continue
        raw = path.read_bytes()
        for secret in (args.prowlarr_key, args.stub_key):
            if secret.encode() in raw:
                leaks.append(f"{path.relative_to(out)} contains a raw key")
    if leaks:
        raise SystemExit("scrubbing check failed: " + "; ".join(leaks))

    print(f"wrote {len(recorder.requests)} recorded requests to {out}")
    print(f"torrent infohash {info_hash} ({len(download_response.body)} bytes) matches search result")
    return 0


if __name__ == "__main__":
    sys.exit(main())
