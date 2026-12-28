// Generates the Material 3 Expressive design tokens for @swarm/ui.
//
// Usage:
//   node scripts/generate-tokens.mjs           write generated files
//   node scripts/generate-tokens.mjs --check   fail when generated files are stale
//
// Color roles come from @material/material-color-utilities SchemeExpressive
// (HCT tonal palettes from one seed). Motion curves are sampled from the
// Material 3 Expressive spring specs in src/lib/motion/spring.ts. Everything is
// deterministic; `just check` runs the --check mode through `tokens:check`.

import { registerHooks } from "node:module";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// material-color-utilities 0.4.0 ships extensionless relative imports in a few
// files, which Node's ESM resolver rejects. The bundler resolves them fine; this
// hook appends `.js` only when the normal resolution fails.
registerHooks({
  resolve(specifier, context, nextResolve) {
    try {
      return nextResolve(specifier, context);
    } catch (error) {
      if (specifier.startsWith(".")) {
        return nextResolve(`${specifier}.js`, context);
      }
      throw error;
    }
  },
});

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "..");
const outDir = resolve(root, "src/lib/tokens");
const palette = await import("@material/material-color-utilities");
const { SPRING_SPECS, springCurve } = await import(
  pathToFileURL(resolve(root, "src/lib/motion/spring.ts")).href
);

const { argbFromHex, hexFromArgb, Hct, SchemeExpressive } = palette;

/** Seed color for the default Swarm palette (jade green; Expressive detaches primary). */
const SEED_HEX = "#006c4c";

/** M3 color roles exported to CSS custom properties and typed TS metadata. */
const COLOR_ROLES = [
  "primary",
  "onPrimary",
  "primaryContainer",
  "onPrimaryContainer",
  "secondary",
  "onSecondary",
  "secondaryContainer",
  "onSecondaryContainer",
  "tertiary",
  "onTertiary",
  "tertiaryContainer",
  "onTertiaryContainer",
  "error",
  "onError",
  "errorContainer",
  "onErrorContainer",
  "background",
  "onBackground",
  "surface",
  "onSurface",
  "surfaceVariant",
  "onSurfaceVariant",
  "surfaceDim",
  "surfaceBright",
  "surfaceContainerLowest",
  "surfaceContainerLow",
  "surfaceContainer",
  "surfaceContainerHigh",
  "surfaceContainerHighest",
  "outline",
  "outlineVariant",
  "inverseSurface",
  "inverseOnSurface",
  "inversePrimary",
  "shadow",
  "scrim",
  "surfaceTint",
];

/** Surface-family roles forced to pure black in the AMOLED theme. */
const AMOLED_BLACK_ROLES = [
  "background",
  "surface",
  "surfaceDim",
  "surfaceContainerLowest",
  "surfaceContainerLow",
  "surfaceContainer",
  "surfaceContainerHigh",
  "surfaceContainerHighest",
];

function toKebab(name) {
  return name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
}

const sourceHct = Hct.fromInt(argbFromHex(SEED_HEX));
const lightScheme = new SchemeExpressive(sourceHct, false, 0);
const darkScheme = new SchemeExpressive(sourceHct, true, 0);

function readScheme(scheme, overrides = {}) {
  const colors = {};
  for (const role of COLOR_ROLES) {
    const argb = Object.hasOwn(overrides, role) ? argbFromHex(overrides[role]) : scheme[role];
    if (typeof argb !== "number") {
      throw new Error(`SchemeExpressive is missing color role ${role}`);
    }
    colors[role] = hexFromArgb(argb);
  }
  return colors;
}

const THEME_COLORS = {
  light: readScheme(lightScheme),
  dark: readScheme(darkScheme),
  amoled: readScheme(
    darkScheme,
    Object.fromEntries(AMOLED_BLACK_ROLES.map((role) => [role, "#000000"])),
  ),
};

