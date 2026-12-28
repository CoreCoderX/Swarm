<script lang="ts">
  interface Props {
    checked: boolean;
    /** Visible label and accessible name of the switch. */
    label: string;
    disabled?: boolean;
    /** Hide the visible label while keeping it as the accessible name. */
    hideLabel?: boolean;
    onchange: (checked: boolean) => void;
    class?: string;
  }

  const {
    checked,
    label,
    disabled = false,
    hideLabel = false,
    onchange,
    class: className = "",
  }: Props = $props();

  function handleClick(): void {
    if (!disabled) {
      onchange(!checked);
    }
  }
</script>

<button
  type="button"
  role="switch"
  class="switch {className}"
  data-hide-label={hideLabel ? "true" : undefined}
  aria-checked={checked}
  aria-label={hideLabel ? label : undefined}
  {disabled}
  onclick={handleClick}
>
  <span class="switch__track" aria-hidden="true">
    <span class="switch__thumb">
      {#if checked}
        <span class="switch__check"></span>
      {/if}
    </span>
  </span>
  {#if !hideLabel}
    <span class="switch__label md-typescale-body-large">{label}</span>
  {/if}
</button>

<style>
  .switch {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-3);
    padding: var(--md-sys-space-1) 0;
    border: none;
    background: transparent;
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    text-align: start;
    cursor: pointer;
    border-radius: var(--md-sys-shape-corner-small);
  }

  .switch__track {
    position: relative;
    display: inline-flex;
    align-items: center;
    flex: none;
    width: 3.5rem;
    height: var(--md-comp-switch-height);
    padding: var(--md-sys-space-1);
    border: 2px solid var(--md-sys-color-outline);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-surface-container-highest);
    transition:
      background-color var(--md-sys-motion-duration-spatial-fast)
        var(--md-sys-motion-spring-spatial-fast),
      border-color var(--md-sys-motion-duration-spatial-fast)
        var(--md-sys-motion-spring-spatial-fast);
  }

  .switch__thumb {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: calc(var(--md-comp-switch-height) - 0.75rem);
    height: calc(var(--md-comp-switch-height) - 0.75rem);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-outline);
    color: var(--md-sys-color-on-primary-container);
    transition:
      transform var(--md-sys-motion-duration-spatial-default)
        var(--md-sys-motion-spring-spatial-default),
      width var(--md-sys-motion-duration-spatial-default)
        var(--md-sys-motion-spring-spatial-default),
      height var(--md-sys-motion-duration-spatial-default)
        var(--md-sys-motion-spring-spatial-default),
      background-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast);
  }

  .switch[aria-checked="true"] .switch__track {
    background: var(--md-sys-color-primary);
    border-color: var(--md-sys-color-primary);
  }

  .switch[aria-checked="true"] .switch__thumb {
    width: calc(var(--md-comp-switch-height) + var(--md-sys-space-1));
    height: calc(var(--md-comp-switch-height) + var(--md-sys-space-1));
    background: var(--md-sys-color-on-primary);
    transform: translateX(calc(3.5rem - var(--md-comp-switch-height) - 0.75rem));
  }

  :global([dir="rtl"]) .switch[aria-checked="true"] .switch__thumb {
    transform: translateX(calc((3.5rem - var(--md-comp-switch-height) - 0.75rem) * -1));
  }

  .switch__check {
    width: 0.75rem;
    height: 0.75rem;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-primary);
  }

  .switch:disabled {
    opacity: var(--md-sys-state-disabled-content-opacity);
    cursor: default;
  }

  .switch__label {
    overflow-wrap: anywhere;
  }
</style>
