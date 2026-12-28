# T0.6 - Material 3 Expressive shapes and motion spike

This directory holds the evidence and throwaway tooling for T0.6: a TypeScript
port of `androidx.graphics.shapes` (`RoundedPolygon` + `Morph`), golden
reference output generated from the canonical Kotlin library, and a Svelte 5
prototype that compares SVG, Canvas 2D and CSS `clip-path: path()` renderings of
the morphing loading indicator and wavy progress under `prefers-reduced-motion`.
The decision and measurements are recorded in
[`docs/adr/0006-m3e-shapes.md`](../../docs/adr/0006-m3e-shapes.md).

## Layout

| Path                                | Purpose                                                                                                                     |
| ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `reference/GenerateReference.java`  | Java program that drives `androidx.graphics.shapes` 1.1.0 and writes the golden geometry.                                   |
| `../../fixtures/m3e/reference.json` | Golden output: 9 normalized shapes and 8 morphs sampled at `t = 0, 0.25, 0.5, 0.75, 1`.                                     |
| `harness/`                          | Workspace package `@swarm/m3e-harness`: Svelte 5 + Vite prototypes, benchmark mode, reduced-motion behaviour.               |
| `bench_server.py`                   | Loopback static server for `harness/dist` and `POST /api/results` sink that stores payloads in `results/`.                  |
| `cdp_bench.py`                      | Drives headless Chromium through the DevTools protocol with a mobile viewport, software raster and optional CPU throttling. |
| `results/`                          | Raw benchmark payloads uploaded by the harness (valid runs and excluded exploratory runs, see below).                       |

The production port lives in `packages/ui/src/lib/shapes/` and is exported from
`@swarm/ui`; the harness imports it through the workspace link.

## Reference fixture

The golden file is generated from the published library, not from a hand-written
expectation:

- `androidx.graphics:graphics-shapes-android:1.1.0` AAR (127,379 bytes) from
  `https://dl.google.com/android/maven2/androidx/graphics/graphics-shapes-android/1.1.0/graphics-shapes-android-1.1.0.aar`;
  `classes.jar` inside it has SHA-256
  `3277C8A025ECB802083FC797F1E50C21D7B15D517C0A16CFAC83B4E59C5D0D2E`.
  1.1.0 is the latest release in the Google Maven metadata (checked 2026-12-28).
- `graphics-shapes-1.1.0-sources.jar` (63,807 bytes) from the same Maven
  directory; its `commonMain/androidx/graphics/shapes/*.kt` sources were the
  reference for the TypeScript port and tests (`RoundedPolygon.kt`, `Morph.kt`,
  `Cubic.kt`, `Point.kt`, `Utils.kt`, `Features.kt`, `FeatureDetector.kt`,
  `FeatureMapping.kt`, `FloatMapping.kt`, `PolygonMeasure.kt`,
  `CornerRounding.kt`, `Shapes.kt`, `SvgPathParser.kt`).
- Runtime jars from Maven: `kotlin-stdlib-2.0.21.jar` (1,747,660 bytes) and
  `collection-jvm-1.5.0.jar` (877,998 bytes).
- Shape recipes and the indeterminate/determinate sequences come from
  `androidx.compose.material3.MaterialShapes` and `LoadingIndicator` on
  `androidx-main`, fetched 2026-12-28:
  `compose/material3/material3/src/commonMain/kotlin/androidx/compose/material3/{MaterialShapes.kt,LoadingIndicator.kt}`.
  Default indeterminate order: SoftBurst, Cookie9Sided, Pentagon, Pill, Sunny,
  Cookie4Sided, Oval. Default determinate order: Circle (10 vertices, rotated by
  360/20 degrees in Compose) and SoftBurst. `GlobalRotationDurationMillis` is 4666.
- JDK 21 (`C:\Program Files\Android\Android Studio\jbr`) compiled and ran the
  generator. The generator models Compose's `Offset`/`Matrix` transform helpers
  as plain float math; every shape is built and normalized by the real library.

Regenerate (Windows classpath separator shown; use `:` elsewhere):

