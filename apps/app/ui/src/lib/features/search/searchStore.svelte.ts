// Search screen store: debounced query execution, in-flight cancellation,
// provider/category filters, sorting, and one-tap downloads through the typed
// IPC boundary. Stale or cancelled responses never replace newer results.

import {
  cancelSearch as cancelSearchCommand,
  downloadSearchResult as downloadSearchResultCommand,
  getSearchProviders as getSearchProvidersCommand,
  runSearch as runSearchCommand,
  toAppError,
  type AppError,
  type SearchProviderInfoDto_Serialize,
  type SearchRequestDto,
  type SearchResponseDto_Serialize,
  type SearchResultDto_Serialize,
  type TorrentDto_Serialize,
} from "#lib/ipc/index.ts";
import { errorToasts } from "#lib/state/errors.svelte.ts";

import {
  allProvidersUnavailable,
  answeredProviders,
  availableCategories,
  dedupeSearchResults,
  filterSearchResults,
  hasReadyProvider,
  sortSearchResults,
  type SearchCategoryBucket,
  type SearchCategoryFilter,
  type SearchSortMode,
} from "./searchView.ts";

/** Debounce between the last keystroke and a search command. */
export const SEARCH_DEBOUNCE_MS = 300;

/** Typed commands the search store depends on. */
export interface SearchApi {
  runSearch: (request: SearchRequestDto) => Promise<SearchResponseDto_Serialize>;
  cancelSearch: () => Promise<void>;
  downloadSearchResult: (provider: string, resultId: string) => Promise<TorrentDto_Serialize>;
  getSearchProviders: () => Promise<SearchProviderInfoDto_Serialize[]>;
}

export interface SearchStoreOptions {
  api?: Partial<SearchApi>;
  reportError?: (error: AppError) => void;
  debounceMs?: number;
}

function resolveApi(overrides: Partial<SearchApi> | undefined): SearchApi {
  return {
    runSearch: overrides?.runSearch ?? runSearchCommand,
    cancelSearch: overrides?.cancelSearch ?? cancelSearchCommand,
    downloadSearchResult: overrides?.downloadSearchResult ?? downloadSearchResultCommand,
    getSearchProviders: overrides?.getSearchProviders ?? getSearchProvidersCommand,
  };
}

export type DownloadState = "pending" | "done";

export interface DownloadFailure {
  readonly title: string;
  readonly error: AppError;
}

export class SearchStore {
  /** Raw text currently in the search field. */
  query = $state("");
  /** Latest completed response, or `null` when idle/loading/failed. */
  response = $state<SearchResponseDto_Serialize | null>(null);
  /** Wall-clock time (ms) when the latest response arrived, for relative ages. */
  responseReceivedAtMs = $state(0);
  /** Provider configuration/readiness from `search_providers`. */
  providers = $state<SearchProviderInfoDto_Serialize[]>([]);
  providersLoaded = $state(false);
  providersError = $state<AppError | null>(null);
  loading = $state(false);
  error = $state<AppError | null>(null);
  cancelledNotice = $state(false);
  selectedProvider = $state<string | null>(null);
  selectedCategory = $state<SearchCategoryFilter>("all");
  sort = $state<SearchSortMode>("seeders");
  downloads = $state<Record<string, DownloadState>>({});
  downloadedTitle = $state<string | null>(null);
  downloadError = $state<DownloadFailure | null>(null);

  private readonly api: SearchApi;
  private readonly report: (error: AppError) => void;
  private readonly debounceMs: number;
  private requestId = 0;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private disposed = false;

  constructor(options: SearchStoreOptions = {}) {
    this.api = resolveApi(options.api);
    this.report =
      options.reportError ??
      ((error) => {
        errorToasts.pushAppError(error);
      });
    this.debounceMs = options.debounceMs ?? SEARCH_DEBOUNCE_MS;
  }

  /** Deduplicated releases from the latest response. */
  get deduped(): SearchResultDto_Serialize[] {
    const response = this.response;
    return response === null ? [] : dedupeSearchResults(response.releases);
  }

  /** Filtered and sorted releases for display. */
  get visibleResults(): SearchResultDto_Serialize[] {
    const filtered = filterSearchResults(this.deduped, {
      provider: this.selectedProvider,
      category: this.selectedCategory,
    });
    return sortSearchResults(filtered, this.sort);
  }

  /** Providers that answered the latest search (for filter chips). */
  get providerOptions(): string[] {
    const response = this.response;
    return response === null ? [] : answeredProviders(response.providers);
  }

  /** Category buckets present in the latest results (for filter chips). */
  get categoryOptions(): SearchCategoryBucket[] {
    return availableCategories(this.deduped);
  }

  /** True when no provider is enabled/ready, or none were usable for a search. */
  get needsSetup(): boolean {
    if (this.providersLoaded && this.providers.length > 0 && !hasReadyProvider(this.providers)) {
      return true;
    }
    const response = this.response;
    return response !== null && allProvidersUnavailable(response.providers);
  }

  /** True when the latest response had a failed or partial provider. */
  get hasFailure(): boolean {
    return this.response?.partial === true;
  }

