<script lang="ts">
  import { untrack } from "svelte";

  import { Card, Switch } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import { describeError, type AppPlatformDto, type DesktopSettingsDto } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  interface Props {
    store: SettingsStore;
    platform: AppPlatformDto;
  }

  const { store, platform }: Props = $props();

  const headingId = $props.id();

  const persistedDesktop = untrack(
    () => store.settings?.desktop ?? { startOnLogin: false, hideToTrayOnClose: false },
  );

  let desired = $state<DesktopSettingsDto>({ ...persistedDesktop });
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let request = 0;

  async function persist(next: DesktopSettingsDto): Promise<void> {
    const previous = desired;
    desired = next;
    request += 1;
    const current = request;
    saving = true;
    status = "";
    error = "";
    const outcome = await store.saveDesktop(next);
    if (current !== request) {
      return;
    }
    saving = false;
    if (outcome.ok) {
      desired = outcome.settings.desktop;
      status = t("settings.saved");
    } else {
      desired = store.settings?.desktop ?? previous;
      error = describeError(outcome.error);
    }
  }

  function changeStartOnLogin(checked: boolean): void {
    void persist({ ...desired, startOnLogin: checked });
  }

  function changeHideToTrayOnClose(checked: boolean): void {
    void persist({ ...desired, hideToTrayOnClose: checked });
  }

  const isFlatpak = $derived(platform === "flatpak");
</script>

<section
  class="desktop"
  data-settings-section="desktop"
  data-testid="settings-section-desktop"
  data-platform={platform}
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="desktop__title md-typescale-title-large">
      {t("settings.section.desktop")}
    </h2>
    {#if platform === "desktop" || isFlatpak}
      <p class="desktop__hint md-typescale-body-medium">
        {t("settings.section.desktopHint")}
      </p>
      <div class="desktop__toggles">
        <div class="desktop__toggle">
          <Switch
            checked={desired.startOnLogin}
            label={t("settings.desktop.startOnLogin")}
            disabled={saving || isFlatpak}
            onchange={changeStartOnLogin}
          />
          {#if isFlatpak}
            <p
              class="desktop__supporting md-typescale-body-small"
              data-testid="settings-desktop-flatpak-note"
            >
              {t("settings.desktop.startOnLoginFlatpak")}
            </p>
          {:else}
            <p class="desktop__supporting md-typescale-body-small">
              {t("settings.desktop.startOnLoginSupporting")}
            </p>
          {/if}
        </div>
        <div class="desktop__toggle">
          <Switch
            checked={desired.hideToTrayOnClose}
            label={t("settings.desktop.hideToTrayOnClose")}
            disabled={saving}
            onchange={changeHideToTrayOnClose}
          />
          <p class="desktop__supporting md-typescale-body-small">
            {t("settings.desktop.hideToTrayOnCloseSupporting")}
          </p>
        </div>
      </div>
      <p
        class="desktop__status md-typescale-body-medium"
        role="status"
        aria-live="polite"
        data-testid="settings-status-desktop"
      >
        {saving ? t("settings.saving") : status}
      </p>
      {#if error !== ""}
        <p
          class="desktop__error md-typescale-body-medium"
          role="alert"
          data-testid="settings-error-desktop"
        >
          {error}
        </p>
      {/if}
    {:else}
      <p class="desktop__hint md-typescale-body-medium" data-testid="settings-desktop-android-note">
        {t("settings.desktop.androidNote")}
      </p>
    {/if}
  </Card>
</section>

<style>
  .desktop {
    min-width: 0;
  }

  .desktop__title,
  .desktop__hint,
  .desktop__supporting,
  .desktop__status,
  .desktop__error {
    margin: 0;
  }

  .desktop__hint,
  .desktop__supporting {
    color: var(--md-sys-color-on-surface-variant);
  }

  .desktop__toggles {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .desktop__toggle {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .desktop__status {
    color: var(--md-sys-color-primary);
  }

  .desktop__error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }
</style>