```powershell
javac -cp "classes.jar;kotlin-stdlib-2.0.21.jar;collection-jvm-1.5.0.jar" -d gen-out spikes/m3e/reference/GenerateReference.java
java -cp "gen-out;classes.jar;kotlin-stdlib-2.0.21.jar;collection-jvm-1.5.0.jar" GenerateReference fixtures/m3e/reference.json
```

The checked-in fixture has SHA-256
`6705406A729C507EE8DD2FCC1185F492F57150EDF15D8A6D2D346B0DBF45CB3E`; a clean
recompile and rerun reproduced these exact bytes on 2026-12-28.

| Shape       | Features | Cubics | Center `(x, y)`            |
| ----------- | -------- | ------ | -------------------------- |
| `circle`    | 20       | 11     | `(0.5040456, 0.5)`         |
| `square`    | 8        | 9      | `(0.5, 0.5)`               |
| `oval`      | 20       | 11     | `(0.50000006, 0.50000006)` |
| `pill`      | 20       | 13     | `(0.49999994, 0.5)`        |
| `pentagon`  | 10       | 11     | `(0.5, 0.5002369)`         |
| `sunny`     | 32       | 33     | `(0.5030948, 0.5)`         |
| `cookie4`   | 16       | 17     | `(0.500163, 0.5)`          |
| `cookie9`   | 36       | 19     | `(0.5, 0.5009827)`         |
| `softBurst` | 40       | 41     | `(0.49999994, 0.5)`        |

Morph match counts in the fixture (every sample of a morph has the same count):
`softBurst -> cookie9` 58, `cookie9 -> pentagon` 28, `pentagon -> pill` 22,
`pill -> sunny` 44, `sunny -> cookie4` 48, `cookie4 -> oval` 26,
`oval -> softBurst` 50, `circle -> softBurst` 50.

## TypeScript port

`packages/ui/src/lib/shapes/` (see headers for the AOSP Apache-2.0 attribution):

| Module              | Ported from                                           | Notes                                                                                                                      |
| ------------------- | ----------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `math.ts`           | `Utils.kt`, `Point.kt`                                | Points, interpolation, wrap-aware modulo, collinearity, convexity, epsilons.                                               |
| `cubic.ts`          | `Cubic.kt`                                            | Straight lines, circular arcs, sampling, bounds, split, reverse, transform, in-place `setInterpolated`.                    |
| `features.ts`       | `Features.kt`                                         | Edge and convex/concave corner features, transform, reverse.                                                               |
| `roundedPolygon.ts` | `RoundedPolygon.kt`, `CornerRounding.kt`, `Shapes.kt` | `fromNumVertices`, `fromVertices`, `fromFeatures`, `circle`, `rectangle`, `star`, `pill`, transform, `normalized`, bounds. |
| `measure.ts`        | `PolygonMeasure.kt`                                   | `MeasuredPolygon`, `MeasuredCubic`, `LengthMeasurer` (three-chord arc-length approximation).                               |
| `mapping.ts`        | `FeatureMapping.kt`, `FloatMapping.kt`                | Greedy non-crossing corner matching, `DoubleMapper`, piecewise-linear wrapping map.                                        |
| `morph.ts`          | `Morph.kt`                                            | `Morph.match`, `asCubics`, allocation-free `forEachCubic`, bounds.                                                         |
| `materialShapes.ts` | `MaterialShapes.kt` recipes                           | `createMaterialShapes()` for the 9 reference shapes, loading orders, `buildMorphSequence`.                                 |
| `svgPath.ts`        | new helper                                            | Closed cubic outline to an SVG `d` string with optional coordinate mapping.                                                |

Intentionally out of scope for T0.6 (not needed by the Material 3 loading and
progress shapes, so not ported): `pillStar`, `FeatureDetector` (feature detection
from arbitrary cubics), `SvgPathParser`, ignorable features, polygon validation
helpers, and the remaining 26 Material shape recipes. The seven loading shapes
and circle/rectangle use only the ported subset.

Tests (`packages/ui/src/lib/shapes/shapes.test.ts`, run with
`pnpm --filter @swarm/ui test`) compare every feature, cubic, center, bounds and
max bounds of the 9 shapes, and every sampled cubic of the 8 morphs, against
`fixtures/m3e/reference.json`. Kotlin computes in float32 and the port in
float64; the largest observed coordinate deviation is about 1.1e-6, and the
suite asserts `1e-5` (about 0.001% of the normalized shape size) while requiring
exact feature and cubic counts. Local result 2026-12-28: 2 test files, 36 tests
passed. `pnpm --filter @swarm/ui typecheck` passes.

