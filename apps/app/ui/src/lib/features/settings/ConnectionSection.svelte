<script lang="ts">
  import { untrack } from "svelte";

  import { RadioGroup, Switch, TextField, type RadioOption } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type { NetworkSettingsDto_Deserialize } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import {
    CONNECTION_FIELD_MAP,
    errorTextProps,
    fieldErrorsFor,
    formatOptionalNumber,
    optionalText,
    parseOptionalInteger,
    unmappedError,
  } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface Props {
    store: SettingsStore;
    network: NetworkSettingsDto_Deserialize;
  }

  const { store, network }: Props = $props();

  const initial = untrack(() => ({
    listenPort: formatOptionalNumber(network.listenPort),
    listenMode: network.listenMode,
    proxyUrl: network.proxyUrl ?? "",
    bindDeviceName: network.bindDeviceName ?? "",
    killSwitch: network.killSwitch,
  }));

  let listenPort = $state(initial.listenPort);
  let listenMode = $state(initial.listenMode);
  let proxyUrl = $state(initial.proxyUrl);
  let bindDeviceName = $state(initial.bindDeviceName);
  let killSwitch = $state(initial.killSwitch);
  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  const listenModeOptions = $derived<RadioOption[]>([
    { value: "tcpAndUtp", label: t("settings.connection.mode.tcpAndUtp") },
    { value: "tcpOnly", label: t("settings.connection.mode.tcpOnly") },
  ]);

  function syncFrom(next: NetworkSettingsDto_Deserialize): void {
    listenPort = formatOptionalNumber(next.listenPort);
    listenMode = next.listenMode;
    proxyUrl = next.proxyUrl ?? "";
    bindDeviceName = next.bindDeviceName ?? "";
    killSwitch = next.killSwitch;
  }

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    const parsedPort = parseOptionalInteger(listenPort);
    const errors: Record<string, string> = {};
    if (!parsedPort.ok) {
      errors.listenPort = t("settings.error.invalidInteger");
    } else if (parsedPort.value !== null && parsedPort.value < 0) {
      errors.listenPort = t("error.rule.out_of_range");
    }
    fieldErrors = errors;
    error = "";
    status = "";
    if (!parsedPort.ok || (parsedPort.value !== null && parsedPort.value < 0)) {
      return;
    }

    saving = true;
    const outcome = await store.saveNetwork({
      listenPort: parsedPort.value,
      listenMode,
      enableDht: network.enableDht,
      enableTrackers: network.enableTrackers,
      enableLocalDiscovery: network.enableLocalDiscovery,
      enableUpnp: network.enableUpnp,
      proxyUrl: optionalText(proxyUrl),
      bindDeviceName: optionalText(bindDeviceName),
      killSwitch,
    });
    saving = false;
    if (outcome.ok) {
      syncFrom(outcome.settings.network);
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, CONNECTION_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }
</script>

<SettingsSection
  id="connection"
  title={t("settings.section.connection")}
  hint={t("settings.section.connectionHint")}
  {saving}
  {status}
  {error}
  restartRequired={true}
  onsubmit={() => {
    void save();
  }}
>
  <div class="connection__fields">
    <TextField
      label={t("settings.connection.port")}
      supportingText={t("settings.connection.portSupporting")}
      value={listenPort}
      {...errorTextProps(fieldErrors.listenPort)}
      oninput={(value) => {
        listenPort = value;
      }}
    />
    <div class="connection__group">
      <RadioGroup
        name="settings-listen-mode"
        label={t("settings.connection.mode")}
        options={listenModeOptions}
        value={listenMode}
        onchange={(value) => {
          listenMode = value;
        }}
      />
      {#if fieldErrors.listenMode !== undefined}
        <p class="connection__field-error md-typescale-body-small">{fieldErrors.listenMode}</p>
      {/if}
    </div>
    <TextField
      label={t("settings.connection.proxy")}
      supportingText={t("settings.connection.proxySupporting")}
      value={proxyUrl}
      {...errorTextProps(fieldErrors.proxyUrl)}
      oninput={(value) => {
        proxyUrl = value;
      }}
    />
    <TextField
      label={t("settings.connection.iface")}
      supportingText={t("settings.connection.ifaceSupporting")}
      value={bindDeviceName}
      {...errorTextProps(fieldErrors.bindDeviceName)}
      oninput={(value) => {
        bindDeviceName = value;
      }}
    />
    <div class="connection__group">
      <Switch
        checked={killSwitch}
        label={t("settings.connection.killSwitch")}
        onchange={(checked) => {
          killSwitch = checked;
        }}
      />
      <p class="connection__hint md-typescale-body-small">
        {t("settings.connection.killSwitchSupporting")}
      </p>
      {#if fieldErrors.killSwitch !== undefined}
        <p class="connection__field-error md-typescale-body-small" role="alert">
          {fieldErrors.killSwitch}
        </p>
      {/if}
    </div>
  </div>
</SettingsSection>

<style>
  .connection__fields {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .connection__group {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .connection__hint {
    margin: 0;
    padding-inline-start: var(--md-sys-space-2);
    color: var(--md-sys-color-on-surface-variant);
  }

  .connection__field-error {
    margin: 0;
    padding-inline-start: var(--md-sys-space-2);
    color: var(--md-sys-color-error);
  }
</style>
