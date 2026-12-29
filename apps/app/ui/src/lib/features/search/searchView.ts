// Pure view helpers for the Search screen: defensive dedupe/merge by
// infohash (mirroring the core rule), sorting, category bucketing, provider
// filters, and localized status labels. Provider titles are never interpreted
// as markup here; they are only compared, sorted, and returned as strings.

import { t, type MessageKey } from "#lib/i18n/index.svelte.ts";
import type {
  SearchProviderInfoDto_Serialize,
  SearchProviderStatusDto_Serialize,
  SearchResultDto_Serialize,
} from "#lib/ipc/index.ts";

/** Mirrors the core aggregated result cap. */
export const SEARCH_RESULT_CAP = 200;

/** Mirrors the core per-result source label cap. */
export const MAX_SOURCE_LABELS = 8;

export const SEARCH_SORT_MODES = ["seeders", "size", "age"] as const;
export type SearchSortMode = (typeof SEARCH_SORT_MODES)[number];

export const SEARCH_CATEGORY_BUCKETS = [
  "all",
  "video",
  "audio",
  "books",
  "software",
  "other",
] as const;
export type SearchCategoryFilter = (typeof SEARCH_CATEGORY_BUCKETS)[number];
export type SearchCategoryBucket = Exclude<SearchCategoryFilter, "all">;

/** Provider tokens in the stable core order. */
export const SEARCH_PROVIDER_TOKENS = [
  "internet_archive",
  "torrents_csv",
  "prowlarr",
  "torznab",
] as const;

function cloneResult(result: SearchResultDto_Serialize): SearchResultDto_Serialize {
  return {
    ...result,
    categoryIds: [...result.categoryIds],
    sourceLabels: [...result.sourceLabels],
    providers: [...result.providers],
  };
}

function seedersValue(seeders: number | null): number {
  return seeders ?? 0;
}

function mergeSourceLabels(
  existing: string[],
  incoming: readonly string[],
  representative: boolean,
): void {
  if (incoming.length === 0) {
    return;
  }
  if (representative) {
    const head: string[] = [];
    for (const label of incoming) {
      if (head.length < MAX_SOURCE_LABELS && !head.includes(label)) {
        head.push(label);
      }
    }
    const tail = existing
      .filter((label) => !head.includes(label))
      .slice(0, MAX_SOURCE_LABELS - head.length);
    existing.splice(0, existing.length, ...head, ...tail);
    return;
  }
  for (const label of incoming) {
    if (existing.length >= MAX_SOURCE_LABELS) {
      return;
    }
    if (!existing.includes(label)) {
      existing.push(label);
    }
  }
}

/**
 * Deduplicates releases by validated infohash, keeping the entry with the most
 * seeders (a tie keeps the first) and merging provider and source labels.
 * Releases without an infohash (Internet Archive before download) are never
 * merged. Mirrors the core rule defensively so the UI still renders one row
 * per infohash if duplicate rows ever arrive.
 */
export function dedupeSearchResults(
  releases: readonly SearchResultDto_Serialize[],
): SearchResultDto_Serialize[] {
  const entries: SearchResultDto_Serialize[] = [];
  const byHash = new Map<string, number>();
  for (const source of releases) {
    const release = cloneResult(source);
    if (release.providers.length === 0) {
      release.providers = [release.provider];
    }
    if (release.infoHash !== null) {
      const existingIndex = byHash.get(release.infoHash);
      if (existingIndex !== undefined) {
        const entry = entries[existingIndex];
        if (entry !== undefined) {
          const replaces = seedersValue(release.seeders) > seedersValue(entry.seeders);
          for (const provider of release.providers) {
            if (!entry.providers.includes(provider)) {
              entry.providers.push(provider);
            }
          }
          mergeSourceLabels(entry.sourceLabels, release.sourceLabels, replaces);
          if (replaces) {
            const mergedProviders = entry.providers;
            const mergedLabels = entry.sourceLabels;
            Object.assign(entry, release);
            entry.providers = mergedProviders;
            entry.sourceLabels = mergedLabels;
          }
        }
        continue;
      }
      byHash.set(release.infoHash, entries.length);
    }
    entries.push(release);
  }
  return entries.slice(0, SEARCH_RESULT_CAP);
}

