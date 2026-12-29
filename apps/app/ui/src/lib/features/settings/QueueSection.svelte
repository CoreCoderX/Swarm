<script lang="ts">
  import { untrack } from "svelte";

  import { TextField } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type { QueueLimitsDto } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    QUEUE_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    parseInteger,
    unmappedError,
  } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface Props {
    store: SettingsStore;
    queue: QueueLimitsDto;
  }

  const { store, queue }: Props = $props();

  const initial = untrack(() => ({
    maxActiveDownloads: String(queue.maxActiveDownloads),
    maxActiveSeeds: String(queue.maxActiveSeeds),
  }));

  let maxActiveDownloads = $state(initial.maxActiveDownloads);
  let maxActiveSeeds = $state(initial.maxActiveSeeds);
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  function syncFrom(next: QueueLimitsDto): void {
    maxActiveDownloads = String(next.maxActiveDownloads);
    maxActiveSeeds = String(next.maxActiveSeeds);
  }

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    const downloads = parseInteger(maxActiveDownloads);
    const seeds = parseInteger(maxActiveSeeds);
    const errors: Record<string, string> = {};
    if (!downloads.ok) {
      errors.maxActiveDownloads = t("settings.error.invalidInteger");
    } else if (downloads.value < 0) {
      errors.maxActiveDownloads = t("error.rule.out_of_range");
    }
    if (!seeds.ok) {
      errors.maxActiveSeeds = t("settings.error.invalidInteger");
    } else if (seeds.value < 0) {
      errors.maxActiveSeeds = t("error.rule.out_of_range");
    }
    fieldErrors = errors;
    error = "";
    status = "";
    if (!downloads.ok || downloads.value < 0 || !seeds.ok || seeds.value < 0) {
      return;
    }

    saving = true;
    const outcome = await store.saveQueue({
      maxActiveDownloads: downloads.value,
      maxActiveSeeds: seeds.value,
    });
    saving = false;
    if (outcome.ok) {
      syncFrom(outcome.settings.queue);
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, QUEUE_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }
</script>

<SettingsSection
  id="queue"
  title={t("settings.section.queue")}
  hint={t("settings.section.queueHint")}
  {saving}
  {status}
  {error}
  restartRequired={false}
  onsubmit={() => {
    void save();
  }}
>
  <div class="queue__fields">
    <TextField
      label={t("settings.queue.downloads")}
      supportingText={t("settings.queue.supporting")}
      value={maxActiveDownloads}
      {...errorTextProps(fieldErrors.maxActiveDownloads)}
      oninput={(value) => {
        maxActiveDownloads = value;
      }}
    />
    <TextField
      label={t("settings.queue.seeds")}
      supportingText={t("settings.queue.supporting")}
      value={maxActiveSeeds}
      {...errorTextProps(fieldErrors.maxActiveSeeds)}
      oninput={(value) => {
        maxActiveSeeds = value;
      }}
    />
  </div>
</SettingsSection>

<style>
  .queue__fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 14rem), 1fr));
    gap: var(--md-sys-space-3);
  }
</style>
