<script lang="ts">
  import { Icon, type IconName } from "../icons/index.js";
  import type { ControlSize } from "./types.js";

  interface Props {
    icon: IconName;
    /** Required accessible label (icon-only control). */
    label: string;
    variant?: "standard" | "filled" | "tonal" | "outlined";
    size?: ControlSize;
    disabled?: boolean;
    /** Toggle state; when defined the button exposes `aria-pressed`. */
    selected?: boolean;
    type?: "button" | "submit" | "reset";
    mirror?: boolean;
    hasPopup?: "menu";
    expanded?: boolean;
    class?: string;
    onclick?: (event: MouseEvent) => void;
  }

  const {
    icon,
    label,
    variant = "standard",
    size = "md",
    disabled = false,
    selected,
    type = "button",
    mirror = false,
    hasPopup,
    expanded,
    class: className = "",
    onclick,
  }: Props = $props();
</script>

<button
  {type}
  class="icon-button {className}"
  data-variant={variant}
  data-size={size}
  aria-label={label}
  aria-pressed={selected}
  aria-haspopup={hasPopup}
  aria-expanded={expanded}
  {disabled}
  onclick={(event) => onclick?.(event)}
>
  <Icon name={icon} size={size === "sm" ? "sm" : "md"} {mirror} />
</button>

<style>
  .icon-button {
    --icon-button-bg: transparent;
    --icon-button-fg: var(--md-sys-color-on-surface-variant);
    --icon-button-border: transparent;
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: var(--md-comp-icon-button-size);
    height: var(--md-comp-icon-button-size);
    border: var(--md-comp-outline-width) solid var(--icon-button-border);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--icon-button-bg);
    color: var(--icon-button-fg);
    cursor: pointer;
    overflow: hidden;
    isolation: isolate;
    transition:
      border-radius var(--md-sys-motion-duration-spatial-fast)
        var(--md-sys-motion-spring-spatial-fast),
      background-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast);
    -webkit-tap-highlight-color: transparent;
  }

  .icon-button::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    background: currentColor;
    opacity: 0;
    pointer-events: none;
    transition: opacity var(--md-sys-motion-duration-effects-fast)
      var(--md-sys-motion-spring-effects-fast);
  }

  .icon-button:hover:not(:disabled)::before {
    opacity: var(--md-sys-state-hover-opacity);
  }

  .icon-button:focus-visible::before {
    opacity: var(--md-sys-state-focus-opacity);
  }

  .icon-button:active:not(:disabled)::before {
    opacity: var(--md-sys-state-pressed-opacity);
  }

  .icon-button[data-variant="standard"] {
    --icon-button-fg: var(--md-sys-color-on-surface-variant);
  }

  .icon-button[data-variant="standard"][aria-pressed="true"] {
    --icon-button-bg: var(--md-sys-color-secondary-container);
    --icon-button-fg: var(--md-sys-color-on-secondary-container);
  }

  .icon-button[data-variant="filled"] {
    --icon-button-bg: var(--md-sys-color-primary);
    --icon-button-fg: var(--md-sys-color-on-primary);
  }

  .icon-button[data-variant="filled"][aria-pressed="true"] {
    --icon-button-bg: var(--md-sys-color-primary);
    --icon-button-fg: var(--md-sys-color-on-primary);
  }

  .icon-button[data-variant="tonal"] {
    --icon-button-bg: var(--md-sys-color-secondary-container);
    --icon-button-fg: var(--md-sys-color-on-secondary-container);
  }

  .icon-button[data-variant="tonal"][aria-pressed="true"] {
    --icon-button-bg: var(--md-sys-color-secondary);
    --icon-button-fg: var(--md-sys-color-on-secondary);
  }

  .icon-button[data-variant="outlined"] {
    --icon-button-fg: var(--md-sys-color-on-surface-variant);
    --icon-button-border: var(--md-sys-color-outline);
  }

  .icon-button[data-variant="outlined"][aria-pressed="true"] {
    --icon-button-bg: var(--md-sys-color-inverse-surface);
    --icon-button-fg: var(--md-sys-color-inverse-on-surface);
  }

  .icon-button[data-size="sm"] {
    width: calc(var(--md-comp-icon-button-size) - var(--md-sys-space-2));
    height: calc(var(--md-comp-icon-button-size) - var(--md-sys-space-2));
  }

  .icon-button[data-size="lg"] {
    width: calc(var(--md-comp-icon-button-size) + var(--md-sys-space-2));
    height: calc(var(--md-comp-icon-button-size) + var(--md-sys-space-2));
  }

  .icon-button:disabled {
    background: transparent;
    border-color: transparent;
    color: color-mix(in srgb, var(--md-sys-color-on-surface) 38%, transparent);
    cursor: default;
  }
</style>
