// Keeps the localStorage-backed appearance store and the Rust-persisted UI
// settings (`settings.ui.v1`) in agreement.
//
// The Rust core is the durable source of truth. On startup the shell compares
// the stored local appearance with the core value: a pre-Phase-3 local choice
// is migrated once when the core still holds defaults; otherwise the core
// value wins. Every user change applies immediately and is persisted through
// the settings command.

import type { DesignAppearance } from "@swarm/ui";

import { setUiSettings, toAppError, type UiSettingsDto } from "#lib/ipc/index.ts";
import { appearance } from "./appearance.svelte.ts";
import { errorToasts } from "./errors.svelte.ts";

/** Appearance defaults, matching `UiSettings::default()` in Rust. */
export const DEFAULT_UI_APPEARANCE: DesignAppearance = {
  theme: "light",
  density: "comfortable",
  direction: "ltr",
};

/** Result of reconciling local appearance with the persisted core setting. */
export interface AppearanceReconciliation {
  readonly apply: DesignAppearance;
  /** True when the local choice should be written to the core. */
  readonly persist: boolean;
}

function sameAppearance(left: DesignAppearance, right: DesignAppearance): boolean {
  return (
    left.theme === right.theme &&
    left.density === right.density &&
    left.direction === right.direction
  );
}

/** Decides which appearance wins when the shell loads persisted settings. */
export function reconcileAppearance(
  stored: DesignAppearance,
  persisted: UiSettingsDto,
): AppearanceReconciliation {
  const fromCore: DesignAppearance = {
    theme: persisted.theme as DesignAppearance["theme"],
    density: persisted.density as DesignAppearance["density"],
    direction: persisted.direction as DesignAppearance["direction"],
  };
  const coreIsDefault = sameAppearance(fromCore, DEFAULT_UI_APPEARANCE);
  const storedIsDefault = sameAppearance(stored, DEFAULT_UI_APPEARANCE);
  if (coreIsDefault && !storedIsDefault) {
    return { apply: stored, persist: true };
  }
  return { apply: fromCore, persist: false };
}

/** Returns the appearance axes in the wire shape expected by Rust. */
export function currentUiSettings(): UiSettingsDto {
  return {
    theme: appearance.current.theme,
    density: appearance.current.density,
    direction: appearance.current.direction,
  };
}

/** Persists the current appearance store through the settings command. */
export function persistAppearance(): void {
  void setUiSettings(currentUiSettings()).catch((error: unknown) => {
    errorToasts.push(toAppError(error));
  });
}

/**
 * Applies the reconciled appearance to the live store and migrates a stored
 * local preference to the core when needed.
 */
export function applyPersistedAppearance(persisted: UiSettingsDto): void {
  const result = reconcileAppearance(appearance.current, persisted);
  appearance.hydrate(result.apply);
  if (result.persist) {
    persistAppearance();
  }
}
