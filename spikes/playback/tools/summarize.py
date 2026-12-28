#!/usr/bin/env python3
"""Print a one-line summary for each clip in browser-harness result files.

Usage: python summarize.py <result.json> [<result.json> ...]
"""

import json
import sys
from pathlib import Path


def main() -> int:
    for arg in sys.argv[1:]:
        data = json.loads(Path(arg).read_text(encoding="utf-8"))
        env = data.get("env", {})
        print(
            f"### {arg} label={data.get('label')} clips={len(data.get('clips', []))} "
            f"finished={data.get('finishedAt')} post={data.get('postStatus')}"
        )
        if "fatal" in data:
            print("FATAL", data["fatal"])
        print("UA:", env.get("userAgent"))
        print("canPlayType:", {k: v for k, v in env.get("canPlayType", {}).items() if v})
        for c in data.get("clips", []):
            if "harnessError" in c:
                print(f"{c['id']:28s} HARNESS ERROR {c['harnessError']}")
                continue
            q = c.get("quality") or {}
            frames = q.get("totalVideoFrames", q.get("webkitDecodedFrameCount"))
            audio = c.get("audioTracks") or {}
            at = f"{audio.get('length')}" if audio.get("supported") else "unsup"
            emb = c.get("embeddedTextTracks") or []
            emb_s = (
                ",".join(f"{t.get('kind')}:{t.get('language')}:cues={t.get('cues')}" for t in emb)
                or "-"
            )
            ext = c.get("externalSubsResult")
            ext_s = f"cues={ext.get('cueCount')},mode={ext.get('mode')}" if ext else "-"
            sw = c.get("audioTrackSwitch")
            sw_s = ""
            if sw:
                after = sw.get("after") or []
                sw_s = (
                    f" switch={sw.get('switched')} {sw.get('reason', '')} "
                    f"{[x.get('enabled') for x in after]}"
                )
            err = c.get("error")
            px = c.get("pixel") or {}
            px_s = f"{px.get('nonBlack')}/{px.get('total')}" if px else "-"
            print(
                f"{c['id']:28s} meta={c.get('metadataEvent')} play={c.get('played')} "
                f"t={c.get('currentTime')} frames={frames} "
                f"a={c.get('audioDecodedBytes')} v={c.get('videoDecodedBytes')} px={px_s} "
                f"at={at} emb=[{emb_s}] ext={ext_s} err={err}{sw_s}"
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
