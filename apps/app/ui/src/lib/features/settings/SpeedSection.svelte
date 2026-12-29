<script lang="ts">
  import { untrack } from "svelte";

  import { Checkbox, Switch, TextField } from "@swarm/ui";

  import { bpsToKib, formatMinutesOfDay, kibToBps, parseMinutesOfDay } from "#lib/format.ts";
  import { t, type MessageKey } from "#lib/i18n/index.svelte.ts";
  import type { SpeedSettingsDto } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    SPEED_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    parseInteger,
    unmappedError,
    type ParseResult,
  } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface DayOption {
    readonly bit: number;
    readonly key: MessageKey;
  }

  const DAYS: readonly DayOption[] = [
    { bit: 1 << 0, key: "settings.speed.day.mon" },
    { bit: 1 << 1, key: "settings.speed.day.tue" },
    { bit: 1 << 2, key: "settings.speed.day.wed" },
    { bit: 1 << 3, key: "settings.speed.day.thu" },
    { bit: 1 << 4, key: "settings.speed.day.fri" },
    { bit: 1 << 5, key: "settings.speed.day.sat" },
    { bit: 1 << 6, key: "settings.speed.day.sun" },
  ];

  interface Props {
    store: SettingsStore;
    speed: SpeedSettingsDto;
  }

  const { store, speed }: Props = $props();

  const initial = untrack(() => ({
    normalDownload: String(bpsToKib(speed.normal.downloadBps)),
    normalUpload: String(bpsToKib(speed.normal.uploadBps)),
    alternateDownload: String(bpsToKib(speed.alternate.downloadBps)),
    alternateUpload: String(bpsToKib(speed.alternate.uploadBps)),
    scheduleEnabled: speed.schedule.enabled,
    days: speed.schedule.days,
    start: formatMinutesOfDay(speed.schedule.startMinute),
    end: formatMinutesOfDay(speed.schedule.endMinute),
  }));

  let normalDownload = $state(initial.normalDownload);
  let normalUpload = $state(initial.normalUpload);
  let alternateDownload = $state(initial.alternateDownload);
  let alternateUpload = $state(initial.alternateUpload);
  let scheduleEnabled = $state(initial.scheduleEnabled);
  let days = $state(initial.days);
  let start = $state(initial.start);
  let end = $state(initial.end);
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  function syncFrom(next: SpeedSettingsDto): void {
    normalDownload = String(bpsToKib(next.normal.downloadBps));
    normalUpload = String(bpsToKib(next.normal.uploadBps));
    alternateDownload = String(bpsToKib(next.alternate.downloadBps));
    alternateUpload = String(bpsToKib(next.alternate.uploadBps));
    scheduleEnabled = next.schedule.enabled;
    days = next.schedule.days;
    start = formatMinutesOfDay(next.schedule.startMinute);
    end = formatMinutesOfDay(next.schedule.endMinute);
  }

  function assignLimitError(
    errors: Record<string, string>,
    key: string,
    parsed: ParseResult<number>,
  ): void {
    if (!parsed.ok) {
      errors[key] = t("settings.error.invalidInteger");
    } else if (parsed.value < 0) {
      errors[key] = t("error.rule.out_of_range");
    }
  }

  function toggleDay(bit: number, checked: boolean): void {
    if (checked) {
      days |= bit;
    } else {
      days &= ~bit;
    }
  }

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    const normalDown = parseInteger(normalDownload);
    const normalUp = parseInteger(normalUpload);
    const altDown = parseInteger(alternateDownload);
    const altUp = parseInteger(alternateUpload);
    const startMinute = parseMinutesOfDay(start);
    const endMinute = parseMinutesOfDay(end);
    const errors: Record<string, string> = {};
    assignLimitError(errors, "normalDownload", normalDown);
    assignLimitError(errors, "normalUpload", normalUp);
    assignLimitError(errors, "alternateDownload", altDown);
    assignLimitError(errors, "alternateUpload", altUp);
    if (startMinute === null) {
      errors.start = t("settings.error.invalidTime");
    }
    if (endMinute === null) {
      errors.end = t("settings.error.invalidTime");
    }
    fieldErrors = errors;
    error = "";
    status = "";
    if (
      !normalDown.ok ||
      normalDown.value < 0 ||
      !normalUp.ok ||
      normalUp.value < 0 ||
      !altDown.ok ||
      altDown.value < 0 ||
      !altUp.ok ||
      altUp.value < 0 ||
      startMinute === null ||
      endMinute === null
    ) {
      return;
    }

    saving = true;
    const outcome = await store.saveSpeed({
      normal: {
        downloadBps: kibToBps(normalDown.value),
        uploadBps: kibToBps(normalUp.value),
      },
      alternate: {
        downloadBps: kibToBps(altDown.value),
        uploadBps: kibToBps(altUp.value),
      },
      schedule: {
        enabled: scheduleEnabled,
        days,
        startMinute,
        endMinute,
      },
    });
    saving = false;
    if (outcome.ok) {
      syncFrom(outcome.settings.speed);
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, SPEED_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }
</script>

