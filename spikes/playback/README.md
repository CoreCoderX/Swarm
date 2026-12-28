# T0.4 playback capability spike

Throwaway harnesses used to measure what each platform can play (ADR-0004).
Nothing here is production code. Generated media, build output, and raw result
JSON live under `spikes/playback/out/` (gitignored); the recorded results and
the decision live in `docs/adr/0004-playback-capabilities.md`.

## Layout

| Path        | Purpose                                                                  |
| ----------- | ------------------------------------------------------------------------ |
| `tools/`    | Matrix generator and result runners (Python 3.13)                        |
| `harness/`  | Browser harness (auto-runs the matrix, POSTs JSON back to the server)    |
| `server/`   | Standalone loopback Range server and harness host (Rust, no workspace)   |
| `webview2/` | WinForms WebView2 host for the harness (C#, .NET 9)                      |
| `android/`  | Android spike app: `WebViewActivity` and `Media3Activity` (Java, Gradle) |
| `libmpv/`   | Standalone Rust probe over the libmpv C client API (Windows)             |

## 1. Generate the matrix

```powershell
python spikes\playback\tools\make_matrix.py
```

Needs `ffmpeg` and `ffprobe` on `PATH` (or pass `--ffmpeg` / `--ffprobe`).
Writes 32 clips (2 s, 160×90, 10 fps) to `spikes/playback/out/media/`,
`subs/en.vtt`, and `out/matrix.json`. Total generated media is about 1.5 MB.

## 2. Start the loopback server

```powershell
cargo test -j 2 --manifest-path spikes\playback\server\Cargo.toml
cargo build -j 2 --release --manifest-path spikes\playback\server\Cargo.toml
.\spikes\playback\server\target\release\playback-spike-server.exe `
  --root spikes\playback\out --out spikes\playback\out --port 47821 --token t04spike
```

The server binds `127.0.0.1:47821`, serves the harness at
`http://127.0.0.1:47821/t04spike/harness.html?label=<label>`, serves media and
subtitles under the same token prefix with single-range `206`/`416` handling,
and writes POSTed results to `spikes/playback/out/results/<label>.json`.
It validates `Host` and rejects unknown tokens.

## 3. Run probes

**WebView2 (Windows):**

```powershell
dotnet build spikes\playback\webview2\WebView2Probe.csproj -c Release
.\spikes\playback\webview2\bin\Release\net9.0-windows\WebView2Probe.exe `
  "http://127.0.0.1:47821/t04spike/harness.html?label=webview2" "$env:TEMP\swarm-t04-wv2" 240
```

**Android WebView and Media3 (emulator or device):**

```powershell
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr"
Push-Location spikes\playback\android
.\gradlew.bat --no-daemon assembleDebug
Pop-Location
adb reverse tcp:47821 tcp:47821
adb install -r spikes\playback\android\app\build\outputs\apk\debug\app-debug.apk
adb shell am start -n dev.swarm.playbackspike/.WebViewActivity `
  --es url "http://127.0.0.1:47821/t04spike/harness.html?label=android-webview"
adb shell am start -n dev.swarm.playbackspike/.Media3Activity `
  --es base "http://127.0.0.1:47821/t04spike" --es label android-media3
```

`adb reverse` makes the host server reachable at `127.0.0.1:47821` from the
Android app. Each run writes its JSON to `spikes/playback/out/results/` (the
Media3 run also saves a copy under the app's external files directory).

**libmpv (Windows):**

Download `mpv-dev-x86_64-<date>-git-<sha>.7z` from
<https://github.com/shinchiro/mpv-winbuild-cmake/releases>, extract it, put its
directory on `PATH` (so `libmpv-2.dll` resolves), then:

```powershell
cargo build -j 2 --release --manifest-path spikes\playback\libmpv\Cargo.toml
$env:PATH = "<mpv-dev-dir>;$env:PATH"
python spikes\playback\tools\run_libmpv.py spikes\playback\out `
  spikes\playback\libmpv\target\release\libmpv-probe.exe `
  "http://127.0.0.1:47821/t04spike" libmpv-windows
```

The probe runs mpv with `vo=null`, `ao=null`, and `hwdec=no`, loads one clip
(and an external subtitle URL when `matrix.json` says so), plays until the
clock passes 0.5 s or the file ends, and prints the observed `track-list`.

**Playwright WebKit (supplementary only):**

```powershell
python -m pip install --target "$env:TEMP\pydeps" playwright==1.66.1
$env:PYTHONPATH = "$env:TEMP\pydeps"
python -m playwright install webkit
python spikes\playback\tools\run_webkit.py `
  "http://127.0.0.1:47821/t04spike/harness.html?label=webkit-pw"
```

This is Playwright's own WebKit build running on the Windows host. It is not
WKWebView and not WebKitGTK, so it is recorded only as a supplementary column
in ADR-0004.

## 4. Summarize results

```powershell
python spikes\playback\tools\summarize.py spikes\playback\out\results\webview2.json
```

`WebView2Probe.exe`, `Media3Activity`, and the harness send a label and write
one JSON file per run. The raw results are not committed; ADR-0004 carries the
condensed matrix and the exact environment versions.

## Human verification still needed

Run the harness in a real macOS WKWebView host and a Linux WebKitGTK host (for
example a small Tauri shell with the same server and `label=wkwebview` /
`label=webkitgtk`), plus a physical low-end Android device for both Android
activities. Compare `canPlayType`, per-clip playback, `audioTracks`, and
embedded `textTracks` against ADR-0004, then update the matrix there.
