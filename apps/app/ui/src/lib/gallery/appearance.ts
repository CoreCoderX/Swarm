import {
  DEFAULT_APPEARANCE,
  DESIGN_DENSITIES,
  DESIGN_DIRECTIONS,
  DESIGN_THEMES,
  type DensityName,
  type DesignAppearance,
  type Direction,
  type ThemeName,
} from "@swarm/ui";

function pick<T extends string>(value: string | null, allowed: readonly T[], fallback: T): T {
  return value !== null && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
}

/** Anything with `URLSearchParams.get`, including SvelteKit's read-only view. */
export interface QueryReader {
  get(name: string): string | null;
}

/** Parses theme, density and direction query parameters for deep links. */
export function parseAppearance(search: QueryReader): DesignAppearance {
  return {
    theme: pick<ThemeName>(search.get("theme"), DESIGN_THEMES, DEFAULT_APPEARANCE.theme),
    density: pick<DensityName>(search.get("density"), DESIGN_DENSITIES, DEFAULT_APPEARANCE.density),
    direction: pick<Direction>(search.get("dir"), DESIGN_DIRECTIONS, DEFAULT_APPEARANCE.direction),
  };
}
