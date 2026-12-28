// DOM and keyboard-navigation helpers shared by @swarm/ui components.

/** Matches elements that can receive keyboard focus through Tab. */
export const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled]):not([type='hidden'])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

/** Whether the nearest `[dir]` ancestor of `element` declares right-to-left. */
export function isRtl(element: Element | null): boolean {
  if (element === null) {
    return false;
  }
  const host = element.closest("[dir]");
  if (host !== null) {
    return host.getAttribute("dir") === "rtl";
  }
  return typeof document !== "undefined" && document.documentElement.dir === "rtl";
}

/** Lists focusable descendants of `root` in DOM order. */
export function focusableElements(root: ParentNode): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
    (element) => !element.hasAttribute("hidden") && element.getAttribute("aria-hidden") !== "true",
  );
}

/**
 * Returns the next enabled index in `enabled` walking by `step`, wrapping when
 * `loop` is true. Returns -1 when no enabled entry exists in range.
 */
export function stepEnabled(
  enabled: readonly boolean[],
  current: number,
  step: number,
  loop = true,
): number {
  const count = enabled.length;
  if (count === 0) {
    return -1;
  }
  let index = current;
  for (let visited = 0; visited < count; visited++) {
    index += step;
    if (loop) {
      index = ((index % count) + count) % count;
    } else if (index < 0 || index >= count) {
      return -1;
    }
    if (enabled[index] === true) {
      return index;
    }
  }
  return -1;
}

/** First enabled index, or -1. */
export function firstEnabled(enabled: readonly boolean[]): number {
  return enabled.indexOf(true);
}

/** Clamps a number into `[min, max]`; returns `min` for NaN. */
export function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) {
    return min;
  }
  return Math.min(Math.max(value, min), max);
}

/** Dispatches a bubbling custom-like callback safely; used where needed. */
export function restoreFocus(element: Element | null): void {
  if (element instanceof HTMLElement && element.isConnected) {
    element.focus();
  }
}
