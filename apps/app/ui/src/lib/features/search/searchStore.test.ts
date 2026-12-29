import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type {
  AppError,
  SearchProviderInfoDto_Serialize,
  SearchResponseDto_Serialize,
  SearchResultDto_Serialize,
  TorrentDto_Serialize,
} from "#lib/ipc/index.ts";

import { SearchStore, type SearchApi } from "./searchStore.svelte.ts";

function result(overrides: Partial<SearchResultDto_Serialize> = {}): SearchResultDto_Serialize {
  return {
    provider: "torrents_csv",
    resultId: "tcsv-1",
    title: "Swarm Linux ISO",
    infoHash: "a".repeat(40),
    sizeBytes: 1_024,
    seeders: 12,
    leechers: 1,
    categoryIds: [],
    sourceLabels: ["Torrents-CSV"],
    providers: ["torrents_csv"],
    publishedUnixSecs: 1_700_000_000,
    isMagnet: true,
    ...overrides,
  };
}

function response(
  overrides: Partial<SearchResponseDto_Serialize> = {},
): SearchResponseDto_Serialize {
  return {
    query: "linux",
    releases: [result()],
    providers: [
      {
        provider: "torrents_csv",
        state: "ok",
        code: null,
        reason: null,
        retryAfterSecs: null,
        degraded: [],
        resultCount: 1,
      },
      {
        provider: "internet_archive",
        state: "ok",
        code: null,
        reason: null,
        retryAfterSecs: null,
        degraded: [],
        resultCount: 0,
      },
    ],
    partial: false,
    ...overrides,
  };
}

function providerInfo(
  overrides: Partial<SearchProviderInfoDto_Serialize> = {},
): SearchProviderInfoDto_Serialize {
  return {
    provider: "internet_archive",
    enabled: true,
    ready: true,
    reason: null,
    keyConfigured: false,
    capabilities: {
      defaultEnabled: true,
      configurableUrl: false,
      supportsConnectionTest: false,
      apiKey: "none",
      fetchesTorrentBytes: true,
    },
    ...overrides,
  };
}

function apiError(
  code: string,
  messageKey: string,
  details: Record<string, string> = {},
): AppError {
  return { code, message_key: messageKey, details };
}

interface Deferred<T> {
  readonly promise: Promise<T>;
  resolve(value: T): void;
  reject(error: unknown): void;
}

