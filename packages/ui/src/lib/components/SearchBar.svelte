<script lang="ts">
  import type { Snippet } from "svelte";

  import { Icon } from "../icons/index.js";
  import IconButton from "./IconButton.svelte";

  interface Props {
    /** Controlled search query; update it from `oninput`. */
    value?: string;
    /** Accessible name and placeholder for the search input. */
    label: string;
    placeholder?: string;
    /** Accessible label for the clear button; when omitted no clear button renders. */
    clearLabel?: string;
    disabled?: boolean;
    oninput?: (value: string) => void;
    onclear?: () => void;
    onsubmit?: (value: string) => void;
    /** Extra actions rendered at the trailing edge. */
    trailing?: Snippet;
    class?: string;
  }

  const {
    value = "",
    label,
    placeholder,
    clearLabel,
    disabled = false,
    oninput,
    onclear,
    onsubmit,
    trailing,
    class: className = "",
  }: Props = $props();

  function handleInput(event: Event & { currentTarget: HTMLInputElement }): void {
    oninput?.(event.currentTarget.value);
  }

  function handleSubmit(event: SubmitEvent): void {
    event.preventDefault();
    onsubmit?.(value);
  }

  function clear(): void {
    oninput?.("");
    onclear?.();
  }
</script>

<form class="search-bar {className}" role="search" aria-label={label} onsubmit={handleSubmit}>
  <span class="search-bar__icon" aria-hidden="true">
    <Icon name="search" />
  </span>
  <input
    class="search-bar__input md-typescale-body-large"
    type="search"
    {placeholder}
    {disabled}
    aria-label={label}
    {value}
    oninput={handleInput}
  />
  {#if value.length > 0 && clearLabel !== undefined}
    <IconButton icon="close" label={clearLabel} size="sm" {disabled} onclick={clear} />
  {/if}
  {#if trailing !== undefined}
    <span class="search-bar__trailing">{@render trailing()}</span>
  {/if}
</form>

<style>
  .search-bar {
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-2);
    min-height: var(--md-comp-searchbar-height);
    padding-inline: var(--md-sys-space-4) var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-surface-container-high);
    color: var(--md-sys-color-on-surface);
    box-shadow: var(--md-sys-elevation-level1);
  }

  .search-bar:focus-within {
    box-shadow: var(--md-sys-elevation-level2);
  }

  .search-bar:has(.search-bar__input:disabled) {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-container-opacity) * 100%),
      transparent
    );
    box-shadow: none;
  }

  .search-bar:has(.search-bar__input:disabled) .search-bar__icon {
    color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-content-opacity) * 100%),
      transparent
    );
  }

  .search-bar__icon {
    display: inline-flex;
    flex: none;
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-bar__input:disabled {
    color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-content-opacity) * 100%),
      transparent
    );
    -webkit-text-fill-color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-content-opacity) * 100%),
      transparent
    );
    cursor: default;
  }

  .search-bar__input {
    flex: 1;
    min-width: 0;
    height: var(--md-comp-searchbar-height);
    border: none;
    background: transparent;
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    outline: none;
  }

  .search-bar__input::placeholder {
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-bar__input::-webkit-search-cancel-button {
    appearance: none;
    display: none;
  }

  .search-bar__trailing {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-1);
  }
</style>
