<script lang="ts">
  import { tick } from "svelte";

  import { Icon } from "../icons/index.js";
  import { modal } from "../internal/attachments.js";
  import CircularProgress from "./CircularProgress.svelte";
  import IconButton from "./IconButton.svelte";
  import type { SearchResultItem } from "./types.js";

  interface Props {
    open: boolean;
    /** Controlled search query; update it from `oninput`. */
    query?: string;
    /** Accessible name of the search view dialog. */
    label: string;
    placeholder?: string;
    backLabel: string;
    clearLabel: string;
    results: readonly SearchResultItem[];
    /** Shown when there is no query or no result matches. */
    emptyText: string;
    loading?: boolean;
    loadingLabel?: string;
    oninput?: (value: string) => void;
    onclose: () => void;
    onselect: (id: string) => void;
    class?: string;
  }

  const {
    open,
    query = "",
    label,
    placeholder,
    backLabel,
    clearLabel,
    results,
    emptyText,
    loading = false,
    loadingLabel,
    oninput,
    onclose,
    onselect,
    class: className = "",
  }: Props = $props();

  const modalAttachment = modal(() => ({ dismissible: true, onclose }));
  let searchInput: HTMLInputElement | undefined = $state();
  let resultsEl: HTMLDivElement | undefined = $state();

  const showEmpty = $derived(!loading && results.length === 0);

  async function handleKeydown(event: KeyboardEvent): Promise<void> {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") {
      return;
    }
    if (resultsEl === undefined) {
      return;
    }
    const buttons = Array.from(
      resultsEl.querySelectorAll<HTMLButtonElement>("button[data-result]"),
    );
    if (buttons.length === 0) {
      return;
    }
    event.preventDefault();
    const current = buttons.findIndex((button) => button === document.activeElement);
    const next =
      event.key === "ArrowDown"
        ? current < 0
          ? 0
          : (current + 1) % buttons.length
        : current <= 0
          ? buttons.length - 1
          : current - 1;
    buttons[next]?.focus();
  }

  $effect(() => {
    if (open) {
      void tick().then(() => searchInput?.focus());
    }
  });
</script>

{#if open}
  <div class="search-view {className}">
    <div
      class="search-view__panel"
      role="dialog"
      aria-modal="true"
      aria-label={label}
      tabindex="-1"
      {@attach modalAttachment}
      onkeydown={handleKeydown}
    >
      <div class="search-view__bar">
        <IconButton icon="arrow_back" label={backLabel} mirror onclick={onclose} />
        <div class="search-view__field">
          <span class="search-view__icon" aria-hidden="true"><Icon name="search" /></span>
          <input
            bind:this={searchInput}
            class="search-view__input md-typescale-body-large"
            type="search"
            {placeholder}
            aria-label={label}
            value={query}
            oninput={(event) => oninput?.(event.currentTarget.value)}
          />
          {#if query.length > 0}
            <IconButton icon="close" label={clearLabel} size="sm" onclick={() => oninput?.("")} />
          {/if}
        </div>
      </div>
      <div class="search-view__body">
        {#if loading}
          <div class="search-view__status" role="status">
            <CircularProgress label={loadingLabel ?? emptyText} variant="wavy" size={40} />
            <span class="search-view__status-text md-typescale-body-medium">
              {loadingLabel ?? emptyText}
            </span>
          </div>
        {:else if showEmpty}
          <div class="search-view__status">
            <span class="search-view__empty-icon" aria-hidden="true">
              <Icon name="search" size="lg" />
            </span>
            <p class="search-view__status-text md-typescale-body-medium">{emptyText}</p>
          </div>
        {:else}
          <div bind:this={resultsEl} class="search-view__results" role="list">
            {#each results as result (result.id)}
              <div class="search-view__row" role="listitem">
                <button
                  type="button"
                  class="search-view__result"
                  data-result
                  onclick={() => onselect(result.id)}
                >
                  <span class="search-view__result-icon" aria-hidden="true">
                    <Icon name={result.icon ?? "search"} />
                  </span>
                  <span class="search-view__result-text">
                    <span class="md-typescale-body-large">{result.title}</span>
                    {#if result.supporting !== undefined}
                      <span class="md-typescale-body-small search-view__supporting">
                        {result.supporting}
                      </span>
                    {/if}
                  </span>
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .search-view {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: flex;
    justify-content: center;
    background: color-mix(in srgb, var(--md-sys-color-scrim) 40%, transparent);
  }

  .search-view__panel {
    width: min(100%, 44rem);
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--md-sys-color-surface-container-low);
    color: var(--md-sys-color-on-surface);
    outline: none;
    overflow: hidden;
  }

  .search-view__bar {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-2);
    padding: var(--md-sys-space-3) var(--md-sys-space-4);
  }

  .search-view__field {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-2);
    min-height: var(--md-comp-searchbar-height);
    padding-inline: var(--md-sys-space-4) var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-surface-container-high);
  }

  .search-view__icon {
    display: inline-flex;
    flex: none;
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-view__input {
    flex: 1;
    min-width: 0;
    height: var(--md-comp-searchbar-height);
    border: none;
    background: transparent;
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    outline: none;
  }

  .search-view__input::-webkit-search-cancel-button {
    appearance: none;
    display: none;
  }

  .search-view__body {
    flex: 1;
    overflow-y: auto;
    padding-block-end: var(--md-sys-space-6);
  }

  .search-view__status {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--md-sys-space-4);
    margin: 0;
    padding-block: var(--md-sys-space-8) var(--md-sys-space-6);
    padding-inline: var(--md-sys-space-5);
    color: var(--md-sys-color-on-surface-variant);
    text-align: center;
  }

  .search-view__status-text {
    margin: 0;
  }

  .search-view__empty-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--md-sys-space-9);
    height: var(--md-sys-space-9);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-surface-container-high);
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-view__results {
    display: grid;
    padding-inline: var(--md-sys-space-2);
  }

  .search-view__result {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-4);
    width: 100%;
    min-height: var(--md-comp-list-item-two-line-min-height);
    padding: var(--md-sys-space-2) var(--md-sys-space-4);
    border: none;
    border-radius: var(--md-sys-shape-corner-full);
    background: transparent;
    color: inherit;
    font-family: inherit;
    text-align: start;
    cursor: pointer;
  }

  .search-view__result:hover,
  .search-view__result:focus-visible {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .search-view__result-icon {
    display: inline-flex;
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-view__result-text {
    display: grid;
    gap: var(--md-sys-space-1);
    min-width: 0;
  }

  .search-view__supporting {
    color: var(--md-sys-color-on-surface-variant);
  }
</style>
