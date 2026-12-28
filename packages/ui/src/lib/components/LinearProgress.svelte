<script lang="ts">
  import { clamp } from "../internal/dom.js";
  import {
    LINEAR_WAVY_AMPLITUDE,
    LINEAR_WAVY_HEIGHT,
    LINEAR_WAVY_INDETERMINATE_WAVELENGTH,
    LINEAR_WAVY_STOP_SIZE,
    LINEAR_WAVY_WAVELENGTH,
    PROGRESS_GAP,
    PROGRESS_THICKNESS,
    linearWaveLength,
    linearWavePath,
  } from "../progress/geometry.js";

  interface Props {
    /** Accessible name of the indicator. The same text labels the meta row when `showValue` is set. */
    label: string;
    /** Progress in [0, 100]; omit for an indeterminate indicator. */
    value?: number;
    variant?: "flat" | "wavy";
    /** Render the label and formatted percentage above the bar. */
    showValue?: boolean;
    /** Formats the percentage for display and `aria-valuetext`. */
    formatValue?: (percent: number) => string;
    class?: string;
  }

  const {
    label,
    value,
    variant = "flat",
    showValue = false,
    formatValue,
    class: className = "",
  }: Props = $props();

  const uid = $props.id();
  const maskId = `linear-wave-mask-${uid}`;

  /** Width used when the layout engine cannot measure the container (SSR/jsdom). */
  const FALLBACK_WIDTH = 240;

  let canvasEl: HTMLDivElement | undefined = $state();
  let measuredWidth = $state(0);

  $effect(() => {
    const node = canvasEl;
    if (node === undefined) {
      return;
    }
    const update = (): void => {
      measuredWidth = node.clientWidth;
    };
    update();
    if (typeof ResizeObserver === "undefined") {
      window.addEventListener("resize", update);
      return () => {
        window.removeEventListener("resize", update);
      };
    }
    const observer = new ResizeObserver(update);
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  });

  const determinate = $derived(value !== undefined);
  const percent = $derived(value === undefined ? 0 : clamp(value, 0, 100));
  const display = $derived(
    formatValue === undefined ? `${Math.round(percent)}%` : formatValue(percent),
  );

  const HEIGHT = LINEAR_WAVY_HEIGHT;
  const CENTER_Y = HEIGHT / 2;
  const CAP = PROGRESS_THICKNESS / 2;
  const viewWidth = $derived(
    measuredWidth > 0 ? Math.max(measuredWidth, PROGRESS_THICKNESS * 2) : FALLBACK_WIDTH,
  );
  const usableStart = CAP;
  const usableEnd = $derived(viewWidth - CAP);
  const usableLength = $derived(usableEnd - usableStart);

  const waveAmplitude = $derived(percent > 10 && percent < 95 ? LINEAR_WAVY_AMPLITUDE : 0);
  const headX = $derived(usableStart + (percent / 100) * usableLength);

  const activePath = $derived(
    determinate && percent > 0
      ? linearWavePath({
          start: usableStart,
          end: headX,
          centerY: CENTER_Y,
          amplitude: waveAmplitude,
          wavelength: LINEAR_WAVY_WAVELENGTH,
        })
      : "",
  );

  const trackStart = $derived.by(() => {
    if (percent <= 0) {
      return usableStart;
    }
    const remaining = Math.max(0, usableEnd - headX);
    const gap = Math.min(PROGRESS_GAP, remaining);
    return headX + gap + PROGRESS_THICKNESS;
  });

  const trackPath = $derived(
    determinate && trackStart < usableEnd - 0.5
      ? linearWavePath({
          start: trackStart,
          end: usableEnd,
          centerY: CENTER_Y,
          amplitude: 0,
          wavelength: LINEAR_WAVY_WAVELENGTH,
        })
      : "",
  );

  /** Stop indicator at the end of the track; shrinks away as progress reaches it. */
  const stop = $derived.by(() => {
    const progressX = viewWidth * (percent / 100) + CAP;
    const indicatorLeft = viewWidth - LINEAR_WAVY_STOP_SIZE;
    if (indicatorLeft <= progressX) {
      const size = Math.max(0, LINEAR_WAVY_STOP_SIZE - (progressX - indicatorLeft));
      return { radius: size / 2, cx: progressX + size / 2 };
    }
    return { radius: LINEAR_WAVY_STOP_SIZE / 2, cx: viewWidth - CAP };
  });

  const indeterminate = $derived.by(() => {
    const wavelength = LINEAR_WAVY_INDETERMINATE_WAVELENGTH;
    const activeLength = Math.min(
      usableLength,
      Math.max(PROGRESS_THICKNESS * 2, usableLength * 0.32),
    );
    const pathStart = usableStart - activeLength;
    const pathEnd = usableEnd + activeLength;
    const wave = {
      start: pathStart,
      end: pathEnd,
      centerY: CENTER_Y,
      amplitude: LINEAR_WAVY_AMPLITUDE,
      wavelength,
    };
    const totalLength = linearWaveLength(wave);
    const dashLength = linearWaveLength({ ...wave, end: pathStart + activeLength });
    const runDistance = usableLength + activeLength;
    const windowX = pathStart - PROGRESS_GAP;
    const windowWidth = activeLength + PROGRESS_GAP * 2;
    return {
      wavePath: linearWavePath(wave),
      trackPath: linearWavePath({ ...wave, amplitude: 0 }),
      totalLength,
      dashLength,
      runDistance,
      windowX,
      windowWidth,
    };
  });
