#!/usr/bin/env python3
"""Run the playback harness in Playwright's WebKit build (supplementary only).

Usage: python run_webkit.py <harness-url>

Playwright's WebKit on Windows is a Playwright-built engine, not WKWebView and
not WebKitGTK. Results from this script are a supplementary signal only and
must never be recorded as WKWebView or WebKitGTK evidence (ADR-0004).

Requires ``pip install playwright`` and ``python -m playwright install webkit``.
The harness POSTs its own JSON to the spike server; this script only waits for
the run to finish and prints the page status.
"""

import sys

from playwright.sync_api import sync_playwright


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    url = sys.argv[1]
    with sync_playwright() as p:
        browser = p.webkit.launch(headless=True)
        page = browser.new_page()
        page.on("console", lambda m: print("console:", m.text))
        page.on("pageerror", lambda e: print("pageerror:", e))
        page.goto(url, wait_until="load")
        try:
            page.wait_for_function("document.title.startsWith('DONE')", timeout=300000)
            print("title:", page.title())
        except Exception as exc:  # noqa: BLE001 - report whichever wait failure occurred
            print("wait failed:", exc)
        print("status:", page.locator("#status").inner_text())
        browser.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