function compareDescending(left: number | null, right: number | null): number {
  if (left === null && right === null) {
    return 0;
  }
  if (left === null) {
    return 1;
  }
  if (right === null) {
    return -1;
  }
  return right - left;
}

/** Returns a new array sorted by seeders, size, or publication age. */
export function sortSearchResults(
  releases: readonly SearchResultDto_Serialize[],
  mode: SearchSortMode,
): SearchResultDto_Serialize[] {
  const copy = [...releases];
  copy.sort((left, right) => {
    if (mode === "seeders") {
      return compareDescending(left.seeders, right.seeders);
    }
    if (mode === "size") {
      return compareDescending(left.sizeBytes, right.sizeBytes);
    }
    return compareDescending(left.publishedUnixSecs, right.publishedUnixSecs);
  });
  return copy;
}

/**
 * Maps validated category ids to a small set of filter buckets. Standard
 * Newznab ranges are used for Torznab and Prowlarr results; providers that do
 * not expose categories map to `other`.
 */
export function categoryBucket(categoryIds: readonly number[]): SearchCategoryBucket {
  for (const id of categoryIds) {
    if ((id >= 2000 && id <= 2999) || (id >= 5000 && id <= 5999)) {
      return "video";
    }
    if (id >= 3000 && id <= 3999) {
      return "audio";
    }
    if (id >= 7000 && id <= 7999) {
      return "books";
    }
    if ((id >= 1000 && id <= 1999) || (id >= 4000 && id <= 4999)) {
      return "software";
    }
  }
  return "other";
}

export interface SearchFilters {
  readonly provider: string | null;
  readonly category: SearchCategoryFilter;
}

/** Filters merged results by provider membership and category bucket. */
export function filterSearchResults(
  releases: readonly SearchResultDto_Serialize[],
  filters: SearchFilters,
): SearchResultDto_Serialize[] {
  return releases.filter((release) => {
    if (filters.provider !== null && !release.providers.includes(filters.provider)) {
      return false;
    }
    if (filters.category !== "all" && categoryBucket(release.categoryIds) !== filters.category) {
      return false;
    }
    return true;
  });
}

/** Providers that answered with results or a partial result. */
export function answeredProviders(
  statuses: readonly SearchProviderStatusDto_Serialize[],
): string[] {
  return statuses
    .filter((status) => status.state === "ok" || status.state === "partial")
    .map((status) => status.provider);
}

/** Category buckets present in the given results, in stable filter order. */
export function availableCategories(
  releases: readonly SearchResultDto_Serialize[],
): SearchCategoryBucket[] {
  const present = new Set<SearchCategoryBucket>();
  for (const release of releases) {
    present.add(categoryBucket(release.categoryIds));
  }
  return SEARCH_CATEGORY_BUCKETS.filter(
    (bucket): bucket is SearchCategoryBucket => bucket !== "all" && present.has(bucket),
  );
}

/** Whether at least one provider is enabled and fully configured. */
export function hasReadyProvider(providers: readonly SearchProviderInfoDto_Serialize[]): boolean {
  return providers.some((info) => info.ready);
}

/** Whether every provider in the response was off or lacked configuration. */
export function allProvidersUnavailable(
  statuses: readonly SearchProviderStatusDto_Serialize[],
): boolean {
  return (
    statuses.length > 0 &&
    statuses.every((status) => status.state === "disabled" || status.state === "not_configured")
  );
}

/** Whether a provider status should be called out in the failure banner. */
export function isDegradedStatus(status: SearchProviderStatusDto_Serialize): boolean {
  return status.state === "failed" || status.state === "partial";
}

const PROVIDER_LABEL_KEYS: Readonly<Record<string, MessageKey>> = {
  internet_archive: "search.provider.internet_archive",
  torrents_csv: "search.provider.torrents_csv",
  prowlarr: "search.provider.prowlarr",
  torznab: "search.provider.torznab",
};