</script>

<div
  class="linear-progress {className}"
  data-variant={variant}
  data-state={determinate ? "determinate" : "indeterminate"}
  role="progressbar"
  aria-label={label}
  aria-valuemin={0}
  aria-valuemax={100}
  aria-valuenow={determinate ? Math.round(percent) : undefined}
  aria-valuetext={determinate && formatValue !== undefined ? display : undefined}
>
  {#if showValue}
    <div class="linear-progress__meta md-typescale-label-medium">
      <span>{label}</span>
      <span class="md-numeric">{determinate ? display : undefined}</span>
    </div>
  {/if}

  {#if variant === "flat"}
    <div class="linear-progress__track" aria-hidden="true">
      {#if determinate}
        <div class="linear-progress__fill" style:width={`${percent}%`}></div>
      {:else}
        <div class="linear-progress__active"></div>
      {/if}
    </div>
  {:else}
    <div class="linear-progress__canvas" bind:this={canvasEl} aria-hidden="true">
      <svg
        class="linear-progress__svg"
        width={viewWidth}
        height={HEIGHT}
        viewBox={`0 0 ${viewWidth} ${HEIGHT}`}
        aria-hidden="true"
        focusable="false"
        style:--run-distance={`${indeterminate.runDistance}px`}
        style:--dash-distance={`${-(indeterminate.totalLength - indeterminate.dashLength)}px`}
      >
        {#if determinate}
          {#if trackPath !== ""}
            <path class="linear-progress__wave-track" d={trackPath} />
          {/if}
          {#if activePath !== ""}
            <path class="linear-progress__wave-fill" d={activePath} />
          {/if}
          {#if stop.radius > 0.05}
            <circle class="linear-progress__stop" cx={stop.cx} cy={CENTER_Y} r={stop.radius} />
          {/if}
        {:else}
          <defs>
            <mask
              id={maskId}
              maskUnits="userSpaceOnUse"
              x="0"
              y="0"
              width={viewWidth}
              height={HEIGHT}
            >
              <rect x="0" y="0" width={viewWidth} height={HEIGHT} fill="white" />
              <rect
                class="linear-progress__window"
                x={indeterminate.windowX}
                y="-2"
                width={indeterminate.windowWidth}
                height={HEIGHT + 4}
                rx={PROGRESS_GAP}
                fill="black"
              />
            </mask>
          </defs>
          <path
            class="linear-progress__wave-track"
            d={indeterminate.trackPath}
            mask={`url(#${maskId})`}
          />
          <path
            class="linear-progress__wave-fill linear-progress__wave-run"
            d={indeterminate.wavePath}
            stroke-dasharray={`${indeterminate.dashLength} ${indeterminate.totalLength}`}
          />
        {/if}
      </svg>
    </div>
  {/if}
</div>

<style>
  .linear-progress {
    display: grid;
    gap: var(--md-sys-space-1);
    width: 100%;
    min-width: 6rem;
  }

  .linear-progress__meta {
    display: flex;
    justify-content: space-between;
    gap: var(--md-sys-space-3);
    color: var(--md-sys-color-on-surface-variant);
  }

  .linear-progress__track {
    position: relative;
    height: var(--md-comp-progress-thickness);
    overflow: hidden;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-secondary-container);
  }

  .linear-progress__fill {
    height: 100%;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
    transition: width var(--md-sys-motion-duration-spatial-default)
      var(--md-sys-motion-spring-spatial-default);
  }

  .linear-progress__active {
    position: absolute;
    inset-block: 0;
    inset-inline-start: 0;
    width: 35%;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
    animation: linear-indeterminate calc(var(--md-comp-progress-cycle) * 1.6) linear infinite;
  }

  :global([dir="rtl"]) .linear-progress__track,
  :global([dir="rtl"]) .linear-progress__canvas {
    transform: scaleX(-1);
  }

  .linear-progress__canvas {
    width: 100%;
    min-width: 0;
  }

  .linear-progress__svg {
    display: block;
    overflow: hidden;
  }

  .linear-progress__wave-track,
  .linear-progress__wave-fill {
    fill: none;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-width: var(--md-comp-progress-thickness);
  }

  .linear-progress__wave-track {
    stroke: var(--md-sys-color-secondary-container);
  }

  .linear-progress__wave-fill {
    stroke: var(--md-sys-color-primary);
  }

  .linear-progress__stop {
    fill: var(--md-sys-color-primary);
  }

  /* The resting transform/dash position places the active segment in the
     middle of the track. It is the static frame for reduced motion and for
     environments that cancel infinite animations (such as screenshot tools);
     the keyframes below override it while the animation is running. */
  .linear-progress__window {
    animation: linear-window var(--md-comp-progress-cycle) linear infinite;
    transform: translateX(calc(var(--run-distance) * 0.34));
  }

  .linear-progress__wave-run {
    animation: linear-dash var(--md-comp-progress-cycle) linear infinite;
    stroke-dashoffset: calc(var(--dash-distance) * 0.34);
  }

  @keyframes linear-indeterminate {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(286%);
    }
  }

  @keyframes linear-window {
    from {
      transform: translateX(0);
    }
    to {
      transform: translateX(var(--run-distance));
    }
  }

  @keyframes linear-dash {
    from {
      stroke-dashoffset: 0;
    }
    to {
      stroke-dashoffset: var(--dash-distance);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .linear-progress__active,
    .linear-progress__window,
    .linear-progress__wave-run {
      animation: none;
    }
  }
</style>
