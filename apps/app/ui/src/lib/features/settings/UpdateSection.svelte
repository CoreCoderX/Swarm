<script lang="ts">
  import { onMount, untrack } from "svelte";

  import { Button, Card, LinearProgress, RadioGroup, Switch, type RadioOption } from "@swarm/ui";

  import { formatBytes } from "#lib/format.ts";
  import { i18n, t } from "#lib/i18n/index.svelte.ts";
  import {
    describeError,
    type UpdateChannelDto,
    type UpdateSettingsDto,
    type UpdateStatusDto_Serialize,
  } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";
  import { updateStore, type UpdateStore } from "#lib/state/update.svelte.ts";

  interface Props {
    store: SettingsStore;
    updater?: UpdateStore;
  }

  const { store, updater = updateStore }: Props = $props();

  const headingId = $props.id();

  const persistedUpdate: UpdateSettingsDto = untrack(
    () => store.settings?.update ?? { enabled: false, channel: "stable" },
  );

  let desired = $state<UpdateSettingsDto>({ ...persistedUpdate });
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let request = 0;

  let pendingAction = $state<"check" | "download" | "cancel" | null>(null);
  let actionError = $state("");

  onMount(() => {
    void updater.start();
    return () => {
      updater.stop();
    };
  });

  const update = $derived(updater.update);
  const streamStatus = $derived(updater.status);

  const channelOptions = $derived<RadioOption[]>([
    {
      value: "stable",
      label: t("settings.update.channel.stable"),
      supportingText: t("settings.update.channel.stableSupporting"),
      disabled: saving || !desired.enabled,
    },
    {
      value: "beta",
      label: t("settings.update.channel.beta"),
      supportingText: t("settings.update.channel.betaSupporting"),
      disabled: saving || !desired.enabled,
    },
  ]);

  const phaseText = $derived.by(() => {
    if (update === null) {
      return t("settings.update.loading");
    }
    return describePhase(update);
  });

  const availableVersion = $derived(update?.availableVersion ?? null);
  const releaseDateText = $derived.by(() => {
    const raw = update?.releaseDate ?? null;
    return raw === null ? "" : formatReleaseDate(raw);
  });
  const releaseNotes = $derived(update?.releaseNotes ?? null);

  const progressText = $derived.by(() => {
    if (update === null || update.phase !== "downloading") {
      return "";
    }
    const downloaded = formatBytes(update.downloadedBytes);
    if (update.totalBytes === null) {
      return t("settings.update.progressUnknownTotal", { downloaded });
    }
    return t("settings.update.progress", {
      downloaded,
      total: formatBytes(update.totalBytes),
    });
  });

  const progressPercent = $derived.by(() => {
    if (update === null || update.phase !== "downloading") {
      return undefined;
    }
    const total = update.totalBytes;
    if (total === null || total <= 0) {
      return undefined;
    }
    return Math.min(100, Math.max(0, (update.downloadedBytes / total) * 100));
  });

  const statusError = $derived.by(() => {
    if (update === null || update.phase !== "error") {
      return "";
    }
    return update.error === null ? t("settings.update.error") : describeError(update.error);
  });

  const canCheck = $derived(
    streamStatus === "current" &&
      update !== null &&
      desired.enabled &&
      !saving &&
      pendingAction === null &&
      (update.phase === "idle" ||
        update.phase === "up_to_date" ||
        update.phase === "available" ||
        update.phase === "ready" ||
        update.phase === "error"),
  );
  const canDownload = $derived(
    streamStatus === "current" &&
      update !== null &&
      desired.enabled &&
      !saving &&
      pendingAction === null &&
      update.phase === "available",
  );
  const canCancel = $derived(
    streamStatus === "current" &&
      update !== null &&
      desired.enabled &&
      !saving &&
      pendingAction === null &&
      (update.phase === "checking" || update.phase === "downloading"),
  );

  function describePhase(current: UpdateStatusDto_Serialize): string {
    switch (current.phase) {
      case "disabled":
        return t("settings.update.disabled");
      case "unconfigured":
        return t("settings.update.unconfigured");
      case "unsupported":
        return t("settings.update.unsupported");
      case "idle":
        return t("settings.update.idle");
      case "checking":
        return t("settings.update.checking");
      case "up_to_date":
        return t("settings.update.upToDate", { version: current.currentVersion });
      case "available":
        return t("settings.update.available", {
          version: current.availableVersion ?? current.currentVersion,
        });
      case "downloading":
        return t("settings.update.downloading");
      case "ready":
        return t("settings.update.ready");
      case "installing":
        return t("settings.update.installing");
      case "error":
        return t("settings.update.error");
    }
  }

  function formatReleaseDate(raw: string): string {
    const parsed = new Date(raw);
    if (Number.isNaN(parsed.getTime())) {
      return raw;
    }
    return new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium" }).format(parsed);
  }

  async function persist(next: UpdateSettingsDto): Promise<void> {
    const previous = desired;
    desired = next;
    request += 1;
    const current = request;
    saving = true;
    status = "";
    error = "";
    const outcome = await store.saveUpdate(next);
    if (current !== request) {
      return;
    }
    saving = false;
    if (outcome.ok) {
      desired = outcome.settings.update;
      status = t("settings.saved");
    } else {
      desired = store.settings?.update ?? previous;
      error = describeError(outcome.error);
    }
  }

  function changeEnabled(checked: boolean): void {
    void persist({ ...desired, enabled: checked });
  }

  function changeChannel(value: string): void {
    const channel: UpdateChannelDto = value === "beta" ? "beta" : "stable";
    if (channel === desired.channel) {
      return;
    }
    void persist({ ...desired, channel });
  }

  async function runAction(kind: "check" | "download" | "cancel"): Promise<void> {
    if (pendingAction !== null) {
      return;
    }
    pendingAction = kind;
    actionError = "";
    const outcome =
      kind === "check"
        ? await updater.check()
        : kind === "download"
          ? await updater.downloadAndInstall()
          : await updater.cancel();
    pendingAction = null;
    if (!outcome.ok) {
      actionError = describeError(outcome.error);
    }
  }
