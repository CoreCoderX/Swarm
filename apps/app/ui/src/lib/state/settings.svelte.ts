// Settings screen store: loads persisted settings and labels, commits each
// section through the typed settings commands, and reports failures as typed
// error state plus the shared error toast.

import {
  clearProwlarrKey as clearProwlarrKeyCommand,
  clearTorznabKey as clearTorznabKeyCommand,
  deleteLabel as deleteLabelCommand,
  getMobileStatus as getMobileStatusCommand,
  getSearchProviders as getSearchProvidersCommand,
  getSettings as getSettingsCommand,
  listLabels as listLabelsCommand,
  requestMobilePermission as requestMobilePermissionCommand,
  setAdvancedSettings as setAdvancedCommand,
  setCompletionSettings as setCompletionCommand,
  setDesktopSettings as setDesktopCommand,
  setMobileSettings as setMobileCommand,
  setNetworkSettings as setNetworkCommand,
  setPathsSettings as setPathsCommand,
  setProwlarrKey as setProwlarrKeyCommand,
  setQueueSettings as setQueueCommand,
  setSearchSettings as setSearchCommand,
  setSeedingSettings as setSeedingCommand,
  setSpeedSettings as setSpeedCommand,
  setTorznabKey as setTorznabKeyCommand,
  setUiSettings as setUiCommand,
  setUpdateSettings as setUpdateCommand,
  setWatchSettings as setWatchCommand,
  testProwlarrConnection as testProwlarrCommand,
  testTorznabConnection as testTorznabCommand,
  toAppError,
  type AdvancedSettingsDto,
  type AppError,
  type CompletionActionsDto_Deserialize,
  type ConnectionInfoDto_Serialize,
  type DesktopSettingsDto,
  type LabelDto,
  type MobilePermissionDto,
  type MobileSettingsDto_Deserialize,
  type MobileStatusDto_Serialize,
  type NetworkSettingsDto_Deserialize,
  type PathsSettingsDto_Deserialize,
  type QueueLimitsDto,
  type SearchProviderInfoDto_Serialize,
  type SearchSettingsDto_Deserialize,
  type SeedGoalDto_Deserialize,
  type SettingsDto,
  type SpeedSettingsDto,
  type UiSettingsDto,
  type UpdateSettingsDto,
  type WatchSettingsDto_Deserialize,
} from "#lib/ipc/index.ts";
import { errorToasts } from "./errors.svelte.ts";
import { applyPersistedAppearance } from "./uiAppearance.ts";

/** Typed commands the settings screen depends on. */
export interface SettingsApi {
  getSettings: () => Promise<SettingsDto>;
  listLabels: () => Promise<LabelDto[]>;
  deleteLabel: (name: string) => Promise<boolean>;
  setQueueSettings: (limits: QueueLimitsDto) => Promise<SettingsDto>;
  setSpeedSettings: (speed: SpeedSettingsDto) => Promise<SettingsDto>;
  setSeedingSettings: (goal: SeedGoalDto_Deserialize) => Promise<SettingsDto>;
  setCompletionSettings: (actions: CompletionActionsDto_Deserialize) => Promise<SettingsDto>;
  setNetworkSettings: (network: NetworkSettingsDto_Deserialize) => Promise<SettingsDto>;
  setPathsSettings: (paths: PathsSettingsDto_Deserialize) => Promise<SettingsDto>;
  setUiSettings: (ui: UiSettingsDto) => Promise<SettingsDto>;
  setAdvancedSettings: (advanced: AdvancedSettingsDto) => Promise<SettingsDto>;
  setWatchSettings: (watch: WatchSettingsDto_Deserialize) => Promise<SettingsDto>;
  setDesktopSettings: (desktop: DesktopSettingsDto) => Promise<SettingsDto>;
  setMobileSettings: (mobile: MobileSettingsDto_Deserialize) => Promise<SettingsDto>;
  getMobileStatus: () => Promise<MobileStatusDto_Serialize>;
  requestMobilePermission: (permission: MobilePermissionDto) => Promise<MobileStatusDto_Serialize>;
  setUpdateSettings: (update: UpdateSettingsDto) => Promise<SettingsDto>;
  setSearchSettings: (search: SearchSettingsDto_Deserialize) => Promise<SettingsDto>;
  getSearchProviders: () => Promise<SearchProviderInfoDto_Serialize[]>;
  setProwlarrKey: (apiKey: string) => Promise<void>;
  clearProwlarrKey: () => Promise<void>;
  setTorznabKey: (apiKey: string) => Promise<void>;
  clearTorznabKey: () => Promise<void>;
  testProwlarrConnection: () => Promise<ConnectionInfoDto_Serialize>;
  testTorznabConnection: () => Promise<ConnectionInfoDto_Serialize>;
}

export type SaveOutcome =
  | { readonly ok: true; readonly settings: SettingsDto }
  | { readonly ok: false; readonly error: AppError };

export type ActionResult = { readonly ok: true } | { readonly ok: false; readonly error: AppError };