## Prototype harness

`spikes/m3e/harness` is a workspace package with Svelte 5.63.0, Vite 8.4.6 and
svelte-check 4.8.2 (all already in the lockfile; the harness added no new
external dependency). Components:

- `MorphingLoader.svelte` - indeterminate seven-shape loader. Renderers:
  `svg` (`<path d>` rebuilt per frame), `canvas` (2D context, reused `Cubic` via
  `Morph.forEachCubic`), `clip-path` (`clip-path: path()` on a solid `div`). A
  rotator wrapper applies the global rotation. Reduced motion renders one
  static SoftBurst path and schedules no animation frame.
- `WavyProgress.svelte` - determinate wavy progress: track and fill bands
  around a sine centre line, fill clipped to 62%. Renderers: `svg` (`<path d>`
  plus `<clipPath>` rect) and `canvas` (2D context and `rect` clip). Reduced
  motion renders flat rounded rects.
- `App.svelte` - demo grid or auto-running benchmark (`?bench=1`). Tracks
  `matchMedia('(prefers-reduced-motion: reduce)')` live, including `change`
  events.

The prototype cadence is simplified relative to Compose: one morph per
714 ms (7 morphs over a 5 s loop, smoothstep-eased) and a linear half turn per
4666 ms in the same requestAnimationFrame loop. The rotation update is part of
the measured prototype cost; moving rotation to a CSS animation on the
compositor is a production option noted in the ADR.

### Run locally

```powershell
pnpm install
pnpm --filter @swarm/m3e-harness build
python spikes/m3e/bench_server.py --port 47951   # serves dist/ and stores results/
# open http://127.0.0.1:47951/ for the live demo
```

Query parameters: `bench=1` runs all scenarios; `label=<name>` names the saved
payload; `warmup`, `measure` and `settle` are milliseconds (defaults 800 / 4000
/ 400; the Android runs used warmup 1500 and settle 5000). The harness POSTs
one JSON payload to `/api/results?label=...`; the server stores it as
`results/<UTC timestamp>-<label>.json`. Bench mode keeps animations running even
when the host requests reduced motion and records the real media-query value in
the payload.

Reduced-motion check on desktop Chrome/Edge (no extra tooling):

```powershell
& "C:\Program Files\Google\Chrome\Application\chrome.exe" --headless=new --disable-gpu --force-prefers-reduced-motion --virtual-time-budget=1500 --dump-dom "http://127.0.0.1:47951/" | Select-String "data-reduced-motion"
```

Observed 2026-12-28 with Chrome 159: the normal page has
`data-app="m3e-harness" data-reduced-motion="animated" data-bench="off"` and
components with `data-renderer="svg|canvas|clip-path"` /
`data-renderer="svg|canvas"`; with `--force-prefers-reduced-motion` the app
reports `data-reduced-motion="static"` and all five components report
`data-renderer="static" data-reduced-motion="static"`. Screenshots of both modes
were inspected (normal: animated SoftBurst snapshot and wavy bands; reduced:
three identical static SoftBurst shapes and flat 62% bars).

### Host benchmark via CDP

`cdp_bench.py` needs `websocket-client` (`pip install websocket-client`). It
launches headless Chrome with `--disable-gpu` (software raster), emulates a
412x915 viewport at DPR 2.625, optionally throttles the main thread through
`Emulation.setCPUThrottlingRate`, navigates to the harness and waits for the
payload to be stored:

```powershell
python spikes/m3e/cdp_bench.py --label chrome-cdp-cpu1-software --cpu-rate 1 --timeout 180
python spikes/m3e/cdp_bench.py --label chrome-cdp-cpu6-software --cpu-rate 6 --timeout 240
python spikes/m3e/cdp_bench.py --label chrome-cdp-cpu20-software --cpu-rate 20 --timeout 240
```

### Android WebView benchmark

The harness reuses the T0.4 WebView host in `spikes/playback/android`
(`dev.swarm.playbackspike/.WebViewActivity`, which loads a `url` string extra).
Build the APK with `gradlew.bat --no-daemon assembleDebug` in
`spikes/playback/android`, start an emulator or connect a device, then:

