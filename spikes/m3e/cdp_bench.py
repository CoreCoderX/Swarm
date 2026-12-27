#!/usr/bin/env python3
"""Run the T0.6 harness in mobile-emulated Chromium with optional CPU throttling.

Chromium is driven through the DevTools protocol so the benchmark sees a phone
sized viewport, a high device pixel ratio and a throttled main thread while
software rasterization replaces a GPU. The harness posts its own results to the
bench server, so this script only navigates, waits for completion and reports.

Requires the ``websocket-client`` module (``pip install websocket-client``).

Usage:
  python cdp_bench.py --label chrome-cdp-cpu6 --cpu-rate 6
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

import websocket

CHROME_CANDIDATES = [
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
]


def find_browser(explicit: str | None) -> str:
    if explicit:
        return explicit
    for candidate in CHROME_CANDIDATES:
        if Path(candidate).is_file():
            return candidate
    for name in ("google-chrome", "chromium", "chromium-browser", "chrome"):
        found = shutil.which(name)
        if found:
            return found
    raise SystemExit("error: no Chromium based browser found; pass --browser")


class CdpSession:
    def __init__(self, ws_url: str) -> None:
        self.ws = websocket.create_connection(ws_url, timeout=60, suppress_origin=True)
        self.next_id = 0

    def call(self, method: str, params: dict[str, object] | None = None) -> dict[str, object]:
        self.next_id += 1
        message_id = self.next_id
        self.ws.send(json.dumps({"id": message_id, "method": method, "params": params or {}}))
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            raw = self.ws.recv()
            message = json.loads(raw)
            if message.get("id") == message_id:
                if "error" in message:
                    raise RuntimeError(f"{method} failed: {message['error']}")
                result = message.get("result", {})
                return result if isinstance(result, dict) else {}
        raise TimeoutError(f"{method} did not respond")

    def close(self) -> None:
        try:
            self.ws.close()
        except OSError:
            pass


def wait_for_page_target(port: int, deadline: float) -> str:
    url = f"http://127.0.0.1:{port}/json/list"
    while time.monotonic() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=2) as response:
                targets = json.loads(response.read().decode("utf-8"))
        except (urllib.error.URLError, TimeoutError, ConnectionError):
            time.sleep(0.3)
            continue
        for target in targets:
            if target.get("type") == "page" and target.get("webSocketDebuggerUrl"):
                return str(target["webSocketDebuggerUrl"])
        time.sleep(0.3)
    raise TimeoutError("browser did not expose a page target")


def evaluate(session: CdpSession, expression: str) -> str:
    result = session.call(
        "Runtime.evaluate",
        {"expression": expression, "returnByValue": True, "awaitPromise": False},
    )
    inner = result.get("result", {})
    if not isinstance(inner, dict):
        return ""
    value = inner.get("value", "")
    return value if isinstance(value, str) else ""


def main() -> int:
    parser = argparse.ArgumentParser(description="Drive the T0.6 harness through CDP.")
    parser.add_argument("--base-url", default="http://127.0.0.1:47951/")
    parser.add_argument("--label", default="chrome-cdp")
    parser.add_argument("--cpu-rate", type=float, default=6.0, help="CDP CPU throttling factor (1 disables)")
    parser.add_argument("--width", type=int, default=412)
    parser.add_argument("--height", type=int, default=915)
    parser.add_argument("--dpr", type=float, default=2.625)
    parser.add_argument("--warmup", type=int, default=800)
    parser.add_argument("--measure", type=int, default=4000)
    parser.add_argument("--settle", type=int, default=400)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--port", type=int, default=9223)
    parser.add_argument("--browser", default=None)
    parser.add_argument("--keep-open", action="store_true")
    args = parser.parse_args()

    browser = find_browser(args.browser)
    profile = Path(tempfile.mkdtemp(prefix="swarm-m3e-cdp-"))
    process = subprocess.Popen(
        [
            browser,
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--hide-scrollbars",
            f"--remote-debugging-port={args.port}",
            "--remote-allow-origins=*",
            f"--user-data-dir={profile}",
            "about:blank",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    session: CdpSession | None = None
    exit_code = 1
    try:
        ws_url = wait_for_page_target(args.port, time.monotonic() + 30)
        session = CdpSession(ws_url)
        session.call(
            "Emulation.setDeviceMetricsOverride",
            {
                "width": args.width,
                "height": args.height,
                "deviceScaleFactor": args.dpr,
                "mobile": True,
            },
        )
        if args.cpu_rate > 1:
            session.call("Emulation.setCPUThrottlingRate", {"rate": args.cpu_rate})
        session.call("Page.enable")
        bench_url = (
            f"{args.base_url.rstrip('/')}/?bench=1&label={args.label}"
            f"&warmup={args.warmup}&measure={args.measure}&settle={args.settle}"
        )
        session.call("Page.navigate", {"url": bench_url})
        print(f"navigated: {bench_url} (cpu rate {args.cpu_rate}, {args.width}x{args.height} @ {args.dpr})", flush=True)

        deadline = time.monotonic() + args.timeout
        state = ""
        last_report = 0.0
        while time.monotonic() < deadline:
            time.sleep(0.5)
            state = evaluate(session, "document.querySelector('[data-app]')?.dataset.bench ?? 'missing'")
            if state in ("done", "error"):
                break
            if time.monotonic() - last_report > 5:
                active = evaluate(
                    session,
                    "document.querySelector('[data-bench-stage]')?.getAttribute('data-active-scenario') ?? ''",
                )
                print(f"  state={state} active={active or '-'}", flush=True)
                last_report = time.monotonic()

        if state == "done":
            print("benchmark finished and results were posted", flush=True)
            exit_code = 0
        else:
            detail = evaluate(session, "document.querySelector('.bench__error')?.textContent ?? ''")
            print(f"benchmark did not finish: state={state} detail={detail}", file=sys.stderr)
    finally:
        if session is not None:
            session.close()
        if not args.keep_open:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
            shutil.rmtree(profile, ignore_errors=True)
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
