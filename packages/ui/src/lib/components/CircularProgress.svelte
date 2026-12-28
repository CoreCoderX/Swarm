<script lang="ts">
  import { clamp } from "../internal/dom.js";
  import {
    CIRCULAR_WAVY_AMPLITUDE,
    CIRCULAR_WAVY_RADIUS,
    CIRCULAR_WAVY_WAVES,
    PROGRESS_GAP,
    PROGRESS_THICKNESS,
    circularWaveLength,
    circularWavePath,
  } from "../progress/geometry.js";

  interface Props {
    /** Accessible name of the indicator. The same text labels the meta row when `showValue` is set. */
    label: string;
    /** Progress in [0, 100]; omit for an indeterminate indicator. */
    value?: number;
    variant?: "flat" | "wavy";
    /** Outer diameter in CSS pixels. */
    size?: number;
    /** Render the formatted percentage below the indicator. */
    showValue?: boolean;
    /** Formats the percentage for display and `aria-valuetext`. */
    formatValue?: (percent: number) => string;
    class?: string;
  }

  const {
    label,
    value,
    variant = "flat",
    size = 48,
    showValue = false,
    formatValue,
    class: className = "",
  }: Props = $props();

  const VIEW = 48;
  const CENTER = VIEW / 2;
  const RADIUS = 20;
  const STROKE = PROGRESS_THICKNESS;
  const CIRCUMFERENCE = 2 * Math.PI * RADIUS;
  const INDETERMINATE_ARC = 0.3 * CIRCUMFERENCE;
  const TAU = Math.PI * 2;
  const WAVY_AMPLITUDE = CIRCULAR_WAVY_AMPLITUDE;
  const WAVY_WAVES = CIRCULAR_WAVY_WAVES;
  const WAVY_FULL_WAVE = {
    radius: CIRCULAR_WAVY_RADIUS,
    amplitude: WAVY_AMPLITUDE,
    waves: WAVY_WAVES,
    startAngle: 0,
    sweep: TAU,
  } as const;
  const WAVY_RING_PATH = circularWavePath(WAVY_FULL_WAVE, CENTER, CENTER, 2);
  const WAVY_RING_LENGTH = circularWaveLength(WAVY_FULL_WAVE);
  /**
   * Centre-line gap between the active arc and the track. Round caps add
   * half a stroke on each side, leaving the 4px visual gap of the design.
   */
  const GAP_FRACTION = (PROGRESS_GAP + PROGRESS_THICKNESS) / CIRCUMFERENCE;
  const INDETERMINATE_FRACTION = 0.28;

  const determinate = $derived(value !== undefined);
  const percent = $derived(value === undefined ? 0 : clamp(value, 0, 100));
  const display = $derived(
    formatValue === undefined ? `${Math.round(percent)}%` : formatValue(percent),
  );
  const dashOffset = $derived(CIRCUMFERENCE * (1 - percent / 100));

  const wavyAmplitude = $derived(percent > 10 && percent < 95 ? WAVY_AMPLITUDE : 0);
  const wavyFillPath = $derived.by(() => {
    if (!determinate || percent <= 0) {
      return "";
    }
    return circularWavePath(
      {
        radius: CIRCULAR_WAVY_RADIUS,
        amplitude: wavyAmplitude,
        waves: WAVY_WAVES,
        startAngle: 0,
        sweep: (percent / 100) * TAU,
      },
      CENTER,
      CENTER,
      2,
    );
  });

  const wavyTrack = $derived.by(() => {
    const progressFraction = percent / 100;
    if (!determinate || progressFraction <= 0) {
      return { full: true, dash: 0, rotation: 0 };
    }
    const remaining = 1 - progressFraction;
    const gap = Math.min(GAP_FRACTION, remaining / 2);
    const visible = remaining - gap * 2;
    if (visible <= 0.0001) {
      return { full: false, dash: 0, rotation: 0 };
    }
    return {
      full: false,
      dash: visible * CIRCUMFERENCE,
      rotation: (progressFraction + gap) * 360 - 90,
    };
  });

  const indeterminateTrackDash = (1 - INDETERMINATE_FRACTION - GAP_FRACTION * 2) * CIRCUMFERENCE;
  const indeterminateTrackRotation = (INDETERMINATE_FRACTION + GAP_FRACTION) * 360 - 90;
  const indeterminateActiveLength = INDETERMINATE_FRACTION * WAVY_RING_LENGTH;
</script>