/** Localized display name for a provider token, falling back to the token. */
export function providerLabel(provider: string): string {
  const key = PROVIDER_LABEL_KEYS[provider];
  return key === undefined ? provider : t(key);
}

const STATE_LABEL_KEYS: Readonly<Record<string, MessageKey>> = {
  ok: "search.state.ok",
  partial: "search.state.partial",
  failed: "search.state.failed",
  disabled: "search.state.disabled",
  not_configured: "search.state.not_configured",
};

/** Localized state label for a provider health badge. */
export function stateLabel(state: string): string {
  const key = STATE_LABEL_KEYS[state];
  return key === undefined ? state : t(key);
}

const FAILURE_MESSAGE_KEYS: Readonly<Record<string, MessageKey>> = {
  search_rate_limited: "error.search.rate_limited",
  search_unavailable: "error.search.unavailable",
  search_invalid_query: "error.search.invalid_query",
  search_provider_failed: "error.search.provider_failed",
};

/** Message key describing a failed provider outcome from its stable code. */
export function providerFailureMessageKey(code: string | null): MessageKey {
  if (code !== null) {
    const key = FAILURE_MESSAGE_KEYS[code];
    if (key !== undefined) {
      return key;
    }
  }
  return "error.search.provider_failed";
}

const REASON_LABEL_KEYS: Readonly<Record<string, MessageKey>> = {
  url_missing: "search.reason.url_missing",
  api_key_missing: "search.reason.api_key_missing",
  secret_unavailable: "search.reason.secret_unavailable",
};

/** Localized configuration reason for a not-configured provider. */
export function reasonLabel(reason: string | null): string | null {
  if (reason === null) {
    return null;
  }
  const key = REASON_LABEL_KEYS[reason];
  return key === undefined ? reason : t(key);
}

/** Localized category bucket label. */
export function categoryLabel(bucket: SearchCategoryBucket): string {
  switch (bucket) {
    case "video":
      return t("search.category.video");
    case "audio":
      return t("search.category.audio");
    case "books":
      return t("search.category.books");
    case "software":
      return t("search.category.software");
    case "other":
      return t("search.category.other");
  }
}

/** Formatting descriptor for a result's publication age. */
export type AgeDisplay =
  | { readonly kind: "key"; readonly key: "search.age.justNow" | "search.age.unknown" }
  | {
      readonly kind: "count";
      readonly key:
        | "search.age.minutes"
        | "search.age.hours"
        | "search.age.days"
        | "search.age.months"
        | "search.age.years";
      readonly count: number;
    };

/** Buckets a Unix-seconds publication time into a localized relative age. */
export function publishedAge(epochSeconds: number | null, nowMs: number): AgeDisplay {
  if (epochSeconds === null || !Number.isFinite(epochSeconds)) {
    return { kind: "key", key: "search.age.unknown" };
  }
  const nowSeconds = Math.floor(nowMs / 1000);
  const seconds = Math.max(0, nowSeconds - epochSeconds);
  if (seconds < 60) {
    return { kind: "key", key: "search.age.justNow" };
  }
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) {
    return { kind: "count", key: "search.age.minutes", count: minutes };
  }
  const hours = Math.floor(minutes / 60);
  if (hours < 24) {
    return { kind: "count", key: "search.age.hours", count: hours };
  }
  const days = Math.floor(hours / 24);
  if (days < 30) {
    return { kind: "count", key: "search.age.days", count: days };
  }
  const months = Math.floor(days / 30);
  if (months < 12) {
    return { kind: "count", key: "search.age.months", count: months };
  }
  return { kind: "count", key: "search.age.years", count: Math.floor(days / 365) };
}

/** Renders an {@link AgeDisplay} through the message catalog. */
export function ageText(age: AgeDisplay): string {
  if (age.kind === "key") {
    return t(age.key);
  }
  return t(age.key, { count: age.count });
}
