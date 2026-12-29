<script lang="ts">
  import { untrack } from "svelte";

  import { Switch, TextField } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type { CompletionActionsDto_Deserialize } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    COMPLETION_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    splitArgs,
    unmappedError,
  } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface Props {
    store: SettingsStore;
    completion: CompletionActionsDto_Deserialize;
  }

  const { store, completion }: Props = $props();

  const initial = untrack(() => ({
    notify: completion.notify,
    openFolder: completion.openFolder,
    runProgram: completion.runProgram !== null && completion.runProgram !== undefined,
    program: completion.runProgram?.program ?? "",
    args: completion.runProgram?.args.join(" ") ?? "",
  }));

  let notify = $state(initial.notify);
  let openFolder = $state(initial.openFolder);
  let runProgram = $state(initial.runProgram);
  let program = $state(initial.program);
  let args = $state(initial.args);
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  function syncFrom(next: CompletionActionsDto_Deserialize): void {
    notify = next.notify;
    openFolder = next.openFolder;
    runProgram = next.runProgram !== null && next.runProgram !== undefined;
    program = next.runProgram?.program ?? "";
    args = next.runProgram?.args.join(" ") ?? "";
  }

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    saving = true;
    error = "";
    status = "";
    fieldErrors = {};
    const outcome = await store.saveCompletion({
      notify,
      openFolder,
      runProgram: runProgram ? { program, args: splitArgs(args) } : null,
    });
    saving = false;
    if (outcome.ok) {
      syncFrom(outcome.settings.completion);
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, COMPLETION_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }
</script>

<SettingsSection
  id="completion"
  title={t("settings.section.completion")}
  hint={t("settings.section.completionHint")}
  {saving}
  {status}
  {error}
  restartRequired={false}
  onsubmit={() => {
    void save();
  }}
>
  <div class="completion">
    <Switch
      checked={notify}
      label={t("settings.completion.notify")}
      onchange={(checked) => {
        notify = checked;
      }}
    />
    <Switch
      checked={openFolder}
      label={t("settings.completion.openFolder")}
      onchange={(checked) => {
        openFolder = checked;
      }}
    />
    <div class="completion__program">
      <Switch
        checked={runProgram}
        label={t("settings.completion.runProgram")}
        onchange={(checked) => {
          runProgram = checked;
        }}
      />
      <p class="completion__supporting md-typescale-body-small">
        {t("settings.completion.runProgramSupporting")}
      </p>
    </div>
    {#if runProgram}
      <div class="completion__fields">
        <TextField
          label={t("settings.completion.program")}
          value={program}
          {...errorTextProps(fieldErrors.program)}
          oninput={(value) => {
            program = value;
          }}
        />
        <TextField
          label={t("settings.completion.args")}
          supportingText={t("settings.completion.argsSupporting")}
          value={args}
          {...errorTextProps(fieldErrors.args)}
          oninput={(value) => {
            args = value;
          }}
        />
      </div>
    {/if}
  </div>
</SettingsSection>

<style>
  .completion {
    display: grid;
    gap: var(--md-sys-space-3);
  }

  .completion__program {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .completion__supporting {
    margin: 0;
    padding-inline-start: var(--md-sys-space-2);
    color: var(--md-sys-color-on-surface-variant);
  }

  .completion__fields {
    display: grid;
    gap: var(--md-sys-space-3);
  }
</style>
