<script lang="ts">
  import { Card, RadioGroup, type RadioOption } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import { appearance } from "#lib/state/appearance.svelte.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";
  import { currentUiSettings } from "#lib/state/uiAppearance.ts";

  import { APPEARANCE_FIELD_MAP, fieldErrorsFor, unmappedError } from "./settingsForm.ts";

  interface Props {
    store: SettingsStore;
  }

  const { store }: Props = $props();

  const headingId = $props.id();

  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});
  let pending = 0;

  const themeOptions = $derived<RadioOption[]>([
    { value: "light", label: t("shell.appearance.theme.light") },
    { value: "dark", label: t("shell.appearance.theme.dark") },
    { value: "amoled", label: t("shell.appearance.theme.amoled") },
  ]);

  const densityOptions = $derived<RadioOption[]>([
    { value: "comfortable", label: t("shell.appearance.density.comfortable") },
    { value: "compact", label: t("shell.appearance.density.compact") },
  ]);

  const directionOptions = $derived<RadioOption[]>([
    { value: "ltr", label: t("shell.appearance.direction.ltr") },
    { value: "rtl", label: t("shell.appearance.direction.rtl") },
  ]);

  async function persist(): Promise<void> {
    pending += 1;
    const request = pending;
    saving = true;
    error = "";
    status = "";
    fieldErrors = {};
    const outcome = await store.saveUi(currentUiSettings());
    if (request !== pending) {
      return;
    }
    saving = false;
    if (outcome.ok) {
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, APPEARANCE_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }

  function changeTheme(value: string): void {
    appearance.setTheme(value);
    void persist();
  }

  function changeDensity(value: string): void {
    appearance.setDensity(value);
    void persist();
  }

  function changeDirection(value: string): void {
    appearance.setDirection(value);
    void persist();
  }
</script>

<section
  class="appearance"
  data-settings-section="appearance"
  data-testid="settings-section-appearance"
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="appearance__title md-typescale-title-large">
      {t("settings.section.appearance")}
    </h2>
    <p class="appearance__hint md-typescale-body-medium">
      {t("settings.section.appearanceHint")}
    </p>
    <div class="appearance__groups">
      <div class="appearance__group">
        <RadioGroup
          name="settings-theme"
          label={t("shell.appearance.theme")}
          options={themeOptions}
          value={appearance.current.theme}
          onchange={changeTheme}
        />
        {#if fieldErrors.theme !== undefined}
          <p class="appearance__field-error md-typescale-body-small">{fieldErrors.theme}</p>
        {/if}
      </div>
      <div class="appearance__group">
        <RadioGroup
          name="settings-density"
          label={t("shell.appearance.density")}
          options={densityOptions}
          value={appearance.current.density}
          onchange={changeDensity}
        />
        {#if fieldErrors.density !== undefined}
          <p class="appearance__field-error md-typescale-body-small">{fieldErrors.density}</p>
        {/if}
      </div>
      <div class="appearance__group">
        <RadioGroup
          name="settings-direction"
          label={t("shell.appearance.direction")}
          options={directionOptions}
          value={appearance.current.direction}
          onchange={changeDirection}
        />
        {#if fieldErrors.direction !== undefined}
          <p class="appearance__field-error md-typescale-body-small">{fieldErrors.direction}</p>
        {/if}
      </div>
    </div>
    <p
      class="appearance__status md-typescale-body-medium"
      role="status"
      aria-live="polite"
      data-testid="settings-status-appearance"
    >
      {saving ? t("settings.saving") : status}
    </p>
    {#if error !== ""}
      <p
        class="appearance__error md-typescale-body-medium"
        role="alert"
        data-testid="settings-error-appearance"
      >
        {error}
      </p>
    {/if}
  </Card>
</section>

<style>
  .appearance {
    min-width: 0;
  }

  .appearance__title,
  .appearance__hint,
  .appearance__status,
  .appearance__error,
  .appearance__field-error {
    margin: 0;
  }

  .appearance__hint {
    color: var(--md-sys-color-on-surface-variant);
  }

  .appearance__groups {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .appearance__group {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .appearance__field-error {
    color: var(--md-sys-color-error);
  }

  .appearance__status {
    color: var(--md-sys-color-primary);
  }

  .appearance__error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }
</style>
