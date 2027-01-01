// Reactive holder for Android system dynamic-color roles (T7.2 slice d).
//
// The app shell populates it from `mobile_dynamic_color` and applies the
// selected light/dark/AMOLED overrides to the document root. `null` means the
// platform palette is unavailable or malformed, so tokens.css stays in charge.

import type { DynamicColorSelection } from "#lib/theme/dynamicColor.ts";

export class DynamicColorStore {
  current = $state<DynamicColorSelection | null>(null);

  /** Replaces the active palette; null restores the generated tokens. */
  set(selection: DynamicColorSelection | null): void {
    this.current = selection;
  }
}

/** Application-wide system dynamic-color selection. */
export const dynamicColor = new DynamicColorStore();
