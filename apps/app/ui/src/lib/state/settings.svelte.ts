// Settings screen store: loads persisted settings and labels, commits each
// section through the typed settings commands, and reports failures as typed
// error state plus the shared error toast.

import {
  deleteLabel as deleteLabelCommand,
  getSettings as getSettingsCommand,
  listLabels as listLabelsCommand,
  setAdvancedSettings as setAdvancedCommand,
  setCompletionSettings as setCompletionCommand,
  setNetworkSettings as setNetworkCommand,
  setPathsSettings as setPathsCommand,
  setQueueSettings as setQueueCommand,
  setSeedingSettings as setSeedingCommand,
  setSpeedSettings as setSpeedCommand,
  setUiSettings as setUiCommand,
  setWatchSettings as setWatchCommand,
  toAppError,
  type AdvancedSettingsDto,
  type AppError,
  type CompletionActionsDto_Deserialize,
  type LabelDto,
  type NetworkSettingsDto_Deserialize,
  type PathsSettingsDto_Deserialize,
  type QueueLimitsDto,
  type SeedGoalDto_Deserialize,
  type SettingsDto,
  type SpeedSettingsDto,
  type UiSettingsDto,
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
}

export type SaveOutcome =
  | { readonly ok: true; readonly settings: SettingsDto }
  | { readonly ok: false; readonly error: AppError };

export type ActionResult = { readonly ok: true } | { readonly ok: false; readonly error: AppError };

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
