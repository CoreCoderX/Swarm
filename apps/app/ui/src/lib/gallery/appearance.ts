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

/**
 * Parses theme, density and direction query parameters for deep links.
 * Missing or invalid parameters fall back to `base` (the current appearance).
 */
export function parseAppearance(
  search: QueryReader,
  base: DesignAppearance = DEFAULT_APPEARANCE,
): DesignAppearance {
  return {
    theme: pick<ThemeName>(search.get("theme"), DESIGN_THEMES, base.theme),
    density: pick<DensityName>(search.get("density"), DESIGN_DENSITIES, base.density),
    direction: pick<Direction>(search.get("dir"), DESIGN_DIRECTIONS, base.direction),
  };
}

/** Reads the appearance currently applied to a root element (for example `<html>`). */
export function readAppearanceAttributes(root: {
  getAttribute(name: string): string | null;
}): DesignAppearance {
  return {
    theme: pick<ThemeName>(
      root.getAttribute("data-theme"),
      DESIGN_THEMES,
      DEFAULT_APPEARANCE.theme,
    ),
    density: pick<DensityName>(
      root.getAttribute("data-density"),
      DESIGN_DENSITIES,
      DEFAULT_APPEARANCE.density,
    ),
    direction: pick<Direction>(
      root.getAttribute("dir"),
      DESIGN_DIRECTIONS,
      DEFAULT_APPEARANCE.direction,
    ),
  };
}

/** Appearance applied to the document before the gallery mounts. */
export function currentDocumentAppearance(): DesignAppearance {
  if (typeof document === "undefined") {
    return DEFAULT_APPEARANCE;
  }
  return readAppearanceAttributes(document.documentElement);
}