export type ProvidersOutcome =
  | { readonly ok: true; readonly providers: SearchProviderInfoDto_Serialize[] }
  | { readonly ok: false; readonly error: AppError };

export type ConnectionOutcome =
  | { readonly ok: true; readonly info: ConnectionInfoDto_Serialize }
  | { readonly ok: false; readonly error: AppError };

export type MobileStatusOutcome =
  | { readonly ok: true; readonly status: MobileStatusDto_Serialize }
  | { readonly ok: false; readonly error: AppError };

export interface SettingsStoreOptions {
  api?: Partial<SettingsApi>;
  reportError?: (error: AppError) => void;
  applyAppearance?: (ui: UiSettingsDto) => void;
}

function resolveApi(overrides: Partial<SettingsApi> | undefined): SettingsApi {
  return {
    getSettings: overrides?.getSettings ?? getSettingsCommand,
    listLabels: overrides?.listLabels ?? listLabelsCommand,
    deleteLabel: overrides?.deleteLabel ?? deleteLabelCommand,
    setQueueSettings: overrides?.setQueueSettings ?? setQueueCommand,
    setSpeedSettings: overrides?.setSpeedSettings ?? setSpeedCommand,
    setSeedingSettings: overrides?.setSeedingSettings ?? setSeedingCommand,
    setCompletionSettings: overrides?.setCompletionSettings ?? setCompletionCommand,
    setNetworkSettings: overrides?.setNetworkSettings ?? setNetworkCommand,
    setPathsSettings: overrides?.setPathsSettings ?? setPathsCommand,
    setUiSettings: overrides?.setUiSettings ?? setUiCommand,
    setAdvancedSettings: overrides?.setAdvancedSettings ?? setAdvancedCommand,
    setWatchSettings: overrides?.setWatchSettings ?? setWatchCommand,
    setDesktopSettings: overrides?.setDesktopSettings ?? setDesktopCommand,
    setMobileSettings: overrides?.setMobileSettings ?? setMobileCommand,
    getMobileStatus: overrides?.getMobileStatus ?? getMobileStatusCommand,
    requestMobilePermission: overrides?.requestMobilePermission ?? requestMobilePermissionCommand,
    setUpdateSettings: overrides?.setUpdateSettings ?? setUpdateCommand,
    setSearchSettings: overrides?.setSearchSettings ?? setSearchCommand,
    getSearchProviders: overrides?.getSearchProviders ?? getSearchProvidersCommand,
    setProwlarrKey: overrides?.setProwlarrKey ?? setProwlarrKeyCommand,
    clearProwlarrKey: overrides?.clearProwlarrKey ?? clearProwlarrKeyCommand,
    setTorznabKey: overrides?.setTorznabKey ?? setTorznabKeyCommand,
    clearTorznabKey: overrides?.clearTorznabKey ?? clearTorznabKeyCommand,
    testProwlarrConnection: overrides?.testProwlarrConnection ?? testProwlarrCommand,
    testTorznabConnection: overrides?.testTorznabConnection ?? testTorznabCommand,
  };
}

export class SettingsStore {
  settings = $state<SettingsDto | null>(null);
  labels = $state<LabelDto[]>([]);
  loading = $state(false);
  loadError = $state<AppError | null>(null);

  private readonly api: SettingsApi;
  private readonly report: (error: AppError) => void;
  private readonly applyAppearance: (ui: UiSettingsDto) => void;
  private uiRequest = 0;

  constructor(options: SettingsStoreOptions = {}) {
    this.api = resolveApi(options.api);
    this.report =
      options.reportError ??
      ((error) => {
        errorToasts.pushAppError(error);
      });
    this.applyAppearance = options.applyAppearance ?? applyPersistedAppearance;
  }

  /** Loads settings and labels; applies the persisted appearance on success. */
  async load(): Promise<void> {
    if (this.loading) {
      return;
    }
    this.loading = true;
    this.loadError = null;
    try {
      const [settings, labels] = await Promise.all([this.api.getSettings(), this.api.listLabels()]);
      this.settings = settings;
      this.labels = labels;
      this.applyAppearance(settings.ui);
    } catch (caught) {
      const error = toAppError(caught);
      this.settings = null;
      this.labels = [];
      this.loadError = error;
      this.report(error);
    } finally {
      this.loading = false;
    }
  }

  saveQueue(limits: QueueLimitsDto): Promise<SaveOutcome> {
    return this.save(() => this.api.setQueueSettings(limits));
  }

  saveSpeed(speed: SpeedSettingsDto): Promise<SaveOutcome> {
    return this.save(() => this.api.setSpeedSettings(speed));
  }

  saveSeeding(goal: SeedGoalDto_Deserialize): Promise<SaveOutcome> {
    return this.save(() => this.api.setSeedingSettings(goal));
  }

  saveCompletion(actions: CompletionActionsDto_Deserialize): Promise<SaveOutcome> {
    return this.save(() => this.api.setCompletionSettings(actions));
  }

  saveNetwork(network: NetworkSettingsDto_Deserialize): Promise<SaveOutcome> {
    return this.save(() => this.api.setNetworkSettings(network));
  }

