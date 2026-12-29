<script lang="ts">
  import { untrack } from "svelte";

  import { RadioGroup, TextField, type RadioOption } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type { SeedGoalDto_Deserialize } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    SEEDING_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    formatOptionalNumber,
    parseOptionalInteger,
    parseOptionalNumber,
    unmappedError,
  } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface Props {
    store: SettingsStore;
    seeding: SeedGoalDto_Deserialize;
  }

  const { store, seeding }: Props = $props();

  const initial = untrack(() => ({
    ratio: formatOptionalNumber(seeding.ratio),
    timeMinutes: formatOptionalNumber(seeding.timeMinutes),
    action: seeding.action,
  }));

  let ratio = $state(initial.ratio);
  let timeMinutes = $state(initial.timeMinutes);
  let action = $state(initial.action);
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  const actionOptions = $derived<RadioOption[]>([
    { value: "pause", label: t("seeding.action.pause") },
    { value: "remove", label: t("seeding.action.remove") },
  ]);

  function syncFrom(next: SeedGoalDto_Deserialize): void {
    ratio = formatOptionalNumber(next.ratio);
    timeMinutes = formatOptionalNumber(next.timeMinutes);
    action = next.action;
  }

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    const parsedRatio = parseOptionalNumber(ratio);
    const parsedTime = parseOptionalInteger(timeMinutes);
    const errors: Record<string, string> = {};
    if (!parsedRatio.ok) {
      errors.ratio = t("settings.error.invalidNumber");
    }
    if (!parsedTime.ok) {
      errors.timeMinutes = t("settings.error.invalidInteger");
    } else if (parsedTime.value !== null && parsedTime.value < 0) {
      errors.timeMinutes = t("error.rule.out_of_range");
    }
    fieldErrors = errors;
    error = "";
    status = "";
    if (!parsedRatio.ok || !parsedTime.ok || (parsedTime.value !== null && parsedTime.value < 0)) {
      return;
    }

    saving = true;
    const outcome = await store.saveSeeding({
      ratio: parsedRatio.value,
      timeMinutes: parsedTime.value,
      action,
    });
    saving = false;
    if (outcome.ok) {
      syncFrom(outcome.settings.seeding);
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, SEEDING_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }
</script>

<SettingsSection
  id="seeding"
  title={t("settings.section.seeding")}
  hint={t("settings.section.seedingHint")}
  {saving}
  {status}
  {error}
  restartRequired={false}
  onsubmit={() => {
    void save();
  }}
>
  <div class="seeding__fields">
    <TextField
      label={t("seeding.ratio")}
      supportingText={t("seeding.ratioSupporting")}
      value={ratio}
      {...errorTextProps(fieldErrors.ratio)}
      oninput={(value) => {
        ratio = value;
      }}
    />
    <TextField
      label={t("seeding.time")}
      supportingText={t("seeding.timeSupporting")}
      value={timeMinutes}
      {...errorTextProps(fieldErrors.timeMinutes)}
      oninput={(value) => {
        timeMinutes = value;
      }}
    />
    <div class="seeding__group">
      <RadioGroup
        name="settings-seeding-action"
        label={t("seeding.action")}
        options={actionOptions}
        value={action}
        onchange={(value) => {
          action = value;
        }}
      />
      {#if fieldErrors.action !== undefined}
        <p class="seeding__field-error md-typescale-body-small">{fieldErrors.action}</p>
      {/if}
    </div>
  </div>
</SettingsSection>

<style>
  .seeding__fields {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .seeding__group {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .seeding__field-error {
    margin: 0;
    color: var(--md-sys-color-error);
  }
</style>
