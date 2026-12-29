<script lang="ts">
  import { untrack } from "svelte";

  import { Button, Card, Switch, TextField } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type {
    PathsSettingsDto_Deserialize,
    WatchSettingsDto_Deserialize,
  } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    PATHS_FIELD_MAP,
    WATCH_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    optionalText,
    unmappedError,
  } from "./settingsForm.ts";

  interface Props {
    store: SettingsStore;
    paths: PathsSettingsDto_Deserialize;
    watch: WatchSettingsDto_Deserialize;
  }

  const { store, paths, watch }: Props = $props();

  const headingId = $props.id();

  const initial = untrack(() => ({
    downloadRoot: paths.downloadRoot ?? "",
    watchEnabled: watch.enabled,
    watchFolder: watch.folder ?? "",
    watchOutput: watch.outputFolder ?? "",
  }));

  let downloadRoot = $state(initial.downloadRoot);
  let watchEnabled = $state(initial.watchEnabled);
  let watchFolder = $state(initial.watchFolder);
  let watchOutput = $state(initial.watchOutput);

  let pathsSaving = $state(false);
  let pathsStatus = $state("");
  let pathsError = $state("");
  let pathFieldErrors = $state<Record<string, string>>({});

  let watchSaving = $state(false);
  let watchStatus = $state("");
  let watchError = $state("");
  let watchFieldErrors = $state<Record<string, string>>({});

  async function savePaths(): Promise<void> {
    if (pathsSaving) {
      return;
    }
    pathsSaving = true;
    pathsError = "";
    pathsStatus = "";
    pathFieldErrors = {};
    const outcome = await store.savePaths({ downloadRoot: optionalText(downloadRoot) });
    pathsSaving = false;
    if (outcome.ok) {
      downloadRoot = outcome.settings.paths.downloadRoot ?? "";
      pathsStatus = t("settings.saved");
    } else {
      pathFieldErrors = fieldErrorsFor(outcome.error, PATHS_FIELD_MAP);
      pathsError = unmappedError(outcome.error, pathFieldErrors);
    }
  }

  async function saveWatch(): Promise<void> {
    if (watchSaving) {
      return;
    }
    watchSaving = true;
    watchError = "";
    watchStatus = "";
    watchFieldErrors = {};
    const outcome = await store.saveWatch({
      enabled: watchEnabled,
      folder: optionalText(watchFolder),
      outputFolder: optionalText(watchOutput),
    });
    watchSaving = false;
    if (outcome.ok) {
      const next = outcome.settings.watch;
      watchEnabled = next.enabled;
      watchFolder = next.folder ?? "";
      watchOutput = next.outputFolder ?? "";
      watchStatus = t("settings.saved");
    } else {
      watchFieldErrors = fieldErrorsFor(outcome.error, WATCH_FIELD_MAP);
      watchError = unmappedError(outcome.error, watchFieldErrors);
    }
  }
</script>

<section
  class="paths"
  data-settings-section="paths"
  data-testid="settings-section-paths"
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="paths__title md-typescale-title-large">
      {t("settings.section.paths")}
    </h2>
    <p class="paths__hint md-typescale-body-medium">{t("settings.section.pathsHint")}</p>
    <div class="paths__forms">
      <form
        class="paths__form"
        data-settings-subsection="paths"
        onsubmit={(event) => {
          event.preventDefault();
          void savePaths();
        }}
        novalidate
      >
        <TextField
          label={t("settings.paths.downloadRoot")}
          supportingText={t("settings.paths.downloadRootSupporting")}
          value={downloadRoot}
          {...errorTextProps(pathFieldErrors.downloadRoot)}
          oninput={(value) => {
            downloadRoot = value;
          }}
        />
        <div class="paths__actions">
          <Button type="submit" icon="check" disabled={pathsSaving}>
            {pathsSaving ? t("settings.saving") : t("settings.save")}
          </Button>
          <p
            class="paths__status md-typescale-body-medium"
            role="status"
            aria-live="polite"
            data-testid="settings-status-paths"
          >
            {pathsStatus}
          </p>
        </div>
        {#if pathsError !== ""}
          <p
            class="paths__error md-typescale-body-medium"
            role="alert"
            data-testid="settings-error-paths"
          >
            {pathsError}
          </p>
        {/if}
      </form>

      <form
        class="paths__form"
        data-settings-subsection="watch"
        onsubmit={(event) => {
          event.preventDefault();
          void saveWatch();
        }}
        novalidate
      >
        <Switch
          checked={watchEnabled}
          label={t("settings.paths.watchEnabled")}
          onchange={(checked) => {
            watchEnabled = checked;
          }}
        />
        <TextField
          label={t("settings.paths.watchFolder")}
          supportingText={t("settings.paths.watchFolderSupporting")}
          value={watchFolder}
          {...errorTextProps(watchFieldErrors.watchFolder)}
          oninput={(value) => {
            watchFolder = value;
          }}
        />
        <TextField
          label={t("settings.paths.watchOutput")}
          supportingText={t("settings.paths.watchOutputSupporting")}
          value={watchOutput}
          {...errorTextProps(watchFieldErrors.watchOutput)}
          oninput={(value) => {
            watchOutput = value;
          }}
        />
        <div class="paths__actions">
          <Button type="submit" icon="check" disabled={watchSaving}>
            {watchSaving ? t("settings.saving") : t("settings.save")}
          </Button>
          <p
            class="paths__status md-typescale-body-medium"
            role="status"
            aria-live="polite"
            data-testid="settings-status-watch"
          >
            {watchStatus}
          </p>
        </div>
        {#if watchError !== ""}
          <p
            class="paths__error md-typescale-body-medium"
            role="alert"
            data-testid="settings-error-watch"
          >
            {watchError}
          </p>
        {/if}
      </form>
    </div>
    <p class="paths__restart md-typescale-body-small">{t("settings.restartRequired")}</p>
  </Card>
</section>

<style>
  .paths {
    min-width: 0;
  }

  .paths__title,
  .paths__hint,
  .paths__status,
  .paths__error,
  .paths__restart {
    margin: 0;
  }

  .paths__hint,
  .paths__restart {
    color: var(--md-sys-color-on-surface-variant);
  }

  .paths__forms {
    display: grid;
    gap: var(--md-sys-space-5);
  }

  .paths__form {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .paths__form + .paths__form {
    padding-top: var(--md-sys-space-4);
    border-top: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
  }

  .paths__actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .paths__status {
    color: var(--md-sys-color-primary);
  }

  .paths__error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }
</style>
