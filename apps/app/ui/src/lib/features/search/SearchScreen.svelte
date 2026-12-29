<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { resolve } from "$app/paths";

  import {
    Button,
    Card,
    Chip,
    Icon,
    MorphingLoader,
    RadioGroup,
    SearchBar,
    type RadioOption,
  } from "@swarm/ui";

  import { formatBytes } from "#lib/format.ts";
  import { t } from "#lib/i18n/index.svelte.ts";
  import { describeError, type AppError } from "#lib/ipc/index.ts";
  import { SearchStore } from "#lib/features/search/searchStore.svelte.ts";
  import {
    ageText,
    allProvidersUnavailable,
    categoryLabel,
    isDegradedStatus,
    providerFailureMessageKey,
    providerLabel,
    publishedAge,
    reasonLabel,
    stateLabel,
    type SearchSortMode,
  } from "#lib/features/search/searchView.ts";

  const store = new SearchStore();

  const sortOptions = $derived<RadioOption[]>([
    { value: "seeders", label: t("search.sort.seeders") },
    { value: "size", label: t("search.sort.size") },
    { value: "age", label: t("search.sort.age") },
  ]);

  const torrentsCsvEnabled = $derived(
    store.providers.some((info) => info.provider === "torrents_csv" && info.enabled) ||
      (store.response?.providers.some(
        (status) => status.provider === "torrents_csv" && status.state !== "disabled",
      ) ??
        false),
  );

  const responseUnavailable = $derived(
    store.response !== null && allProvidersUnavailable(store.response.providers),
  );

  const degradedStatuses = $derived(
    (store.response?.providers ?? []).filter((status) => isDegradedStatus(status)),
  );

  const hiddenResultCount = $derived(
    store.response === null ? 0 : store.deduped.length - store.visibleResults.length,
  );

  onMount(() => {
    void store.loadProviders();
  });

  onDestroy(() => {
    store.dispose();
  });

  function openSettings(): void {
    void goto(resolve("/(app)/settings"));
  }

  function setSortValue(value: string): void {
    if (value === "seeders" || value === "size" || value === "age") {
      const mode: SearchSortMode = value;
      store.setSort(mode);
    }
  }

  function setCategoryValue(value: string): void {
    if (
      value === "all" ||
      value === "video" ||
      value === "audio" ||
      value === "books" ||
      value === "software" ||
      value === "other"
    ) {
      store.setCategoryFilter(value);
    }
  }

  function resetFilters(): void {
    store.setProviderFilter(null);
    store.setCategoryFilter("all");
  }

  function failureText(code: string | null): string {
    return t(providerFailureMessageKey(code));
  }

  function downloadErrorText(error: AppError): string {
    return describeError(error);
  }
</script>

