<script lang="ts">
  import { clamp } from "../internal/dom.js";
  import { wavyArcBandPath } from "../progress/geometry.js";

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
  const STROKE = 4;
  const CIRCUMFERENCE = 2 * Math.PI * RADIUS;
  const INDETERMINATE_ARC = 0.3 * CIRCUMFERENCE;

  const WAVY_RADIUS = 17;
  const WAVY_AMPLITUDE = 1.5;
  const WAVY_WAVES = 8;
  const WAVY_THICKNESS = 3.2;
  const TAU = Math.PI * 2;

  const determinate = $derived(value !== undefined);
  const percent = $derived(value === undefined ? 0 : clamp(value, 0, 100));
  const display = $derived(
    formatValue === undefined ? `${Math.round(percent)}%` : formatValue(percent),
  );
  const dashOffset = $derived(CIRCUMFERENCE * (1 - percent / 100));
  const wavyPath = $derived.by(() => {
    const sweep = determinate ? (percent / 100) * TAU : 0.28 * TAU;
    return wavyArcBandPath(
      {
        radius: WAVY_RADIUS,
        amplitude: WAVY_AMPLITUDE,
        waves: WAVY_WAVES,
        thickness: WAVY_THICKNESS,
        startAngle: 0,
        sweep,
      },
      CENTER,
      1,
    );
  });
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
    {:else}
      <circle
        class="circular-progress__track"
        cx={CENTER}
        cy={CENTER}
        r={WAVY_RADIUS}
        fill="none"
        stroke-width={WAVY_THICKNESS}
      />
      {#if wavyPath !== ""}
        {#if determinate}
          <path class="circular-progress__fill circular-progress__fill--wavy" d={wavyPath} />
        {:else}
          <g class="circular-progress__spin">
            <path class="circular-progress__fill circular-progress__fill--wavy" d={wavyPath} />
          </g>
        {/if}
      {/if}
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

  /* Flat indicators stroke a circle (unfilled); wavy indicators stroke a
     closed band path that also needs a fill. */
  .circular-progress__fill--wavy {
    fill: var(--md-sys-color-primary);
  }

  .circular-progress__spin {
    transform-box: fill-box;
    transform-origin: center;
    animation: circular-spin calc(var(--md-sys-motion-duration-spatial-slow) * 6) linear infinite;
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
