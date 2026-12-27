#!/usr/bin/env python3
"""Generate the T0.4 playback test matrix with ffmpeg.

Every clip is 2 s, 160x90 at 10 fps, with a distinct audio tone per track so
tracks can be told apart. Intermediate streams are encoded once and remuxed
with ``-c copy`` into each container. Output goes to ``<out>`` (default:
``spikes/playback/out/media``): ``media/`` with the clips and ``matrix.json``
describing them. The generated files are scratch artefacts of the spike and
are not committed; only this script and the recorded results (ADR-0004) are.

Usage: python make_matrix.py [<out-dir>] [--ffmpeg <path>] [--ffprobe <path>]
"""

from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
from pathlib import Path

WIDTH, HEIGHT, FPS, DURATION = 160, 90, 10, 2

SRT = """1
00:00:00,200 --> 00:00:01,800
Swarm subtitle test line one
Second line of the cue

2
00:00:01,800 --> 00:00:02,000
End cue
"""

VTT = """WEBVTT

1
00:00:00.200 --> 00:00:01.800
Swarm subtitle test line one
Second line of the cue

2
00:00:01.800 --> 00:00:02.000
End cue
"""

ASS = """[Script Info]
ScriptType: v4.00+
PlayResX: 320
PlayResY: 180
WrapStyle: 0

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,0,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.20,0:00:01.80,Default,,0,0,0,,Swarm ASS subtitle test
"""

AUDIO_SPECS = {
    "aac": ("aac", "m4a", ["-c:a", "aac", "-b:a", "64k"], "eng", "English AAC", 440),
    "ac3": ("ac3", "ac3", ["-c:a", "ac3", "-b:a", "192k"], "spa", "Español AC-3", 660),
    "opus": ("opus", "opus", ["-c:a", "libopus", "-b:a", "48k"], "jpn", "日本語 Opus", 880),
}

VIDEO_SPECS = {
    "h264": ("mp4", "h264", [
        "-c:v", "libx264", "-profile:v", "baseline", "-level", "3.0",
        "-pix_fmt", "yuv420p", "-preset", "veryfast", "-crf", "28", "-g", str(FPS),
    ]),
    "hevc": ("mp4", "hevc", [
        "-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error",
        "-pix_fmt", "yuv420p", "-crf", "30", "-g", str(FPS), "-tag:v", "hvc1",
    ]),
    "vp9": ("webm", "vp9", [
        "-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8",
        "-b:v", "0", "-crf", "40", "-pix_fmt", "yuv420p", "-g", str(FPS),
    ]),
    "av1": ("webm", "av1", [
        "-c:v", "libsvtav1", "-preset", "12", "-crf", "45", "-pix_fmt", "yuv420p",
        "-g", str(FPS),
    ]),
}

MIME = {"mp4": "video/mp4", "mkv": "video/x-matroska", "webm": "video/webm"}
EXT = {"mp4": "mp4", "mkv": "mkv", "webm": "webm"}
FORMAT = {"mp4": "mp4", "mkv": "matroska", "webm": "webm"}