<SettingsSection
  id="speed"
  title={t("settings.section.speed")}
  hint={t("settings.section.speedHint")}
  {saving}
  {status}
  {error}
  restartRequired={false}
  onsubmit={() => {
    void save();
  }}
>
  <div class="speed__groups">
    <fieldset class="speed__group">
      <legend class="speed__legend md-typescale-title-small">{t("settings.speed.normal")}</legend>
      <div class="speed__limits">
        <TextField
          label={t("settings.speed.download")}
          value={normalDownload}
          {...errorTextProps(fieldErrors.normalDownload)}
          oninput={(value) => {
            normalDownload = value;
          }}
        />
        <TextField
          label={t("settings.speed.upload")}
          value={normalUpload}
          {...errorTextProps(fieldErrors.normalUpload)}
          oninput={(value) => {
            normalUpload = value;
          }}
        />
      </div>
    </fieldset>
    <fieldset class="speed__group">
      <legend class="speed__legend md-typescale-title-small">
        {t("settings.speed.alternate")}
      </legend>
      <div class="speed__limits">
        <TextField
          label={t("settings.speed.download")}
          value={alternateDownload}
          {...errorTextProps(fieldErrors.alternateDownload)}
          oninput={(value) => {
            alternateDownload = value;
          }}
        />
        <TextField
          label={t("settings.speed.upload")}
          value={alternateUpload}
          {...errorTextProps(fieldErrors.alternateUpload)}
          oninput={(value) => {
            alternateUpload = value;
          }}
        />
      </div>
    </fieldset>
  </div>
  <p class="speed__hint md-typescale-body-small">{t("settings.speed.zeroHint")}</p>
  <div class="speed__schedule">
    <Switch
      checked={scheduleEnabled}
      label={t("settings.speed.scheduleEnabled")}
      onchange={(checked) => {
        scheduleEnabled = checked;
      }}
    />
    <fieldset class="speed__group">
      <legend class="speed__legend md-typescale-title-small">{t("settings.speed.days")}</legend>
      <div class="speed__day-row">
        {#each DAYS as day (day.bit)}
          <Checkbox
            checked={(days & day.bit) !== 0}
            label={t(day.key)}
            onchange={(checked) => {
              toggleDay(day.bit, checked);
            }}
          />
        {/each}
      </div>
      {#if fieldErrors.days !== undefined}
        <p class="speed__field-error md-typescale-body-small">{fieldErrors.days}</p>
      {/if}
    </fieldset>
    <div class="speed__times">
      <TextField
        label={t("settings.speed.start")}
        supportingText={t("settings.speed.timeSupporting")}
        value={start}
        {...errorTextProps(fieldErrors.start)}
        oninput={(value) => {
          start = value;
        }}
      />
      <TextField
        label={t("settings.speed.end")}
        value={end}
        {...errorTextProps(fieldErrors.end)}
        oninput={(value) => {
          end = value;
        }}
      />
    </div>
  </div>
</SettingsSection>

<style>
  .speed__groups {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .speed__group {
    display: grid;
    gap: var(--md-sys-space-2);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .speed__legend {
    padding: 0;
    color: var(--md-sys-color-on-surface-variant);
  }

  .speed__limits,
  .speed__times {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 9rem), 1fr));
    gap: var(--md-sys-space-3);
  }

  .speed__hint {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
  }

  .speed__schedule {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .speed__day-row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-1) var(--md-sys-space-3);
  }

  .speed__field-error {
    margin: 0;
    color: var(--md-sys-color-error);
  }
</style>
