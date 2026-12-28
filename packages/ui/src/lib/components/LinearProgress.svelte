<script lang="ts">
  import { clamp } from "../internal/dom.js";
  import { waveBandPath } from "../progress/geometry.js";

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
  const clipId = `linear-clip-${uid}`;

  const VIEW_WIDTH = 300;
  const VIEW_HEIGHT = 40;
  const WAVELENGTH = 32;
  const WAVE = {
    width: VIEW_WIDTH + WAVELENGTH,
    height: VIEW_HEIGHT,
    amplitude: 6,
    wavelength: WAVELENGTH,
    thickness: 8,
    phase: 0,
  } as const;
  const wavePath = waveBandPath(WAVE, 1);

  const determinate = $derived(value !== undefined);
  const percent = $derived(value === undefined ? 0 : clamp(value, 0, 100));
  const display = $derived(
    formatValue === undefined ? `${Math.round(percent)}%` : formatValue(percent),
  );
  const fillWidth = $derived((percent / 100) * VIEW_WIDTH);
  // Indeterminate window spans roughly a third of the bar and slides across it.
  const windowWidth = 132;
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
    <svg
      class="linear-progress__svg"
      viewBox={`0 0 ${VIEW_WIDTH} ${VIEW_HEIGHT}`}
      preserveAspectRatio="none"
      aria-hidden="true"
      focusable="false"
    >
      <defs>
        <clipPath id={clipId}>
          {#if determinate}
            <rect x="0" y="0" width={fillWidth} height={VIEW_HEIGHT} />
          {:else}
            <rect x="0" y="0" width={windowWidth} height={VIEW_HEIGHT} />
          {/if}
        </clipPath>
      </defs>
      <g class="linear-progress__wave">
        <path class="linear-progress__wave-track" d={wavePath} />
      </g>
      {#if determinate}
        <g clip-path={`url(#${clipId})`}>
          <g class="linear-progress__wave">
            <path class="linear-progress__wave-fill" d={wavePath} />
          </g>
        </g>
      {:else}
        <g clip-path={`url(#${clipId})`}>
          <g class="linear-progress__slide">
            <g class="linear-progress__wave">
              <path class="linear-progress__wave-fill" d={wavePath} />
            </g>
          </g>
        </g>
      {/if}
    </svg>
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
    height: var(--md-sys-space-1);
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
    animation: linear-indeterminate calc(var(--md-sys-motion-duration-spatial-slow) * 5) linear
      infinite;
  }

  :global([dir="rtl"]) .linear-progress__track {
    transform: scaleX(-1);
  }

  .linear-progress__svg {
    display: block;
    width: 100%;
    height: 2.5rem;
    overflow: hidden;
  }

  :global([dir="rtl"]) .linear-progress__svg {
    transform: scaleX(-1);
  }

  .linear-progress__wave-track {
    fill: var(--md-sys-color-secondary-container);
  }

  .linear-progress__wave-fill {
    fill: var(--md-sys-color-primary);
  }

  .linear-progress__wave {
    animation: linear-wave calc(var(--md-sys-motion-duration-spatial-slow) * 6) linear infinite;
  }

  .linear-progress__slide {
    animation: linear-slide calc(var(--md-sys-motion-duration-spatial-slow) * 5) linear infinite;
  }

  @keyframes linear-indeterminate {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(286%);
    }
  }

  @keyframes linear-wave {
    from {
      transform: translateX(0);
    }
    to {
      transform: translateX(-32px);
    }
  }

  @keyframes linear-slide {
    from {
      transform: translateX(-144px);
    }
    to {
      transform: translateX(304px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .linear-progress__active,
    .linear-progress__wave,
    .linear-progress__slide {
      animation: none;
    }
  }
</style>
