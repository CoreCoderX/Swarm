<script lang="ts">
  import { Icon } from "../icons/index.js";
  import type { NavigationItem } from "./types.js";

  interface Props {
    items: readonly NavigationItem[];
    value: string;
    onchange: (id: string) => void;
    /** Accessible name of the navigation landmark. */
    label: string;
    class?: string;
  }

  const { items, value, onchange, label, class: className = "" }: Props = $props();
</script>

<nav class="nav-bar {className}" aria-label={label}>
  <ul class="nav-bar__list">
    {#each items as item (item.id)}
      <li class="nav-bar__cell">
        <button
          type="button"
          class="nav-bar__item"
          aria-current={item.id === value ? "page" : undefined}
          disabled={item.disabled === true}
          onclick={() => {
            if (item.id !== value) onchange(item.id);
          }}
        >
          <span class="nav-bar__indicator">
            <Icon name={item.icon} />
            {#if item.badge !== undefined}
              <span class="nav-bar__badge md-typescale-label-small" aria-hidden="true">
                {item.badge}
              </span>
            {/if}
          </span>
          <span class="nav-bar__label md-typescale-label-medium">
            {item.label}
            {#if item.badge !== undefined}
              <span class="md-visually-hidden">({item.badge})</span>
            {/if}
          </span>
        </button>
      </li>
    {/each}
  </ul>
</nav>

<style>
  .nav-bar {
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-on-surface-variant);
  }

  .nav-bar__list {
    list-style: none;
    margin: 0;
    /* The bar's surface extends behind the gesture bar and side cutouts; the
       destination row stays above them. */
    padding-top: var(--md-sys-space-2);
    padding-right: calc(var(--md-sys-space-2) + var(--swarm-safe-right, 0px));
    padding-bottom: var(--swarm-safe-bottom, 0px);
    padding-left: calc(var(--md-sys-space-2) + var(--swarm-safe-left, 0px));
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    min-height: calc(var(--md-comp-nav-bar-height) + var(--swarm-safe-bottom, 0px));
  }

  .nav-bar__cell {
    display: flex;
    justify-content: center;
  }

  .nav-bar__item {
    display: grid;
    justify-items: center;
    gap: var(--md-sys-space-1);
    flex: 1;
    max-width: 6rem;
    padding: var(--md-sys-space-1) var(--md-sys-space-1) var(--md-sys-space-3);
    border: none;
    border-radius: var(--md-sys-shape-corner-medium);
    background: transparent;
    color: inherit;
    font-family: inherit;
    cursor: pointer;
  }

  .nav-bar__indicator {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 4rem;
    height: var(--md-sys-space-8);
    border-radius: var(--md-sys-shape-corner-full);
    transition: background-color var(--md-sys-motion-duration-effects-fast)
      var(--md-sys-motion-spring-effects-fast);
  }

  .nav-bar__item:hover .nav-bar__indicator {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .nav-bar__item[aria-current="page"] {
    color: var(--md-sys-color-on-surface);
  }

  .nav-bar__item[aria-current="page"] .nav-bar__indicator {
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
  }

  .nav-bar__item:disabled {
    opacity: var(--md-sys-state-disabled-content-opacity);
    cursor: default;
  }

  .nav-bar__badge {
    position: absolute;
    inset-block-start: 0;
    inset-inline-end: 0.35rem;
    min-width: 1rem;
    padding-inline: 0.25rem;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-error);
    color: var(--md-sys-color-on-error);
    line-height: 1rem;
    text-align: center;
  }

  .nav-bar__label {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