/** M3 Expressive type scale (size px, line-height px, weight, tracking px). */
const TYPE_SCALE = {
  "display-large": [57, 64, 400, -0.25],
  "display-medium": [45, 52, 400, 0],
  "display-small": [36, 44, 400, 0],
  "headline-large": [32, 40, 400, 0],
  "headline-medium": [28, 36, 400, 0],
  "headline-small": [24, 32, 400, 0],
  "title-large": [22, 28, 400, 0],
  "title-medium": [16, 24, 500, 0.15],
  "title-small": [14, 20, 500, 0.1],
  "body-large": [16, 24, 400, 0.5],
  "body-medium": [14, 20, 400, 0.25],
  "body-small": [12, 16, 400, 0.4],
  "label-large": [14, 20, 500, 0.1],
  "label-medium": [12, 16, 500, 0.5],
  "label-small": [11, 16, 500, 0.5],
};

/** M3 shape corner scale. */
const SHAPES = {
  none: "0px",
  "extra-small": "4px",
  small: "8px",
  medium: "12px",
  large: "16px",
  "extra-large": "28px",
  full: "9999px",
};

/** M3 elevation levels (key + ambient shadows using the scrim color). */
const ELEVATION = {
  0: "none",
  1: "0 1px 2px rgb(0 0 0 / 0.3), 0 1px 3px 1px rgb(0 0 0 / 0.15)",
  2: "0 1px 2px rgb(0 0 0 / 0.3), 0 2px 6px 2px rgb(0 0 0 / 0.15)",
  3: "0 1px 3px rgb(0 0 0 / 0.3), 0 4px 8px 3px rgb(0 0 0 / 0.15)",
  4: "0 2px 3px rgb(0 0 0 / 0.3), 0 6px 10px 4px rgb(0 0 0 / 0.15)",
  5: "0 4px 4px rgb(0 0 0 / 0.3), 0 8px 12px 6px rgb(0 0 0 / 0.15)",
};

/** Spacing scale (4px grid, plus 2px hairline). */
const SPACING = {
  0: "0px",
  1: "4px",
  2: "8px",
  3: "12px",
  4: "16px",
  5: "20px",
  6: "24px",
  7: "32px",
  8: "40px",
  9: "48px",
  10: "64px",
};

const DENSITY = {
  comfortable: {
    "button-height": "40px",
    "button-padding-inline": "24px",
    "icon-button-size": "40px",
    "chip-height": "32px",
    "field-height": "56px",
    "list-item-min-height": "56px",
    "list-item-two-line-min-height": "72px",
    "table-row-height": "48px",
    "nav-bar-height": "80px",
    "nav-drawer-width": "280px",
    "toolbar-height": "64px",
    "toolbar-floating-height": "56px",
    "appbar-small-height": "64px",
    "appbar-medium-height": "112px",
    "appbar-large-height": "152px",
    "searchbar-height": "56px",
    "slider-height": "44px",
    "switch-width": "52px",
    "switch-height": "32px",
    "switch-handle-size": "16px",
    "switch-handle-selected-size": "24px",
    "switch-handle-pressed-size": "28px",
    "switch-icon-size": "16px",
    "switch-state-layer-size": "40px",
    "checkbox-size": "18px",
    "radio-size": "20px",
  },
  compact: {
    "button-height": "32px",
    "button-padding-inline": "16px",
    "icon-button-size": "32px",
    "chip-height": "28px",
    "field-height": "48px",
    "list-item-min-height": "48px",
    "list-item-two-line-min-height": "60px",
    "table-row-height": "40px",
    "nav-bar-height": "64px",
    "nav-drawer-width": "256px",
    "toolbar-height": "52px",
    "toolbar-floating-height": "48px",
    "appbar-small-height": "56px",
    "appbar-medium-height": "96px",
    "appbar-large-height": "132px",
    "searchbar-height": "48px",
    "slider-height": "36px",
    "switch-width": "48px",
    "switch-height": "28px",
    "switch-handle-size": "14px",
    "switch-handle-selected-size": "22px",
    "switch-handle-pressed-size": "26px",
    "switch-icon-size": "14px",
    "switch-state-layer-size": "36px",
    "checkbox-size": "16px",
    "radio-size": "18px",
  },
};

function renderColorBlock(colors) {
  const lines = [];
  for (const role of COLOR_ROLES) {
    lines.push(`  --md-sys-color-${toKebab(role)}: ${colors[role]};`);
  }
  return lines.join("\n");
}

