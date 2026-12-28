<script lang="ts">
  import { tick } from "svelte";

  import { Icon } from "../icons/index.js";
  import { restoreFocus } from "../internal/dom.js";
  import type { MenuItem } from "./types.js";

  interface Props {
    open: boolean;
    items: readonly MenuItem[];
    /** Accessible name of the menu list. */
    label: string;
    onclose: () => void;
    onselect: (item: MenuItem) => void;
    placement?: "bottom-start" | "bottom-end" | "top-start" | "top-end";
    /** Trigger element; pointer presses inside it are not treated as outside clicks. */
    owner?: Element | null;
    class?: string;
  }

  const {
    open,
    items,
    label,
    onclose,
    onselect,
    placement = "bottom-start",
    owner = null,
    class: className = "",
  }: Props = $props();

  let menuEl: HTMLDivElement | undefined = $state();
  let openSession = 0;
  let restoreOnClose = false;

  function itemButtons(): HTMLButtonElement[] {
    if (menuEl === undefined) {
      return [];
    }
    return Array.from(
      menuEl.querySelectorAll<HTMLButtonElement>("button[role^='menuitem']:not(:disabled)"),
    );
  }

  function focusIndex(index: number): void {
    const buttons = itemButtons();
    if (buttons.length === 0) {
      menuEl?.focus();
      return;
    }
    const wrapped = ((index % buttons.length) + buttons.length) % buttons.length;
    buttons[wrapped]?.focus();
  }

  function activate(item: MenuItem): void {
    if (item.disabled === true) {
      return;
    }
    restoreOnClose = true;
    onselect(item);
    onclose();
  }

  function handleKeydown(event: KeyboardEvent): void {
    const buttons = itemButtons();
    const active = document.activeElement;
    const current = buttons.findIndex((button) => button === active);
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        focusIndex(current + 1);
        break;
      case "ArrowUp":
        event.preventDefault();
        focusIndex(current < 0 ? buttons.length - 1 : current - 1);
        break;
      case "Home":
        event.preventDefault();
        focusIndex(0);
        break;
      case "End":
        event.preventDefault();
        focusIndex(buttons.length - 1);
        break;
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        restoreOnClose = true;
        onclose();
        break;
      case "Tab":
        restoreOnClose = false;
        onclose();
        break;
      default: {
        if (
          event.key.length === 1 &&
          /\S/.test(event.key) &&
          !event.ctrlKey &&
          !event.metaKey &&
          !event.altKey
        ) {
          const needle = event.key.toLocaleLowerCase();
          const match = buttons.findIndex((button) =>
            (button.dataset.label ?? "").toLocaleLowerCase().startsWith(needle),
          );
          if (match >= 0) {
            event.preventDefault();
            focusIndex(match);
          }
        }
      }
    }
  }

  function handleWindowPointerDown(event: PointerEvent): void {
    const target = event.target;
    if (!(target instanceof Node) || menuEl === undefined || menuEl.contains(target)) {
      return;
    }
    if (owner !== null && owner.contains(target)) {
      return;
    }
    restoreOnClose = false;
    onclose();
  }

  $effect(() => {
    if (!open) {
      return;
    }
    const session = ++openSession;
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    restoreOnClose = false;
    window.addEventListener("pointerdown", handleWindowPointerDown, true);
    void tick().then(() => {
      if (session !== openSession) {
        return;
      }
      // Focus the first enabled item; checkable menus may prefer the checked one.
      const buttons = itemButtons();
      const checked = buttons.findIndex((button) => button.getAttribute("aria-checked") === "true");
      focusIndex(checked >= 0 ? checked : 0);
    });
    return () => {
      window.removeEventListener("pointerdown", handleWindowPointerDown, true);
      if (restoreOnClose) {
        restoreFocus(previous);
      }
    };
  });
</script>

{#if open}
  <div
    bind:this={menuEl}
    class="menu {className}"
    role="menu"
    aria-label={label}
    data-placement={placement}
    tabindex="-1"
    onkeydown={handleKeydown}
  >
    {#each items as item (item.id)}
      {#if item.kind === "divider"}
        <div class="menu__divider" role="separator"></div>
      {:else}
        <button
          type="button"
          role={item.kind === "checkbox"
            ? "menuitemcheckbox"
            : item.kind === "radio"
              ? "menuitemradio"
              : "menuitem"}
          aria-checked={item.kind === "checkbox" || item.kind === "radio"
            ? item.checked === true
            : undefined}
          tabindex="-1"
          class="menu__item md-typescale-body-large"
          data-danger={item.danger === true ? "true" : undefined}
          data-label={item.label}
          disabled={item.disabled === true}
          onclick={() => activate(item)}
        >
          <span class="menu__leading" aria-hidden="true">
            {#if item.icon !== undefined}
              <Icon name={item.icon} size="sm" />
            {:else if item.kind === "checkbox" || item.kind === "radio"}
              {#if item.checked === true}
                <Icon name="check" size="sm" />
              {/if}
            {/if}
          </span>
          <span class="menu__label">{item.label}</span>
        </button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .menu {
    position: absolute;
    z-index: 40;
    min-width: var(--md-comp-menu-min-width);
    max-width: var(--md-comp-menu-max-width);
    max-height: 20rem;
    overflow-y: auto;
    padding-block: var(--md-sys-space-2);
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-on-surface);
    border-radius: var(--md-sys-shape-corner-small);
    box-shadow: var(--md-sys-elevation-level2);
    display: grid;
    outline: none;
  }

  .menu[data-placement="bottom-start"] {
    inset-block-start: calc(100% + var(--md-sys-space-1));
    inset-inline-start: 0;
  }

  .menu[data-placement="bottom-end"] {
    inset-block-start: calc(100% + var(--md-sys-space-1));
    inset-inline-end: 0;
  }

  .menu[data-placement="top-start"] {
    inset-block-end: calc(100% + var(--md-sys-space-1));
    inset-inline-start: 0;
  }

  .menu[data-placement="top-end"] {
    inset-block-end: calc(100% + var(--md-sys-space-1));
    inset-inline-end: 0;
  }

  .menu__item {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-3);
    min-height: var(--md-comp-button-height);
    padding-inline: var(--md-sys-space-3);
    border: none;
    background: transparent;
    color: inherit;
    font-family: inherit;
    text-align: start;
    cursor: pointer;
  }

  .menu__item:hover:not(:disabled),
  .menu__item:focus-visible {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) var(--md-sys-state-hover-opacity),
      transparent
    );
  }

  .menu__item:focus-visible {
    outline-offset: calc(var(--md-comp-focus-ring-offset) * -1);
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) var(--md-sys-state-focus-opacity),
      transparent
    );
  }

  .menu__item:disabled {
    color: color-mix(in srgb, var(--md-sys-color-on-surface) 38%, transparent);
    cursor: default;
  }

  .menu__item[data-danger="true"] {
    color: var(--md-sys-color-error);
  }

  .menu__leading {
    display: inline-flex;
    width: var(--md-sys-icon-size-small);
    height: var(--md-sys-icon-size-small);
    flex: none;
  }

  .menu__label {
    flex: 1;
    overflow-wrap: anywhere;
  }

  .menu__divider {
    height: var(--md-comp-outline-width);
    margin-block: var(--md-sys-space-2);
    background: var(--md-sys-color-outline-variant);
  }
</style>
