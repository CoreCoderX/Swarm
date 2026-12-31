// Edge-to-edge safe-area helpers for the Android shell (T7.2).
//
// Android draws the webview behind the system bars and display cutout. The
// native bridge reports the occupied edges in CSS pixels; these helpers clamp
// that payload and write `--swarm-native-inset-*` custom properties on the
// document root. `base.css` combines those with `env(safe-area-inset-*)` via
// `--swarm-safe-*`, so the UI never pads twice and desktop stays at zero.

import type { SafeAreaInsetsDto_Serialize } from "#lib/ipc/index.ts";

/** Largest inset accepted from the native bridge, mirroring the Rust clamp. */
export const MAX_SAFE_AREA_INSET = 200;

/** Physical edges in the order used by CSS shorthand. */
export const SAFE_AREA_EDGES = ["top", "right", "bottom", "left"] as const;

export type SafeAreaEdge = (typeof SAFE_AREA_EDGES)[number];

export type SafeAreaInsets = Readonly<Record<SafeAreaEdge, number>>;

/** Loose payload accepted from the bridge or from tests. */
export type SafeAreaInsetsInput =
  | Partial<Record<SafeAreaEdge, number | null | undefined>>
  | SafeAreaInsetsDto_Serialize
  | null
  | undefined;

export type SafeAreaVariable = `--swarm-native-inset-${SafeAreaEdge}`;

export const ZERO_SAFE_AREA_INSETS: SafeAreaInsets = Object.freeze({
  top: 0,
  right: 0,
  bottom: 0,
  left: 0,
});

/** Clamps one edge to a finite, non-negative CSS pixel value. */
export function clampSafeAreaInset(value: number | null | undefined): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return 0;
  }
  return Math.min(MAX_SAFE_AREA_INSET, Math.max(0, Math.round(value * 100) / 100));
}

/** Normalizes a bridge payload; missing or malformed edges become zero. */
export function normalizeSafeAreaInsets(input: SafeAreaInsetsInput): SafeAreaInsets {
  if (input === null || input === undefined) {
    return ZERO_SAFE_AREA_INSETS;
  }
  return {
    top: clampSafeAreaInset(input.top),
    right: clampSafeAreaInset(input.right),
    bottom: clampSafeAreaInset(input.bottom),
    left: clampSafeAreaInset(input.left),
  };
}

/** CSS custom properties consumed by `--swarm-safe-*` in base.css. */
export function safeAreaVariables(input: SafeAreaInsetsInput): Record<SafeAreaVariable, string> {
  const insets = normalizeSafeAreaInsets(input);
  return {
    "--swarm-native-inset-top": `${insets.top}px`,
    "--swarm-native-inset-right": `${insets.right}px`,
    "--swarm-native-inset-bottom": `${insets.bottom}px`,
    "--swarm-native-inset-left": `${insets.left}px`,
  };
}

/** Writes the native inset custom properties; a null target is ignored. */
export function applySafeAreaInsets(
  target: Pick<HTMLElement, "style"> | null | undefined,
  input: SafeAreaInsetsInput,
): void {
  if (target === null || target === undefined) {
    return;
  }
  const variables = safeAreaVariables(input);
  for (const edge of SAFE_AREA_EDGES) {
    const name: SafeAreaVariable = `--swarm-native-inset-${edge}`;
    target.style.setProperty(name, variables[name]);
  }
}

/** Source of native insets, normally `getSafeAreaInsets` from the IPC seam. */
export type SafeAreaInsetsReader = () => Promise<SafeAreaInsetsInput>;

/**
 * Applies the native insets now and refreshes them when the window resizes,
 * rotates, or returns to the foreground. Returns a cleanup function.
 *
 * Requests never overlap: a refresh triggered while one is in flight is
 * coalesced into a single follow-up, and responses that arrive after cleanup
 * are ignored. Failures keep the last applied values (or the CSS fallback).
 */
export function watchSafeAreaInsets(
  target: Pick<HTMLElement, "style"> | null,
  win: Window | null,
  read: SafeAreaInsetsReader,
): () => void {
  if (win === null) {
    return () => {};
  }
  let disposed = false;
  let running = false;
  let rerun = false;

  const refresh = (): void => {
    if (disposed) {
      return;
    }
    if (running) {
      rerun = true;
      return;
    }
    running = true;
    let request: Promise<SafeAreaInsetsInput>;
    try {
      request = read();
    } catch {
      running = false;
      return;
    }
    void request
      .then((insets) => {
        if (!disposed) {
          applySafeAreaInsets(target, insets);
        }
      })
      .catch(() => {
        // Keep the previous insets and the CSS `env()` fallback.
      })
      .finally(() => {
        running = false;
        if (rerun && !disposed) {
          rerun = false;
          refresh();
        }
      });
  };

  const windowEvents = ["resize", "orientationchange"] as const;
  for (const type of windowEvents) {
    win.addEventListener(type, refresh);
  }
  win.document.addEventListener("visibilitychange", refresh);
  refresh();

  return () => {
    disposed = true;
    for (const type of windowEvents) {
      win.removeEventListener(type, refresh);
    }
    win.document.removeEventListener("visibilitychange", refresh);
  };
}