<div
  class="circular-progress {className}"
  data-variant={variant}
  data-state={determinate ? "determinate" : "indeterminate"}
  role="progressbar"
  aria-label={label}
  aria-valuemin={0}
  aria-valuemax={100}
  aria-valuenow={determinate ? Math.round(percent) : undefined}
  aria-valuetext={determinate && formatValue !== undefined ? display : undefined}
  style:--circular-size={`${size}px`}
>
  <svg
    class="circular-progress__svg"
    viewBox={`0 0 ${VIEW} ${VIEW}`}
    aria-hidden="true"
    focusable="false"
  >
    {#if variant === "flat"}
      <circle
        class="circular-progress__track"
        cx={CENTER}
        cy={CENTER}
        r={RADIUS}
        fill="none"
        stroke-width={STROKE}
      />
      {#if determinate}
        <circle
          class="circular-progress__fill"
          cx={CENTER}
          cy={CENTER}
          r={RADIUS}
          fill="none"
          stroke-width={STROKE}
          stroke-linecap="round"
          stroke-dasharray={CIRCUMFERENCE}
          stroke-dashoffset={dashOffset}
          transform={`rotate(-90 ${CENTER} ${CENTER})`}
        />
      {:else}
        <g class="circular-progress__spin">
          <circle
            class="circular-progress__fill"
            cx={CENTER}
            cy={CENTER}
            r={RADIUS}
            fill="none"
            stroke-width={STROKE}
            stroke-linecap="round"
            stroke-dasharray={`${INDETERMINATE_ARC} ${CIRCUMFERENCE - INDETERMINATE_ARC}`}
            transform={`rotate(-90 ${CENTER} ${CENTER})`}
          />
        </g>
      {/if}
    {:else if determinate}
      {#if wavyTrack.full}
        <circle
          class="circular-progress__track circular-progress__stroke"
          cx={CENTER}
          cy={CENTER}
          r={CIRCULAR_WAVY_RADIUS}
          fill="none"
        />
      {:else if wavyTrack.dash > 0}
        <circle
          class="circular-progress__track circular-progress__stroke"
          cx={CENTER}
          cy={CENTER}
          r={CIRCULAR_WAVY_RADIUS}
          fill="none"
          stroke-dasharray={`${wavyTrack.dash} ${CIRCUMFERENCE}`}
          transform={`rotate(${wavyTrack.rotation} ${CENTER} ${CENTER})`}
        />
      {/if}
      {#if wavyFillPath !== ""}
        <path class="circular-progress__wave-fill" d={wavyFillPath} />
      {/if}
    {:else}
      <g class="circular-progress__spin">
        <circle
          class="circular-progress__track circular-progress__stroke"
          cx={CENTER}
          cy={CENTER}
          r={CIRCULAR_WAVY_RADIUS}
          fill="none"
          stroke-dasharray={`${indeterminateTrackDash} ${CIRCUMFERENCE}`}
          transform={`rotate(${indeterminateTrackRotation} ${CENTER} ${CENTER})`}
        />
        <path
          class="circular-progress__wave-fill"
          d={WAVY_RING_PATH}
          stroke-dasharray={`${indeterminateActiveLength} ${WAVY_RING_LENGTH}`}
        />
      </g>
    {/if}
  </svg>
  {#if showValue}
    <span class="circular-progress__value md-typescale-label-medium md-numeric">
      {determinate ? display : label}
    </span>
  {/if}
</div>

<style>
  .circular-progress {
    --circular-size: 48px;
    display: inline-grid;
    justify-items: center;
    gap: var(--md-sys-space-1);
    vertical-align: middle;
  }

  .circular-progress__svg {
    display: block;
    width: var(--circular-size);
    height: var(--circular-size);
  }

  :global([dir="rtl"]) .circular-progress__svg {
    transform: scaleX(-1);
  }

  .circular-progress__track {
    stroke: var(--md-sys-color-secondary-container);
  }

  .circular-progress__fill {
    stroke: var(--md-sys-color-primary);
  }

  .circular-progress__stroke {
    stroke-width: var(--md-comp-progress-thickness);
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .circular-progress__wave-fill {
    fill: none;
    stroke: var(--md-sys-color-primary);
    stroke-width: var(--md-comp-progress-thickness);
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .circular-progress__spin {
    transform-box: view-box;
    transform-origin: center;
    animation: circular-spin var(--md-comp-progress-cycle) linear infinite;
  }

  .circular-progress__value {
    color: var(--md-sys-color-on-surface-variant);
    text-align: center;
    max-width: 8rem;
  }

  @keyframes circular-spin {
    from {
      transform: rotate(0deg);
    }
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .circular-progress__spin {
      animation: none;
    }
  }
</style>
