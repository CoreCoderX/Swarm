<script lang="ts">
  import { Icon } from "../icons/index.js";
  import { firstEnabled, isRtl, stepEnabled } from "../internal/dom.js";
  import type { TabItem } from "./types.js";

  interface Props {
    idBase: string;
    tabs: readonly TabItem[];
    selected: string;
    onselect: (id: string) => void;
    /** Accessible name of the tablist. */
    label: string;
    variant?: "primary" | "secondary";
    size?: "sm" | "md" | "lg";
    class?: string;
  }

  const {
    idBase,
    tabs,
    selected,
    onselect,
    label,
    variant = "primary",
    size = "md",
    class: className = "",
  }: Props = $props();

  const enabled = $derived(tabs.map((tab) => tab.disabled !== true));
  const selectedIndex = $derived.by(() => {
    const index = tabs.findIndex((tab) => tab.id === selected);
    return index >= 0 && enabled[index] === true ? index : firstEnabled(enabled);
  });

  const buttons: (HTMLButtonElement | undefined)[] = $state([]);
  let tablistEl: HTMLDivElement | undefined = $state();

  function focusTab(index: number): void {
    const button = buttons[index];
    if (button !== undefined) {
      button.focus();
    }
  }

  function move(currentIndex: number, step: number, loop: boolean): void {
    const next = stepEnabled(enabled, currentIndex, step, loop);
    const tab = tabs[next];
    if (next >= 0 && tab !== undefined) {
      onselect(tab.id);
      focusTab(next);
    }
  }

  function handleKeydown(event: KeyboardEvent): void {
    const target = event.target;
    const current = buttons.findIndex((button) => button === target);
    if (current < 0) {
      return;
    }
    const rtl = isRtl(tablistEl ?? null);
    switch (event.key) {
      case "ArrowRight":
        event.preventDefault();
        move(current, rtl ? -1 : 1, true);
        break;
      case "ArrowLeft":
        event.preventDefault();
        move(current, rtl ? 1 : -1, true);
        break;
      case "Home":
        event.preventDefault();
        move(-1, 1, false);
        break;
      case "End":
        event.preventDefault();
        move(tabs.length, -1, false);
        break;
      case "Enter":
      case " ":
        event.preventDefault();
        move(current, 0, false);
        break;
      default:
        break;
    }
  }

  function activate(index: number): void {
    const tab = tabs[index];
    if (tab !== undefined && tab.disabled !== true) {
      onselect(tab.id);
    }
  }
</script>

<div
  bind:this={tablistEl}
  class="tabs {className}"
  role="tablist"
  aria-label={label}
  data-variant={variant}
  data-size={size}
  tabindex="-1"
  onkeydown={handleKeydown}
>
  {#each tabs as tab, index (tab.id)}
    <button
      bind:this={buttons[index]}
      type="button"
      role="tab"
      id={`${idBase}-tab-${tab.id}`}
      aria-selected={tab.id === selected}
      aria-controls={tab.disabled === true ? undefined : `${idBase}-panel-${tab.id}`}
      tabindex={index === selectedIndex ? 0 : -1}
      class="tab"
      data-selected={tab.id === selected ? "true" : undefined}
      disabled={tab.disabled === true}
      onclick={() => activate(index)}
    >
      {#if tab.icon !== undefined}
        <Icon name={tab.icon} size="sm" />
      {/if}
      <span>{tab.label}</span>
    </button>
  {/each}
</div>

<style>
  .tabs {
    display: flex;
    align-items: stretch;
    gap: var(--md-sys-space-1);
    overflow-x: auto;
    scrollbar-width: thin;
    border-block-end: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
  }

  .tab {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--md-sys-space-2);
    flex: 0 0 auto;
    min-height: calc(var(--md-comp-button-height) + var(--md-sys-space-2));
    padding-inline: var(--md-sys-space-4);
    border: none;
    border-start-start-radius: var(--md-sys-shape-corner-small);
    border-start-end-radius: var(--md-sys-shape-corner-small);
    background: transparent;
    color: var(--md-sys-color-on-surface-variant);
    font-family: inherit;
    font-size: var(--md-sys-typescale-title-small-size);
    line-height: var(--md-sys-typescale-title-small-line-height);
    font-weight: var(--md-sys-typescale-title-small-weight);
    letter-spacing: var(--md-sys-typescale-title-small-tracking);
    white-space: nowrap;
    cursor: pointer;
    transition:
      background-color var(--md-sys-motion-duration-effects-fast)
        var(--md-sys-motion-spring-effects-fast),
      color var(--md-sys-motion-duration-effects-fast) var(--md-sys-motion-spring-effects-fast);
  }

  .tab::after {
    content: "";
    position: absolute;
    inset-inline: var(--md-sys-space-3);
    inset-block-end: 0;
    height: var(--md-comp-focus-ring-width);
    border-start-start-radius: var(--md-comp-focus-ring-width);
    border-start-end-radius: var(--md-comp-focus-ring-width);
    background: var(--md-sys-color-primary);
    opacity: 0;
    transform: scaleX(0.4);
    transition:
      opacity var(--md-sys-motion-duration-effects-fast) var(--md-sys-motion-spring-effects-fast),
      transform var(--md-sys-motion-duration-spatial-default)
        var(--md-sys-motion-spring-spatial-default);
  }

  .tab:hover:not(:disabled) {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .tab[data-selected="true"] {
    color: var(--md-sys-color-primary);
  }

  .tab[data-selected="true"]::after {
    opacity: 1;
    transform: scaleX(1);
  }

  .tab:disabled {
    color: color-mix(in srgb, var(--md-sys-color-on-surface) 38%, transparent);
    cursor: default;
  }

  .tabs[data-variant="secondary"] .tab[data-selected="true"] {
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
  }

  .tabs[data-variant="secondary"] .tab[data-selected="true"]::after {
    opacity: 0;
  }

  .tabs[data-size="sm"] .tab {
    min-height: var(--md-comp-button-height);
    padding-inline: var(--md-sys-space-3);
    font-size: var(--md-sys-typescale-label-large-size);
  }

  .tabs[data-size="lg"] .tab {
    min-height: calc(var(--md-comp-button-height) + var(--md-sys-space-4));
    padding-inline: var(--md-sys-space-6);
    font-size: var(--md-sys-typescale-title-medium-size);
  }
</style>
