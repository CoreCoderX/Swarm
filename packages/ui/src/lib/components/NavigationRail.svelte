<script lang="ts">
  import type { Snippet } from "svelte";

  import { Icon } from "../icons/index.js";
  import type { NavigationItem } from "./types.js";

  interface Props {
    items: readonly NavigationItem[];
    value: string;
    onchange: (id: string) => void;
    label: string;
    header?: Snippet;
    footer?: Snippet;
    class?: string;
  }

  const { items, value, onchange, label, header, footer, class: className = "" }: Props = $props();
</script>

<nav class="nav-rail {className}" aria-label={label}>
  {#if header !== undefined}
    <div class="nav-rail__slot">{@render header()}</div>
  {/if}
  <ul class="nav-rail__list">
    {#each items as item (item.id)}
      <li class="nav-rail__cell">
        <button
          type="button"
          class="nav-rail__item"
          aria-current={item.id === value ? "page" : undefined}
          disabled={item.disabled === true}
          onclick={() => {
            if (item.id !== value) onchange(item.id);
          }}
        >
          <span class="nav-rail__indicator">
            <Icon name={item.icon} />
            {#if item.badge !== undefined}
              <span class="nav-rail__badge md-typescale-label-small" aria-hidden="true">
                {item.badge}
              </span>
            {/if}
          </span>
          <span class="nav-rail__label md-typescale-label-medium">
            {item.label}
            {#if item.badge !== undefined}
              <span class="md-visually-hidden">({item.badge})</span>
            {/if}
          </span>
        </button>
      </li>
    {/each}
  </ul>
  {#if footer !== undefined}
    <div class="nav-rail__slot nav-rail__slot--footer">{@render footer()}</div>
  {/if}
</nav>

<style>
  .nav-rail {
    /* Widen the rail by the horizontal safe insets so destinations keep their
       full width while the surface extends behind cutouts and side bars. */
    width: calc(
      var(--md-comp-nav-rail-width) + var(--swarm-safe-left, 0px) + var(--swarm-safe-right, 0px)
    );
    min-height: 100%;
    padding-top: calc(var(--md-sys-space-3) + var(--swarm-safe-top, 0px));
    padding-right: var(--swarm-safe-right, 0px);
    padding-bottom: calc(var(--md-sys-space-3) + var(--swarm-safe-bottom, 0px));
    padding-left: var(--swarm-safe-left, 0px);
    background: var(--md-sys-color-surface);
    color: var(--md-sys-color-on-surface-variant);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .nav-rail__list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: var(--md-sys-space-2);
    width: 100%;
    justify-items: center;
  }

  .nav-rail__cell {
    width: 100%;
    display: flex;
    justify-content: center;
  }

  .nav-rail__item {
    display: grid;
    justify-items: center;
    gap: var(--md-sys-space-1);
    width: 100%;
    max-width: 4.5rem;
    padding: var(--md-sys-space-1) 0 var(--md-sys-space-2);
    border: none;
    border-radius: var(--md-sys-shape-corner-medium);
    background: transparent;
    color: inherit;
    font-family: inherit;
    cursor: pointer;
  }

  .nav-rail__indicator {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 3.5rem;
    height: var(--md-sys-space-8);
    border-radius: var(--md-sys-shape-corner-full);
  }

  .nav-rail__item:hover .nav-rail__indicator {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .nav-rail__item[aria-current="page"] {
    color: var(--md-sys-color-on-surface);
  }

  .nav-rail__item[aria-current="page"] .nav-rail__indicator {
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
  }

  .nav-rail__item:disabled {
    opacity: var(--md-sys-state-disabled-content-opacity);
    cursor: default;
  }

  .nav-rail__badge {
    position: absolute;
    inset-block-start: 0;
    inset-inline-end: 0.2rem;
    min-width: 1rem;
    padding-inline: 0.25rem;
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-error);
    color: var(--md-sys-color-on-error);
    line-height: 1rem;
    text-align: center;
  }

  .nav-rail__label {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .nav-rail__slot--footer {
    margin-block-start: auto;
  }
</style>
