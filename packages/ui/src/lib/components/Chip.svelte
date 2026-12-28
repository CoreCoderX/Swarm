<script lang="ts">
  import { Icon, type IconName } from "../icons/index.js";

  interface Props {
    label: string;
    variant?: "assist" | "filter" | "input" | "suggestion";
    selected?: boolean;
    disabled?: boolean;
    icon?: IconName;
    /** Accessible label for the remove button (required for input chips). */
    removeLabel?: string;
    onclick?: () => void;
    onremove?: () => void;
    class?: string;
  }

  const {
    label,
    variant = "assist",
    selected = false,
    disabled = false,
    icon,
    removeLabel,
    onclick,
    onremove,
    class: className = "",
  }: Props = $props();

  const showCheck = $derived(variant === "filter" && selected);
  const leadingIcon = $derived(showCheck ? "check" : icon);
</script>

{#if variant === "input"}
  <span class="chip chip--input {className}" data-selected={selected ? "true" : undefined}>
    {#if leadingIcon !== undefined}
      <Icon name={leadingIcon} size="sm" />
    {/if}
    <span class="chip__label md-typescale-label-large">{label}</span>
    {#if onremove !== undefined}
      <button
        type="button"
        class="chip__remove"
        aria-label={removeLabel ?? label}
        {disabled}
        onclick={() => {
          if (!disabled) {
            onremove();
          }
        }}
      >
        <Icon name="close" size="sm" />
      </button>
    {/if}
  </span>
{:else}
  <button
    type="button"
    class="chip {className}"
    data-variant={variant}
    aria-pressed={variant === "filter" ? selected : undefined}
    {disabled}
    onclick={() => {
      if (!disabled) {
        onclick?.();
      }
    }}
  >
    {#if leadingIcon !== undefined}
      <Icon name={leadingIcon} size="sm" />
    {/if}
    <span class="chip__label md-typescale-label-large">{label}</span>
  </button>
{/if}

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-2);
    min-height: var(--md-comp-chip-height);
    padding-inline: var(--md-sys-space-4);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    border-radius: var(--md-sys-shape-corner-small);
    background: transparent;
    color: var(--md-sys-color-on-surface-variant);
    font-family: inherit;
    cursor: pointer;
    transition:
      border-radius var(--md-sys-motion-duration-spatial-fast)
        var(--md-sys-motion-spring-spatial-fast),
      background-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast);
    -webkit-tap-highlight-color: transparent;
  }

  button.chip:hover:not(:disabled) {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface-variant) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  button.chip:focus-visible {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface-variant) calc(var(--md-sys-state-focus-opacity) * 100%),
      transparent
    );
  }

  .chip[aria-pressed="true"],
  .chip[data-selected="true"] {
    background: var(--md-sys-color-secondary-container);
    border-color: transparent;
    color: var(--md-sys-color-on-secondary-container);
  }

  .chip[data-variant="suggestion"] {
    border-color: var(--md-sys-color-outline-variant);
    color: var(--md-sys-color-on-surface-variant);
  }

  .chip[data-variant="assist"] {
    color: var(--md-sys-color-on-surface);
  }

  .chip:disabled {
    opacity: var(--md-sys-state-disabled-content-opacity);
    cursor: default;
  }

  .chip__label {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .chip--input {
    cursor: default;
    padding-inline-end: var(--md-sys-space-1);
  }

  .chip__remove {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--md-sys-icon-size-large);
    height: var(--md-sys-icon-size-large);
    border: none;
    border-radius: var(--md-sys-shape-corner-full);
    background: transparent;
    color: inherit;
    cursor: pointer;
  }

  .chip__remove:hover:not(:disabled) {
    background: color-mix(
      in srgb,
      currentColor calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }
</style>
