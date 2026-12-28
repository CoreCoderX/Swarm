<script lang="ts">
  import { WAVE_SPEED_PX_PER_S } from "./schedule.js";
  import type { ProgressRenderer } from "./types.js";
  import { traceWaveBand, waveBandPath } from "./wave.js";

  interface Props {
    renderer?: ProgressRenderer;
    width?: number;
    height?: number;
    progress?: number;
    amplitude?: number;
    wavelength?: number;
    thickness?: number;
    color?: string;
    trackColor?: string;
    reduced?: boolean;
    onFrame?: ((renderMs: number) => void) | undefined;
  }

  const {
    renderer = "svg",
    width = 280,
    height = 56,
    progress = 0.62,
    amplitude = 5,
    wavelength = 32,
    thickness = 7,
    color = "#6750A4",
    trackColor = "#EADDFF",
    reduced = false,
    onFrame,
  }: Props = $props();

  const uid = $props.id();
  const clipId = `wavy-clip-${uid}`;
  const clampedProgress = $derived(Math.min(Math.max(progress, 0), 1));
  const barWidth = $derived(clampedProgress * width);
  const centerY = $derived(height / 2);

  let trackEl: SVGPathElement | undefined = $state();
  let fillEl: SVGPathElement | undefined = $state();
  let canvasEl: HTMLCanvasElement | undefined = $state();

  let canvasContext: CanvasRenderingContext2D | null = null;
  let canvasPixelsWidth = 0;
  let canvasPixelsHeight = 0;

  function makeBand(phase: number) {
    return { width, height, amplitude, wavelength, thickness, phase };
  }

  function ensureCanvasContext(): CanvasRenderingContext2D | null {
    const canvas = canvasEl;
    if (canvas === undefined) {
      return null;
    }
    const dpr = Math.min(window.devicePixelRatio || 1, 3);
    const targetWidth = Math.max(1, Math.round(width * dpr));
    const targetHeight = Math.max(1, Math.round(height * dpr));
    if (canvasPixelsWidth !== targetWidth || canvasPixelsHeight !== targetHeight) {
      canvas.width = targetWidth;
      canvas.height = targetHeight;
      canvasPixelsWidth = targetWidth;
      canvasPixelsHeight = targetHeight;
      canvasContext = canvas.getContext("2d");
    }
    return canvasContext;
  }

  function drawSvg(phase: number): void {
    if (trackEl === undefined || fillEl === undefined) {
      return;
    }
    const path = waveBandPath(makeBand(phase), 1);
    trackEl.setAttribute("d", path);
    fillEl.setAttribute("d", path);
  }

  function drawCanvas(phase: number): void {
    const ctx = ensureCanvasContext();
    if (ctx === null) {
      return;
    }
    ctx.setTransform(canvasPixelsWidth / width, 0, 0, canvasPixelsHeight / height, 0, 0);
    ctx.clearRect(0, 0, width, height);
    const band = makeBand(phase);
    ctx.beginPath();
    traceWaveBand(ctx, band);
    ctx.fillStyle = trackColor;
    ctx.fill();

    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, barWidth, height);
    ctx.clip();
    ctx.beginPath();
    traceWaveBand(ctx, band);
    ctx.fillStyle = color;
    ctx.fill();
    ctx.restore();
  }

  function renderElapsed(elapsedMs: number): void {
    const started = performance.now();
    const phase = ((elapsedMs / 1000) * WAVE_SPEED_PX_PER_S) % wavelength;
    if (renderer === "svg") {
      drawSvg(phase);
    } else {
      drawCanvas(phase);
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
  class="wavy"
  data-component="wavy-progress"
  data-renderer={reduced ? "static" : renderer}
  data-reduced-motion={reduced ? "static" : "animated"}
  role="progressbar"
  aria-label="Streaming buffer"
  aria-valuemin={0}
  aria-valuemax={100}
  aria-valuenow={Math.round(clampedProgress * 100)}
  style={`width:${width}px;height:${height}px`}
>
  {#if reduced}
    <svg viewBox={`0 0 ${width} ${height}`} {width} {height} aria-hidden="true">
      <rect
        x="0"
        y={centerY - thickness / 2}
        {width}
        height={thickness}
        rx={thickness / 2}
        fill={trackColor}
      />
      <rect
        x="0"
        y={centerY - thickness / 2}
        width={barWidth}
        height={thickness}
        rx={thickness / 2}
        fill={color}
      />
    </svg>
  {:else if renderer === "svg"}
    <svg viewBox={`0 0 ${width} ${height}`} {width} {height} aria-hidden="true">
      <defs>
        <clipPath id={clipId}>
          <rect x="0" y="0" width={barWidth} {height} />
        </clipPath>
      </defs>
      <path bind:this={trackEl} fill={trackColor} />
      <path bind:this={fillEl} fill={color} clip-path={`url(#${clipId})`} />
    </svg>
  {:else}
    <canvas
      bind:this={canvasEl}
      style={`width:${width}px;height:${height}px;display:block`}
      aria-hidden="true"
    ></canvas>
  {/if}
</div>

<style>
  .wavy {
    display: inline-block;
    flex: none;
  }
</style>
