<script lang="ts">
  import { onMount } from "svelte";

  import MorphingLoader from "./lib/MorphingLoader.svelte";
  import WavyProgress from "./lib/WavyProgress.svelte";
  import {
    SCENARIOS,
    computeRenderStats,
    measureFrames,
    type BenchPayload,
    type ScenarioId,
    type ScenarioResult,
  } from "./lib/bench.js";

  const params = new URLSearchParams(window.location.search);
  const benchMode = params.get("bench") === "1";
  const label = params.get("label") ?? "browser";

  function clampNumber(value: number, min: number, max: number, fallback: number): number {
    if (!Number.isFinite(value)) {
      return fallback;
    }
    return Math.min(Math.max(value, min), max);
  }

  const warmupMs = clampNumber(Number(params.get("warmup") ?? "800"), 200, 5000, 800);
  const measureMs = clampNumber(Number(params.get("measure") ?? "4000"), 1000, 30000, 4000);
  const settleMs = clampNumber(Number(params.get("settle") ?? "400"), 0, 15000, 400);
  const motionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");

  let reduced = $state(motionQuery.matches);
  let benchState = $state<"idle" | "running" | "done" | "error">("idle");
  let activeScenario = $state<ScenarioId | null>(null);
  let results = $state<ScenarioResult[]>([]);
  let benchError = $state("");

  const renderDurations: number[] = [];
  let collecting = false;

  function handleFrame(renderMs: number): void {
    if (collecting) {
      renderDurations.push(renderMs);
    }
  }

  function nextFrame(): Promise<void> {
    return new Promise((resolve) => {
      requestAnimationFrame(() => resolve());
    });
  }

  function buildPayload(completed: ScenarioResult[]): BenchPayload {
    return {
      label,
      userAgent: navigator.userAgent,
      devicePixelRatio: window.devicePixelRatio,
      viewport: { width: window.innerWidth, height: window.innerHeight },
      reducedMotion: motionQuery.matches,
      startedAt: new Date().toISOString(),
      settledAfterMs: settleMs,
      warmupMs,
      measureMs,
      scenarios: completed,
    };
  }

  function settle(ms: number): Promise<void> {
    return new Promise((resolve) => {
      window.setTimeout(resolve, ms);
    });
  }

  async function runBench(): Promise<void> {
    benchState = "running";
    const completed: ScenarioResult[] = [];
    try {
      // Let cold starts settle (WebView initialization can block the first seconds).
      if (settleMs > 0) {
        await settle(settleMs);
      }
      for (const scenario of SCENARIOS) {
        activeScenario = scenario.id;
        await nextFrame();
        await nextFrame();
        const frame = await measureFrames(warmupMs, measureMs, {
          onCollect: (value) => {
            collecting = value;
            if (value) {
              renderDurations.length = 0;
            }
          },
        });
        completed.push({
          id: scenario.id,
          description: scenario.description,
          frame,
          render: computeRenderStats(renderDurations),
        });
        results = [...completed];
      }
      activeScenario = null;
      const response = await fetch(`/api/results?label=${encodeURIComponent(label)}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(buildPayload(completed)),
      });
      if (!response.ok) {
        throw new Error(`Result upload failed with HTTP ${response.status}`);
      }
      benchState = "done";
    } catch (error) {
      activeScenario = null;
      benchState = "error";
      benchError = error instanceof Error ? error.message : String(error);
    }
  }

  $effect(() => {
    const onChange = (): void => {
      reduced = motionQuery.matches;
    };
    motionQuery.addEventListener("change", onChange);
    return () => motionQuery.removeEventListener("change", onChange);
  });

  onMount(() => {
    if (benchMode) {
      void runBench();
    }
  });
</script>

<div
  class="app"
  data-app="m3e-harness"
  data-reduced-motion={reduced ? "static" : "animated"}
  data-bench={benchMode ? benchState : "off"}
>
  <header class="hero">
    <p class="eyebrow">Swarm · T0.6 feasibility spike</p>
    <h1>Material 3 Expressive motion</h1>
    <p class="lede">
      TypeScript port of the Android <code>graphics-shapes</code> morph engine rendered with Svelte
      5.
      {#if benchMode}
        Benchmarks run automatically and upload their samples to the local bench server.
      {:else}
        Switch the operating system to reduce motion to see the static alternatives.
      {/if}
    </p>
    <p class="badge" data-testid="motion-mode">
      {reduced
        ? "prefers-reduced-motion: reduce → static alternatives"
        : "prefers-reduced-motion: no-preference → animated"}
    </p>
  </header>

  {#if benchMode}
    <section class="bench" aria-label="Benchmark">
      <div class="bench__bar">
        <span>State: <strong>{benchState}</strong></span>
        {#if activeScenario !== null}
          <span>Running <code>{activeScenario}</code></span>
        {/if}
        <span>Settle {settleMs} ms · Warmup {warmupMs} ms · Measure {measureMs} ms</span>
      </div>
      {#if benchError !== ""}
        <p class="bench__error">{benchError}</p>
      {/if}
      <div class="bench__stage" data-bench-stage data-active-scenario={activeScenario ?? ""}>
        {#key activeScenario}
          {#if activeScenario === "loader-svg"}
            <MorphingLoader renderer="svg" size={144} reduced={false} onFrame={handleFrame} />
          {:else if activeScenario === "loader-canvas"}
            <MorphingLoader renderer="canvas" size={144} reduced={false} onFrame={handleFrame} />
          {:else if activeScenario === "loader-clip-path"}
            <MorphingLoader renderer="clip-path" size={144} reduced={false} onFrame={handleFrame} />
          {:else if activeScenario === "wavy-svg"}
            <WavyProgress
              renderer="svg"
              width={320}
              height={64}
              reduced={false}
              onFrame={handleFrame}
            />
          {:else if activeScenario === "wavy-canvas"}
            <WavyProgress
              renderer="canvas"
              width={320}
              height={64}
              reduced={false}
              onFrame={handleFrame}
            />
          {:else if activeScenario === "combined-svg"}
            <div class="bench__combined">
              <MorphingLoader renderer="svg" size={144} reduced={false} onFrame={handleFrame} />
              <WavyProgress
                renderer="svg"
                width={320}
                height={64}
                reduced={false}
                onFrame={handleFrame}
              />
            </div>
          {/if}
        {/key}
      </div>
      {#if results.length > 0}
        <!-- The scroll wrapper keeps wide result rows from widening the WebView viewport. -->
        <div class="scroll">
          <table class="results">
            <thead>
              <tr>
                <th>Scenario</th>
                <th>fps</th>
                <th>p50 ms</th>
                <th>p95 ms</th>
                <th>p99 ms</th>
                <th>max ms</th>
                <th>&gt;25 ms</th>
                <th>&gt;50 ms</th>
                <th>render avg ms</th>
                <th>render p95 ms</th>
              </tr>
            </thead>
            <tbody>
              {#each results as result (result.id)}
                <tr>
                  <td>{result.id}</td>
                  <td>{result.frame.fps}</td>
                  <td>{result.frame.p50Ms}</td>
                  <td>{result.frame.p95Ms}</td>
                  <td>{result.frame.p99Ms}</td>
                  <td>{result.frame.maxMs}</td>
                  <td>{result.frame.over25Ms}</td>
                  <td>{result.frame.over50Ms}</td>
                  <td>{result.render.avgMs}</td>
                  <td>{result.render.p95Ms}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  {:else}
    <section class="grid">
      <article class="card">
        <h2>Morphing loader · SVG</h2>
        <p>
          Seven shapes, cubic path rebuilt every frame and written to <code>&lt;path d&gt;</code>.
        </p>
        <div class="stage">
          <MorphingLoader renderer="svg" size={112} {reduced} />
        </div>
      </article>
      <article class="card">
        <h2>Morphing loader · Canvas</h2>
        <p>Same sampled cubics traced straight into a 2D canvas context.</p>
        <div class="stage">
          <MorphingLoader renderer="canvas" size={112} {reduced} />
        </div>
      </article>
      <article class="card">
        <h2>Morphing loader · CSS clip-path</h2>
        <p>Same cubic path used as <code>clip-path: path()</code> on a solid element.</p>
        <div class="stage">
          <MorphingLoader renderer="clip-path" size={112} {reduced} />
        </div>
      </article>
      <article class="card">
        <h2>Wavy progress · SVG</h2>
        <p>Two wavy bands (track and fill) clipped to 62% progress.</p>
        <div class="stage">
          <WavyProgress renderer="svg" width={280} height={56} {reduced} />
        </div>
      </article>
      <article class="card">
        <h2>Wavy progress · Canvas</h2>
        <p>Same wave traced and clipped in a 2D canvas context.</p>
        <div class="stage">
          <WavyProgress renderer="canvas" width={280} height={56} {reduced} />
        </div>
      </article>
    </section>
  {/if}
</div>
