#!/usr/bin/env python3
"""Run the libmpv probe over every clip in the generated matrix.

Usage: python run_libmpv.py <out-dir> <libmpv-probe-exe> <base-url> <label>

``<out-dir>`` is the directory produced by ``make_matrix.py`` (contains
``matrix.json``). ``<base-url>`` is the token-prefixed URL served by the spike
server. The libmpv DLL directory must be on ``PATH``. Writes
``<out-dir>/results/<label>.json`` and prints a summary line per clip.
"""

import json
import subprocess
import sys
from pathlib import Path


def main() -> int:
    if len(sys.argv) != 5:
        print(__doc__, file=sys.stderr)
        return 2
    root = Path(sys.argv[1])
    exe = Path(sys.argv[2])
    base = sys.argv[3]
    label = sys.argv[4]
    matrix = json.loads((root / "matrix.json").read_text(encoding="utf-8"))
    clips = []
    env = {}
    for clip in matrix["clips"]:
        url = base + "/" + clip["file"]
        args = [str(exe), url]
        if clip.get("externalSubs"):
            args.append(base + "/" + clip["externalSubs"])
        proc = subprocess.run(args, capture_output=True, text=True, timeout=30, check=False)
        if proc.returncode != 0 or not proc.stdout.strip():
            clips.append(
                {"id": clip["id"], "probeError": proc.stderr.strip(), "returncode": proc.returncode}
            )
            print(f"{clip['id']:28s} ERROR {proc.stderr.strip()}", flush=True)
            continue
        rec = json.loads(proc.stdout.strip().splitlines()[-1])
        rec["id"] = clip["id"]
        rec["container"] = clip["container"]
        rec["video"] = clip["video"]
        rec["audio"] = clip["audio"]
        rec["kind"] = clip["kind"]
        env["mpvVersion"] = rec.get("mpvVersion")
        env["clientApiVersion"] = rec.get("clientApiVersion")
        clips.append(rec)
        tracks = ", ".join(
            f"{'*' if t['selected'] else ''}{t['type']}:{t['codec']}:{t['lang']}:{t['title']}"
            f"{'(ext)' if t['external'] else ''}"
            for t in rec.get("tracks", [])
        )
        print(
            f"{clip['id']:28s} loaded={rec['loaded']} played={rec['played']} "
            f"t={rec['timePos']} err={rec['error']} [{tracks}]",
            flush=True,
        )
    out = {"label": label, "env": env, "clips": clips}
    results = root / "results"
    results.mkdir(parents=True, exist_ok=True)
    (results / f"{label}.json").write_text(
        json.dumps(out, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print("wrote", results / f"{label}.json")
    return 0


if __name__ == "__main__":
    sys.exit(main())
