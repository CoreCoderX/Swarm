<script lang="ts">
  import type { Snippet } from "svelte";

  import { Icon, type IconName } from "../icons/index.js";
  import type { ButtonVariant, ControlSize } from "./types.js";

  interface Props {
    children: Snippet;
    variant?: ButtonVariant;
    size?: ControlSize;
    disabled?: boolean;
    type?: "button" | "submit" | "reset";
    icon?: IconName | undefined;
    trailingIcon?: IconName | undefined;
    href?: string;
    /** Toggle state; when defined the button exposes `aria-pressed`. */
    pressed?: boolean;
    ariaLabel?: string;
    class?: string;
    onclick?: (event: MouseEvent) => void;
  }

  const {
    children,
    variant = "filled",
    size = "md",
    disabled = false,
    type = "button",
    icon,
    trailingIcon,
    href,
    pressed,
    ariaLabel,
    class: className = "",
    onclick,
  }: Props = $props();

  function handleClick(event: MouseEvent): void {
    if (disabled) {
      event.preventDefault();
      return;
    }
    onclick?.(event);
  }
</script>

{#snippet content()}
  {#if icon !== undefined}
    <Icon name={icon} size="sm" />
  {/if}
  <span class="button__label">{@render children()}</span>
  {#if trailingIcon !== undefined}
    <Icon name={trailingIcon} size="sm" />
  {/if}
{/snippet}

{#if href !== undefined && !disabled}
  <a
    {href}
    class="button {className}"
    data-variant={variant}
    data-size={size}
    role={pressed === undefined ? undefined : "button"}
    aria-pressed={pressed}
    aria-label={ariaLabel}
    onclick={handleClick}
  >
    {@render content()}
  </a>
{:else}
  <button
    {type}
    class="button {className}"
    data-variant={variant}
    data-size={size}
    {disabled}
    aria-pressed={pressed}
    aria-label={ariaLabel}
    onclick={handleClick}
  >
    {@render content()}
  </button>
{/if}

<style>
  .button {
    --button-bg: var(--md-sys-color-primary);
    --button-fg: var(--md-sys-color-on-primary);
    --button-border: transparent;
    --button-shadow: none;
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--md-sys-space-2);
    min-height: var(--md-comp-button-height);
    padding-inline: var(--md-comp-button-padding-inline);
    border: var(--md-comp-outline-width) solid var(--button-border);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--button-bg);
    color: var(--button-fg);
    box-shadow: var(--button-shadow);
    font-family: inherit;
    font-size: var(--md-sys-typescale-label-large-size);
    line-height: var(--md-sys-typescale-label-large-line-height);
    font-weight: var(--md-sys-typescale-label-large-weight);
    letter-spacing: var(--md-sys-typescale-label-large-tracking);
    text-decoration: none;
    white-space: nowrap;
    cursor: pointer;
    overflow: hidden;
    isolation: isolate;
    transition-property: border-radius, background-color, box-shadow;
    transition-duration: var(--md-sys-motion-duration-spatial-fast);
    transition-timing-function: var(--md-sys-motion-spring-spatial-fast);
    -webkit-tap-highlight-color: transparent;
  }

  .button::before {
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

  .button:hover:not(:disabled)::before {
    opacity: var(--md-sys-state-hover-opacity);
  }

  .button:focus-visible::before {
    opacity: var(--md-sys-state-focus-opacity);
  }

  .button:active:not(:disabled)::before {
    opacity: var(--md-sys-state-pressed-opacity);
  }

  .button[data-variant="filled"] {
    --button-bg: var(--md-sys-color-primary);
    --button-fg: var(--md-sys-color-on-primary);
  }

  .button[data-variant="tonal"] {
    --button-bg: var(--md-sys-color-secondary-container);
    --button-fg: var(--md-sys-color-on-secondary-container);
  }

  .button[data-variant="outlined"] {
    --button-bg: transparent;
    --button-fg: var(--md-sys-color-primary);
    --button-border: var(--md-sys-color-outline);
  }

  .button[data-variant="text"] {
    --button-bg: transparent;
    --button-fg: var(--md-sys-color-primary);
    --button-border: transparent;
    padding-inline: var(--md-sys-space-3);
  }

  .button[data-variant="elevated"] {
    --button-bg: var(--md-sys-color-surface-container-low);
    --button-fg: var(--md-sys-color-primary);
    --button-shadow: var(--md-sys-elevation-level1);
  }

  .button[data-size="sm"] {
    min-height: calc(var(--md-comp-button-height) - var(--md-sys-space-2));
    padding-inline: var(--md-comp-button-padding-inline);
    font-size: var(--md-sys-typescale-label-medium-size);
    line-height: var(--md-sys-typescale-label-medium-line-height);
  }

  .button[data-size="lg"] {
    min-height: calc(var(--md-comp-button-height) + var(--md-sys-space-2));
    font-size: var(--md-sys-typescale-title-medium-size);
    line-height: var(--md-sys-typescale-title-medium-line-height);
  }

  .button:disabled {
    background: color-mix(in srgb, var(--md-sys-color-on-surface) 12%, transparent);
    color: color-mix(in srgb, var(--md-sys-color-on-surface) 38%, transparent);
    border-color: transparent;
    box-shadow: none;
    cursor: default;
  }

  .button[data-variant="outlined"]:disabled,
  .button[data-variant="text"]:disabled {
    background: transparent;
    border-color: color-mix(in srgb, var(--md-sys-color-on-surface) 12%, transparent);
  }

  .button__label {
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
