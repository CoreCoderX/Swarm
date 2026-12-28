<script lang="ts">
  import type { Snippet } from "svelte";

  import { Icon, type IconName } from "../icons/index.js";

  interface Props {
    headline: string;
    supporting?: string;
    overline?: string;
    leadingIcon?: IconName;
    leading?: Snippet;
    trailing?: Snippet;
    trailingText?: string;
    selected?: boolean;
    disabled?: boolean;
    href?: string;
    onclick?: (event: MouseEvent) => void;
    class?: string;
  }

  const {
    headline,
    supporting,
    overline,
    leadingIcon,
    leading,
    trailing,
    trailingText,
    selected = false,
    disabled = false,
    href,
    onclick,
    class: className = "",
  }: Props = $props();

  const interactive = $derived((onclick !== undefined || href !== undefined) && !disabled);
</script>

{#snippet content()}
  {#if leading !== undefined || leadingIcon !== undefined}
    <span class="list-item__leading" aria-hidden="true">
      {#if leading !== undefined}
        {@render leading()}
      {:else if leadingIcon !== undefined}
        <Icon name={leadingIcon} />
      {/if}
    </span>
  {/if}
  <span class="list-item__text">
    {#if overline !== undefined}
      <span class="list-item__overline md-typescale-label-small">{overline}</span>
    {/if}
    <span class="list-item__headline md-typescale-body-large">{headline}</span>
    {#if supporting !== undefined}
      <span class="list-item__supporting md-typescale-body-medium">{supporting}</span>
    {/if}
  </span>
  {#if trailingText !== undefined}
    <span class="list-item__trailing-text md-typescale-label-medium md-numeric">
      {trailingText}
    </span>
  {/if}
  {#if trailing !== undefined}
    <span class="list-item__trailing">{@render trailing()}</span>
  {/if}
{/snippet}

<li
  class="list-item {className}"
  data-selected={selected ? "true" : undefined}
  data-disabled={disabled ? "true" : undefined}
  data-interactive={interactive ? "true" : undefined}
>
  {#if href !== undefined && !disabled}
    <a
      class="list-item__surface"
      {href}
      aria-current={selected ? "true" : undefined}
      onclick={(event) => onclick?.(event)}
    >
      {@render content()}
    </a>
  {:else if onclick !== undefined && !disabled}
    <button
      type="button"
      class="list-item__surface"
      aria-current={selected ? "true" : undefined}
      onclick={(event) => onclick(event)}
    >
      {@render content()}
    </button>
  {:else}
    <div class="list-item__surface">
      {@render content()}
    </div>
  {/if}
</li>

<style>
  .list-item {
    display: block;
    color: var(--md-sys-color-on-surface);
  }

  .list-item__surface {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-4);
    width: 100%;
    min-height: var(--md-comp-list-item-min-height);
    padding: var(--md-sys-space-2) var(--md-sys-space-4);
    border: none;
    background: transparent;
    color: inherit;
    font-family: inherit;
    text-align: start;
    text-decoration: none;
  }

  .list-item[data-interactive="true"] .list-item__surface {
    cursor: pointer;
    transition: background-color var(--md-sys-motion-duration-effects-fast)
      var(--md-sys-motion-spring-effects-fast);
  }

  .list-item[data-interactive="true"] .list-item__surface:hover {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .list-item__text:has(.list-item__supporting),
  .list-item__text:has(.list-item__overline) {
    padding-block: var(--md-sys-space-2);
  }

  .list-item[data-selected="true"] .list-item__surface {
    background: var(--md-sys-color-secondary-container);
    color: var(--md-sys-color-on-secondary-container);
  }

  /* Disabled items are plain list content, not native controls, so their text
     keeps accessible contrast; only the decorative icons are de-emphasized. */
  .list-item[data-disabled="true"] .list-item__leading,
  .list-item[data-disabled="true"] .list-item__trailing {
    opacity: var(--md-sys-state-disabled-content-opacity);
  }

  .list-item[data-disabled="true"] .list-item__headline {
    color: var(--md-sys-color-on-surface-variant);
  }

  .list-item__leading {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    color: var(--md-sys-color-on-surface-variant);
  }

  .list-item__text {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .list-item__overline {
    color: var(--md-sys-color-on-surface-variant);
  }

  .list-item__headline,
  .list-item__supporting {
    overflow-wrap: anywhere;
  }

  .list-item__supporting {
    color: var(--md-sys-color-on-surface-variant);
  }

  .list-item__trailing-text {
    flex: none;
    color: var(--md-sys-color-on-surface-variant);
  }

  .list-item__trailing {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: var(--md-sys-space-2);
  }
</style>
