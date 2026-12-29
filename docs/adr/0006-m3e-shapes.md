# ADR-0006: Port graphics-shapes to TypeScript and render M3E motion with Canvas 2D

- **Status:** Accepted (physical low-end device acceptance pending, see
  Consequences)
- **Date:** 2026-12-28
- **Deciders:** Engineering agent (spike measurements and recommendation);
  project owner (device verification)
- **Related tasks:** T0.6; follow-ups T2.1 (`@swarm/ui` foundations), T2.2
  (progress and loading indicator components), T4.3 (search loading state)
- **Related ADRs:** ADR-0001 (foundations and tooling baseline); TASK.md §4
  Material 3 Expressive research notes; AGENTS.md §4 and §9

## Context

T0.6 asks Swarm to settle how Material 3 Expressive (M3E) shape animation is
implemented and rendered before the design system is built:

- port `RoundedPolygon` + `Morph` to TypeScript, or to WASM from Rust if
  measurements show it is faster;
- prove the port with unit tests against reference output from Kotlin's
  `androidx.graphics.shapes`;
- prototype the morphing loading indicator and wavy progress with Svelte 5 and
  Canvas/SVG, and test on a low-end Android WebView;
- accept sustained 60 fps (or document a fallback to 30 fps) on the target
  low-end device, require `prefers-reduced-motion` to produce a static
  alternative, and record whether SVG path, Canvas or CSS `clip-path` is used.

The canonical engine is `androidx.graphics:graphics-shapes-android:1.1.0`
(Apache-2.0, Google Maven; 1.1.0 is the newest version in the Google Maven
metadata). The M3E `MaterialShapes` recipes and loading-indicator sequences come
from `androidx.compose.material3` on `androidx-main` (fetched 2026-12-28): the
default indeterminate loading indicator loops through seven shapes (SoftBurst,
Cookie9Sided, Pentagon, Pill, Sunny, Cookie4Sided, Oval) and the wavy linear
indicator is the long-running progress treatment. The prototype runs in the
same WebView family the app targets: Android WebView (Chromium), WebView2
(Chromium) and, on macOS/Linux, WKWebView/WebKitGTK (WebKit).

Environment constraints for this spike: Windows 11, AMD Ryzen 7 8845HS
(8 cores/16 threads), 16 GB RAM, Chrome 159, JDK 21 from Android Studio, and
Android Emulator AVD `Medium_Phone_API_36.1` (Android 16, WebView
134.0.6998.135) with `-gpu swiftshader_indirect` (software GPU). No physical
low-end Android device, WKWebView host or WebKitGTK host was available.

### Reference fixture

`spikes/m3e/reference/GenerateReference.java` drives the published AAR
(`classes.jar` extracted, SHA-256
`3277C8A025ECB802083FC797F1E50C21D7B15D517C0A16CFAC83B4E59C5D0D2E`) with
`kotlin-stdlib-2.0.21` and `collection-jvm-1.5.0` and writes
`fixtures/m3e/reference.json` (223,014 bytes, SHA-256
`6705406A729C507EE8DD2FCC1185F492F57150EDF15D8A6D2D346B0DBF45CB3E`). It
contains nine normalized shapes (the seven loading shapes plus `circle` and
`square`) with centers, bounds, max bounds, features and cubics, and eight
morphs sampled at `t = 0, 0.25, 0.5, 0.75, 1` (the seven cyclic loader pairs plus
`circle -> softBurst`). A clean recompile and rerun reproduced the fixture
byte-for-byte. Compose `Offset`/`Matrix` helpers are modelled as float math in
the generator; all shape construction, normalization, feature mapping and
morphing are the real library calls.

## Options considered

### Shape engine: Option A - TypeScript port (chosen)

Port the needed subset of `androidx.graphics.shapes` to strict TypeScript in
`packages/ui/src/lib/shapes/` with no new runtime dependency. The output is
compared against the Kotlin reference in vitest. Costs: manual port to maintain
against upstream changes, float32-vs-float64 rounding tolerances in tests, and a
deliberately partial API (no `pillStar`, `FeatureDetector`, `SvgPathParser`,
ignorable features, validation helpers or the other 26 Material recipes).
Benefit: one language and build for the UI, zero runtime dependencies, and
per-frame geometry work that runs directly against Canvas/DOM APIs.

### Shape engine: Option B - Rust compiled to WASM

A Rust crate could mirror the Kotlin engine, compile to WASM and be called from
`@swarm/ui` with typed bindings. It would add a second implementation of the
geometry (Rust + existing TypeScript path helpers), a wasm build step and
toolchain to the UI pipeline, a binary payload loaded by the SPA, and a JS/WASM
boundary crossed every frame for path sampling or vertex buffers. The measured
JavaScript render cost is 0.09-1.41 ms per frame in every non-saturated profile
(see the table below), well inside the 16.7 ms 60 fps budget, so the rewrite
and toolchain cost buys nothing measurable for the loading indicator or wavy
progress. Rejected.