```powershell
adb reverse tcp:47951 tcp:47951
adb install -r spikes/playback/android/app/build/outputs/apk/debug/app-debug.apk
adb shell svc power stayon true
adb shell am start -n dev.swarm.playbackspike/.WebViewActivity --es url "'http://127.0.0.1:47951/?bench=1&label=<label>&measure=4000&warmup=1500&settle=5000'"
```

Single-quote the URL inside the `am start` argument so the device shell keeps
the `&` query separators. The emulator used for the recorded run is AVD
`Medium_Phone_API_36.1`: Android 16 (build `BE4B.251210.005`), 4 vCPU, 4 GB RAM,
1080x2400 at 420 dpi (CSS viewport 411x914, DPR 2.625), 60 Hz display,
`-gpu swiftshader_indirect`, `-no-window -no-audio -no-boot-anim -no-snapshot`,
system WebView `134.0.6998.135`. A mid-run screenshot confirmed the Canvas
loader rendered a morphed pentagon inside the WebView.

## Measurements

All payloads are committed under `results/`. `render avg` is the mean
JavaScript time per component sample (shape sampling plus path/style update); it
excludes paint, rasterization and compositing.

### Valid runs

**Chrome 159 headless, mobile-emulated 412x915 @ 2.625, software raster,
60 Hz** (`20261227T210852Z-chrome-cdp-cpu1-software.json`, CPU 1x):

| Scenario           | fps   | p95 ms | max ms | >25 ms | render avg ms |
| ------------------ | ----- | ------ | ------ | ------ | ------------- |
| `loader-svg`       | 60.00 | 16.8   | 16.8   | 0      | 0.197         |
| `loader-canvas`    | 60.00 | 16.7   | 16.8   | 0      | 0.148         |
| `loader-clip-path` | 60.00 | 16.8   | 16.8   | 0      | 0.211         |
| `wavy-svg`         | 60.00 | 16.7   | 16.8   | 0      | 0.270         |
| `wavy-canvas`      | 60.00 | 16.8   | 16.8   | 0      | 0.169         |
| `combined-svg`     | 60.00 | 16.8   | 16.8   | 0      | 0.193         |

**Same, CPU throttled 6x** (`20261227T210625Z-chrome-cdp-cpu6-software.json`):
all scenarios held 60.00 fps (p95 16.7-16.8 ms, zero frames over 25 ms) except
`combined-svg` at 59.76 fps (p95 16.8 ms, one frame over 25 ms, max 33.4 ms).
Render averages: `loader-svg` 1.212, `loader-canvas` 0.747,
`loader-clip-path` 1.017, `wavy-svg` 1.409, `wavy-canvas` 0.893,
`combined-svg` 1.163 ms.

**Same, CPU throttled 20x** (`20261227T210821Z-chrome-cdp-cpu20-software.json`):
every scenario falls below 25 fps, the deliberate saturation point:

| Scenario           | fps   | p95 ms | render avg ms | render p95 ms |
| ------------------ | ----- | ------ | ------------- | ------------- |
| `loader-svg`       | 22.66 | 66.7   | 9.730         | 16.8          |
| `loader-canvas`    | 21.66 | 99.9   | 5.546         | 12.8          |
| `loader-clip-path` | 19.67 | 99.9   | 8.611         | 17.6          |
| `wavy-svg`         | 23.15 | 83.3   | 10.273        | 21.8          |
| `wavy-canvas`      | 21.16 | 66.8   | 6.067         | 11.8          |
| `combined-svg`     | 14.63 | 116.7  | 8.518         | 20.4          |

At this saturation point Canvas 2D costs roughly 40-45% less main-thread time
than the SVG path and clip-path variants per scenario, and the clipping
variants are slowest or tied with SVG.

**Windows host Chrome 159 headless, unthrottled**
(`20261227T205810Z-chrome-headless.json`, 762x484, DPR 1, rAF at ~143.6 Hz):
all six scenarios 143.35-143.61 fps, p95 7.1 ms, max 7.7-14.1 ms, zero frames
over 25 ms, render avg 0.092-0.310 ms. This only shows the JS cost is
negligible when the compositor is fast; it is not a phone measurement.

