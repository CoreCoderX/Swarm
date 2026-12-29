<script lang="ts">
  import type { RadioOption } from "./types.js";

  interface Props {
    name: string;
    /** Accessible name for the radio group. */
    label: string;
    options: readonly RadioOption[];
    value: string;
    onchange: (value: string) => void;
    direction?: "vertical" | "horizontal";
    class?: string;
  }

  const {
    name,
    label,
    options,
    value,
    onchange,
    direction = "vertical",
    class: className = "",
  }: Props = $props();
  const uid = $props.id();
  const labelId = `${uid}-label`;
</script>

<div
  class="radio-group {className}"
  role="radiogroup"
  aria-labelledby={labelId}
  data-direction={direction}
>
  <span id={labelId} class="radio-group__label md-typescale-title-small">{label}</span>
  {#each options as option (option.value)}
    <label class="radio" data-disabled={option.disabled === true ? "true" : undefined}>
      <span class="radio__control">
        <input
          type="radio"
          class="radio__input"
          {name}
          id={`${uid}-${option.value}`}
          value={option.value}
          checked={value === option.value}
          disabled={option.disabled === true}
          aria-labelledby={`${uid}-${option.value}-label`}
          aria-describedby={option.supportingText === undefined
            ? undefined
            : `${uid}-${option.value}-supporting`}
          onchange={() => onchange(option.value)}
        />
        <span class="radio__circle" aria-hidden="true"></span>
      </span>
      <span class="radio__text">
        <span id={`${uid}-${option.value}-label`} class="radio__label md-typescale-body-large">
          {option.label}
        </span>
        {#if option.supportingText !== undefined}
          <span
            id={`${uid}-${option.value}-supporting`}
            class="radio__supporting md-typescale-body-small"
          >
            {option.supportingText}
          </span>
        {/if}
      </span>
    </label>
  {/each}
</div>

<style>
  .radio-group {
    display: grid;
    gap: var(--md-sys-space-2);
    min-width: 0;
  }

  .radio-group__label {
    color: var(--md-sys-color-on-surface);
  }

  .radio-group[data-direction="horizontal"] {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    column-gap: var(--md-sys-space-5);
    row-gap: var(--md-sys-space-2);
  }

  .radio {
    display: inline-flex;
    align-items: flex-start;
    gap: var(--md-sys-space-3);
    padding-block: var(--md-sys-space-1);
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    cursor: pointer;
  }

  .radio__control {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: var(--md-comp-icon-button-size);
    height: var(--md-comp-icon-button-size);
  }

  .radio__input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    opacity: 0;
    cursor: inherit;
  }

  .radio__circle {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--md-comp-radio-size);
    height: var(--md-comp-radio-size);
    border: 2px solid var(--md-sys-color-on-surface-variant);
    border-radius: var(--md-sys-shape-corner-full);
    /* The transparent native input covers this control and receives pointer
       input directly; the decorative circle must never intercept clicks. */
    pointer-events: none;
    transition: border-color var(--md-sys-motion-duration-effects-fast)
      var(--md-sys-motion-spring-effects-fast);
  }

  .radio__circle::after {
    content: "";
    width: calc(var(--md-comp-radio-size) / 2);
    height: calc(var(--md-comp-radio-size) / 2);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
    transform: scale(0);
    transition: transform var(--md-sys-motion-duration-spatial-default)
      var(--md-sys-motion-spring-spatial-default);
  }

  .radio__input:checked + .radio__circle {
    border-color: var(--md-sys-color-primary);
  }

  .radio__input:checked + .radio__circle::after {
    transform: scale(1);
  }

  .radio__input:focus-visible + .radio__circle {
    outline: var(--md-comp-focus-ring-width) solid var(--md-sys-color-primary);
    outline-offset: var(--md-comp-focus-ring-offset);
  }

  .radio__text {
    display: grid;
    gap: var(--md-sys-space-1);
    padding-block-start: var(--md-sys-space-1);
  }

  .radio__supporting {
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .radio[data-disabled="true"] {
    opacity: var(--md-sys-state-disabled-content-opacity);
    cursor: default;
  }
</style>
