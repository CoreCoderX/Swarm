<script lang="ts">
  import { untrack } from "svelte";

  import { Switch } from "@swarm/ui";

  import { t } from "#lib/i18n/index.svelte.ts";
  import type { NetworkSettingsDto_Deserialize } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  import { BITTORRENT_FIELD_MAP, fieldErrorsFor, unmappedError } from "./settingsForm.ts";
  import SettingsSection from "./SettingsSection.svelte";

  interface Props {
    store: SettingsStore;
    network: NetworkSettingsDto_Deserialize;
  }

  const { store, network }: Props = $props();

  const initial = untrack(() => ({
    enableDht: network.enableDht,
    enableTrackers: network.enableTrackers,
    enableLocalDiscovery: network.enableLocalDiscovery,
    enableUpnp: network.enableUpnp,
  }));
  let observed = { ...initial };
  const draft = $state({ ...initial });

  let saving = $state(false);
  let status = $state("");
  let error = $state("");
  let fieldErrors = $state<Record<string, string>>({});

  // Pick up server-side changes (for example DHT forced off by a proxy) while
  // keeping unsaved local toggles when an unrelated settings slice changes.
  $effect(() => {
    const next = {
      enableDht: network.enableDht,
      enableTrackers: network.enableTrackers,
      enableLocalDiscovery: network.enableLocalDiscovery,
      enableUpnp: network.enableUpnp,
    };
    if (
      next.enableDht !== observed.enableDht ||
      next.enableTrackers !== observed.enableTrackers ||
      next.enableLocalDiscovery !== observed.enableLocalDiscovery ||
      next.enableUpnp !== observed.enableUpnp
    ) {
      observed = next;
      draft.enableDht = next.enableDht;
      draft.enableTrackers = next.enableTrackers;
      draft.enableLocalDiscovery = next.enableLocalDiscovery;
      draft.enableUpnp = next.enableUpnp;
    }
  });

  async function save(): Promise<void> {
    if (saving) {
      return;
    }
    saving = true;
    error = "";
    status = "";
    fieldErrors = {};
    const outcome = await store.saveNetwork({
      listenPort: network.listenPort ?? null,
      listenMode: network.listenMode,
      enableDht: draft.enableDht,
      enableTrackers: draft.enableTrackers,
      enableLocalDiscovery: draft.enableLocalDiscovery,
      enableUpnp: draft.enableUpnp,
      proxyUrl: network.proxyUrl ?? null,
      bindDeviceName: network.bindDeviceName ?? null,
      killSwitch: network.killSwitch ?? false,
    });
    saving = false;
    if (outcome.ok) {
      status = t("settings.saved");
    } else {
      fieldErrors = fieldErrorsFor(outcome.error, BITTORRENT_FIELD_MAP);
      error = unmappedError(outcome.error, fieldErrors);
    }
  }
</script>

<SettingsSection
  id="bittorrent"
  title={t("settings.section.bittorrent")}
  hint={t("settings.section.bittorrentHint")}
  {saving}
  {status}
  {error}
  restartRequired={true}
  onsubmit={() => {
    void save();
  }}
>
  <div class="bittorrent__options">
    <div class="bittorrent__option">
      <Switch
        checked={draft.enableDht}
        label={t("settings.connection.dht")}
        onchange={(checked) => {
          draft.enableDht = checked;
        }}
      />
      <p class="bittorrent__supporting md-typescale-body-small">
        {t("settings.connection.dhtSupporting")}
      </p>
      {#if fieldErrors.enableDht !== undefined}
        <p class="bittorrent__field-error md-typescale-body-small">{fieldErrors.enableDht}</p>
      {/if}
    </div>
    <div class="bittorrent__option">
      <Switch
        checked={draft.enableTrackers}
        label={t("settings.connection.trackers")}
        onchange={(checked) => {
          draft.enableTrackers = checked;
        }}
      />
      <p class="bittorrent__supporting md-typescale-body-small">
        {t("settings.connection.trackersSupporting")}
      </p>
      {#if fieldErrors.enableTrackers !== undefined}
        <p class="bittorrent__field-error md-typescale-body-small">{fieldErrors.enableTrackers}</p>
      {/if}
    </div>
    <div class="bittorrent__option">
      <Switch
        checked={draft.enableLocalDiscovery}
        label={t("settings.connection.lsd")}
        onchange={(checked) => {
          draft.enableLocalDiscovery = checked;
        }}
      />
      <p class="bittorrent__supporting md-typescale-body-small">
        {t("settings.connection.lsdSupporting")}
      </p>
      {#if fieldErrors.enableLocalDiscovery !== undefined}
        <p class="bittorrent__field-error md-typescale-body-small">
          {fieldErrors.enableLocalDiscovery}
        </p>
      {/if}
    </div>
    <div class="bittorrent__option">
      <Switch
        checked={draft.enableUpnp}
        label={t("settings.connection.upnp")}
        onchange={(checked) => {
          draft.enableUpnp = checked;
        }}
      />
      <p class="bittorrent__supporting md-typescale-body-small">
        {t("settings.connection.upnpSupporting")}
      </p>
      {#if fieldErrors.enableUpnp !== undefined}
        <p class="bittorrent__field-error md-typescale-body-small">{fieldErrors.enableUpnp}</p>
      {/if}
    </div>
  </div>
</SettingsSection>

<style>
  .bittorrent__options {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .bittorrent__option {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .bittorrent__supporting {
    margin: 0;
    padding-inline-start: var(--md-sys-space-2);
    color: var(--md-sys-color-on-surface-variant);
  }

  .bittorrent__field-error {
    margin: 0;
    padding-inline-start: var(--md-sys-space-2);
    color: var(--md-sys-color-error);
  }
</style>