**Android emulator, 4 vCPU / 4 GB, SwiftShader software GPU, WebView 134**
(`20261227T210539Z-android-emulator-swiftshader-4core-settled.json`, settle
5000 / warmup 1500 / measure 4000 ms, viewport 411x914, DPR 2.625):

| Scenario           | fps   | p50 ms | p95 ms | p99 ms | max ms | >25 ms | >50 ms | render avg ms |
| ------------------ | ----- | ------ | ------ | ------ | ------ | ------ | ------ | ------------- |
| `loader-svg`       | 56.75 | 16.7   | 16.8   | 33.4   | 50.1   | 11     | 1      | 0.362         |
| `loader-canvas`    | 55.02 | 16.7   | 33.3   | 33.4   | 66.6   | 18     | 1      | 0.273         |
| `loader-clip-path` | 55.00 | 16.7   | 33.3   | 50.0   | 83.3   | 15     | 1      | 0.395         |
| `wavy-svg`         | 50.75 | 16.7   | 33.4   | 33.4   | 66.6   | 35     | 1      | 0.651         |
| `wavy-canvas`      | 55.00 | 16.7   | 33.3   | 33.4   | 33.4   | 20     | 0      | 0.441         |
| `combined-svg`     | 45.56 | 16.7   | 33.4   | 33.5   | 33.5   | 58     | 0      | 0.439         |

`combined-svg` has two components per frame, so its per-frame JS cost is about
0.88 ms. The emulator is a software-rasterized proxy, not the target low-end
phone: single-component scenarios land at 51-57 fps, the combined SVG scene at
45.6 fps, and ordering between SVG and Canvas on the three loader variants is
within noise. It does not demonstrate sustained 60 fps on hardware.

### Excluded exploratory runs (kept for transparency)

- `20261227T205950Z-android-emulator-swiftshader.json`: emulator started with
  2 vCPU / 2 GB. Android's "System UI isn't responding" ANR dialog appeared
  during the third scenario, and before the results table was wrapped in a
  scroll container the bench mode widened the WebView viewport to 723x1607.
  Invalid comparison; discarded.
- `20261227T210306Z-android-emulator-swiftshader-4core.json`: 4 vCPU emulator
  immediately after cold boot without a settle delay; the first scenario
  (`loader-svg`) recorded two frames with a 13 s cold-start stall. Discarded;
  the harness gained the `settle` delay and the settled rerun above was used.

## Human verification still required

1. Build the harness (`pnpm --filter @swarm/m3e-harness build`), run
   `bench_server.py`, expose it to a physical low-end Android device (USB
   `adb reverse tcp:47951 tcp:47951`, or serve on the LAN and allow cleartext for
   the spike APK), and open the benchmark URL with `label=low-end-<device>` and
   `measure=10000&warmup=2000&settle=5000`.
2. Acceptance target for the production Canvas renderer: `loader-canvas` and a
   Canvas combined scene sustain 60 fps on the target device (proposed threshold:
   reported fps >= 58, p95 <= 17.5 ms, zero intervals > 50 ms over a 10 s run).
   If the target device cannot hold that, record the device and numbers and
   apply the documented 30 fps fallback from ADR-0006 (render the morph every
   second vsync while rotation stays smooth via CSS/compositor).
3. Toggle the device's reduce-motion accessibility setting ("Remove animations"
   on Android) and reload `http://127.0.0.1:47951/`: the loader must show a
   static SoftBurst (no rotation or morph) and the progress a flat 62% bar,
   with `data-reduced-motion="static"` in the DOM (inspect via
   `adb shell` is not available for WebView; visual check plus the desktop DOM
   check above).
4. Repeat the desktop harness in Tauri's WebView2 (Windows) and, when hardware
   is available, WKWebView (macOS) and WebKitGTK (Linux). Only Chrome 159 and
   Android WebView 134 were exercised here.

## Cleanup notes

`spikes/m3e/harness/dist/`, the Gradle build output under
`spikes/playback/android/**/build/` and `node_modules/` are ignored. Temporary
files used while producing the fixture (`%TEMP%\swarm-t06`: downloaded jars,
Kotlin sources, compiled generator, emulator log and screenshots) are not part
of the repository and were removed at the end of T0.6.
