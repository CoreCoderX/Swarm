<script lang="ts">
  import { untrack } from "svelte";

  import { TextField } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type { AdvancedSettingsDto } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    ADVANCED_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    parseInteger,
    unmappedError,
  } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface Props {
    store: SettingsStore;
    advanced: AdvancedSettingsDto;
  }

  const { store, advanced }: Props = $props();

  const initial = untrack(() => String(advanced.maxPendingIncomingHandshakeChecks));

  let handshakes = $state(initial);
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    const parsed = parseInteger(handshakes);
    const errors: Record<string, string> = {};
    if (!parsed.ok) {
      errors.handshakes = t("settings.error.invalidInteger");
    } else if (parsed.value < 0) {
      errors.handshakes = t("error.rule.out_of_range");
    }
    fieldErrors = errors;
    error = "";
    status = "";
    if (!parsed.ok || parsed.value < 0) {
      return;
    }

    saving = true;
    const outcome = await store.saveAdvanced({
      maxPendingIncomingHandshakeChecks: parsed.value,
    });
    saving = false;
    if (outcome.ok) {
      handshakes = String(outcome.settings.advanced.maxPendingIncomingHandshakeChecks);
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, ADVANCED_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }
</script>

<SettingsSection
  id="advanced"
  title={t("settings.section.advanced")}
  hint={t("settings.section.advancedHint")}
  {saving}
  {status}
  {error}
  restartRequired={true}
  onsubmit={() => {
    void save();
  }}
>
  <TextField
    label={t("settings.advanced.handshakes")}
    supportingText={t("settings.advanced.handshakesSupporting")}
    value={handshakes}
    {...errorTextProps(fieldErrors.handshakes)}
    oninput={(value) => {
      handshakes = value;
    }}
  />
</SettingsSection>
