<script lang="ts">
  import type { Snippet } from "svelte";

  import { Icon } from "../icons/index.js";
  import type { NavigationItem } from "./types.js";

  interface Props {
    items: readonly NavigationItem[];
    value: string;
    onchange: (id: string) => void;
    label: string;
    /** Optional brand or context block at the top of the drawer. */
    headline?: Snippet;
    /** Optional block pinned to the bottom (for example appearance controls). */
    footer?: Snippet;
    class?: string;
  }

  const {
    items,
    value,
    onchange,
    label,
    headline,
    footer,
    class: className = "",
  }: Props = $props();
</script>

<nav class="nav-drawer {className}" aria-label={label}>
  {#if headline !== undefined}
    <div class="nav-drawer__headline">{@render headline()}</div>
  {/if}
  <ul class="nav-drawer__list">
    {#each items as item (item.id)}
      <li>
        <button
          type="button"
          class="nav-drawer__item md-typescale-label-large"
          aria-current={item.id === value ? "page" : undefined}
          disabled={item.disabled === true}
          onclick={() => {
            if (item.id !== value) onchange(item.id);
          }}
        >
          <Icon name={item.icon} />
          <span class="nav-drawer__label">{item.label}</span>
          {#if item.badge !== undefined}
            <span class="nav-drawer__badge md-typescale-label-small">{item.badge}</span>
          {/if}
        </button>
      </li>
    {/each}
  </ul>
  {#if footer !== undefined}
    <div class="nav-drawer__footer">{@render footer()}</div>
  {/if}
</nav>

<style>
  .nav-drawer {
    /* Widen the drawer by the horizontal safe insets so destinations keep
       their full width while the surface extends behind cutouts and side bars. */
    width: calc(
      var(--md-comp-nav-drawer-width) + var(--swarm-safe-left, 0px) + var(--swarm-safe-right, 0px)
    );
    min-height: 100%;
    padding-top: calc(var(--md-sys-space-3) + var(--swarm-safe-top, 0px));
    padding-right: calc(var(--md-sys-space-3) + var(--swarm-safe-right, 0px));
    padding-bottom: calc(var(--md-sys-space-4) + var(--swarm-safe-bottom, 0px));
    padding-left: calc(var(--md-sys-space-3) + var(--swarm-safe-left, 0px));
    background: var(--md-sys-color-surface-container-low);
    color: var(--md-sys-color-on-surface-variant);
    display: flex;
    flex-direction: column;
    gap: var(--md-sys-space-3);
  }

  .nav-drawer__headline {
    padding: var(--md-sys-space-2) var(--md-sys-space-4);
    color: var(--md-sys-color-on-surface);
  }

  .nav-drawer__list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .nav-drawer__item {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-3);
    width: 100%;
    min-height: var(--md-comp-list-item-min-height);
    padding-inline: var(--md-sys-space-4);
    border: none;
    border-radius: var(--md-sys-shape-corner-full);
    background: transparent;
    color: inherit;
    font-family: inherit;
    text-align: start;
    cursor: pointer;
  }

  .nav-drawer__item:hover:not(:disabled) {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .nav-drawer__item[aria-current="page"] {
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
  }

  .nav-drawer__item:disabled {
    opacity: var(--md-sys-state-disabled-content-opacity);
    cursor: default;
  }

  .nav-drawer__label {
    flex: 1;
    overflow-wrap: anywhere;
  }

  .nav-drawer__badge {
    flex: none;
    min-width: 1.25rem;
    padding-inline: 0.35rem;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-error);
    color: var(--md-sys-color-on-error);
    line-height: 1.25rem;
    text-align: center;
  }

  .nav-drawer__footer {
    margin-block-start: auto;
    padding: var(--md-sys-space-2);
  }
</style>