class Ffmpeg:
    def __init__(self, exe: str, probe: str) -> None:
        self.exe = exe
        self.probe = probe

    def run(self, args: list[str]) -> None:
        proc = subprocess.run(
            [self.exe, "-hide_banner", "-loglevel", "error", "-y", *args],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            raise RuntimeError(f"ffmpeg failed ({proc.returncode}): {' '.join(args)}\n{proc.stderr}")

    def version(self) -> str:
        proc = subprocess.run([self.exe, "-version"], capture_output=True, text=True, check=True)
        return proc.stdout.splitlines()[0]

    def streams(self, path: Path) -> list[dict[str, str]]:
        proc = subprocess.run(
            [self.probe, "-v", "error", "-show_entries",
             "stream=codec_type,codec_name:stream_tags=language,title,handler_name",
             "-of", "json", str(path)],
            capture_output=True, text=True, check=True,
        )
        return json.loads(proc.stdout).get("streams", [])


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("out", nargs="?", default=str(Path(__file__).resolve().parents[1] / "out"))
    parser.add_argument("--ffmpeg", default="ffmpeg")
    parser.add_argument("--ffprobe", default="ffprobe")
    args = parser.parse_args()

    ff = Ffmpeg(args.ffmpeg, args.ffprobe)
    out = Path(args.out).resolve()
    media = out / "media"
    work = out / "work"
    subs = out / "subs"
    for d in (media, work, subs):
        d.mkdir(parents=True, exist_ok=True)

    (work / "sample.srt").write_text(SRT, encoding="utf-8")
    (work / "sample.vtt").write_text(VTT, encoding="utf-8")
    (work / "sample.ass").write_text(ASS, encoding="utf-8")
    shutil.copyfile(work / "sample.vtt", subs / "en.vtt")

    # Video elementary streams, encoded once.
    video: dict[str, Path] = {}
    for name, (ext, _vcodec, codec_args) in VIDEO_SPECS.items():
        path = work / f"video-{name}.{ext}"
        ff.run(["-f", "lavfi", "-i", f"testsrc2=size={WIDTH}x{HEIGHT}:rate={FPS}:duration={DURATION}",
                *codec_args, "-an", "-f", ext, str(path)])
        video[name] = path

    # Audio streams, one per codec (language and tone differ per track).
    audio: dict[str, Path] = {}
    for name, (_acodec, ext, codec_args, _lang, _title, freq) in AUDIO_SPECS.items():
        path = work / f"audio-{name}.{ext}"
        ff.run(["-f", "lavfi", "-i", f"sine=frequency={freq}:sample_rate=48000:duration={DURATION}",
                *codec_args, "-ac", "2", str(path)])
        audio[name] = path

    clips: list[dict[str, object]] = []

    def mux(clip_id: str, container: str, vcodec: str, acodecs: list[str],
            kind: str, subtitle: str | None = None, external: str | None = None) -> None:
        dest = media / f"{clip_id}.{EXT[container]}"
        inputs: list[str] = ["-i", str(video[vcodec])]
        for codec in acodecs:
            inputs += ["-i", str(audio[codec])]
        sub_index = None
        if subtitle is not None:
            sub_index = 1 + len(acodecs)
            inputs += ["-i", str(work / f"sample.{subtitle}")]
        cmd = [*inputs, "-map", "0:v:0"]
        for i in range(len(acodecs)):
            cmd += ["-map", f"{i + 1}:a:0"]
        if sub_index is not None:
            cmd += ["-map", f"{sub_index}:s:0"]
        cmd += ["-c:v", "copy", "-c:a", "copy"]
        if sub_index is not None:
            if container == "mp4":
                cmd += ["-c:s", "mov_text"]
            elif container == "webm":
                cmd += ["-c:s", "webvtt"]
            elif subtitle == "ass":
                cmd += ["-c:s", "ass"]
            else:
                cmd += ["-c:s", "srt"]
        for i, codec in enumerate(acodecs):
            _a, _e, _args, lang, title, _f = AUDIO_SPECS[codec]
            cmd += ["-metadata:s:a:%d" % i, f"language={lang}",
                    "-metadata:s:a:%d" % i, f"title={title}"]
        if sub_index is not None:
            cmd += ["-metadata:s:s:0", "language=eng", "-metadata:s:s:0", "title=English subtitle"]
        if container == "mp4":
            cmd += ["-movflags", "+faststart"]
        cmd += ["-f", FORMAT[container], str(dest)]
        try:
            ff.run(cmd)
        except RuntimeError as exc:
            print(f"SKIP {clip_id}: {exc}", file=sys.stderr)
            return
        streams = ff.streams(dest)
        entry: dict[str, object] = {
            "id": clip_id,
            "container": container,
            "video": vcodec,
            "audio": "+".join(acodecs),
            "kind": kind,
            "file": f"media/{dest.name}",
            "mime": MIME[container],
            "bytes": dest.stat().st_size,
            "streams": [
                {
                    "type": s.get("codec_type"),
                    "codec": s.get("codec_name"),
                    "language": s.get("tags", {}).get("language"),
                    "title": s.get("tags", {}).get("title") or s.get("tags", {}).get("handler_name"),
                }
                for s in streams
            ],
        }
        if subtitle is not None:
            entry["subtitle"] = subtitle
        if external is not None:
            entry["externalSubs"] = external
        clips.append(entry)

    # 1. Codec matrix: MP4 and MKV can carry all four video and three audio
    # codecs; WebM only VP9/AV1 + Opus (spec-valid combinations).
    for container in ("mp4", "mkv"):
        for vcodec in ("h264", "hevc", "vp9", "av1"):
            for acodec in ("aac", "ac3", "opus"):
                external = "subs/en.vtt" if (vcodec, acodec) == ("h264", "aac") else None
                mux(f"{container}-{vcodec}-{acodec}", container, vcodec, [acodec], "codec",
                    external=external)
    for vcodec in ("vp9", "av1"):
        external = "subs/en.vtt" if vcodec == "vp9" else None
        mux(f"webm-{vcodec}-opus", "webm", vcodec, ["opus"], "codec", external=external)

    # 2. Multi-audio.
    mux("mp4-h264-multiaudio", "mp4", "h264", ["aac", "ac3"], "multi-audio")
    mux("mkv-h264-multiaudio", "mkv", "h264", ["aac", "ac3", "opus"], "multi-audio")

    # 3. Embedded subtitles (one per container / format).
    mux("mp4-h264-aac-embedded", "mp4", "h264", ["aac"], "embedded-subs", subtitle="srt")
    mux("mkv-h264-aac-embedded", "mkv", "h264", ["aac"], "embedded-subs", subtitle="srt")
    mux("mkv-h264-aac-embedded-ass", "mkv", "h264", ["aac"], "embedded-subs", subtitle="ass")
    mux("webm-vp9-opus-embedded", "webm", "vp9", ["opus"], "embedded-subs", subtitle="vtt")

    matrix = {
        "generatedBy": "spikes/playback/tools/make_matrix.py",
        "ffmpeg": ff.version(),
        "clip": {"width": WIDTH, "height": HEIGHT, "fps": FPS, "seconds": DURATION},
        "clips": clips,
    }
    (out / "matrix.json").write_text(json.dumps(matrix, indent=2, ensure_ascii=False) + "\n",
                                     encoding="utf-8")
    print(f"generated {len(clips)} clips in {media}")
    for c in clips:
        print(f"  {c['id']}: {c['bytes']} B, {len(c['streams'])} streams")
    return 0


if __name__ == "__main__":
    sys.exit(main())
