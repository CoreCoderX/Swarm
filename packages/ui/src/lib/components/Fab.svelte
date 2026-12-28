<script lang="ts">
  import type { Snippet } from "svelte";

  import { Icon, type IconName } from "../icons/index.js";
  import type { ControlSize } from "./types.js";

  interface Props {
    icon: IconName;
    /** Required accessible name for the FAB. */
    label: string;
    size?: ControlSize;
    color?: "primary" | "secondary" | "tertiary" | "surface";
    variant?: "filled" | "tonal";
    /** When provided the FAB renders extended with this label text. */
    children?: Snippet;
    disabled?: boolean;
    hasPopup?: "menu";
    expanded?: boolean;
    class?: string;
    onclick?: (event: MouseEvent) => void;
  }

  const {
    icon,
    label,
    size = "md",
    color = "primary",
    variant = "filled",
    children,
    disabled = false,
    hasPopup,
    expanded,
    class: className = "",
    onclick,
  }: Props = $props();
</script>

<button
  type="button"
  class="fab {className}"
  data-size={size}
  data-color={color}
  data-variant={variant}
  data-extended={children === undefined ? undefined : "true"}
  aria-label={label}
  aria-haspopup={hasPopup}
  aria-expanded={expanded}
  {disabled}
  onclick={(event) => onclick?.(event)}
>
  <Icon name={icon} size="md" />
  {#if children !== undefined}
    <span class="fab__label">{@render children()}</span>
  {/if}
</button>

<style>
  .fab {
    --fab-bg: var(--md-sys-color-primary-container);
    --fab-fg: var(--md-sys-color-on-primary-container);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--md-sys-space-3);
    min-width: calc(var(--md-comp-icon-button-size) + var(--md-sys-space-6));
    height: calc(var(--md-comp-icon-button-size) + var(--md-sys-space-6));
    padding-inline: var(--md-sys-space-4);
    border: none;
    border-radius: var(--md-sys-shape-corner-large);
    background: var(--fab-bg);
    color: var(--fab-fg);
    box-shadow: var(--md-sys-elevation-level3);
    font-family: inherit;
    font-size: var(--md-sys-typescale-label-large-size);
    line-height: var(--md-sys-typescale-label-large-line-height);
    font-weight: var(--md-sys-typescale-label-large-weight);
    letter-spacing: var(--md-sys-typescale-label-large-tracking);
    cursor: pointer;
    transition:
      border-radius var(--md-sys-motion-duration-spatial-default)
        var(--md-sys-motion-spring-spatial-default),
      box-shadow var(--md-sys-motion-duration-effects-default)
        var(--md-sys-motion-spring-effects-default);
  }

  .fab:hover:not(:disabled) {
    box-shadow: var(--md-sys-elevation-level4);
  }

  .fab:active:not(:disabled) {
    border-radius: var(--md-sys-shape-corner-medium);
    box-shadow: var(--md-sys-elevation-level3);
  }

  .fab[data-color="secondary"] {
    --fab-bg: var(--md-sys-color-secondary-container);
    --fab-fg: var(--md-sys-color-on-secondary-container);
  }

  .fab[data-color="tertiary"] {
    --fab-bg: var(--md-sys-color-tertiary-container);
    --fab-fg: var(--md-sys-color-on-tertiary-container);
  }

  .fab[data-color="surface"] {
    --fab-bg: var(--md-sys-color-surface-container-high);
    --fab-fg: var(--md-sys-color-primary);
  }

  .fab[data-variant="tonal"] {
    --fab-bg: var(--md-sys-color-secondary-container);
    --fab-fg: var(--md-sys-color-on-secondary-container);
    box-shadow: none;
  }

  .fab[data-size="sm"] {
    min-width: var(--md-comp-icon-button-size);
    height: var(--md-comp-icon-button-size);
    padding-inline: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-medium);
  }

  .fab[data-size="lg"] {
    min-width: calc(var(--md-comp-icon-button-size) + var(--md-sys-space-8));
    height: calc(var(--md-comp-icon-button-size) + var(--md-sys-space-8));
    border-radius: var(--md-sys-shape-corner-extra-large);
  }

  .fab[data-extended="true"] {
    padding-inline: var(--md-sys-space-5);
    border-radius: var(--md-sys-shape-corner-large);
  }

  .fab:disabled {
    background: color-mix(in srgb, var(--md-sys-color-on-surface) 12%, transparent);
    color: color-mix(in srgb, var(--md-sys-color-on-surface) 38%, transparent);
    box-shadow: none;
    cursor: default;
  }

  .fab__label {
    white-space: nowrap;
  }
</style>