</script>

<section
  class="update"
  data-settings-section="update"
  data-testid="settings-section-update"
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="update__title md-typescale-title-large">
      {t("settings.section.updates")}
    </h2>
    <p class="update__hint md-typescale-body-medium">
      {t("settings.section.updatesHint")}
    </p>

    <div class="update__preferences">
      <div class="update__toggle">
        <Switch
          checked={desired.enabled}
          label={t("settings.update.enable")}
          disabled={saving}
          onchange={changeEnabled}
        />
        <p class="update__supporting md-typescale-body-small">
          {t("settings.update.enableSupporting")}
        </p>
      </div>
      <RadioGroup
        name="update-channel"
        label={t("settings.update.channel")}
        options={channelOptions}
        value={desired.channel}
        onchange={changeChannel}
      />
    </div>

    <p
      class="update__status md-typescale-body-medium"
      role="status"
      aria-live="polite"
      data-testid="settings-status-update"
    >
      {saving ? t("settings.saving") : status}
    </p>
    {#if error !== ""}
      <p
        class="update__error md-typescale-body-medium"
        role="alert"
        data-testid="settings-error-update"
      >
        {error}
      </p>
    {/if}

    <div class="update__state" data-testid="settings-update-state">
      {#if update === null}
        <div
          class="update__loading"
          role="status"
          aria-live="polite"
          data-testid="settings-update-loading"
        >
          <LinearProgress label={t("settings.update.loading")} />
          <p class="update__phase md-typescale-body-medium">
            {t("settings.update.loading")}
          </p>
        </div>
      {:else}
        <p class="update__current md-typescale-body-medium" data-testid="settings-update-current">
          {t("settings.update.currentVersion", { version: update.currentVersion })}
        </p>
        <p
          class="update__phase md-typescale-body-medium"
          role="status"
          aria-live="polite"
          data-testid="settings-update-phase"
        >
          {phaseText}
        </p>

        {#if availableVersion !== null}
          <div class="update__release" data-testid="settings-update-release">
            <p class="update__release-version md-typescale-body-large">
              {t("settings.update.available", { version: availableVersion })}
            </p>
            {#if releaseDateText !== ""}
              <p
                class="update__release-date md-typescale-body-small"
                data-testid="settings-update-release-date"
              >
                {t("settings.update.availableDate", { date: releaseDateText })}
              </p>
            {/if}
            {#if releaseNotes !== null}
              <h3 class="update__notes-title md-typescale-title-small">
                {t("settings.update.releaseNotes")}
              </h3>
              <p
                class="update__notes md-typescale-body-medium"
                data-testid="settings-update-release-notes"
              >
                {releaseNotes}
              </p>
            {/if}
          </div>
        {/if}

        {#if update.phase === "downloading"}
          <div class="update__progress" data-testid="settings-update-progress">
            {#if progressPercent !== undefined}
              <LinearProgress label={progressText} value={progressPercent} showValue />
            {:else}
              <LinearProgress label={progressText} />
            {/if}
            <p class="update__progress-text md-typescale-body-small">{progressText}</p>
          </div>
        {/if}

        {#if statusError !== ""}
          <p
            class="update__error md-typescale-body-medium"
            role="alert"
            data-testid="settings-update-error"
          >
            {statusError}
          </p>
        {/if}

        <div class="update__actions">
          <Button
            variant="tonal"
            icon="refresh"
            disabled={!canCheck}
            onclick={() => {
              void runAction("check");
            }}
          >
            {t("settings.update.check")}
          </Button>
          {#if update.phase === "available"}
            <Button
              icon="download"
              disabled={!canDownload}
              onclick={() => {
                void runAction("download");
              }}
            >
              {t("settings.update.download")}
            </Button>
          {/if}
          {#if update.phase === "checking" || update.phase === "downloading"}
            <Button
              variant="outlined"
              disabled={!canCancel}
              onclick={() => {
                void runAction("cancel");
              }}
            >
              {pendingAction === "cancel"
                ? t("settings.update.cancelling")
                : t("settings.update.cancel")}
            </Button>
          {/if}
        </div>
        {#if actionError !== ""}
          <p
            class="update__error md-typescale-body-medium"
            role="alert"
            data-testid="settings-update-action-error"
          >
            {actionError}
          </p>
        {/if}
      {/if}
    </div>

    <div class="update__rollback" data-testid="settings-update-rollback">
      <h3 class="update__rollback-title md-typescale-title-small">
        {t("settings.update.rollbackTitle")}
      </h3>
      <p class="update__rollback-body md-typescale-body-small">
        {t("settings.update.rollbackBody")}
      </p>
    </div>
  </Card>
</section>

<style>
  .update {
    min-width: 0;
  }

  .update__title,
  .update__hint,
  .update__supporting,
  .update__status,
  .update__error,
  .update__current,
  .update__phase,
  .update__release-version,
  .update__release-date,
  .update__notes-title,
  .update__notes,
  .update__progress-text,
  .update__rollback-title,
  .update__rollback-body {
    margin: 0;
  }

  .update__hint,
  .update__supporting,
  .update__release-date,
  .update__progress-text,
  .update__rollback-body {
    color: var(--md-sys-color-on-surface-variant);
  }

  .update__preferences {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .update__toggle {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .update__status {
    color: var(--md-sys-color-primary);
  }

  .update__error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }

  .update__state,
  .update__loading,
  .update__release,
  .update__progress,
  .update__rollback {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .update__state {
    gap: var(--md-sys-space-3);
  }

  .update__phase {
    color: var(--md-sys-color-on-surface);
  }

  .update__notes {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .update__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-3);
  }

  .update__rollback {
    padding-top: var(--md-sys-space-3);
    border-top: 1px solid var(--md-sys-color-outline-variant);
  }

  .update__rollback-title {
    color: var(--md-sys-color-on-surface);
  }
</style>
