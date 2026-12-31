<script lang="ts">
  import { onMount } from "svelte";

  import { Button, Card, LinearProgress } from "@swarm/ui";

  import AboutSection from "#lib/features/settings/AboutSection.svelte";
  import AdvancedSection from "#lib/features/settings/AdvancedSection.svelte";
  import AppearanceSection from "#lib/features/settings/AppearanceSection.svelte";
  import BitTorrentSection from "#lib/features/settings/BitTorrentSection.svelte";
  import CompletionSection from "#lib/features/settings/CompletionSection.svelte";
  import ConnectionSection from "#lib/features/settings/ConnectionSection.svelte";
  import DesktopSection from "#lib/features/settings/DesktopSection.svelte";
  import LabelsSection from "#lib/features/settings/LabelsSection.svelte";
  import MobileSection from "#lib/features/settings/MobileSection.svelte";
  import PathsSection from "#lib/features/settings/PathsSection.svelte";
  import QueueSection from "#lib/features/settings/QueueSection.svelte";
  import SearchSection from "#lib/features/settings/SearchSection.svelte";
  import SeedingSection from "#lib/features/settings/SeedingSection.svelte";
  import SpeedSection from "#lib/features/settings/SpeedSection.svelte";
  import UpdateSection from "#lib/features/settings/UpdateSection.svelte";
  import { t } from "#lib/i18n/index.svelte.ts";
  import {
    describeError,
    getAppPlatform,
    toAppError,
    type AppError,
    type AppPlatformDto,
  } from "#lib/ipc/index.ts";
  import { settingsStore } from "#lib/state/settings.svelte.ts";

  const store = settingsStore;
  let started = $state(false);
  let platform = $state<AppPlatformDto | null>(null);
  let platformLoading = $state(false);
  let platformError = $state<AppError | null>(null);

  const showLoading = $derived(!started || store.loading || platformLoading);
  const loadError = $derived(store.loadError ?? platformError);

  async function loadPlatform(): Promise<void> {
    platformLoading = true;
    platformError = null;
    try {
      platform = await getAppPlatform();
    } catch (caught) {
      platform = null;
      platformError = toAppError(caught);
    } finally {
      platformLoading = false;
    }
  }

  function loadScreen(): void {
    started = true;
    void store.load();
    void loadPlatform();
  }

  onMount(loadScreen);
</script>

<div class="settings" data-settings data-testid="settings-screen">
  <p class="settings__lede md-typescale-body-medium">{t("settings.lede")}</p>

  {#if showLoading}
    <Card variant="outlined">
      <div
        class="settings__loading"
        role="status"
        aria-live="polite"
        data-testid="settings-loading"
      >
        <LinearProgress label={t("settings.loading")} />
        <p class="settings__loading-text md-typescale-body-medium">{t("settings.loading")}</p>
      </div>
    </Card>
  {:else if loadError !== null || store.settings === null || platform === null}
    <Card variant="outlined">
      <div class="settings__load-error" data-testid="settings-load-error">
        <h2 class="settings__load-title md-typescale-title-large">{t("settings.loadError")}</h2>
        {#if loadError !== null}
          <p class="settings__load-detail md-typescale-body-medium" role="alert">
            {describeError(loadError)}
          </p>
        {/if}
        <div class="settings__load-actions">
          <Button icon="refresh" disabled={store.loading || platformLoading} onclick={loadScreen}>
            {t("settings.retry")}
          </Button>
        </div>
      </div>
    </Card>
  {:else}
    <div class="settings__grid">
      <ConnectionSection {store} network={store.settings.network} />
      <BitTorrentSection {store} network={store.settings.network} />
      <SpeedSection {store} speed={store.settings.speed} />
      <QueueSection {store} queue={store.settings.queue} />
      <SeedingSection {store} seeding={store.settings.seeding} />
      <CompletionSection {store} completion={store.settings.completion} />
      <PathsSection {store} paths={store.settings.paths} watch={store.settings.watch} />
      <AppearanceSection {store} />
      <DesktopSection {store} {platform} />
      <MobileSection {store} {platform} />
      <UpdateSection {store} />
      <SearchSection {store} search={store.settings.search} />
      <AdvancedSection {store} advanced={store.settings.advanced} />
      <LabelsSection {store} />
      <AboutSection />
    </div>
  {/if}
</div>

<style>
  .settings {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-4);
    max-width: 72rem;
    min-width: 0;
  }

  .settings__lede,
  .settings__loading-text,
  .settings__load-title,
  .settings__load-detail {
    margin: 0;
  }

  .settings__lede {
    color: var(--md-sys-color-on-surface-variant);
  }

  .settings__grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 22rem), 1fr));
    gap: var(--md-sys-space-4);
    align-items: start;
    min-width: 0;
  }

  .settings__loading {
    display: grid;
    gap: var(--md-sys-space-3);
  }

  .settings__load-error {
    display: grid;
    gap: var(--md-sys-space-3);
  }

  .settings__load-detail {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }

  .settings__load-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-3);
  }
</style>
