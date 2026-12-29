// Persisted appearance preferences for the app shell (T2.3): theme, density
// and reading direction. Each axis is validated against the design-system
// options; values are applied to the document root by the shell layout.

import {
  DEFAULT_APPEARANCE,
  DESIGN_DENSITIES,
  DESIGN_DIRECTIONS,
  DESIGN_THEMES,
  type DesignAppearance,
} from "@swarm/ui";

export const APPEARANCE_STORAGE_KEY = "swarm.appearance";

export interface AppearanceStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

function pickOption<T extends string>(value: unknown, options: readonly T[], fallback: T): T {
  return typeof value === "string" && (options as readonly string[]).includes(value)
    ? (value as T)
    : fallback;
}

/** Parses persisted JSON into a full appearance, falling back per axis. */
export function parseStoredAppearance(raw: string | null): DesignAppearance {
  if (raw === null) {
    return DEFAULT_APPEARANCE;
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return DEFAULT_APPEARANCE;
  }
  if (typeof parsed !== "object" || parsed === null) {
    return DEFAULT_APPEARANCE;
  }
  const record = parsed as Record<string, unknown>;
  return {
    theme: pickOption(record.theme, DESIGN_THEMES, DEFAULT_APPEARANCE.theme),
    density: pickOption(record.density, DESIGN_DENSITIES, DEFAULT_APPEARANCE.density),
    direction: pickOption(record.direction, DESIGN_DIRECTIONS, DEFAULT_APPEARANCE.direction),
  };
}

function defaultStorage(): AppearanceStorage | null {
  if (typeof window === "undefined") {
    return null;
  }
  try {
    return window.localStorage ?? null;
  } catch {
    return null;
  }
}

export class AppearanceStore {
  current = $state<DesignAppearance>(DEFAULT_APPEARANCE);
  private readonly storage: AppearanceStorage | null;

  constructor(storage: AppearanceStorage | null = defaultStorage()) {
    this.storage = storage;
    try {
      this.current = parseStoredAppearance(storage?.getItem(APPEARANCE_STORAGE_KEY) ?? null);
    } catch {
      // Storage can be blocked by privacy settings; keep the in-memory default.
      this.current = DEFAULT_APPEARANCE;
    }
  }

  private commit(next: DesignAppearance): void {
    this.current = next;
    try {
      this.storage?.setItem(
        APPEARANCE_STORAGE_KEY,
        JSON.stringify({ theme: next.theme, density: next.density, direction: next.direction }),
      );
    } catch {
      // Persisting is best effort; the active appearance still applies.
    }
  }

  /** Applies settings persisted by the Rust core without losing reactivity. */
  hydrate(next: DesignAppearance): void {
    this.commit({
      theme: pickOption(next.theme, DESIGN_THEMES, DEFAULT_APPEARANCE.theme),
      density: pickOption(next.density, DESIGN_DENSITIES, DEFAULT_APPEARANCE.density),
      direction: pickOption(next.direction, DESIGN_DIRECTIONS, DEFAULT_APPEARANCE.direction),
    });
  }

  setTheme(value: string): void {
    this.commit({
      ...this.current,
      theme: pickOption(value, DESIGN_THEMES, this.current.theme),
    });
  }

  setDensity(value: string): void {
    this.commit({
      ...this.current,
      density: pickOption(value, DESIGN_DENSITIES, this.current.density),
    });
  }

  setDirection(value: string): void {
    this.commit({
      ...this.current,
      direction: pickOption(value, DESIGN_DIRECTIONS, this.current.direction),
    });
  }

  reset(): void {
    this.commit(DEFAULT_APPEARANCE);
  }
}

export const appearance = new AppearanceStore();
