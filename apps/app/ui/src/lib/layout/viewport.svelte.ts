// Shared viewport store for adaptive layout decisions (T7.2).
//
// The window size class drives the shell navigation, adaptive dialogs and the
// compact torrent layout. Keeping the width in one reactive store lets every
// screen agree on the current class and lets components be unit tested by
// setting the width directly.

import type { WindowSizeClass } from "@swarm/ui";

import { windowSizeClass } from "./windowSize.ts";

/** Fallback width used when no window exists (SSR and unit tests). */
export const DEFAULT_VIEWPORT_WIDTH = 1280;

export class ViewportStore {
  width = $state(DEFAULT_VIEWPORT_WIDTH);
  size: WindowSizeClass = $derived(windowSizeClass(this.width));

  constructor(initialWidth?: number) {
    const width =
      initialWidth ?? (typeof window === "undefined" ? DEFAULT_VIEWPORT_WIDTH : window.innerWidth);
    this.setWidth(width);
  }

  /** Updates the width, ignoring non-finite or negative measurements. */
  setWidth(width: number): void {
    if (Number.isFinite(width) && width >= 0) {
      this.width = width;
    }
  }

  /** Reads the current window width; a no-op outside the browser. */
  measure(): void {
    if (typeof window !== "undefined") {
      this.setWidth(window.innerWidth);
    }
  }

  /** Listens for window resizes and returns a cleanup function. */
  attach(
    target: Pick<Window, "addEventListener" | "removeEventListener" | "innerWidth">,
  ): () => void {
    const update = (): void => {
      this.setWidth(target.innerWidth);
    };
    target.addEventListener("resize", update);
    update();
    return () => {
      target.removeEventListener("resize", update);
    };
  }
}

/** Application-wide viewport measurements. */
export const viewport = new ViewportStore();
