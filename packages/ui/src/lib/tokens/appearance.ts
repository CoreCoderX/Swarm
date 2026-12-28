import type { ColorRole, DensityName, ThemeName } from "./roles.generated.js";

/** CSS custom property reference for a color role, e.g. `var(--md-sys-color-primary)`. */
export function colorVar(role: ColorRole): string {
  const kebab = role.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
  return `var(--md-sys-color-${kebab})`;
}

/** Reading direction attribute values supported by the design system. */
export type Direction = "ltr" | "rtl";

/** User-selectable appearance axes expressed as root data attributes. */
export interface DesignAppearance {
  readonly theme: ThemeName;
  readonly density: DensityName;
  readonly direction: Direction;
}

/** All supported themes, in the order shown in pickers. */
export const DESIGN_THEMES: readonly ThemeName[] = ["light", "dark", "amoled"];

/** All supported density modes. */
export const DESIGN_DENSITIES: readonly DensityName[] = ["comfortable", "compact"];

/** All supported reading directions. */
export const DESIGN_DIRECTIONS: readonly Direction[] = ["ltr", "rtl"];

/** Default appearance: light theme, comfortable density, left-to-right. */
export const DEFAULT_APPEARANCE: DesignAppearance = {
  theme: "light",
  density: "comfortable",
  direction: "ltr",
};

/**
 * Applies appearance axes to a root element (`<html>` in the apps).
 *
 * CSS tokens switch through `[data-theme]` and `[data-density]`, while
 * `dir` drives logical properties and mirrored directional icons.
 */
export function applyDesignAttributes(
  element: { setAttribute(name: string, value: string): void },
  appearance: DesignAppearance,
): void {
  element.setAttribute("data-theme", appearance.theme);
  element.setAttribute("data-density", appearance.density);
  element.setAttribute("dir", appearance.direction);
}