function deferred<T>(): Deferred<T> {
  let resolve: (value: T) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function api(overrides: Partial<SearchApi> = {}): SearchApi {
  return {
    runSearch: vi.fn(() => Promise.resolve(response())),
    cancelSearch: vi.fn(() => Promise.resolve()),
    downloadSearchResult: vi.fn(() => Promise.resolve({} as TorrentDto_Serialize)),
    getSearchProviders: vi.fn(() => Promise.resolve([providerInfo()])),
    ...overrides,
  };
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("SearchStore", () => {
  test("debounces queries and only runs the latest one", async () => {
    const runSearch = vi.fn(() => Promise.resolve(response()));
    const store = new SearchStore({ api: api({ runSearch }), reportError: vi.fn() });

    store.setQuery("lin");
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(299);
    expect(runSearch).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);

    expect(runSearch).toHaveBeenCalledExactlyOnceWith({ query: "linux", providers: [] });
    expect(store.loading).toBe(false);
    expect(store.response?.query).toBe("linux");
    expect(store.visibleResults).toHaveLength(1);
  });

  test("records the response receipt time for relative publication ages", async () => {
    vi.setSystemTime(1_700_000_000_000);
    const store = new SearchStore({ api: api(), reportError: vi.fn() });

    expect(store.responseReceivedAtMs).toBe(0);
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);

    expect(store.responseReceivedAtMs).toBe(1_700_000_000_300);
  });

  test("clearing the query aborts in-flight work and resets results", async () => {
    const pending = deferred<SearchResponseDto_Serialize>();
    const cancelSearch = vi.fn(() => Promise.resolve());
    const store = new SearchStore({
      api: api({ runSearch: () => pending.promise, cancelSearch }),
      reportError: vi.fn(),
    });

    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);
    expect(store.loading).toBe(true);

    store.setQuery("");
    expect(cancelSearch).toHaveBeenCalledTimes(1);
    expect(store.loading).toBe(false);
    expect(store.response).toBeNull();

    pending.resolve(response());
    await Promise.resolve();
    expect(store.response).toBeNull();
  });

  test("cancel issues search_cancel and surfaces a cancelled notice", async () => {
    const pending = deferred<SearchResponseDto_Serialize>();
    const cancelSearch = vi.fn(() => Promise.resolve());
    const store = new SearchStore({
      api: api({ runSearch: () => pending.promise, cancelSearch }),
      reportError: vi.fn(),
    });
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);

    store.cancel();
    expect(cancelSearch).toHaveBeenCalledTimes(1);
    expect(store.loading).toBe(false);
    expect(store.cancelledNotice).toBe(true);
    expect(store.response).toBeNull();

    pending.reject(apiError("search_cancelled", "error.search.cancelled"));
    await Promise.resolve();
    expect(store.error).toBeNull();
    expect(store.cancelledNotice).toBe(true);
  });

  test("keeps the newest response when an older search resolves late", async () => {
    const first = deferred<SearchResponseDto_Serialize>();
    const second = deferred<SearchResponseDto_Serialize>();
    const responses = [first.promise, second.promise];
    const runSearch = vi.fn(() => responses.shift() ?? Promise.resolve(response()));
    const store = new SearchStore({ api: api({ runSearch }), reportError: vi.fn() });

    store.setQuery("first");
    await vi.advanceTimersByTimeAsync(300);
    store.setQuery("second");
    await vi.advanceTimersByTimeAsync(300);

    second.resolve(response({ query: "second", releases: [] }));
    await Promise.resolve();
    first.resolve(response({ query: "first" }));
    await Promise.resolve();

    expect(store.response?.query).toBe("second");
  });

  test("maps validation failures to a typed error state and reports download errors", async () => {
    const validation = apiError("search_invalid_query", "error.search.invalid_query", {
      field: "query",
      rule: "too_long",
    });
    const report = vi.fn();
    const store = new SearchStore({
      api: api({
        runSearch: () => Promise.reject(validation),
      }),
      reportError: report,
    });
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);
    expect(store.error).toEqual(validation);
    expect(store.response).toBeNull();

    const downloadError = apiError("search_download_failed", "error.search.download_failed", {
      reason: "result_not_found",
    });
    const okStore = new SearchStore({
      api: api({
        downloadSearchResult: () => Promise.reject(downloadError),
      }),
      reportError: report,
    });
    okStore.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);
    const entry = okStore.visibleResults[0];
    expect(entry).toBeDefined();
    if (entry === undefined) {
      return;
    }

    await okStore.download(entry);
    expect(okStore.downloadError).toEqual({ title: entry.title, error: downloadError });
    expect(okStore.downloadState(entry)).toBeUndefined();
    expect(report).toHaveBeenCalledWith(downloadError);
  });

  test("downloads are idempotent and remember completion", async () => {
    const pending = deferred<TorrentDto_Serialize>();
    const download = vi.fn(() => pending.promise);
    const store = new SearchStore({
      api: api({ downloadSearchResult: download }),
      reportError: vi.fn(),
    });
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);
    const entry = store.visibleResults[0];
    expect(entry).toBeDefined();
    if (entry === undefined) {
      return;
    }

    const first = store.download(entry);
    expect(store.downloadState(entry)).toBe("pending");
    await store.download(entry);
    expect(download).toHaveBeenCalledTimes(1);

    pending.resolve({} as TorrentDto_Serialize);
    await first;
    expect(store.downloadState(entry)).toBe("done");
    expect(store.downloadedTitle).toBe(entry.title);

    await store.download(entry);
    expect(download).toHaveBeenCalledTimes(1);
  });

  test("filters, sorts, and normalizes stale filter selections", async () => {
    const first = result({
      provider: "internet_archive",
      resultId: "ia-1",
      infoHash: null,
      seeders: null,
      sourceLabels: ["Internet Archive"],
      providers: ["internet_archive"],
      categoryIds: [],
      isMagnet: false,
    });
    const second = result({ seeders: 99, categoryIds: [3030] });
    const store = new SearchStore({
      api: api({
        runSearch: () => Promise.resolve(response({ releases: [first, second], partial: true })),
      }),
      reportError: vi.fn(),
    });
    await store.loadProviders();
    expect(store.needsSetup).toBe(false);
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);

    expect(store.hasFailure).toBe(true);
    expect(store.providerOptions).toEqual(["torrents_csv", "internet_archive"]);
    expect(store.categoryOptions).toEqual(["audio", "other"]);

    store.setProviderFilter("internet_archive");
    store.setCategoryFilter("other");
    expect(store.visibleResults.map((entry) => entry.resultId)).toEqual(["ia-1"]);

    store.setSort("size");
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);
    expect(store.selectedProvider).toBeNull();
    expect(store.selectedCategory).toBe("all");
  });

  test("detects needs-setup when no provider is ready", async () => {
    const store = new SearchStore({
      api: api({
        getSearchProviders: () =>
          Promise.resolve([
            providerInfo({ provider: "torrents_csv", enabled: false, ready: false }),
            providerInfo({
              provider: "prowlarr",
              enabled: true,
              ready: false,
              reason: "url_missing",
            }),
          ]),
      }),
      reportError: vi.fn(),
    });

    await store.loadProviders();
    expect(store.providersLoaded).toBe(true);
    expect(store.needsSetup).toBe(true);
    expect(store.providersError).toBeNull();
  });

  test("dispose cancels an in-flight search", async () => {
    const pending = deferred<SearchResponseDto_Serialize>();
    const cancelSearch = vi.fn(() => Promise.resolve());
    const store = new SearchStore({
      api: api({ runSearch: () => pending.promise, cancelSearch }),
      reportError: vi.fn(),
    });
    store.setQuery("linux");
    await vi.advanceTimersByTimeAsync(300);
    store.dispose();
    expect(cancelSearch).toHaveBeenCalledTimes(1);
    expect(store.loading).toBe(false);
  });
});
