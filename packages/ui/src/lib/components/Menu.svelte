<script lang="ts">
  import { tick } from "svelte";

  import { Icon } from "../icons/index.js";
  import { dismissibleOverlay } from "../internal/attachments.js";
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

  const viewportMargin = 8;
  const anchorGap = 4;

  let menuEl: HTMLDivElement | undefined = $state();
  let openSession = 0;
  let restoreOnClose = false;
  let previousFocus: HTMLElement | null = null;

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

  /** Nearest ancestor that becomes the containing block of fixed descendants. */
  function fixedContainingBlock(el: HTMLElement): HTMLElement | null {
    let current = el.parentElement;
    while (current !== null && current !== document.documentElement) {
      const style = getComputedStyle(current);
      if (
        style.transform !== "none" ||
        style.perspective !== "none" ||
        style.filter !== "none" ||
        style.backdropFilter !== "none" ||
        /(^|\s)(paint|layout|strict|content)(\s|$)/.test(style.contain) ||
        /(^|\s)(transform|perspective|filter|backdrop-filter)(\s|$)/.test(style.willChange)
      ) {
        return current;
      }
      current = current.parentElement;
    }
    return null;
  }

  /** Anchors the fixed menu to its trigger, flipping or clamping to fit its containing block. */
  function positionMenu(el: HTMLElement | undefined = menuEl): void {
    if (el === undefined) {
      return;
    }
    const anchor = owner instanceof HTMLElement ? owner : el.parentElement;
    if (anchor === null) {
      return;
    }
    const anchorRect = anchor.getBoundingClientRect();
    const containingBlock = fixedContainingBlock(el);
    let originX = 0;
    let originY = 0;
    let boundsWidth = window.innerWidth;
    let boundsHeight = window.innerHeight;
    if (containingBlock !== null) {
      const rect = containingBlock.getBoundingClientRect();
      originX = rect.left + containingBlock.clientLeft;
      originY = rect.top + containingBlock.clientTop;
      boundsWidth = containingBlock.clientWidth;
      boundsHeight = containingBlock.clientHeight;
    }

    const style = getComputedStyle(el);
    const tokenMaxWidth =
      Number.parseFloat(style.getPropertyValue("--md-comp-menu-max-width")) || 280;
    const maxWidth = Math.max(0, Math.min(tokenMaxWidth, boundsWidth - viewportMargin * 2));
    el.style.maxWidth = `${maxWidth}px`;
    el.style.maxHeight = `${Math.max(0, boundsHeight - viewportMargin * 2)}px`;

    const anchorLeft = anchorRect.left - originX;
    const anchorTop = anchorRect.top - originY;
    const anchorRight = anchorLeft + anchorRect.width;
    const anchorBottom = anchorTop + anchorRect.height;
    const width = el.offsetWidth;
    const height = el.offsetHeight;

    const spaceBelow = boundsHeight - viewportMargin - (anchorBottom + anchorGap);
    const spaceAbove = anchorTop - anchorGap - viewportMargin;
    const preferTop = placement.startsWith("top");
    const fitsAbove = height <= spaceAbove;
    const fitsBelow = height <= spaceBelow;
    let top: number;
    if (preferTop) {
      if (fitsAbove) {
        top = anchorTop - anchorGap - height;
      } else if (fitsBelow) {
        top = anchorBottom + anchorGap;
      } else if (spaceAbove >= spaceBelow) {
        el.style.maxHeight = `${Math.max(0, spaceAbove)}px`;
        top = viewportMargin;
      } else {
        el.style.maxHeight = `${Math.max(0, spaceBelow)}px`;
        top = anchorBottom + anchorGap;
      }
    } else if (fitsBelow) {
      top = anchorBottom + anchorGap;
    } else if (fitsAbove) {
      top = anchorTop - anchorGap - height;
    } else if (spaceAbove > spaceBelow) {
      el.style.maxHeight = `${Math.max(0, spaceAbove)}px`;
      top = viewportMargin;
    } else {
      el.style.maxHeight = `${Math.max(0, spaceBelow)}px`;
      top = anchorBottom + anchorGap;
    }

    const rtl = style.direction === "rtl";
    const alignStart = placement.endsWith("start");
    let left = alignStart
      ? rtl
        ? anchorRight - width
        : anchorLeft
      : rtl
        ? anchorLeft
        : anchorRight - width;
    left = Math.min(
      Math.max(left, viewportMargin),
      Math.max(viewportMargin, boundsWidth - viewportMargin - width),
    );

    el.style.left = `${Math.round(left)}px`;
    el.style.top = `${Math.round(top)}px`;
  }

  /**
   * Positions and focuses synchronously at mount: the menu is never painted at
   * the origin and focus never lands on an element that is still hidden.
   */
  function anchorAtMount(node: HTMLElement): () => void {
    positionMenu(node);
    // Capture the trigger before moving focus so closing can restore it; the
    // effect below runs after mount and would otherwise see the menu item.
    previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const buttons = Array.from(
      node.querySelectorAll<HTMLButtonElement>("button[role^='menuitem']:not(:disabled)"),
    );
    // Checkable menus may prefer the checked item.
    const checked = buttons.findIndex((button) => button.getAttribute("aria-checked") === "true");
    const target = buttons[checked >= 0 ? checked : 0];
    if (target !== undefined) {
      target.focus();
    } else {
      node.focus();
    }
    return () => {};
  }

  $effect(() => {
    if (!open) {
      return;
    }
    const session = ++openSession;
    restoreOnClose = false;
    const releaseOverlay = dismissibleOverlay(() => {
      restoreOnClose = true;
      onclose();
    });
    const reposition = (): void => positionMenu();
    window.addEventListener("pointerdown", handleWindowPointerDown, true);
    window.addEventListener("resize", reposition);
    window.addEventListener("scroll", reposition, true);
    let observer: ResizeObserver | undefined;
    void tick().then(() => {
      const el = menuEl;
      if (session !== openSession || el === undefined || el === null) {
        return;
      }
      positionMenu(el);
      const anchor = owner instanceof HTMLElement ? owner : (el.parentElement ?? null);
      if (typeof ResizeObserver !== "undefined" && anchor !== null) {
        observer = new ResizeObserver(reposition);
        observer.observe(el);
        observer.observe(anchor);
      }
    });
    return () => {
      releaseOverlay();
      window.removeEventListener("pointerdown", handleWindowPointerDown, true);
      window.removeEventListener("resize", reposition);
      window.removeEventListener("scroll", reposition, true);
      observer?.disconnect();
      if (restoreOnClose) {
        restoreFocus(previousFocus);
      }
    };
  });