function renderMotionCss() {
  const lines = [];
  for (const [name, spec] of Object.entries(SPRING_SPECS)) {
    const curve = springCurve(spec);
    const kebab = toKebab(name);
    lines.push(`  --md-sys-motion-spring-${kebab}: ${curve.easing};`);
    lines.push(`  --md-sys-motion-duration-${kebab}: ${curve.durationMs}ms;`);
  }
  return lines.join("\n");
}

function renderTokensCss() {
  const sections = [];
  sections.push(`/* Generated by scripts/generate-tokens.mjs from seed ${SEED_HEX}. Do not edit by hand. */
/* Run \`pnpm --filter @swarm/ui tokens\` after changing the generator. */

:root,
[data-theme="light"] {
  color-scheme: light;
${renderColorBlock(THEME_COLORS.light)}
}

[data-theme="dark"] {
  color-scheme: dark;
${renderColorBlock(THEME_COLORS.dark)}
}

[data-theme="amoled"] {
  color-scheme: dark;
${renderColorBlock(THEME_COLORS.amoled)}
}

:root {
  /* Type scale */
  --md-sys-typescale-font: "Roboto Flex Variable", system-ui, -apple-system, "Segoe UI", sans-serif;
${Object.entries(TYPE_SCALE)
  .map(
    ([role, [size, line, weight, tracking]]) =>
      `  --md-sys-typescale-${role}-size: ${size}px;\n` +
      `  --md-sys-typescale-${role}-line-height: ${line}px;\n` +
      `  --md-sys-typescale-${role}-weight: ${weight};\n` +
      `  --md-sys-typescale-${role}-tracking: ${tracking}px;`,
  )
  .join("\n")}

  /* Shape scale */
${Object.entries(SHAPES)
  .map(([name, value]) => `  --md-sys-shape-corner-${name}: ${value};`)
  .join("\n")}

  /* Elevation */
${Object.entries(ELEVATION)
  .map(([level, value]) => `  --md-sys-elevation-level${level}: ${value};`)
  .join("\n")}

  /* State layers and disabled opacity */
  --md-sys-state-hover-opacity: 0.08;
  --md-sys-state-focus-opacity: 0.1;
  --md-sys-state-pressed-opacity: 0.1;
  --md-sys-state-dragged-opacity: 0.16;
  --md-sys-state-disabled-content-opacity: 0.38;
  --md-sys-state-disabled-container-opacity: 0.12;

  /* Spacing scale */
${Object.entries(SPACING)
  .map(([step, value]) => `  --md-sys-space-${step}: ${value};`)
  .join("\n")}

  /* Icon sizes */
  --md-sys-icon-size-small: 18px;
  --md-sys-icon-size-medium: 24px;
  --md-sys-icon-size-large: 36px;
  --md-sys-icon-size-extra-large: 48px;

  /* Motion: Material 3 Expressive springs sampled to CSS linear() + settle duration */
${renderMotionCss()}

  /* Component tokens that do not vary by density */
  --md-comp-nav-rail-width: 80px;
  --md-comp-dialog-max-width: 560px;
  --md-comp-menu-min-width: 112px;
  --md-comp-menu-max-width: 280px;
  --md-comp-menu-item-height: 48px;
  --md-comp-snackbar-min-width: 280px;
  --md-comp-snackbar-max-width: 560px;
  --md-comp-sheet-side-width: min(360px, 100vw);
  --md-comp-carousel-item-width: 320px;
  --md-comp-focus-ring-width: 3px;
  --md-comp-focus-ring-offset: 2px;
  --md-comp-outline-width: 1px;
  --md-comp-table-header-height: 44px;
  --md-comp-progress-thickness: 4px;
  --md-comp-progress-gap: 4px;
  --md-comp-progress-stop-size: 4px;
  --md-comp-progress-wavy-height: 10px;
  --md-comp-progress-cycle: calc(var(--md-sys-motion-duration-spatial-slow) * 3);
}

:root,
[data-density="comfortable"] {
${Object.entries(DENSITY.comfortable)
  .map(([name, value]) => `  --md-comp-${name}: ${value};`)
  .join("\n")}
}

[data-density="compact"] {
${Object.entries(DENSITY.compact)
  .map(([name, value]) => `  --md-comp-${name}: ${value};`)
  .join("\n")}
}
`);
  return sections.join("\n");
}

