import { describe, expect, test } from "vitest";

import {
  COLOR_ROLES,
  DENSITY_TOKENS,
  SHAPE_SCALE,
  THEME_COLORS,
  TOKEN_SEED_HEX,
  TYPE_SCALE,
} from "./index.js";
import {
  DESIGN_DENSITIES,
  DESIGN_DIRECTIONS,
  DESIGN_THEMES,
  applyDesignAttributes,
} from "./appearance.js";

function channel(value: number): number {
  const srgb = value / 255;
  return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
}

function luminance(hex: string): number {
  const digits = hex.replace("#", "");
  const r = Number.parseInt(digits.slice(0, 2), 16);
  const g = Number.parseInt(digits.slice(2, 4), 16);
  const b = Number.parseInt(digits.slice(4, 6), 16);
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

function contrast(foreground: string, background: string): number {
  const a = luminance(foreground);
  const b = luminance(background);
  const lighter = Math.max(a, b);
  const darker = Math.min(a, b);
  return (lighter + 0.05) / (darker + 0.05);
}

const TEXT_PAIRS: readonly [string, string][] = [
  ["primary", "onPrimary"],
  ["primaryContainer", "onPrimaryContainer"],
  ["secondary", "onSecondary"],
  ["secondaryContainer", "onSecondaryContainer"],
  ["tertiary", "onTertiary"],
  ["tertiaryContainer", "onTertiaryContainer"],
  ["error", "onError"],
  ["errorContainer", "onErrorContainer"],
  ["surface", "onSurface"],
  ["surface", "onSurfaceVariant"],
  ["surfaceContainer", "onSurface"],
  ["surfaceContainerHigh", "onSurface"],
  ["inverseSurface", "inverseOnSurface"],
  ["inverseSurface", "inversePrimary"],
];

describe("generated color tokens", () => {
  test("define every M3 role for light, dark and AMOLED", () => {
    expect(TOKEN_SEED_HEX).toBe("#006c4c");
    expect(Object.keys(THEME_COLORS).sort()).toEqual(["amoled", "dark", "light"]);
    expect(COLOR_ROLES).toContain("primary");
    expect(COLOR_ROLES).toContain("surfaceContainerHighest");
    for (const theme of Object.values(THEME_COLORS)) {
      expect(Object.keys(theme).sort()).toEqual([...COLOR_ROLES].sort());
      for (const color of Object.values(theme)) {
        expect(color).toMatch(/^#[0-9a-f]{6}$/);
      }
    }
  });

  test("AMOLED keeps surfaces pure black and text roles readable", () => {
    for (const role of [
      "background",
      "surface",
      "surfaceDim",
      "surfaceContainerLowest",
      "surfaceContainerLow",
      "surfaceContainer",
      "surfaceContainerHigh",
      "surfaceContainerHighest",
    ] as const) {
      expect(THEME_COLORS.amoled[role]).toBe("#000000");
    }
    expect(contrast(THEME_COLORS.amoled.onSurface, "#000000")).toBeGreaterThanOrEqual(7);
  });

  test.each(DESIGN_THEMES)("%s text pairs meet WCAG AA contrast", (theme) => {
    const colors = THEME_COLORS[theme];
    for (const [backgroundRole, foregroundRole] of TEXT_PAIRS) {
      const background = colors[backgroundRole as keyof typeof colors];
      const foreground = colors[foregroundRole as keyof typeof colors];
      const ratio = contrast(foreground, background);
      expect(
        ratio,
        `${theme}: ${foregroundRole} (${foreground}) on ${backgroundRole} (${background}) = ${ratio.toFixed(2)}`,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  test.each(DESIGN_THEMES)("%s outline is distinguishable from the surface", (theme) => {
    const colors = THEME_COLORS[theme];
    expect(contrast(colors.outline, colors.surface)).toBeGreaterThanOrEqual(3);
  });
});

describe("shape, type and density scales", () => {
  test("shape corners grow from none to full", () => {
    expect(Object.keys(SHAPE_SCALE)).toEqual([
      "none",
      "extra-small",
      "small",
      "medium",
      "large",
      "extra-large",
      "full",
    ]);
    expect(SHAPE_SCALE.none).toBe("0px");
    expect(SHAPE_SCALE.full).toBe("9999px");
  });

  test("type scale covers the 15 M3 roles with numeric sizing", () => {
    expect(Object.keys(TYPE_SCALE)).toHaveLength(15);
    for (const token of Object.values(TYPE_SCALE)) {
      expect(Number.parseFloat(token.size)).toBeGreaterThan(0);
      expect(Number.parseFloat(token.lineHeight)).toBeGreaterThanOrEqual(
        Number.parseFloat(token.size),
      );
      expect(token.weight).toBeGreaterThanOrEqual(300);
      expect(token.weight).toBeLessThanOrEqual(700);
    }
  });

  test("compact density never exceeds comfortable control sizes", () => {
    for (const name of Object.keys(
      DENSITY_TOKENS.comfortable,
    ) as (keyof typeof DENSITY_TOKENS.comfortable)[]) {
      const comfortable = Number.parseFloat(DENSITY_TOKENS.comfortable[name]);
      const compact = Number.parseFloat(DENSITY_TOKENS.compact[name]);
      expect(compact, name).toBeLessThanOrEqual(comfortable);
    }
  });
});

describe("design appearance attributes", () => {
  test("lists every supported axis", () => {
    expect(DESIGN_THEMES).toEqual(["light", "dark", "amoled"]);
    expect(DESIGN_DENSITIES).toEqual(["comfortable", "compact"]);
    expect(DESIGN_DIRECTIONS).toEqual(["ltr", "rtl"]);
  });

  test("applies theme, density and direction to a root element", () => {
    const attributes = new Map<string, string>();
    applyDesignAttributes(
      { setAttribute: (name, value) => attributes.set(name, value) },
      { theme: "amoled", density: "compact", direction: "rtl" },
    );
    expect(attributes.get("data-theme")).toBe("amoled");
    expect(attributes.get("data-density")).toBe("compact");
    expect(attributes.get("dir")).toBe("rtl");
  });
});
