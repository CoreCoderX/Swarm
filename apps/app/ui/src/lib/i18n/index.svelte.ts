// Reactive i18n façade. English ships first; message strings use ICU syntax
// for plurals and interpolation so adding locales later needs only a catalog.

import { IntlMessageFormat } from "intl-messageformat";

import { enMessages, type MessageKey } from "./messages";

export type Locale = "en";

export const i18n = $state<{ locale: Locale }>({ locale: "en" });

// Plain object cache: formatters are immutable and memoized outside Svelte
// reactivity, so `t()` can be called from templates and derived values without
// mutating reactive state.
const formatters: Record<string, IntlMessageFormat> = Object.create(null) as Record<
  string,
  IntlMessageFormat
>;

function formatterFor(pattern: string, locale: Locale): IntlMessageFormat {
  const cacheKey = `${locale}\u0000${pattern}`;
  const cached = formatters[cacheKey];
  if (cached !== undefined) {
    return cached;
  }
  const created = new IntlMessageFormat(pattern, locale);
  formatters[cacheKey] = created;
  return created;
}

export type MessageValues = Record<string, string | number>;

/** Translates a catalog key, formatting ICU placeholders when values are given. */
export function t(key: MessageKey, values?: MessageValues): string {
  const pattern: string = enMessages[key];
  if (values === undefined) {
    return pattern;
  }
  return String(formatterFor(pattern, i18n.locale).format(values));
}

/** Formats a number for the active locale (for counts, sizes and speeds). */
export function formatNumber(value: number, options?: Intl.NumberFormatOptions): string {
  return new Intl.NumberFormat(i18n.locale, options).format(value);
}

export type { MessageKey };
