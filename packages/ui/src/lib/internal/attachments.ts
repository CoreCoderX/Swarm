// Svelte attachments for modal focus management and roving-tabindex toolbars.

import type { Attachment } from "svelte/attachments";

import { focusableElements, isRtl, restoreFocus } from "./dom.js";

export interface ModalOptions {
  /** Whether Escape closes the modal. */
  readonly dismissible: boolean;
  /** Called when Escape is pressed on a dismissible modal. */
  readonly onclose: () => void;
}

/**
 * Traps Tab focus inside a modal surface, focuses `[data-autofocus]`, the first
 * focusable child, or the surface itself on mount, closes on Escape, and
 * restores focus to the previously focused element on teardown. The host
 * element must be focusable (`tabindex="-1"`) for fallback focus.
 */
export function modal(getOptions: () => ModalOptions): Attachment<HTMLElement> {
  return (node) => {
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;

    const initial =
      node.querySelector<HTMLElement>("[data-autofocus]") ?? focusableElements(node)[0] ?? node;
    initial.focus();

    const onKeydown = (event: KeyboardEvent): void => {
      const options = getOptions();
      if (event.key === "Escape" && options.dismissible) {
        event.preventDefault();
        event.stopPropagation();
        options.onclose();
        return;
      }
      if (event.key !== "Tab") {
        return;
      }
      const focusable = focusableElements(node);
      if (focusable.length === 0) {
        event.preventDefault();
        node.focus();
        return;
      }
      const first = focusable[0];
      const last = focusable[focusable.length - 1];
      if (first === undefined || last === undefined) {
        return;
      }
      const active = document.activeElement;
      if (event.shiftKey) {
        if (active === first || active === node || !node.contains(active)) {
          event.preventDefault();
          last.focus();
        }
      } else if (active === last || !node.contains(active)) {
        event.preventDefault();
        first.focus();
      }
    };

    document.addEventListener("keydown", onKeydown, true);

    return () => {
      document.removeEventListener("keydown", onKeydown, true);
      restoreFocus(previous);
    };
  };
}

/**
 * Roving tabindex for ARIA toolbars: only one control is in the Tab order;
 * arrow keys, Home and End move focus between enabled controls. Horizontal
 * arrows follow visual direction in RTL layouts.
 */
export function rovingToolbar(): Attachment<HTMLElement> {
  return (node) => {
    let activeIndex = 0;

    const controls = (): HTMLElement[] =>
      focusableElements(node).filter((element) => element.getAttribute("role") !== "separator");

    const sync = (): void => {
      const items = controls();
      if (items.length === 0) {
        return;
      }
      if (activeIndex >= items.length) {
        activeIndex = 0;
      }
      items.forEach((item, index) => {
        item.tabIndex = index === activeIndex ? 0 : -1;
      });
    };

    const onFocusIn = (event: FocusEvent): void => {
      const items = controls();
      const target = event.target;
      const index = items.findIndex((item) => item === target);
      if (index >= 0) {
        activeIndex = index;
        sync();
      }
    };

    const onKeydown = (event: KeyboardEvent): void => {
      const items = controls();
      if (items.length === 0) {
        return;
      }
      const target = event.target instanceof HTMLElement ? event.target : null;
      const current = target === null ? -1 : items.indexOf(target);
      if (current < 0) {
        return;
      }
      const rtl = isRtl(node);
      const vertical = node.getAttribute("aria-orientation") === "vertical";
      let next: number;
      switch (event.key) {
        case "ArrowRight":
          if (vertical) return;
          next = current + (rtl ? -1 : 1);
          break;
        case "ArrowLeft":
          if (vertical) return;
          next = current + (rtl ? 1 : -1);
          break;
        case "ArrowDown":
          if (!vertical) return;
          next = current + 1;
          break;
        case "ArrowUp":
          if (!vertical) return;
          next = current - 1;
          break;
        case "Home":
          next = 0;
          break;
        case "End":
          next = items.length - 1;
          break;
        default:
          return;
      }
      event.preventDefault();
      const wrapped = ((next % items.length) + items.length) % items.length;
      activeIndex = wrapped;
      sync();
      items[wrapped]?.focus();
    };

    node.addEventListener("focusin", onFocusIn);
    node.addEventListener("keydown", onKeydown);
    sync();

    return () => {
      node.removeEventListener("focusin", onFocusIn);
      node.removeEventListener("keydown", onKeydown);
    };
  };
}
