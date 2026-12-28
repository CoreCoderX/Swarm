#!/usr/bin/env python3
"""Static server and result sink for the T0.6 M3E harness.

Serves the built harness (``spikes/m3e/harness/dist``) on loopback and accepts
benchmark payloads at ``POST /api/results?label=<label>``. Each payload is
written to the results directory as ``<UTC timestamp>-<label>.json`` so runs
from different hosts or devices never overwrite one another.

Usage: python bench_server.py [--port 47951] [--root <dir>] [--results <dir>]
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import urllib.parse
from datetime import datetime, timezone
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_ROOT = HERE / "harness" / "dist"
DEFAULT_RESULTS = HERE / "results"
LABEL_PATTERN = re.compile(r"^[a-z0-9][a-z0-9._-]{0,47}$")
MAX_BODY_BYTES = 1_000_000


class BenchHandler(SimpleHTTPRequestHandler):
    server_version = "SwarmM3EBench/1.0"

    def __init__(self, *args: object, directory: str, results_dir: Path, **kwargs: object) -> None:
        self.results_dir = results_dir
        super().__init__(*args, directory=directory, **kwargs)

    def end_headers(self) -> None:
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_POST(self) -> None:
        parsed = urllib.parse.urlparse(self.path)
        if parsed.path != "/api/results":
            self.send_error(404, "not found")
            return

        length_header = self.headers.get("Content-Length", "0")
        try:
            length = int(length_header)
        except ValueError:
            length = -1
        if length <= 0 or length > MAX_BODY_BYTES:
            self.send_error(400, "invalid content length")
            return

        raw = self.rfile.read(length)
        try:
            payload = json.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError) as exc:
            self.send_error(400, f"invalid JSON: {exc}")
            return

        if not isinstance(payload, dict) or not isinstance(payload.get("scenarios"), list):
            self.send_error(400, "payload must be an object with a scenarios list")
            return

        query = urllib.parse.parse_qs(parsed.query)
        label = (query.get("label") or ["browser"])[0].strip().lower()
        label = re.sub(r"[^a-z0-9._-]+", "-", label).strip("-") or "browser"
        if not LABEL_PATTERN.match(label):
            label = label[:48]
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        self.results_dir.mkdir(parents=True, exist_ok=True)
        target = self.results_dir / f"{stamp}-{label}.json"
        counter = 1
        while target.exists():
            target = self.results_dir / f"{stamp}-{label}-{counter}.json"
            counter += 1

        target.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
        body = json.dumps({"saved": target.name}).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
        print(f"saved benchmark payload: {target}", flush=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="Serve the T0.6 harness and store benchmark results.")
    parser.add_argument("--port", type=int, default=47951)
    parser.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    parser.add_argument("--results", type=Path, default=DEFAULT_RESULTS)
    args = parser.parse_args()

    root = args.root.resolve()
    if not root.is_dir():
        print(f"error: harness dist directory not found: {root}", file=sys.stderr)
        print("build it first: pnpm --filter @swarm/m3e-harness build", file=sys.stderr)
        return 2

    results_dir = args.results.resolve()

    def handler(*handler_args: object, **handler_kwargs: object) -> BenchHandler:
        return BenchHandler(*handler_args, directory=str(root), results_dir=results_dir, **handler_kwargs)

    server = ThreadingHTTPServer(("127.0.0.1", args.port), handler)
    print(f"serving {root} on http://127.0.0.1:{args.port} -> results in {results_dir}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