<div class="search" data-search data-testid="search-screen">
  <p class="search__lede md-typescale-body-medium">{t("search.lede")}</p>

  <div class="search__controls">
    <SearchBar
      value={store.query}
      label={t("search.inputLabel")}
      placeholder={t("search.inputPlaceholder")}
      clearLabel={t("search.clear")}
      disabled={store.loading}
      oninput={(value) => {
        store.setQuery(value);
      }}
      onclear={() => {
        store.setQuery("");
      }}
      onsubmit={() => {
        store.submitNow();
      }}
    />
    <div class="search__actions">
      <Button
        icon="search"
        disabled={store.loading || store.query.trim().length === 0}
        onclick={() => {
          store.submitNow();
        }}
      >
        {t("search.title")}
      </Button>
      {#if store.loading}
        <Button
          variant="tonal"
          icon="close"
          onclick={() => {
            store.cancel();
          }}
        >
          {t("search.cancel")}
        </Button>
      {/if}
    </div>
  </div>

  {#if store.cancelledNotice}
    <p
      class="search__cancelled md-typescale-body-medium"
      role="status"
      aria-live="polite"
      data-testid="search-cancelled"
    >
      {t("search.cancelled")}
    </p>
  {/if}

  {#if store.loading}
    <Card variant="outlined">
      <div class="search__loading" role="status" aria-live="polite" data-testid="search-loading">
        <MorphingLoader label={t("search.loading")} />
        <p class="search__state-body md-typescale-body-medium">{t("search.loading")}</p>
      </div>
    </Card>
  {:else if store.error !== null}
    <Card variant="outlined">
      <div class="search__error" role="alert" data-testid="search-error">
        <span class="search__error-icon" aria-hidden="true">
          <Icon name="error" />
        </span>
        <div class="search__state-body">
          <h2 class="search__state-title md-typescale-title-medium">{t("search.errorTitle")}</h2>
          <p class="search__state-text md-typescale-body-medium">{describeError(store.error)}</p>
          <div class="search__state-actions">
            <Button
              icon="refresh"
              onclick={() => {
                store.retry();
              }}
            >
              {t("search.retry")}
            </Button>
          </div>
        </div>
      </div>
    </Card>
  {:else if store.response !== null}
    {#if responseUnavailable}
      <Card variant="outlined">
        <div class="search__state" data-testid="search-needs-setup">
          <h2 class="search__state-title md-typescale-title-medium">
            {t("search.needsSetupTitle")}
          </h2>
          <p class="search__state-text md-typescale-body-medium">{t("search.needsSetupBody")}</p>
          <div class="search__state-actions">
            <Button icon="settings" onclick={openSettings}>{t("search.openSettings")}</Button>
          </div>
        </div>
      </Card>
    {:else}
      {#if store.hasFailure}
        <div class="search__banner" role="alert" data-testid="search-failure-banner">
          <span class="search__banner-icon" aria-hidden="true">
            <Icon name="warning" />
          </span>
          <div class="search__banner-body">
            <h2 class="search__banner-title md-typescale-title-small">
              {t("search.banner.title")}
            </h2>
            <ul class="search__banner-list">
              {#each degradedStatuses as status (status.provider)}
                <li data-testid={`search-failure-${status.provider}`}>
                  {t("search.banner.provider", {
                    provider: providerLabel(status.provider),
                    message: failureText(status.code),
                  })}{#if status.retryAfterSecs !== null}{t("search.banner.retryAfter", {
                      seconds: status.retryAfterSecs,
                    })}{/if}
                </li>
                {#each status.degraded as indexer (indexer.indexerId)}
                  <li class="search__banner-degraded">
                    {t("search.banner.degradedIndexer", {
                      provider: providerLabel(status.provider),
                      indexer: indexer.name ?? `#${indexer.indexerId}`,
                    })}
                  </li>
                {/each}
              {/each}
            </ul>
          </div>
        </div>
      {/if}

      <ul class="search__health" aria-label={t("search.health.title")} data-testid="search-health">
        {#each store.response.providers as status (status.provider)}
          <li
            class="search__health-item"
            data-state={status.state}
            data-testid={`search-health-${status.provider}`}
            aria-label={t("search.health.count", {
              provider: providerLabel(status.provider),
              state: stateLabel(status.state),
              count: status.resultCount,
            })}
          >
            <span class="search__health-provider">{providerLabel(status.provider)}</span>
            <span class="search__health-state">{stateLabel(status.state)}</span>
            {#if status.reason !== null && reasonLabel(status.reason) !== null}
              <span class="search__health-reason">{reasonLabel(status.reason)}</span>
            {/if}
            {#if status.state === "ok" || status.state === "partial"}
              <span class="search__health-count md-numeric">{status.resultCount}</span>
            {/if}
          </li>
        {/each}
      </ul>

      {#if torrentsCsvEnabled}
        <p class="search__notice md-typescale-body-small" data-testid="search-torrents-csv-notice">
          <Icon name="info" size="sm" />
          <span>{t("search.torrentsCsvNotice")}</span>
        </p>
      {/if}

      {#if store.deduped.length > 0}
        <div class="search__filters">
          <div class="search__filter-group" role="group" aria-label={t("search.filter.providers")}>
            <Chip
              variant="filter"
              label={t("search.filter.providerAll")}
              selected={store.selectedProvider === null}
              onclick={() => {
                store.setProviderFilter(null);
              }}
            />
            {#each store.providerOptions as provider (provider)}
              <Chip
                variant="filter"
                label={providerLabel(provider)}
                selected={store.selectedProvider === provider}
                onclick={() => {
                  store.setProviderFilter(provider);
                }}
              />
            {/each}
          </div>
          <div class="search__filter-group" role="group" aria-label={t("search.filter.categories")}>
            <Chip
              variant="filter"
              label={t("search.filter.categoryAll")}
              selected={store.selectedCategory === "all"}
              onclick={() => {
                setCategoryValue("all");
              }}
            />
            {#each store.categoryOptions as bucket (bucket)}
              <Chip
                variant="filter"
                label={categoryLabel(bucket)}
                selected={store.selectedCategory === bucket}
                onclick={() => {
                  setCategoryValue(bucket);
                }}
              />
            {/each}
          </div>
          <RadioGroup
            name="search-sort"
            label={t("search.filter.sort")}
            options={sortOptions}
            value={store.sort}
            direction="horizontal"
            onchange={setSortValue}
          />
        </div>

        {#if store.visibleResults.length > 0}
          <p class="search__summary md-typescale-body-medium" data-testid="search-summary">
            {#if hiddenResultCount > 0}
              {t("search.resultsSummaryFiltered", {
                count: store.visibleResults.length,
                query: store.response.query,
                shown: store.visibleResults.length,
                total: store.deduped.length,
              })}
            {:else}
              {t("search.resultsSummary", {
                count: store.visibleResults.length,
                query: store.response.query,
              })}
            {/if}
          </p>
          <ol
            class="search__results"
            aria-label={t("search.resultsLabel")}
            data-testid="search-results"
          >
            {#each store.visibleResults as result (`${result.provider}:${result.resultId}`)}
              <li
                class="search__result"
                data-testid="search-result"
                data-provider={result.provider}
                data-infohash={result.infoHash ?? undefined}
              >
                <Card variant="outlined">
                  <div class="search__result-content">
                    <div class="search__result-head">
                      <h2 class="search__result-title md-typescale-title-medium">{result.title}</h2>
                      <Button
                        size="sm"
                        icon={store.downloadState(result) === "done" ? "check" : "download"}
                        variant={store.downloadState(result) === "done" ? "tonal" : "filled"}
                        disabled={store.downloadState(result) === "pending" ||
                          store.downloadState(result) === "done"}
                        ariaLabel={t("search.downloadResult", { title: result.title })}
                        onclick={() => {
                          void store.download(result);
                        }}
                      >
                        {store.downloadState(result) === "pending"
                          ? t("search.downloading")
                          : store.downloadState(result) === "done"
                            ? t("search.downloaded")
                            : t("search.download")}
                      </Button>
                    </div>
                    <p class="search__meta md-typescale-body-small">
                      <span data-testid="search-result-providers">
                        {result.providers.map((provider) => providerLabel(provider)).join(" / ")}
                      </span>
                      <span>
                        {result.isMagnet
                          ? t("search.result.downloadKindMagnet")
                          : t("search.result.downloadKindTorrent")}
                      </span>
                      <span>
                        {result.sizeBytes === null
                          ? t("search.result.sizeUnknown")
                          : formatBytes(result.sizeBytes)}
                      </span>
                      <span>
                        {result.seeders === null
                          ? t("search.result.seedersUnknown")
                          : t("search.result.seeders", { count: result.seeders })}
                      </span>
                      {#if result.leechers !== null}
                        <span>{t("search.result.leechers", { count: result.leechers })}</span>
                      {/if}
                      <span>
                        {ageText(
                          publishedAge(result.publishedUnixSecs, store.responseReceivedAtMs),
                        )}
                      </span>
                      {#if result.sourceLabels.length > 0}
                        <span>
                          {t("search.result.sources", { sources: result.sourceLabels.join(", ") })}
                        </span>
                      {/if}
                    </p>
                  </div>
                </Card>
              </li>
            {/each}
          </ol>
        {:else if store.deduped.length === 0}
          <Card variant="outlined">
            <div class="search__state" data-testid="search-empty">
              <h2 class="search__state-title md-typescale-title-medium">
                {t("search.emptyTitle")}
              </h2>
              <p class="search__state-text md-typescale-body-medium">
                {store.hasFailure
                  ? t("search.emptyDegraded")
                  : t("search.emptyBody", { query: store.response.query })}
              </p>
            </div>
          </Card>
        {:else}
          <Card variant="outlined">
            <div class="search__state" data-testid="search-empty-filtered">
              <p class="search__state-text md-typescale-body-medium">
                {t("search.emptyFiltered")}
              </p>
              <div class="search__state-actions">
                <Button variant="tonal" icon="close" onclick={resetFilters}>
                  {t("search.clearFilters")}
                </Button>
              </div>
            </div>
          </Card>
        {/if}
      {:else}
        <Card variant="outlined">
          <div class="search__state" data-testid="search-empty">
            <h2 class="search__state-title md-typescale-title-medium">{t("search.emptyTitle")}</h2>
            <p class="search__state-text md-typescale-body-medium">
              {store.hasFailure
                ? t("search.emptyDegraded")
                : t("search.emptyBody", { query: store.response.query })}
            </p>
          </div>
        </Card>
      {/if}

      <div
        class="search__download-status"
        role="status"
        aria-live="polite"
        data-testid="search-download-status"
      >
        {#if store.downloadedTitle !== null}
          <p class="search__download-ok md-typescale-body-medium">
            {t("search.downloadedStatus", { title: store.downloadedTitle })}
          </p>
        {/if}
      </div>
      {#if store.downloadError !== null}
        <p
          class="search__download-error md-typescale-body-medium"
          role="alert"
          data-testid="search-download-error"
        >
          {t("search.downloadFailedStatus", { title: store.downloadError.title })}
          {downloadErrorText(store.downloadError.error)}
        </p>
      {/if}
    {/if}
  {:else if store.needsSetup}
    <Card variant="outlined">
      <div class="search__state" data-testid="search-needs-setup">
        <h2 class="search__state-title md-typescale-title-medium">
          {t("search.needsSetupTitle")}
        </h2>
        <p class="search__state-text md-typescale-body-medium">{t("search.needsSetupBody")}</p>
        <div class="search__state-actions">
          <Button icon="settings" onclick={openSettings}>{t("search.openSettings")}</Button>
        </div>
      </div>
    </Card>
  {:else}
    <Card variant="outlined">
      <div class="search__state" data-testid="search-idle">
        <h2 class="search__state-title md-typescale-title-medium">{t("search.idleTitle")}</h2>
        <p class="search__state-text md-typescale-body-medium">{t("search.idleBody")}</p>
      </div>
    </Card>
  {/if}
</div>

<style>
  .search {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-4);
    max-width: 72rem;
    min-width: 0;
  }

  .search__lede,
  .search__cancelled,
  .search__summary,
  .search__notice,
  .search__state-title,
  .search__state-text,
  .search__download-ok,
  .search__download-error {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .search__lede,
  .search__cancelled,
  .search__state-text {
    color: var(--md-sys-color-on-surface-variant);
  }

  .search__controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  .search__controls > :global(.search-bar) {
    flex: 1;
    min-width: min(100%, 18rem);
  }

  .search__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-2);
  }

  .search__state,
  .search__loading {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-3);
    justify-items: start;
    min-width: 0;
  }

  .search__loading {
    justify-items: center;
    padding-block: var(--md-sys-space-3);
    text-align: center;
  }

  .search__error {
    display: flex;
    gap: var(--md-sys-space-3);
    align-items: flex-start;
  }

  .search__error-icon {
    color: var(--md-sys-color-error);
    flex: none;
  }

  .search__state-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-2);
  }

  .search__banner {
    display: flex;
    gap: var(--md-sys-space-3);
    padding: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-error-container);
    color: var(--md-sys-color-on-error-container);
    overflow-wrap: anywhere;
  }

  .search__banner-body {
    min-width: 0;
  }

  .search__banner-icon {
    flex: none;
    color: var(--md-sys-color-on-error-container);
  }

  .search__banner-title {
    margin: 0;
  }

  .search__banner-list {
    margin: var(--md-sys-space-1) 0 0;
    padding-inline-start: var(--md-sys-space-5);
  }

  .search__banner-degraded {
    opacity: 0.9;
  }

  .search__health {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .search__health-item {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-2);
    max-width: 100%;
    padding: var(--md-sys-space-1) var(--md-sys-space-3);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    border-radius: var(--md-sys-shape-corner-full);
    background: var(--md-sys-color-surface-container-low);
    font-size: var(--md-sys-typescale-label-medium-size);
    overflow-wrap: anywhere;
  }

  .search__health-item[data-state="ok"] {
    border-color: var(--md-sys-color-primary);
    color: var(--md-sys-color-primary);
  }

  .search__health-item[data-state="partial"],
  .search__health-item[data-state="failed"] {
    border-color: var(--md-sys-color-error);
    color: var(--md-sys-color-error);
  }

  .search__health-item[data-state="disabled"],
  .search__health-item[data-state="not_configured"] {
    color: var(--md-sys-color-on-surface-variant);
  }

  .search__health-provider {
    font-weight: var(--md-sys-typescale-label-medium-weight);
  }

  .search__health-reason {
    color: var(--md-sys-color-on-surface-variant);
  }

  .search__notice {
    display: flex;
    align-items: flex-start;
    gap: var(--md-sys-space-2);
    padding: var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container-high);
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .search__filters {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  .search__filter-group {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-2);
  }

  .search__summary {
    color: var(--md-sys-color-on-surface-variant);
  }

  .search__results {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-3);
    margin: 0;
    padding: 0;
    list-style: none;
    min-width: 0;
  }

  .search__result {
    min-width: 0;
  }

  .search__result-content {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-2);
    min-width: 0;
  }

  .search__result-head {
    display: flex;
    align-items: flex-start;
    gap: var(--md-sys-space-3);
  }

  .search__result-title {
    flex: 1;
    min-width: 0;
    margin: 0;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    overflow: hidden;
  }

  .search__meta {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-1) var(--md-sys-space-3);
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .search__download-status {
    min-height: var(--md-sys-space-5);
  }

  .search__download-ok {
    color: var(--md-sys-color-primary);
    overflow-wrap: anywhere;
  }

  .search__download-error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }
</style>
