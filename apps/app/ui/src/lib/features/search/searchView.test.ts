import { describe, expect, test } from "vitest";

import type {
  SearchProviderInfoDto_Serialize,
  SearchProviderStatusDto_Serialize,
  SearchResultDto_Serialize,
} from "#lib/ipc/index.ts";

import {
  MAX_SOURCE_LABELS,
  SEARCH_RESULT_CAP,
  ageText,
  allProvidersUnavailable,
  answeredProviders,
  availableCategories,
  categoryBucket,
  categoryLabel,
  dedupeSearchResults,
  filterSearchResults,
  hasReadyProvider,
  isDegradedStatus,
  providerFailureMessageKey,
  providerLabel,
  publishedAge,
  reasonLabel,
  sortSearchResults,
  stateLabel,
} from "./searchView.ts";

function release(overrides: Partial<SearchResultDto_Serialize> = {}): SearchResultDto_Serialize {
  return {
    provider: "torrents_csv",
    resultId: "tcsv-1",
    title: "Release",
    infoHash: "a".repeat(40),
    sizeBytes: 1_024,
    seeders: 5,
    leechers: 1,
    categoryIds: [],
    sourceLabels: ["Torrents-CSV"],
    providers: ["torrents_csv"],
    publishedUnixSecs: 1_700_000_000,
    isMagnet: true,
    ...overrides,
  };
}

function status(
  provider: string,
  state: string,
  overrides: Partial<SearchProviderStatusDto_Serialize> = {},
): SearchProviderStatusDto_Serialize {
  return {
    provider,
    state,
    code: null,
    reason: null,
    retryAfterSecs: null,
    degraded: [],
    resultCount: 0,
    ...overrides,
  };
}

function info(
  provider: string,
  overrides: Partial<SearchProviderInfoDto_Serialize> = {},
): SearchProviderInfoDto_Serialize {
  return {
    provider,
    enabled: true,
    ready: true,
    reason: null,
    keyConfigured: false,
    capabilities: {
      defaultEnabled: true,
      configurableUrl: false,
      supportsConnectionTest: false,
      apiKey: "none",
      fetchesTorrentBytes: false,
    },
    ...overrides,
  };
}