### Renderer: Option A - SVG `<path d>` updated per frame

Build the `d` string (or DOM path calls) for the matched cubic pairs each frame
and let SVG rasterize the filled path; rotate via CSS transform. Resolution
independent and easy to inspect, and the natural renderer for a static
reduced-motion fallback. Costs measured in the harness: JS path string building
plus attribute writes are the highest or tied-highest main-thread cost, and the
layout/paint pipeline has to re-parse the path each frame. Scored second.

### Renderer: Option B - Canvas 2D (chosen)

Size a canvas backing store to `cssSize * min(devicePixelRatio, 3)`, reuse one
`Cubic` and call `Morph.forEachCubic(progress, reusable, callback)`, then
`ctx.bezierCurveTo`/`ctx.fill` (or `ctx.clip` for the wavy progress fill). No
per-frame path string or DOM attribute parsing. Costs: backing-store and DPR
management, and the shape is raster rather than a DOM node (acceptable for a
decorative indicator that carries ARIA on its wrapper). In the saturation
profile Canvas 2D had the lowest main-thread cost in every scenario.
Chosen.

### Renderer: Option C - CSS `clip-path: path()`

Animate `clip-path: path('M...')` on a solid element via inline style. This
still builds the same path string per frame as SVG (plus a CSS parser pass), and
in the exploratory emulator run it produced the lowest frame rate of the loader
variants. It has the same CSSOM/API surface caveats across WebViews, no
compositor-only fast path when the path itself changes each frame, and no
advantage over Canvas. Rejected.

### Measured comparison

Harness scenarios (renderer, 144 px loader or 320x64 wavy progress): all runs
measure 4 s of rAF intervals after warmup; `render avg` is JS time per component
sample, excluding paint/raster/compositing. Raw payloads are committed under
`spikes/m3e/results/` and linked in the Evidence section.

| Scenario (render avg ms) | Chrome 159 CDP 412x915 \@2.625 software, CPU 1x | Same, CPU 6x | Same, CPU 20x | Android emulator WebView 134 SwiftShader 4 vCPU | Chrome 159 headless unthrottled |
| ------------------------ | ----------------------------------------------- | ------------ | ------------- | ----------------------------------------------- | ------------------------------- |
| `loader-svg`             | 60.0 fps / 0.197                                | 60.0 / 1.212 | 22.7 / 9.730  | 56.8 / 0.362                                    | 143.4 / 0.214                   |
| `loader-canvas`          | 60.0 / 0.148                                    | 60.0 / 0.747 | 21.7 / 5.546  | 55.0 / 0.273                                    | 143.6 / 0.092                   |
| `loader-clip-path`       | 60.0 / 0.211                                    | 60.0 / 1.017 | 19.7 / 8.611  | 55.0 / 0.395                                    | 143.6 / 0.202                   |
| `wavy-svg`               | 60.0 / 0.270                                    | 60.0 / 1.409 | 23.2 / 10.273 | 50.8 / 0.651                                    | 143.6 / 0.310                   |
| `wavy-canvas`            | 60.0 / 0.169                                    | 60.0 / 0.893 | 21.2 / 6.067  | 55.0 / 0.441                                    | 143.6 / 0.153                   |
| `combined-svg`           | 60.0 / 0.193                                    | 59.8 / 1.163 | 14.6 / 8.518  | 45.6 / 0.439 per component                      | 143.6 / 0.235                   |

The CDP runs use `--disable-gpu` (software raster) with a 412x915 viewport at
DPR 2.625 and real-time 60 Hz rAF; CPU throttling scales the renderer main
thread (`Emulation.setCPUThrottlingRate`). At 1x and 6x all scenarios hold 60
fps (6x `combined-svg`: one 33.4 ms interval, 59.76 fps). At 20x every scenario
saturates below 25 fps; that profile is not a target device, it exposes the
relative JS cost: Canvas is about 40-45% cheaper per frame than the SVG path
and clip-path variants, and `combined-svg` is worst. The unthrottled headless
run only shows JS cost is negligible when the compositor is fast.

