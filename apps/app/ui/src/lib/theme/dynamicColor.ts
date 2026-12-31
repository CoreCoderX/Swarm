// System dynamic color helpers for the Android shell (T7.2 slice d).
//
// Android 14+ reports Material You color roles for the light and dark schemes.
// These helpers validate the bridge payload against the design-system roles
// and translate it into CSS custom-property overrides on the document root.
// When the palette is unavailable or malformed, the generated token palette in
// tokens.css stays in charge.

import { COLOR_ROLES, THEME_COLORS, type ColorRole, type ThemeName } from "@swarm/ui";

/** One validated scheme of hex colors keyed by camelCase color role. */
export type DynamicColorScheme = Readonly<Record<ColorRole, string>>;

/** Validated light and dark system schemes from the native bridge. */
export interface DynamicColorSelection {
  readonly light: DynamicColorScheme;
  readonly dark: DynamicColorScheme;
}

/** Surface-family roles forced to pure black in the AMOLED theme. */
export const AMOLED_BLACK_ROLES: readonly ColorRole[] = [
  "background",
  "surface",
  "surfaceDim",
  "surfaceContainerLowest",
  "surfaceContainerLow",
  "surfaceContainer",
  "surfaceContainerHigh",
  "surfaceContainerHighest",
];

const HEX_COLOR = /^#[0-9a-f]{6}$/i;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function roleVariable(role: ColorRole): string {
  const kebab = role.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
  return `--md-sys-color-${kebab}`;
}

/**
 * Validates one scheme against every design-system color role and normalizes
 * hex values to lowercase. Any missing or malformed role returns `null`.
 */
export function normalizeDynamicColorScheme(input: unknown): DynamicColorScheme | null {
  if (!isRecord(input)) {
    return null;
  }
  const colors: Partial<Record<ColorRole, string>> = {};
  for (const role of COLOR_ROLES) {
    const value = input[role];
    if (typeof value !== "string" || !HEX_COLOR.test(value)) {
      return null;
    }
    colors[role] = value.toLowerCase();
  }
  return colors as Record<ColorRole, string>;
}

/**
 * Validates the bridge payload. A palette is usable only when `available` is
 * true and both the light and dark schemes are complete and well-formed.
 */
export function normalizeDynamicColor(input: unknown): DynamicColorSelection | null {
  if (!isRecord(input) || input.available !== true) {
    return null;
  }
  const light = normalizeDynamicColorScheme(input.light);
  const dark = normalizeDynamicColorScheme(input.dark);
  if (light === null || dark === null) {
    return null;
  }
  return { light, dark };
}

/**
 * Builds the CSS custom-property overrides for a selection and appearance
 * theme. Light uses the light scheme, dark uses the dark scheme, and amoled
 * uses the dark scheme with the surface family forced to pure black.
 */
export function dynamicColorVariables(
  selection: DynamicColorSelection | null,
  theme: ThemeName,
): Record<string, string> | null {
  if (selection === null) {
    return null;
  }
  const scheme = theme === "light" ? selection.light : selection.dark;
  const variables: Record<string, string> = {};
  for (const role of COLOR_ROLES) {
    // AMOLED surfaces come from the generated token palette so the black
    // value stays defined in one place.
    variables[roleVariable(role)] =
      theme === "amoled" && AMOLED_BLACK_ROLES.includes(role)
        ? THEME_COLORS.amoled[role]
        : scheme[role];
  }
  return variables;
}

/**
 * Applies dynamic color overrides on a root element. Passing a null selection
 * removes only the color properties this helper owns, so the generated token
 * palette takes over again.
 */
export function applyDynamicColor(
  target: Pick<HTMLElement, "style"> | null | undefined,
  selection: DynamicColorSelection | null,
  theme: ThemeName,
): void {
  if (target === null || target === undefined) {
    return;
  }
  const variables = dynamicColorVariables(selection, theme) ?? {};
  for (const role of COLOR_ROLES) {
    const name = roleVariable(role);
    const value = variables[name];
    if (value === undefined) {
      target.style.removeProperty(name);
    } else {
      target.style.setProperty(name, value);
    }
  }
}

/** Source of dynamic-color payloads, normally `getDynamicColor` from IPC. */
export type DynamicColorReader = () => Promise<unknown>;

/**
 * Reads system colors on mount and whenever the app becomes visible again, so
 * a wallpaper or system palette change made while backgrounded is picked up.
 *
 * Requests never overlap: a refresh triggered while one is in flight is
 * coalesced into a single follow-up, and responses that arrive after cleanup
 * are ignored. A successful read with an unavailable palette clears dynamic
 * color; failures keep whatever was last applied.
 */
export function watchDynamicColor(
  win: Window | null,
  read: DynamicColorReader,
  onUpdate: (selection: DynamicColorSelection | null) => void,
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
    let request: Promise<unknown>;
    try {
      request = read();
    } catch {
      running = false;
      return;
    }
    void request
      .then((payload) => {
        if (!disposed) {
          onUpdate(normalizeDynamicColor(payload));
        }
      })
      .catch(() => {
        // Keep the last applied palette; tokens.css remains the fallback.
      })
      .finally(() => {
        running = false;
        if (rerun && !disposed) {
          rerun = false;
          refresh();
        }
      });
  };

  win.document.addEventListener("visibilitychange", refresh);
  refresh();

  return () => {
    disposed = true;
    win.document.removeEventListener("visibilitychange", refresh);
  };
}