describe("search result dedupe and merge", () => {
  test("keeps the most-seeded entry and merges providers and source labels", () => {
    const lower = release({
      seeders: 10,
      title: "Torrents-CSV copy",
      resultId: "tcsv-1",
    });
    const higher = release({
      provider: "torznab",
      resultId: "torznab-1",
      title: "Torznab copy",
      seeders: 40,
      sourceLabels: ["Mock Torznab"],
      providers: ["torznab"],
    });

    const merged = dedupeSearchResults([lower, higher]);

    expect(merged).toHaveLength(1);
    expect(merged[0]?.provider).toBe("torznab");
    expect(merged[0]?.resultId).toBe("torznab-1");
    expect(merged[0]?.title).toBe("Torznab copy");
    expect(merged[0]?.seeders).toBe(40);
    expect(merged[0]?.providers).toEqual(["torrents_csv", "torznab"]);
    expect(merged[0]?.sourceLabels).toEqual(["Mock Torznab", "Torrents-CSV"]);
  });

  test("keeps the first entry when seeders tie and treats unknown seeders as zero", () => {
    const first = release({ seeders: 7, title: "First", resultId: "first" });
    const tie = release({
      provider: "torznab",
      resultId: "tie",
      title: "Tie",
      seeders: 7,
      sourceLabels: ["Mock Torznab"],
      providers: ["torznab"],
    });
    const unknown = release({
      provider: "prowlarr",
      resultId: "unknown",
      title: "Unknown",
      seeders: null,
      sourceLabels: ["Mock Indexer"],
      providers: ["prowlarr"],
    });

    const merged = dedupeSearchResults([first, tie, unknown]);

    expect(merged).toHaveLength(1);
    expect(merged[0]?.title).toBe("First");
    expect(merged[0]?.providers).toEqual(["torrents_csv", "torznab", "prowlarr"]);
    expect(merged[0]?.sourceLabels).toEqual(["Torrents-CSV", "Mock Torznab", "Mock Indexer"]);
  });

  test("never merges hashless Internet Archive results", () => {
    const first = release({
      provider: "internet_archive",
      resultId: "ia-1",
      infoHash: null,
      seeders: null,
      sourceLabels: ["Internet Archive"],
      providers: ["internet_archive"],
      isMagnet: false,
    });
    const second = release({
      provider: "internet_archive",
      resultId: "ia-2",
      infoHash: null,
      seeders: null,
      sourceLabels: ["Internet Archive"],
      providers: ["internet_archive"],
      isMagnet: false,
    });

    const merged = dedupeSearchResults([first, second]);

    expect(merged).toHaveLength(2);
    expect(merged.map((entry) => entry.resultId)).toEqual(["ia-1", "ia-2"]);
  });

  test("caps source labels at eight and preserves the representative label first", () => {
    const labels = Array.from({ length: 10 }, (_, index) => `Label ${index + 1}`);
    let current = release({
      seeders: 100,
      sourceLabels: labels.slice(0, 1),
    });
    for (let index = 1; index < labels.length; index += 1) {
      const incoming = release({
        provider: "torznab",
        resultId: `other-${index}`,
        seeders: index,
        sourceLabels: [labels[index] ?? "Unknown"],
        providers: ["torznab"],
      });
      const merged = dedupeSearchResults([current, incoming]);
      current = merged[0] ?? current;
    }

    expect(current.sourceLabels).toHaveLength(MAX_SOURCE_LABELS);
    expect(current.sourceLabels[0]).toBe("Label 1");

    const promoted = dedupeSearchResults([
      current,
      release({
        provider: "prowlarr",
        resultId: "promoted",
        seeders: 500,
        sourceLabels: ["Promoted"],
        providers: ["prowlarr"],
      }),
    ]);
    expect(promoted[0]?.sourceLabels[0]).toBe("Promoted");
    expect(promoted[0]?.sourceLabels).toHaveLength(MAX_SOURCE_LABELS);
  });

  test("caps output at 200 entries and does not mutate inputs", () => {
    const releases = Array.from({ length: SEARCH_RESULT_CAP + 5 }, (_, index) =>
      release({
        resultId: `r-${index}`,
        infoHash: index.toString(16).padStart(40, "0").slice(-40),
      }),
    );
    const originalProviders = releases[0]?.providers;

    const merged = dedupeSearchResults(releases);

    expect(merged).toHaveLength(SEARCH_RESULT_CAP);
    expect(releases[0]?.providers).toEqual(originalProviders);
    expect(releases[0]?.providers).not.toBe(merged[0]?.providers);
  });

  test("fills missing provider membership from the representative token", () => {
    const merged = dedupeSearchResults([release({ providers: [] })]);
    expect(merged[0]?.providers).toEqual(["torrents_csv"]);
  });
});

describe("search filters and sorting", () => {
  const releases = [
    release({
      resultId: "video-low",
      seeders: 2,
      sizeBytes: 500,
      publishedUnixSecs: 300,
      categoryIds: [2040],
      sourceLabels: ["Torrents-CSV"],
      providers: ["torrents_csv"],
    }),
    release({
      resultId: "audio-mid",
      seeders: 20,
      sizeBytes: null,
      publishedUnixSecs: null,
      categoryIds: [3030],
      sourceLabels: ["Mock Torznab"],
      providers: ["torrents_csv", "torznab"],
    }),
    release({
      resultId: "books-high",
      seeders: null,
      sizeBytes: 9_000,
      publishedUnixSecs: 100,
      categoryIds: [7000],
      provider: "torznab",
      providers: ["torznab"],
      sourceLabels: ["Mock Torznab"],
    }),
  ];

  test("sorts by seeders, size, and age with unknown values last", () => {
    expect(sortSearchResults(releases, "seeders").map((entry) => entry.resultId)).toEqual([
      "audio-mid",
      "video-low",
      "books-high",
    ]);
    expect(sortSearchResults(releases, "size").map((entry) => entry.resultId)).toEqual([
      "books-high",
      "video-low",
      "audio-mid",
    ]);
    expect(sortSearchResults(releases, "age").map((entry) => entry.resultId)).toEqual([
      "video-low",
      "books-high",
      "audio-mid",
    ]);
  });

  test("maps standard category ranges into filter buckets", () => {
    expect(categoryBucket([2040])).toBe("video");
    expect(categoryBucket([5000])).toBe("video");
    expect(categoryBucket([3030])).toBe("audio");
    expect(categoryBucket([7000])).toBe("books");
    expect(categoryBucket([1000])).toBe("software");
    expect(categoryBucket([4050])).toBe("software");
    expect(categoryBucket([9999])).toBe("other");
    expect(categoryBucket([])).toBe("other");
    expect(categoryLabel("books")).toBe("Books");
  });

  test("filters merged results by any member provider and category bucket", () => {
    const byProvider = filterSearchResults(releases, { provider: "torznab", category: "all" });
    expect(byProvider.map((entry) => entry.resultId)).toEqual(["audio-mid", "books-high"]);

    const byCategory = filterSearchResults(releases, { provider: null, category: "video" });
    expect(byCategory.map((entry) => entry.resultId)).toEqual(["video-low"]);

    const all = filterSearchResults(releases, { provider: null, category: "all" });
    expect(all).toHaveLength(3);
  });

  test("derives provider and category filter options", () => {
    expect(
      answeredProviders([status("internet_archive", "ok"), status("torrents_csv", "failed")]),
    ).toEqual(["internet_archive"]);
    expect(availableCategories(releases)).toEqual(["video", "audio", "books"]);
  });
});

