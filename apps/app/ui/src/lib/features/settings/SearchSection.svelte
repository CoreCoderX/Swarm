<script lang="ts">
  import { onMount, untrack } from "svelte";

  import { Button, Switch, TextField } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import {
    describeError,
    type ConnectionInfoDto_Serialize,
    type SearchProviderInfoDto_Serialize,
    type SearchSettingsDto,
  } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    SEARCH_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    optionalText,
    unmappedError,
  } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface Props {
    store: SettingsStore;
    search: SearchSettingsDto;
  }

  interface ProviderUiState {
    key: string;
    keyBusy: boolean;
    keyStatus: string;
    keyError: string;
    testBusy: boolean;
    testStatus: string;
    testError: string;
  }

  const { store, search }: Props = $props();

  const initial = untrack(() => ({
    torrentsCsvEnabled: search.torrentsCsvEnabled,
    internetArchiveEnabled: search.internetArchiveEnabled,
    prowlarrEnabled: search.prowlarrEnabled,
    prowlarrUrl: search.prowlarrUrl ?? "",
    torznabEnabled: search.torznabEnabled,
    torznabUrl: search.torznabUrl ?? "",
  }));

  let torrentsCsvEnabled = $state(initial.torrentsCsvEnabled);
  let internetArchiveEnabled = $state(initial.internetArchiveEnabled);
  let prowlarrEnabled = $state(initial.prowlarrEnabled);
  let prowlarrUrl = $state(initial.prowlarrUrl);
  let torznabEnabled = $state(initial.torznabEnabled);
  let torznabUrl = $state(initial.torznabUrl);
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  let providers = $state<SearchProviderInfoDto_Serialize[]>([]);
  let providersError = $state("");

  const prowlarrUi = $state<ProviderUiState>({
    key: "",
    keyBusy: false,
    keyStatus: "",
    keyError: "",
    testBusy: false,
    testStatus: "",
    testError: "",
  });
  const torznabUi = $state<ProviderUiState>({
    key: "",
    keyBusy: false,
    keyStatus: "",
    keyError: "",
    testBusy: false,
    testStatus: "",
    testError: "",
  });

  const prowlarrKeyConfigured = $derived(
    providers.find((info) => info.provider === "prowlarr")?.keyConfigured ?? false,
  );
  const torznabKeyConfigured = $derived(
    providers.find((info) => info.provider === "torznab")?.keyConfigured ?? false,
  );

  function syncFrom(next: SearchSettingsDto): void {
    torrentsCsvEnabled = next.torrentsCsvEnabled;
    internetArchiveEnabled = next.internetArchiveEnabled;
    prowlarrEnabled = next.prowlarrEnabled;
    prowlarrUrl = next.prowlarrUrl ?? "";
    torznabEnabled = next.torznabEnabled;
    torznabUrl = next.torznabUrl ?? "";
  }

  async function refreshProviders(): Promise<void> {
    const outcome = await store.loadSearchProviders();
    if (outcome.ok) {
      providers = outcome.providers;
      providersError = "";
    } else {
      providersError = describeError(outcome.error);
    }
  }

  function uiFor(provider: "prowlarr" | "torznab"): ProviderUiState {
    return provider === "prowlarr" ? prowlarrUi : torznabUi;
  }

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    saving = true;
    status = "";
    error = "";
    fieldErrors = {};
    const outcome = await store.saveSearch({
      torrentsCsvEnabled,
      internetArchiveEnabled,
      prowlarrEnabled,
      prowlarrUrl: optionalText(prowlarrUrl),
      torznabEnabled,
      torznabUrl: optionalText(torznabUrl),
    });
    saving = false;
    if (outcome.ok) {
      syncFrom(outcome.settings.search);
      status = t("settings.saved");
      await refreshProviders();
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, SEARCH_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }

  async function saveKey(provider: "prowlarr" | "torznab"): Promise<void> {
    const ui = uiFor(provider);
    if (ui.keyBusy) {
      return;
    }
    ui.keyBusy = true;
    ui.keyStatus = "";
    ui.keyError = "";
    const outcome = await store.setSearchKey(provider, ui.key);
    ui.keyBusy = false;
    if (outcome.ok) {
      // Never keep a stored secret in the form after it is written.
      ui.key = "";
      ui.keyStatus = t("settings.search.keySaved");
      await refreshProviders();
    } else {
      ui.keyError = describeError(outcome.error);
    }
  }

  async function clearKey(provider: "prowlarr" | "torznab"): Promise<void> {
    const ui = uiFor(provider);
    if (ui.keyBusy) {
      return;
    }
    ui.keyBusy = true;
    ui.keyStatus = "";
    ui.keyError = "";
    const outcome = await store.clearSearchKey(provider);
    ui.keyBusy = false;
    if (outcome.ok) {
      ui.keyStatus = t("settings.search.keyCleared");
      await refreshProviders();
    } else {
      ui.keyError = describeError(outcome.error);
    }
  }

  function connectionSummary(info: ConnectionInfoDto_Serialize): string {
    const name = info.appName ?? info.instanceName ?? info.version;
    if (name === null) {
      return t("settings.search.testOkGeneric");
    }
    const version = info.version;
    return t("settings.search.testOk", {
      server: version !== null && version !== name ? `${name} ${version}` : name,
    });
  }

  async function testConnection(provider: "prowlarr" | "torznab"): Promise<void> {
    const ui = uiFor(provider);
    if (ui.testBusy) {
      return;
    }
    ui.testBusy = true;
    ui.testStatus = "";
    ui.testError = "";
    const outcome = await store.testSearchConnection(provider);
    ui.testBusy = false;
    if (outcome.ok) {
      ui.testStatus = connectionSummary(outcome.info);
    } else {
      ui.testError = describeError(outcome.error);
    }
  }

  onMount(() => {
    void refreshProviders();
  });
