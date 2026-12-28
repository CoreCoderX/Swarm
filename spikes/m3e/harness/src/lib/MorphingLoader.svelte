<script lang="ts">
  import {
    Cubic,
    INDETERMINATE_LOADING_ORDER,
    buildMorphSequence,
    createMaterialShapes,
    cubicsToSvgPath,
    type Morph,
  } from "@swarm/ui";

  import { MorphPathBuilder } from "./path.js";
  import { loaderPhase } from "./schedule.js";
  import type { LoaderRenderer } from "./types.js";

  interface Props {
    renderer?: LoaderRenderer;
    size?: number;
    color?: string;
    reduced?: boolean;
    onFrame?: ((renderMs: number) => void) | undefined;
  }

  const {
    renderer = "svg",
    size = 96,
    color = "#6750A4",
    reduced = false,
    onFrame,
  }: Props = $props();

  const shapes = createMaterialShapes();
  const polygons = INDETERMINATE_LOADING_ORDER.map((key) => shapes[key]);
  const morphs: Morph[] = buildMorphSequence(polygons, true);
  const builder = new MorphPathBuilder();
  const reusable = new Cubic(0, 0, 0, 0, 0, 0, 0, 0);

  // Static alternative shown under prefers-reduced-motion: one fixed SoftBurst.
  const staticPath = cubicsToSvgPath(
    shapes.softBurst.cubics,
    (x, y) => ({ x: 6 + x * 88, y: 6 + y * 88 }),
    2,
  );

  const pad = $derived(Math.max(2, size * 0.16));
  const span = $derived(size - pad * 2);

  let pathEl: SVGPathElement | undefined = $state();
  let canvasEl: HTMLCanvasElement | undefined = $state();
  let clipEl: HTMLDivElement | undefined = $state();
  let rotatorEl: HTMLDivElement | undefined = $state();

  let canvasContext: CanvasRenderingContext2D | null = null;
  let canvasPixels = 0;

  function ensureCanvasContext(): CanvasRenderingContext2D | null {
    const canvas = canvasEl;
    if (canvas === undefined) {
      return null;
    }
    const dpr = Math.min(window.devicePixelRatio || 1, 3);
    const target = Math.max(1, Math.round(size * dpr));
    if (canvasPixels !== target) {
      canvas.width = target;
      canvas.height = target;
      canvasPixels = target;
      canvasContext = canvas.getContext("2d");
    }
    return canvasContext;
  }

  function drawSvg(morph: Morph, t: number): void {
    if (pathEl === undefined) {
      return;
    }
    pathEl.setAttribute("d", builder.build(morph, t, pad, span, 2));
  }

  function drawCanvas(morph: Morph, t: number): void {
    const ctx = ensureCanvasContext();
    if (ctx === null) {
      return;
    }
    const scale = canvasPixels / size;
    ctx.setTransform(scale, 0, 0, scale, 0, 0);
    ctx.clearRect(0, 0, size, size);
    ctx.beginPath();
    let first = true;
    morph.forEachCubic(t, reusable, (cubic) => {
      if (first) {
        first = false;
        ctx.moveTo(pad + cubic.anchor0X * span, pad + cubic.anchor0Y * span);
      }
      ctx.bezierCurveTo(
        pad + cubic.control0X * span,
        pad + cubic.control0Y * span,
        pad + cubic.control1X * span,
        pad + cubic.control1Y * span,
        pad + cubic.anchor1X * span,
        pad + cubic.anchor1Y * span,
      );
    });
    ctx.closePath();
    ctx.fillStyle = color;
    ctx.fill();
  }

  function drawClip(morph: Morph, t: number): void {
    if (clipEl === undefined) {
      return;
    }
    clipEl.style.clipPath = `path('${builder.build(morph, t, pad, span, 2)}')`;
  }

  function renderElapsed(elapsedMs: number): void {
    const started = performance.now();
    const phase = loaderPhase(elapsedMs);
    const morph = morphs[phase.morphIndex];
    if (morph !== undefined) {
      if (renderer === "svg") {
        drawSvg(morph, phase.t);
      } else if (renderer === "canvas") {
        drawCanvas(morph, phase.t);
      } else {
        drawClip(morph, phase.t);
      }
    }
    if (rotatorEl !== undefined) {
      rotatorEl.style.transform = `rotate(${phase.rotationDeg.toFixed(2)}deg)`;
    }
    if (onFrame !== undefined) {
      onFrame(performance.now() - started);
    }
  }

  $effect(() => {
    if (reduced) {
      return;
    }
    let raf = 0;
    const started = performance.now();
    const tick = (now: number): void => {
      renderElapsed(now - started);
      raf = requestAnimationFrame(tick);
    };
    renderElapsed(0);
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  });
</script>

<div
  class="loader"
  data-component="morphing-loader"
  data-renderer={reduced ? "static" : renderer}
  data-reduced-motion={reduced ? "static" : "animated"}
  role="progressbar"
  aria-label="Loading"
  style={`width:${size}px;height:${size}px`}
>
  {#if reduced}
    <svg viewBox="0 0 100 100" width={size} height={size} aria-hidden="true">
      <path d={staticPath} fill={color} />
    </svg>
  {:else}
    <div class="loader__rotator" bind:this={rotatorEl} style={`width:${size}px;height:${size}px`}>
      {#if renderer === "svg"}
        <svg viewBox={`0 0 ${size} ${size}`} width={size} height={size} aria-hidden="true">
          <path bind:this={pathEl} fill={color} />
        </svg>
      {:else if renderer === "canvas"}
        <canvas
          bind:this={canvasEl}
          style={`width:${size}px;height:${size}px;display:block`}
          aria-hidden="true"
        ></canvas>
      {:else}
        <div
          class="loader__clip"
          bind:this={clipEl}
          style={`width:${size}px;height:${size}px;background:${color}`}
          aria-hidden="true"
        ></div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .loader {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
  }

  .loader__rotator {
    position: relative;
    transform-origin: 50% 50%;
    will-change: transform;
  }

  .loader__clip {
    will-change: clip-path;
  }
</style>