The emulator run (settle 5 s, warmup 1.5 s, 60 Hz display, 411x914 CSS viewport
at DPR 2.625, SwiftShader, system WebView 134) is the closest available proxy
for the Android WebView target: single-component scenarios reach 51-57 fps with
p95 16.8-33.4 ms, `wavy-canvas` has no interval above 50 ms, and the combined
SVG scene reaches 45.6 fps. Ordering between SVG, Canvas and clip-path on the
single loader is within noise there; software rasterization dominates, and the
emulator does **not** demonstrate sustained 60 fps. Two earlier exploratory
emulator runs were discarded (2 vCPU run hit a System UI ANR dialog and
viewport widening; cold-start 4 vCPU run stalled 13 s in its first scenario);
both payloads are kept in `results/` and explained in `spikes/m3e/README.md`.

## Decision

1. **Port the engine to TypeScript.** `packages/ui/src/lib/shapes/` implements
   the geometry, measurement (`LengthMeasurer` with three-chord arc
   approximation), feature mapping, `DoubleMapper`, `Morph` matching/sampling,
   the Material shape recipes and an SVG path serializer, exported from
   `@swarm/ui`. No WASM build is added and no runtime dependency is introduced.
   The Kotlin sources are not vendored; files carry an Apache-2.0 AOSP
   attribution header. `fixtures/m3e/reference.json` and the Java generator are
   committed so the golden output can be regenerated and audited.
2. **Test against Kotlin.** Vitest compares feature kinds and convexity, every
   cubic and bounds coordinate of the nine shapes, and every sampled cubic of
   the eight morphs, with exact feature/cubic counts. Kotlin computes in
   float32 and the port in float64; the largest observed deviation is about
   1.1e-6 on normalized coordinates and the test threshold is `1e-5`.
3. **Use Canvas 2D for the animated loader and wavy progress.** Build `Morph`
   objects once per shape pair (cache the sequence, as Compose does), sample
   allocation-free with `forEachCubic` into one reusable `Cubic`, size the
   backing store by `min(devicePixelRatio, 3)`, and trace cubics with
   `bezierCurveTo`. Draw the wavy progress band directly in the 2D context and
   clip the fill with `rect`. The production rotation should be a CSS animation
   on the compositor rather than per-frame JS (the prototype updates rotation
   in JS and those numbers are included above, so production cost is lower).
4. **Use SVG `<path>` for static and non-animated states.** Under
   `prefers-reduced-motion: reduce` the loader renders one static SoftBurst path
   and the progress a flat rounded bar, built once with `cubicsToSvgPath`; no
   rAF loop is scheduled. The harness listens to media-query `change` events, so
   toggling the OS setting switches live. CSS `clip-path: path()` is not used.
5. **Keep 60 fps as the acceptance target with a documented 30 fps fallback.**
   Prototype acceptance criteria for the physical low-end Android device:
   `loader-canvas` and a Canvas combined scene run a 10 s measurement at
   > = 58 fps, p95 <= 17.5 ms and zero intervals > 50 ms. If the target device
   > cannot hold that, T2.1/T2.2 implement the fallback: render the morph on
   > every second vsync (30 fps) while rotation stays smooth on the compositor,
   > and record the device, settings and measured numbers in a follow-up ADR
   > entry. Until the physical-device run is done, T0.6 stays `Needs human
verification`.
6. **Scope limits.** The prototype validates the indeterminate loader and a
   sine-band wavy progress, not pixel parity with Compose's wavy progress
   drawing. The determinate loader is represented by `DETERMINATE_LOADING_ORDER`
   and the `circle -> softBurst` morph; Compose pre-rotates the circle by
   360/20 degrees, which T2.2 must apply. `pillStar`, feature detection from
   arbitrary cubics, the SVG path parser, ignorable features and the remaining
   Material shapes are intentionally not ported in T0.6.

## Consequences

- **Positive:** one strict-TypeScript engine verified against the canonical
  library to ~1e-6 on the shapes the UI needs; zero new runtime dependencies;
  Canvas 2D has the lowest measured main-thread cost and avoids per-frame path
  parsing; static reduced-motion paths reuse the SVG serializer; the reference
  fixture and generator make future `graphics-shapes` upgrades auditable.
- **Negative / costs:** the port is a maintained subset; upstream API changes
  are manual work. Float rounding needs a small test tolerance. Canvas requires
  DPR/backing-store handling and keeps the shape out of the DOM (decorative
  ARIA stays on the wrapper). The wavy prototype is an approximation and the
  determinate loader is not prototyped. `@swarm/ui` now includes spike-derived
  code that T2.1 must finish integrating (tokens, component API, caching).
- **Not verified:** sustained 60 fps (or the 30 fps fallback) on a physical
  low-end Android device; WebView2, WKWebView and WebKitGTK rendering and
  performance; `prefers-reduced-motion` on Android WebView (desktop Chrome 159
  was verified via `--force-prefers-reduced-motion` DOM dump and screenshots);
  Canvas paint/raster cost on real mobile GPUs; the determinate indicator.