</script>

<SettingsSection
  id="search"
  title={t("settings.section.search")}
  hint={t("settings.section.searchHint")}
  {saving}
  {status}
  {error}
  restartRequired={false}
  onsubmit={() => {
    void save();
  }}
>
  <div class="search-settings__fields">
    <div class="search-settings__group">
      <Switch
        checked={torrentsCsvEnabled}
        label={t("settings.search.torrentsCsv")}
        onchange={(checked) => {
          torrentsCsvEnabled = checked;
        }}
      />
      <p class="search-settings__hint md-typescale-body-small">
        {t("settings.search.torrentsCsvSupporting")}
      </p>
      {#if torrentsCsvEnabled}
        <p
          class="search-settings__notice md-typescale-body-small"
          data-testid="settings-search-torrents-csv-notice"
        >
          {t("settings.search.torrentsCsvNotice")}
        </p>
      {/if}
    </div>

    <div class="search-settings__group">
      <Switch
        checked={internetArchiveEnabled}
        label={t("settings.search.internetArchive")}
        onchange={(checked) => {
          internetArchiveEnabled = checked;
        }}
      />
      <p class="search-settings__hint md-typescale-body-small">
        {t("settings.search.internetArchiveSupporting")}
      </p>
    </div>

    <div class="search-settings__group" data-testid="settings-search-prowlarr">
      <Switch
        checked={prowlarrEnabled}
        label={t("settings.search.prowlarr")}
        onchange={(checked) => {
          prowlarrEnabled = checked;
        }}
      />
      <p class="search-settings__hint md-typescale-body-small">
        {t("settings.search.prowlarrSupporting")}
      </p>
      <TextField
        label={t("settings.search.prowlarrUrl")}
        supportingText={t("settings.search.prowlarrUrlSupporting")}
        type="url"
        value={prowlarrUrl}
        {...errorTextProps(fieldErrors.prowlarrUrl)}
        oninput={(value) => {
          prowlarrUrl = value;
        }}
      />
      <p
        class="search-settings__key-state md-typescale-body-small"
        data-configured={prowlarrKeyConfigured ? "true" : "false"}
        data-testid="settings-search-prowlarr-key-indicator"
      >
        {prowlarrKeyConfigured
          ? t("settings.search.keyConfigured")
          : t("settings.search.keyNotConfigured")}
      </p>
      <div class="search-settings__key-row">
        <TextField
          label={t("settings.search.prowlarrKey")}
          supportingText={t("settings.search.prowlarrKeySupporting")}
          type="password"
          value={prowlarrUi.key}
          errorText={prowlarrUi.keyError === "" ? undefined : prowlarrUi.keyError}
          oninput={(value) => {
            prowlarrUi.key = value;
          }}
        />
        <div class="search-settings__key-actions">
          <Button
            variant="tonal"
            icon="check"
            disabled={prowlarrUi.keyBusy}
            onclick={() => {
              void saveKey("prowlarr");
            }}
          >
            {t("settings.search.saveKey")}
          </Button>
          <Button
            variant="text"
            icon="delete"
            disabled={prowlarrUi.keyBusy || !prowlarrKeyConfigured}
            onclick={() => {
              void clearKey("prowlarr");
            }}
          >
            {t("settings.search.clearKey")}
          </Button>
        </div>
      </div>
      <p
        class="search-settings__key-status md-typescale-body-small"
        role="status"
        aria-live="polite"
        data-testid="settings-search-prowlarr-key-status"
      >
        {prowlarrUi.keyStatus}
      </p>
      <p class="search-settings__hint md-typescale-body-small">
        {t("settings.search.saveBeforeTest")}
      </p>
      <div class="search-settings__test">
        <Button
          variant="tonal"
          icon="refresh"
          disabled={prowlarrUi.testBusy || saving}
          onclick={() => {
            void testConnection("prowlarr");
          }}
        >
          {t("settings.search.test")}
        </Button>
        {#if prowlarrUi.testStatus !== ""}
          <p
            class="search-settings__test-ok md-typescale-body-small"
            role="status"
            data-testid="settings-search-prowlarr-test"
          >
            {prowlarrUi.testStatus}
          </p>
        {/if}
        {#if prowlarrUi.testError !== ""}
          <p
            class="search-settings__test-error md-typescale-body-small"
            role="alert"
            data-testid="settings-search-prowlarr-test-error"
          >
            {prowlarrUi.testError}
          </p>
        {/if}
      </div>
    </div>

    <div class="search-settings__group" data-testid="settings-search-torznab">
      <Switch
        checked={torznabEnabled}
        label={t("settings.search.torznab")}
        onchange={(checked) => {
          torznabEnabled = checked;
        }}
      />
      <p class="search-settings__hint md-typescale-body-small">
        {t("settings.search.torznabSupporting")}
      </p>
      <TextField
        label={t("settings.search.torznabUrl")}
        supportingText={t("settings.search.torznabUrlSupporting")}
        type="url"
        value={torznabUrl}
        {...errorTextProps(fieldErrors.torznabUrl)}
        oninput={(value) => {
          torznabUrl = value;
        }}
      />
      <p
        class="search-settings__key-state md-typescale-body-small"
        data-configured={torznabKeyConfigured ? "true" : "false"}
        data-testid="settings-search-torznab-key-indicator"
      >
        {torznabKeyConfigured
          ? t("settings.search.keyConfigured")
          : t("settings.search.keyNotConfigured")}
      </p>
      <div class="search-settings__key-row">
        <TextField
          label={t("settings.search.torznabKey")}
          supportingText={t("settings.search.torznabKeySupporting")}
          type="password"
          value={torznabUi.key}
          errorText={torznabUi.keyError === "" ? undefined : torznabUi.keyError}
          oninput={(value) => {
            torznabUi.key = value;
          }}
        />
        <div class="search-settings__key-actions">
          <Button
            variant="tonal"
            icon="check"
            disabled={torznabUi.keyBusy}
            onclick={() => {
              void saveKey("torznab");
            }}
          >
            {t("settings.search.saveKey")}
          </Button>
          <Button
            variant="text"
            icon="delete"
            disabled={torznabUi.keyBusy || !torznabKeyConfigured}
            onclick={() => {
              void clearKey("torznab");
            }}
          >
            {t("settings.search.clearKey")}
          </Button>
        </div>
      </div>
      <p
        class="search-settings__key-status md-typescale-body-small"
        role="status"
        aria-live="polite"
        data-testid="settings-search-torznab-key-status"
      >
        {torznabUi.keyStatus}
      </p>
      <p class="search-settings__hint md-typescale-body-small">
        {t("settings.search.saveBeforeTest")}
      </p>
      <div class="search-settings__test">
        <Button
          variant="tonal"
          icon="refresh"
          disabled={torznabUi.testBusy || saving}
          onclick={() => {
            void testConnection("torznab");
          }}
        >
          {t("settings.search.test")}
        </Button>
        {#if torznabUi.testStatus !== ""}
          <p
            class="search-settings__test-ok md-typescale-body-small"
            role="status"
            data-testid="settings-search-torznab-test"
          >
            {torznabUi.testStatus}
          </p>
        {/if}
        {#if torznabUi.testError !== ""}
          <p
            class="search-settings__test-error md-typescale-body-small"
            role="alert"
            data-testid="settings-search-torznab-test-error"
          >
            {torznabUi.testError}
          </p>
        {/if}
      </div>
    </div>

    {#if providersError !== ""}
      <p
        class="search-settings__error md-typescale-body-small"
        role="alert"
        data-testid="settings-search-providers-error"
      >
        {providersError}
      </p>
    {/if}
  </div>
</SettingsSection>

<style>
  .search-settings__fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-5);
    min-width: 0;
  }

  .search-settings__group {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  .search-settings__hint,
  .search-settings__key-state,
  .search-settings__key-status,
  .search-settings__notice,
  .search-settings__test-ok,
  .search-settings__test-error,
  .search-settings__error {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .search-settings__hint {
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-settings__notice {
    padding: var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container-high);
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-settings__key-state {
    color: var(--md-sys-color-on-surface-variant);
  }

  .search-settings__key-state[data-configured="true"] {
    color: var(--md-sys-color-primary);
  }

  .search-settings__key-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--md-sys-space-2);
    min-width: 0;
  }

  .search-settings__key-actions,
  .search-settings__test {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-2);
  }

  .search-settings__key-status,
  .search-settings__test-ok {
    color: var(--md-sys-color-primary);
  }

  .search-settings__test-error,
  .search-settings__error {
    color: var(--md-sys-color-error);
  }
</style>