  /** Loads provider configuration and readiness; failures stay inline. */
  async loadProviders(): Promise<void> {
    try {
      const infos = await this.api.getSearchProviders();
      if (this.disposed) {
        return;
      }
      this.providers = infos;
      this.providersError = null;
    } catch (caught) {
      if (this.disposed) {
        return;
      }
      this.providersError = toAppError(caught);
    } finally {
      if (!this.disposed) {
        this.providersLoaded = true;
      }
    }
  }

  /** Updates the query and schedules (or clears) the debounced search. */
  setQuery(value: string): void {
    this.query = value;
    this.cancelledNotice = false;
    this.clearTimer();
    if (value.trim().length === 0) {
      this.abortInFlight();
      this.response = null;
      this.error = null;
      this.loading = false;
      this.downloadError = null;
      this.downloadedTitle = null;
      this.downloads = {};
      this.resetFilters();
      return;
    }
    this.timer = setTimeout(() => {
      this.timer = null;
      void this.execute(value);
    }, this.debounceMs);
  }

  /** Runs the current query immediately (form submit). */
  submitNow(): void {
    this.clearTimer();
    if (this.query.trim().length === 0) {
      return;
    }
    void this.execute(this.query);
  }

  /** Retries the last failed query. */
  retry(): void {
    this.clearTimer();
    if (this.query.trim().length === 0) {
      return;
    }
    void this.execute(this.query);
  }

  /** Cancels an in-flight search and clears the displayed results. */
  cancel(): void {
    this.clearTimer();
    this.abortInFlight();
    this.loading = false;
    this.response = null;
    this.error = null;
    this.cancelledNotice = true;
    this.downloadError = null;
    this.downloadedTitle = null;
    this.downloads = {};
    this.resetFilters();
  }

  /** Selects a provider filter (`null` means all providers). */
  setProviderFilter(provider: string | null): void {
    this.selectedProvider = provider;
  }

  /** Selects a category filter (`all` means every category). */
  setCategoryFilter(category: SearchCategoryFilter): void {
    this.selectedCategory = category;
  }

  /** Selects the result sort order. */
  setSort(sort: SearchSortMode): void {
    this.sort = sort;
  }

  /** Stable download state key for one result. */
  downloadKey(result: SearchResultDto_Serialize): string {
    return `${result.provider}\u0000${result.resultId}`;
  }

  /** Current download state for one result, if any. */
  downloadState(result: SearchResultDto_Serialize): DownloadState | undefined {
    return this.downloads[this.downloadKey(result)];
  }

  /** Downloads one result into the torrent queue (idempotent per row). */
  async download(result: SearchResultDto_Serialize): Promise<void> {
    const key = this.downloadKey(result);
    const state = this.downloads[key];
    if (state === "pending" || state === "done") {
      return;
    }
    this.downloadError = null;
    this.downloadedTitle = null;
    this.downloads = { ...this.downloads, [key]: "pending" };
    try {
      await this.api.downloadSearchResult(result.provider, result.resultId);
      if (this.disposed) {
        return;
      }
      this.downloads = { ...this.downloads, [key]: "done" };
      this.downloadedTitle = result.title;
    } catch (caught) {
      if (this.disposed) {
        return;
      }
      const next = { ...this.downloads };
      delete next[key];
      this.downloads = next;
      const error = toAppError(caught);
      this.downloadError = { title: result.title, error };
      this.report(error);
    }
  }

  /** Cancels timers/in-flight work when the screen unmounts. */
  dispose(): void {
    this.disposed = true;
    this.clearTimer();
    this.requestId += 1;
    if (this.loading) {
      this.loading = false;
      void this.api.cancelSearch().catch(() => undefined);
    }
  }

  private async execute(rawQuery: string): Promise<void> {
    const query = rawQuery.trim();
    if (query.length === 0) {
      return;
    }
    const requestId = this.requestId + 1;
    this.requestId = requestId;
    this.loading = true;
    this.error = null;
    this.cancelledNotice = false;
    this.response = null;
    this.downloadError = null;
    this.downloadedTitle = null;
    this.downloads = {};
    this.resetFilters();
    try {
      const response = await this.api.runSearch({ query, providers: [] });
      if (this.disposed || requestId !== this.requestId) {
        return;
      }
      this.response = response;
      this.responseReceivedAtMs = Date.now();
      this.loading = false;
      this.normalizeFilters();
    } catch (caught) {
      if (this.disposed || requestId !== this.requestId) {
        return;
      }
      this.loading = false;
      const error = toAppError(caught);
      if (error.code === "search_cancelled") {
        this.cancelledNotice = true;
        return;
      }
      this.error = error;
    }
  }

  private abortInFlight(): void {
    this.requestId += 1;
    if (this.loading) {
      this.loading = false;
      void this.api.cancelSearch().catch(() => undefined);
    }
  }

  private clearTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }

  private resetFilters(): void {
    this.selectedProvider = null;
    this.selectedCategory = "all";
  }

  private normalizeFilters(): void {
    if (this.selectedProvider !== null && !this.providerOptions.includes(this.selectedProvider)) {
      this.selectedProvider = null;
    }
    if (this.selectedCategory !== "all" && !this.categoryOptions.includes(this.selectedCategory)) {
      this.selectedCategory = "all";
    }
  }
}
