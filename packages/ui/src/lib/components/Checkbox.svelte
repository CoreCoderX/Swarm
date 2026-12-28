<script lang="ts">
  import { Icon } from "../icons/index.js";

  interface Props {
    checked: boolean | "indeterminate";
    label: string;
    disabled?: boolean;
    supportingText?: string;
    onchange: (checked: boolean) => void;
    class?: string;
  }

  const {
    checked,
    label,
    disabled = false,
    supportingText,
    onchange,
    class: className = "",
  }: Props = $props();

  const uid = $props.id();
  const labelId = `${uid}-label`;
  const supportingId = `${uid}-supporting`;
  let inputEl: HTMLInputElement | undefined = $state();

  $effect(() => {
    if (inputEl !== undefined) {
      inputEl.indeterminate = checked === "indeterminate";
    }
  });

  function handleChange(): void {
    if (disabled || inputEl === undefined) {
      return;
    }
    onchange(inputEl.checked);
  }
</script>

<label class="checkbox {className}" data-disabled={disabled ? "true" : undefined}>
  <span class="checkbox__control">
    <input
      bind:this={inputEl}
      type="checkbox"
      class="checkbox__input"
      checked={checked === true}
      {disabled}
      aria-labelledby={labelId}
      aria-describedby={supportingText === undefined ? undefined : supportingId}
      onchange={handleChange}
    />
    <span class="checkbox__box" aria-hidden="true">
      {#if checked === "indeterminate"}
        <span class="checkbox__dash"></span>
      {:else if checked === true}
        <Icon name="check" size="sm" />
      {/if}
    </span>
  </span>
  <span class="checkbox__text">
    <span id={labelId} class="checkbox__label md-typescale-body-large">{label}</span>
    {#if supportingText !== undefined}
      <span id={supportingId} class="checkbox__supporting md-typescale-body-small">
        {supportingText}
      </span>
    {/if}
  </span>
</label>

<style>
  .checkbox {
    display: inline-flex;
    align-items: flex-start;
    gap: var(--md-sys-space-3);
    padding-block: var(--md-sys-space-1);
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    cursor: pointer;
  }

  .checkbox__control {
    position: relative;
    display: inline-flex;
    flex: none;
    width: var(--md-comp-icon-button-size);
    height: var(--md-comp-icon-button-size);
    align-items: center;
    justify-content: center;
  }

  .checkbox__input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    opacity: 0;
    cursor: inherit;
  }

  .checkbox__box {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--md-comp-checkbox-size);
    height: var(--md-comp-checkbox-size);
    border: 2px solid var(--md-sys-color-on-surface-variant);
    border-radius: var(--md-sys-shape-corner-extra-small);
    background: transparent;
    color: var(--md-sys-color-on-primary);
    pointer-events: none;
    transition:
      background-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast),
      border-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast);
  }

  .checkbox__input:checked + .checkbox__box,
  .checkbox__input:indeterminate + .checkbox__box {
    background: var(--md-sys-color-primary);
    border-color: var(--md-sys-color-primary);
  }

  .checkbox__input:focus-visible + .checkbox__box {
    outline: var(--md-comp-focus-ring-width) solid var(--md-sys-color-primary);
    outline-offset: var(--md-comp-focus-ring-offset);
  }

  .checkbox__dash {
    width: 0.625rem;
    height: 0.125rem;
    border-radius: var(--md-sys-shape-corner-full);
    background: currentColor;
  }

  .checkbox__text {
    display: grid;
    gap: var(--md-sys-space-1);
    padding-block-start: var(--md-sys-space-1);
  }

  .checkbox__supporting {
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .checkbox[data-disabled="true"] {
    opacity: var(--md-sys-state-disabled-content-opacity);
    cursor: default;
  }
</style>