  savePaths(paths: PathsSettingsDto_Deserialize): Promise<SaveOutcome> {
    return this.save(() => this.api.setPathsSettings(paths));
  }

  saveAdvanced(advanced: AdvancedSettingsDto): Promise<SaveOutcome> {
    return this.save(() => this.api.setAdvancedSettings(advanced));
  }

  saveWatch(watch: WatchSettingsDto_Deserialize): Promise<SaveOutcome> {
    return this.save(() => this.api.setWatchSettings(watch));
  }

  /** Persists desktop shell preferences and reconciles the OS login item. */
  saveDesktop(desktop: DesktopSettingsDto): Promise<SaveOutcome> {
    return this.save(() => this.api.setDesktopSettings(desktop));
  }

  /** Persists mobile transfer restriction preferences. */
  saveMobile(mobile: MobileSettingsDto_Deserialize): Promise<SaveOutcome> {
    return this.save(() => this.api.setMobileSettings(mobile));
  }

  /** Loads live Android platform status; failures stay inline. */
  async loadMobileStatus(): Promise<MobileStatusOutcome> {
    try {
      const status = await this.api.getMobileStatus();
      return { ok: true, status };
    } catch (caught) {
      return { ok: false, error: toAppError(caught) };
    }
  }

  /** Requests an Android runtime permission and returns the updated status. */
  async requestMobilePermission(permission: MobilePermissionDto): Promise<MobileStatusOutcome> {
    try {
      const status = await this.api.requestMobilePermission(permission);
      return { ok: true, status };
    } catch (caught) {
      return { ok: false, error: toAppError(caught) };
    }
  }

  /** Persists update preferences and applies them to the update controller. */
  saveUpdate(update: UpdateSettingsDto): Promise<SaveOutcome> {
    return this.save(() => this.api.setUpdateSettings(update));
  }

  /** Persists search provider toggles and optional URLs (never API keys). */
  saveSearch(search: SearchSettingsDto_Deserialize): Promise<SaveOutcome> {
    return this.save(() => this.api.setSearchSettings(search));
  }

  /** Loads provider readiness and key-configured flags; never returns keys. */
  async loadSearchProviders(): Promise<ProvidersOutcome> {
    try {
      const providers = await this.api.getSearchProviders();
      return { ok: true, providers };
    } catch (caught) {
      return { ok: false, error: toAppError(caught) };
    }
  }

  /** Stores a write-only API key for Prowlarr or Torznab. */
  async setSearchKey(provider: "prowlarr" | "torznab", apiKey: string): Promise<ActionResult> {
    try {
      if (provider === "prowlarr") {
        await this.api.setProwlarrKey(apiKey);
      } else {
        await this.api.setTorznabKey(apiKey);
      }
      return { ok: true };
    } catch (caught) {
      const error = toAppError(caught);
      this.report(error);
      return { ok: false, error };
    }
  }

  /** Deletes the stored API key for Prowlarr or Torznab. */
  async clearSearchKey(provider: "prowlarr" | "torznab"): Promise<ActionResult> {
    try {
      if (provider === "prowlarr") {
        await this.api.clearProwlarrKey();
      } else {
        await this.api.clearTorznabKey();
      }
      return { ok: true };
    } catch (caught) {
      const error = toAppError(caught);
      this.report(error);
      return { ok: false, error };
    }
  }

  /** Tests a configured indexer connection; failures stay inline. */
  async testSearchConnection(provider: "prowlarr" | "torznab"): Promise<ConnectionOutcome> {
    try {
      const info =
        provider === "prowlarr"
          ? await this.api.testProwlarrConnection()
          : await this.api.testTorznabConnection();
      return { ok: true, info };
    } catch (caught) {
      return { ok: false, error: toAppError(caught) };
    }
  }

  /**
   * Saves appearance preferences. A newer appearance request supersedes an
   * older one that resolves late, so the stored settings never move backward.
   */
  saveUi(ui: UiSettingsDto): Promise<SaveOutcome> {
    this.uiRequest += 1;
    const request = this.uiRequest;
    return this.save(
      () => this.api.setUiSettings(ui),
      (settings) => {
        if (request === this.uiRequest) {
          this.settings = settings;
        }
      },
    );
  }

  /** Deletes a label from every torrent and refreshes the label list. */
  async removeLabel(name: string): Promise<ActionResult> {
    try {
      await this.api.deleteLabel(name);
      this.labels = await this.api.listLabels();
      return { ok: true };
    } catch (caught) {
      const error = toAppError(caught);
      this.report(error);
      return { ok: false, error };
    }
  }

  private async save(
    request: () => Promise<SettingsDto>,
    commit?: (settings: SettingsDto) => void,
  ): Promise<SaveOutcome> {
    try {
      const settings = await request();
      if (commit === undefined) {
        this.settings = settings;
      } else {
        commit(settings);
      }
      return { ok: true, settings };
    } catch (caught) {
      const error = toAppError(caught);
      this.report(error);
      return { ok: false, error };
    }
  }
}

export const settingsStore = new SettingsStore();
