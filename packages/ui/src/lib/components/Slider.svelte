<script lang="ts">
  import { clamp } from "../internal/dom.js";

  interface Props {
    value: number;
    /** Accessible name of the slider. */
    label: string;
    min?: number;
    max?: number;
    step?: number;
    disabled?: boolean;
    /** Show the numeric value beside the track. */
    showValue?: boolean;
    /** Formats the value for display and `aria-valuetext`. */
    formatValue?: (value: number) => string;
    onchange: (value: number) => void;
    class?: string;
  }

  const {
    value,
    label,
    min = 0,
    max = 100,
    step = 1,
    disabled = false,
    showValue = false,
    formatValue,
    onchange,
    class: className = "",
  }: Props = $props();

  const uid = $props.id();
  const clamped = $derived(clamp(value, min, max));
  const span = $derived(max - min);
  const percent = $derived(span <= 0 ? 0 : ((clamped - min) / span) * 100);
  const display = $derived(formatValue === undefined ? String(clamped) : formatValue(clamped));

  function handleInput(event: Event & { currentTarget: HTMLInputElement }): void {
    onchange(Number(event.currentTarget.value));
  }
</script>

<div class="slider {className}" data-disabled={disabled ? "true" : undefined}>
  <input
    id={uid}
    class="slider__input"
    type="range"
    {min}
    {max}
    {step}
    {disabled}
    value={clamped}
    aria-label={label}
    aria-valuetext={formatValue === undefined ? undefined : display}
    style:--slider-percent={`${percent}%`}
    oninput={handleInput}
  />
  {#if showValue}
    <output class="slider__value md-typescale-label-large md-numeric" for={uid}>{display}</output>
  {/if}
</div>

<style>
  .slider {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-3);
    min-width: 8rem;
  }

  .slider__input {
    --slider-percent: 0%;
    appearance: none;
    -webkit-appearance: none;
    flex: 1;
    height: var(--md-comp-slider-height);
    margin: 0;
    background: transparent;
    cursor: pointer;
    outline-offset: calc(var(--md-comp-focus-ring-offset) * 2);
  }

  .slider__input::-webkit-slider-runnable-track {
    height: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-full);
    background: linear-gradient(
      to right,
      var(--md-sys-color-primary) 0 var(--slider-percent),
      var(--md-sys-color-secondary-container) var(--slider-percent) 100%
    );
  }

  .slider__input::-moz-range-track {
    height: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-secondary-container);
  }

  .slider__input::-moz-range-progress {
    height: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
  }

  .slider__input::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: var(--md-sys-space-6);
    height: var(--md-sys-space-6);
    margin-block-start: calc((var(--md-sys-space-4) - var(--md-sys-space-6)) / 2);
    border: none;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
    box-shadow: var(--md-sys-elevation-level1);
  }

  .slider__input::-moz-range-thumb {
    width: var(--md-sys-space-6);
    height: var(--md-sys-space-6);
    border: none;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
    box-shadow: var(--md-sys-elevation-level1);
  }

  :global([dir="rtl"]) .slider__input::-webkit-slider-runnable-track {
    background: linear-gradient(
      to left,
      var(--md-sys-color-primary) 0 var(--slider-percent),
      var(--md-sys-color-secondary-container) var(--slider-percent) 100%
    );
  }

  .slider__value {
    min-width: 2.5rem;
    text-align: end;
    color: var(--md-sys-color-on-surface-variant);
  }

  .slider[data-disabled="true"] {
    opacity: var(--md-sys-state-disabled-content-opacity);
  }

  .slider[data-disabled="true"] .slider__input {
    cursor: default;
  }
</style>