- **Follow-ups:** T2.1 consumes the shape library and tokens; T2.2 builds the
  progress (linear flat/wavy, circular) and morphing loading indicator
  components with Canvas + static SVG reduced-motion alternatives, compositor
  rotation, sequence caching and the 30 fps fallback behind a measured switch;
  T4.3 uses the loading indicator in search states. Human verification steps
  are in `spikes/m3e/README.md` ("Human verification still required"); record
  the device result in PROGRESS.md and, if needed, a new ADR.

## Evidence and sources

- Library artifacts: `graphics-shapes-android-1.1.0.aar` (127,379 bytes) and
  `graphics-shapes-1.1.0-sources.jar` (63,807 bytes) from
  `https://dl.google.com/android/maven2/androidx/graphics/`;
  `kotlin-stdlib-2.0.21.jar` from Maven Central; `collection-jvm-1.5.0.jar` from
  Google Maven. Sources consulted: `RoundedPolygon.kt`, `Morph.kt`, `Cubic.kt`,
  `Point.kt`, `Utils.kt`, `Features.kt`, `FeatureMapping.kt`, `FloatMapping.kt`,
  `PolygonMeasure.kt`, `CornerRounding.kt`, `Shapes.kt`, `SvgPathParser.kt`,
  `FeatureDetector.kt` (in `commonMain/androidx/graphics/shapes/`).
- Material 3 recipes and cadence: `MaterialShapes.kt` and `LoadingIndicator.kt`
  on `androidx-main` (`compose/material3/material3/src/commonMain/kotlin/androidx/compose/material3/`),
  fetched 2026-12-28: seven-shape indeterminate list, `circle(numVertices = 10)`,
  `square()` = rectangle(1, 1, cornerRounding(0.3)), `GlobalRotationDurationMillis = 4666`,
  determinate pre-rotation 360/20 degrees.
- Reference generator and fixture: `spikes/m3e/reference/GenerateReference.java`;
  `fixtures/m3e/reference.json`. Compile/run on JDK 21 gave `wrote ...: 9
shapes, 8 morphs` and SHA-256 `6705406A...45CB3E` on both the committed file
  and a clean regeneration.
- Engine tests: `pnpm --filter @swarm/ui test` -> 2 files, 36 tests passed
  (2026-12-28); tolerance swept: `1e-6` fails with worst deviation
  1.11e-6 (`pill -> sunny` cubic 19), `1e-5` passes; 9 shapes and 8 morphs all
  match; `pnpm --filter @swarm/ui typecheck` passes; `pnpm lint` and
  `pnpm format:check` pass on the new files.
- Prototype and tooling: `spikes/m3e/harness/` (Svelte 5.63.0, Vite 8.4.6,
  svelte-check 4.8.2), `spikes/m3e/{README.md,bench_server.py,cdp_bench.py}`.
  `pnpm --filter @swarm/m3e-harness build` produced an 82.9 kB JS / 30.3 kB gz
  bundle (2.5 kB CSS) with no new external dependencies.
- Benchmark payloads in `spikes/m3e/results/`:
  `20261227T205810Z-chrome-headless.json`,
  `20261227T210852Z-chrome-cdp-cpu1-software.json`,
  `20261227T210625Z-chrome-cdp-cpu6-software.json`,
  `20261227T210821Z-chrome-cdp-cpu20-software.json`,
  `20261227T210539Z-android-emulator-swiftshader-4core-settled.json`; excluded
  exploratory runs: `20261227T205950Z-android-emulator-swiftshader.json`,
  `20261227T210306Z-android-emulator-swiftshader-4core.json`.
- Reduced-motion check: Chrome 159 `--headless=new --force-prefers-reduced-motion
--dump-dom` showed `data-reduced-motion="static"` and all components
  `data-renderer="static"`; the normal page showed `animated` with
  `svg`/`canvas`/`clip-path` renderers. Screenshots of both modes and a mid-run
  Android WebView screenshot (Canvas loader drawing a morphed pentagon) were
  inspected; they are regenerated by the commands in the README rather than
  committed.
- Emulator details: AVD `Medium_Phone_API_36.1`, Android 16 build
  `BE4B.251210.005`, 4 vCPU, 4 GB RAM, 1080x2400 at 420 dpi, 60 Hz display,
  `-gpu swiftshader_indirect -no-window -no-audio -no-boot-anim -no-snapshot`,
  system WebView `134.0.6998.135`, APK from `spikes/playback/android`
  (`dev.swarm.playbackspike/.WebViewActivity`, 3,589,116 bytes debug build).
  The 2 vCPU exploration produced an Android "System UI isn't responding"
  dialog; a `hide_error_dialogs=1` setting was used only to keep later runs
  free of dialog overlays.