</script>

{#if open}
  <div
    bind:this={menuEl}
    {@attach anchorAtMount}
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
          class="menu__item md-typescale-label-large"
          data-danger={item.danger === true ? "true" : undefined}
          data-label={item.label}
          disabled={item.disabled === true}
          onclick={() => activate(item)}
        >
          <span class="menu__leading" aria-hidden="true">
            {#if item.icon !== undefined}
              <Icon name={item.icon} />
            {:else if item.kind === "checkbox" || item.kind === "radio"}
              {#if item.checked === true}
                <Icon name="check" />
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
    position: fixed;
    z-index: 40;
    left: 0;
    top: 0;
    width: max-content;
    min-width: var(--md-comp-menu-min-width);
    max-width: var(--md-comp-menu-max-width);
    max-height: 20rem;
    overflow-y: auto;
    padding-block: var(--md-sys-space-2);
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-on-surface);
    border-radius: var(--md-sys-shape-corner-extra-small);
    box-shadow: var(--md-sys-elevation-level2);
    display: grid;
    outline: none;
  }

  .menu__item {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--md-sys-space-3);
    min-height: var(--md-comp-menu-item-height);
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
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .menu__item:focus-visible {
    outline-offset: calc(var(--md-comp-focus-ring-offset) * -1);
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-focus-opacity) * 100%),
      transparent
    );
  }

  .menu__item:disabled {
    color: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-disabled-content-opacity) * 100%),
      transparent
    );
    cursor: default;
  }

  .menu__item[data-danger="true"] {
    color: var(--md-sys-color-error);
  }

  .menu__leading {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--md-sys-icon-size-medium);
    height: var(--md-sys-icon-size-medium);
    flex: none;
  }

  .menu__label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .menu__divider {
    height: var(--md-comp-outline-width);
    margin-block: var(--md-sys-space-2);
    background: var(--md-sys-color-outline-variant);
  }
</style>
