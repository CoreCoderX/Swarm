<script lang="ts">
  import { Icon } from "../icons/index.js";
  import type { ButtonGroupItem, ControlSize } from "./types.js";

  interface Props {
    items: readonly ButtonGroupItem[];
    /** Selected item ids (controlled). */
    value: readonly string[];
    onchange: (next: readonly string[]) => void;
    /** Accessible name of the group. */
    label: string;
    selection?: "single" | "multiple";
    variant?: "filled" | "tonal" | "outlined";
    size?: ControlSize;
    class?: string;
  }

  const {
    items,
    value,
    onchange,
    label,
    selection = "single",
    variant = "outlined",
    size = "md",
    class: className = "",
  }: Props = $props();

  function toggle(item: ButtonGroupItem): void {
    if (item.disabled === true) {
      return;
    }
    const selected = value.includes(item.id);
    if (selection === "single") {
      if (!selected) {
        onchange([item.id]);
      }
      return;
    }
    onchange(selected ? value.filter((id) => id !== item.id) : [...value, item.id]);
  }
</script>

<div
  class="button-group {className}"
  role="group"
  aria-label={label}
  data-variant={variant}
  data-size={size}
>
  {#each items as item (item.id)}
    <button
      type="button"
      class="button-group__item"
      aria-pressed={value.includes(item.id)}
      disabled={item.disabled === true}
      onclick={() => toggle(item)}
    >
      {#if item.icon !== undefined}
        <Icon name={item.icon} size="sm" />
      {/if}
      <span>{item.label}</span>
    </button>
  {/each}
</div>

<style>
  .button-group {
    display: inline-flex;
    max-width: 100%;
    flex-wrap: nowrap;
    gap: var(--md-comp-outline-width);
    padding: var(--md-comp-outline-width);
    overflow-x: auto;
    overscroll-behavior-inline: contain;
    scrollbar-width: none;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-outline-variant);
    vertical-align: middle;
  }

  .button-group::-webkit-scrollbar {
    display: none;
  }

  .button-group__item {
    position: relative;
    display: inline-flex;
    flex: 0 0 auto;
    align-items: center;
    justify-content: center;
    gap: var(--md-sys-space-2);
    min-height: var(--md-comp-button-height);
    padding-inline: var(--md-comp-button-padding-inline);
    border: none;
    background: var(--md-sys-color-surface);
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    font-size: var(--md-sys-typescale-label-large-size);
    line-height: var(--md-sys-typescale-label-large-line-height);
    font-weight: var(--md-sys-typescale-label-large-weight);
    letter-spacing: var(--md-sys-typescale-label-large-tracking);
    white-space: nowrap;
    cursor: pointer;
    transition: background-color var(--md-sys-motion-duration-effects-fast)
      var(--md-sys-motion-spring-effects-fast);
  }

  .button-group__item:first-child {
    border-start-start-radius: var(--md-sys-shape-corner-full);
    border-end-start-radius: var(--md-sys-shape-corner-full);
    padding-inline-start: var(--md-sys-space-5);
  }

  .button-group__item:last-child {
    border-start-end-radius: var(--md-sys-shape-corner-full);
    border-end-end-radius: var(--md-sys-shape-corner-full);
    padding-inline-end: var(--md-sys-space-5);
  }

  .button-group[data-variant="tonal"] .button-group__item {
    background: var(--md-sys-color-surface-container-low);
  }

  .button-group[data-variant="filled"] .button-group__item {
    background: var(--md-sys-color-surface-container-highest);
  }

  .button-group[data-variant="tonal"] .button-group__item[aria-pressed="true"],
  .button-group[data-variant="outlined"] .button-group__item[aria-pressed="true"],
  .button-group[data-variant="filled"] .button-group__item[aria-pressed="true"] {
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
  }

  .button-group[data-variant="filled"] .button-group__item[aria-pressed="true"] {
    background: var(--md-sys-color-primary);
    color: var(--md-sys-color-on-primary);
  }

  .button-group[data-size="sm"] .button-group__item {
    min-height: calc(var(--md-comp-button-height) - var(--md-sys-space-2));
    font-size: var(--md-sys-typescale-label-medium-size);
    line-height: var(--md-sys-typescale-label-medium-line-height);
  }

  .button-group[data-size="lg"] .button-group__item {
    min-height: calc(var(--md-comp-button-height) + var(--md-sys-space-2));
    font-size: var(--md-sys-typescale-title-medium-size);
    line-height: var(--md-sys-typescale-title-medium-line-height);
  }

  .button-group__item:disabled {
    color: color-mix(in srgb, var(--md-sys-color-on-surface) 38%, transparent);
    cursor: default;
  }

  /* The group scrolls horizontally when its container is narrower than all
     segments. Draw the focus ring inset so the scroll container cannot clip it. */
  .button-group__item:focus-visible {
    z-index: 1;
    outline-offset: calc(-1 * (var(--md-comp-focus-ring-width) + var(--md-comp-outline-width)));
  }
</style>
