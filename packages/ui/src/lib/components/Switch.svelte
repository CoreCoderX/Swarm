<script lang="ts">
  import { Icon } from "../icons/index.js";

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
    <span class="switch__state-layer"></span>
    <span class="switch__handle">
      {#if checked}
        <span class="switch__icon"><Icon name="check" /></span>
      {/if}
    </span>
  </span>
  {#if !hideLabel}
    <span class="switch__label md-typescale-body-large">{label}</span>
  {/if}
</button>

<style>
  /* Geometry, colours and states follow the Material 3 Expressive switch:
     52x32 track (48x28 in compact density), 16px unselected handle, 24px
     selected handle with a 16px check icon, 28px pressed handle and a 40px
     state layer. All offsets are logical so RTL mirrors automatically. */
  .switch {
    --switch-track-bg: var(--md-sys-color-surface-container-highest);
    --switch-track-outline: var(--md-sys-color-outline);
    --switch-handle-bg: var(--md-sys-color-outline);
    --switch-icon-color: transparent;
    --switch-state-color: var(--md-sys-color-on-surface);
    --switch-handle-size: var(--md-comp-switch-handle-size);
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
    -webkit-tap-highlight-color: transparent;
  }

  .switch[aria-checked="true"] {
    --switch-track-bg: var(--md-sys-color-primary);
    --switch-track-outline: transparent;
    --switch-handle-bg: var(--md-sys-color-on-primary);
    --switch-icon-color: var(--md-sys-color-on-primary-container);
    --switch-state-color: var(--md-sys-color-primary);
    --switch-handle-size: var(--md-comp-switch-handle-selected-size);
  }

  .switch:not(:disabled):hover,
  .switch:not(:disabled):focus-visible,
  .switch:not(:disabled):active {
    --switch-handle-bg: var(--md-sys-color-on-surface-variant);
  }

  .switch[aria-checked="true"]:not(:disabled):hover,
  .switch[aria-checked="true"]:not(:disabled):focus-visible,
  .switch[aria-checked="true"]:not(:disabled):active {
    --switch-handle-bg: var(--md-sys-color-primary-container);
  }

  .switch:active:not(:disabled) {
    --switch-handle-size: var(--md-comp-switch-handle-pressed-size);
  }

  .switch:disabled {
    --switch-track-bg: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-container-opacity) * 100%),
      transparent
    );
    --switch-track-outline: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-container-opacity) * 100%),
      transparent
    );
    --switch-handle-bg: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-content-opacity) * 100%),
      transparent
    );
    --switch-state-color: transparent;
    cursor: default;
  }

  .switch[aria-checked="true"]:disabled {
    --switch-track-outline: transparent;
    --switch-handle-bg: var(--md-sys-color-surface);
    --switch-icon-color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-content-opacity) * 100%),
      transparent
    );
  }

  /* The state layer is a 40px circle that rides with the handle, so put the
     focus ring on the track itself instead of the whole button. */
  .switch:focus-visible {
    outline: none;
  }

  .switch:focus-visible .switch__track {
    outline: var(--md-comp-focus-ring-width) solid var(--md-sys-color-primary);
    outline-offset: var(--md-comp-focus-ring-offset);
  }

  .switch__track {
    position: relative;
    display: inline-flex;
    align-items: center;
    flex: none;
    width: var(--md-comp-switch-width);
    height: var(--md-comp-switch-height);
    border-radius: var(--md-sys-shape-corner-full);
  }

  .switch__track::before {
    content: "";
    position: absolute;
    inset: 0;
    border: 2px solid var(--switch-track-outline);
    border-radius: inherit;
    background: var(--switch-track-bg);
    transition:
      background-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast),
      border-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast);
  }

  .switch__state-layer {
    position: absolute;
    inset-block-start: calc(
      (var(--md-comp-switch-height) - var(--md-comp-switch-state-layer-size)) / 2
    );
    inset-inline-start: calc(
      var(--md-comp-switch-height) / 2 - var(--md-comp-switch-state-layer-size) / 2
    );
    width: var(--md-comp-switch-state-layer-size);
    height: var(--md-comp-switch-state-layer-size);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--switch-state-color);
    opacity: 0;
    pointer-events: none;
    transition:
      inset-inline-start var(--md-sys-motion-duration-spatial-fast)
        var(--md-sys-motion-spring-spatial-fast),
      opacity var(--md-sys-motion-duration-effects-fast) var(--md-sys-motion-spring-effects-fast);
  }

  .switch[aria-checked="true"] .switch__state-layer {
    inset-inline-start: calc(
      var(--md-comp-switch-width) - var(--md-comp-switch-height) / 2 -
        var(--md-comp-switch-state-layer-size) / 2
    );
  }

  .switch:hover:not(:disabled) .switch__state-layer {
    opacity: var(--md-sys-state-hover-opacity);
  }

  .switch:focus-visible .switch__state-layer {
    opacity: var(--md-sys-state-focus-opacity);
  }

  .switch:active:not(:disabled) .switch__state-layer {
    opacity: var(--md-sys-state-pressed-opacity);
  }

  .switch__handle {
    position: absolute;
    inset-block-start: calc((var(--md-comp-switch-height) - var(--switch-handle-size)) / 2);
    inset-inline-start: calc((var(--md-comp-switch-height) - var(--switch-handle-size)) / 2);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--switch-handle-size);
    height: var(--switch-handle-size);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--switch-handle-bg);
    color: var(--switch-icon-color);
    transition:
      inset-inline-start var(--md-sys-motion-duration-spatial-fast)
        var(--md-sys-motion-spring-spatial-fast),
      width var(--md-sys-motion-duration-spatial-fast) var(--md-sys-motion-spring-spatial-fast),
      height var(--md-sys-motion-duration-spatial-fast) var(--md-sys-motion-spring-spatial-fast),
      inset-block-start var(--md-sys-motion-duration-spatial-fast)
        var(--md-sys-motion-spring-spatial-fast),
      background-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast);
  }

  .switch[aria-checked="true"] .switch__handle {
    inset-inline-start: calc(
      var(--md-comp-switch-width) - (var(--md-comp-switch-height) + var(--switch-handle-size)) / 2
    );
  }

  .switch:active:not(:disabled) .switch__handle {
    transition-duration: var(--md-sys-motion-duration-effects-fast);
  }

  .switch:disabled .switch__handle {
    transition: none;
  }

  .switch__icon {
    --md-icon-size: var(--md-comp-switch-icon-size);
    display: inline-flex;
  }

  .switch__label {
    overflow-wrap: break-word;
  }

  .switch:disabled .switch__label {
    color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-content-opacity) * 100%),
      transparent
    );
  }
</style>