function renderRolesTs() {
  const roleLines = COLOR_ROLES.map((role) => `  "${role}",`).join("\n");
  const typeLines = Object.entries(TYPE_SCALE)
    .map(
      ([role, [size, lineHeight, weight, tracking]]) =>
        `  "${role}": { size: "${size}px", lineHeight: "${lineHeight}px", weight: ${weight}, tracking: "${tracking}px" },`,
    )
    .join("\n");
  const shapeLines = Object.entries(SHAPES)
    .map(([name, value]) => `  "${name}": "${value}",`)
    .join("\n");
  const densityLines = Object.entries(DENSITY)
    .map(
      ([density, values]) =>
        `  ${density}: {\n${Object.entries(values)
          .map(([name, value]) => `    "${name}": "${value}",`)
          .join("\n")}\n  },`,
    )
    .join("\n");
  const themeBlocks = Object.entries(THEME_COLORS)
    .map(
      ([theme, colors]) =>
        `  ${theme}: {\n${COLOR_ROLES.map((role) => `    ${role}: "${colors[role]}",`).join("\n")}\n  },`,
    )
    .join("\n");
  return `// Generated by scripts/generate-tokens.mjs. Do not edit by hand.

export const TOKEN_SEED_HEX = "${SEED_HEX}" as const;

export const COLOR_ROLES = [
${roleLines}
] as const;

export type ColorRole = (typeof COLOR_ROLES)[number];
export type ThemeName = "light" | "dark" | "amoled";
export type DensityName = "comfortable" | "compact";

export const THEME_COLORS: Record<ThemeName, Record<ColorRole, string>> = {
${themeBlocks}
};

export const TYPE_SCALE = {
${typeLines}
} as const;

export type TypeScaleRole = keyof typeof TYPE_SCALE;

export const SHAPE_SCALE = {
${shapeLines}
} as const;

export type ShapeScaleName = keyof typeof SHAPE_SCALE;

export const DENSITY_TOKENS = {
${densityLines}
} as const;
`;
}

function renderMotionTs() {
  const entries = Object.entries(SPRING_SPECS)
    .map(([name, spec]) => {
      const curve = springCurve(spec);
      return `  ${name}: {\n    dampingRatio: ${spec.dampingRatio},\n    stiffness: ${spec.stiffness},\n    durationMs: ${curve.durationMs},\n    easing: "${curve.easing}",\n  },`;
    })
    .join("\n");
  return `// Generated by scripts/generate-tokens.mjs. Do not edit by hand.

import type { SpringCurve, SpringName, SpringSpec } from "./spring.js";

export type GeneratedSpring = Pick<SpringCurve, "durationMs" | "easing"> & SpringSpec;

export const SPRING_CURVES: Record<SpringName, GeneratedSpring> = {
${entries}
};
`;
}

const outputs = [
  { path: resolve(outDir, "tokens.css"), content: renderTokensCss() },
  { path: resolve(outDir, "roles.generated.ts"), content: renderRolesTs() },
  { path: resolve(root, "src/lib/motion/motion.generated.ts"), content: renderMotionTs() },
];

const check = process.argv.includes("--check");
let stale = false;
for (const output of outputs) {
  const relative = output.path.slice(root.length + 1).replaceAll("\\", "/");
  if (check) {
    let current;
    try {
      current = readFileSync(output.path, "utf8");
    } catch {
      process.stdout.write(`tokens: missing ${relative}; run pnpm --filter @swarm/ui tokens\n`);
      stale = true;
      continue;
    }
    if (current !== output.content) {
      process.stdout.write(`tokens: stale ${relative}; run pnpm --filter @swarm/ui tokens\n`);
      stale = true;
    }
  } else {
    writeFileSync(output.path, output.content, "utf8");
    process.stdout.write(`tokens: wrote ${relative} (${output.content.length} bytes)\n`);
  }
}
if (check) {
  if (stale) {
    process.exitCode = 1;
  } else {
    process.stdout.write("tokens: OK (3 generated files up to date)\n");
  }
}