describe("search provider state helpers", () => {
  test("detects ready providers and responses where every provider is unavailable", () => {
    expect(hasReadyProvider([info("internet_archive", { ready: false }), info("torznab")])).toBe(
      true,
    );
    expect(hasReadyProvider([info("internet_archive", { ready: false })])).toBe(false);
    expect(allProvidersUnavailable([])).toBe(false);
    expect(
      allProvidersUnavailable([
        status("torrents_csv", "disabled"),
        status("prowlarr", "not_configured"),
      ]),
    ).toBe(true);
    expect(allProvidersUnavailable([status("internet_archive", "ok")])).toBe(false);
  });

  test("identifies degraded statuses and maps failure codes and reasons", () => {
    expect(isDegradedStatus(status("torrents_csv", "failed"))).toBe(true);
    expect(isDegradedStatus(status("prowlarr", "partial"))).toBe(true);
    expect(isDegradedStatus(status("internet_archive", "ok"))).toBe(false);
    expect(providerFailureMessageKey("search_rate_limited")).toBe("error.search.rate_limited");
    expect(providerFailureMessageKey("search_unavailable")).toBe("error.search.unavailable");
    expect(providerFailureMessageKey(null)).toBe("error.search.provider_failed");
    expect(providerFailureMessageKey("future_code")).toBe("error.search.provider_failed");
  });

  test("labels providers, states, and configuration reasons", () => {
    expect(providerLabel("internet_archive")).toBe("Internet Archive");
    expect(providerLabel("torrents_csv")).toBe("Torrents-CSV");
    expect(providerLabel("unknown")).toBe("unknown");
    expect(stateLabel("not_configured")).toBe("Needs setup");
    expect(stateLabel("partial")).toBe("Partial");
    expect(reasonLabel("url_missing")).toBe("URL not configured.");
    expect(reasonLabel("api_key_missing")).toBe("API key not configured.");
    expect(reasonLabel("rate_limited")).toBeNull();
    expect(reasonLabel("future_reason")).toBeNull();
    expect(reasonLabel(null)).toBeNull();
  });
});

describe("published age formatting", () => {
  const now = 1_700_000_000_000;

  test("buckets relative ages into localized units", () => {
    expect(publishedAge(null, now)).toEqual({ kind: "key", key: "search.age.unknown" });
    expect(publishedAge(1_700_000_000, now)).toEqual({ kind: "key", key: "search.age.justNow" });
    expect(publishedAge(1_700_000_000 - 5 * 60, now)).toEqual({
      kind: "count",
      key: "search.age.minutes",
      count: 5,
    });
    expect(publishedAge(1_700_000_000 - 3 * 3_600, now)).toEqual({
      kind: "count",
      key: "search.age.hours",
      count: 3,
    });
    expect(publishedAge(1_700_000_000 - 10 * 86_400, now)).toEqual({
      kind: "count",
      key: "search.age.days",
      count: 10,
    });
    expect(publishedAge(1_700_000_000 - 90 * 86_400, now)).toEqual({
      kind: "count",
      key: "search.age.months",
      count: 3,
    });
    expect(publishedAge(1_700_000_000 - 800 * 86_400, now)).toEqual({
      kind: "count",
      key: "search.age.years",
      count: 2,
    });
  });

  test("renders age text and clamps future timestamps", () => {
    expect(ageText(publishedAge(1_700_000_100, now))).toBe("Just now");
    expect(ageText({ kind: "count", key: "search.age.days", count: 2 })).toBe("2 days ago");
    expect(ageText({ kind: "key", key: "search.age.unknown" })).toBe("Date unknown");
  });
});
