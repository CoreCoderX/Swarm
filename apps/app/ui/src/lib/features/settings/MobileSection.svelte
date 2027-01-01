<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";

  import { Button, Card, Switch } from "@swarm/ui";

  import { formatBytes } from "#lib/format.ts";
  import { formatNumber, t, type MessageKey } from "#lib/i18n/index.svelte.ts";
  import {
    describeError,
    type AppError,
    type AppPlatformDto,
    type MobileBatteryDto_Serialize,
    type MobileBlockerDto,
    type MobileForegroundDto,
    type MobileNetworkDto,
    type MobilePermissionDto,
    type MobilePermissionStateDto,
    type MobileSettingsDto_Deserialize,
    type MobileStatusDto_Serialize,
    type MobileStorageDto_Serialize,
    type MobileTransportDto,
  } from "#lib/ipc/index.ts";
  import type { SettingsStore } from "#lib/state/settings.svelte.ts";

  interface Props {
    store: SettingsStore;
    platform: AppPlatformDto;
  }

  const { store, platform }: Props = $props();

  const headingId = $props.id();
  const STATUS_POLL_MS = 5_000;

  const persistedMobile = untrack(
    () => store.settings?.mobile ?? { wifiOnly: false, batteryAware: false },
  );

  let desired = $state<MobileSettingsDto_Deserialize>({ ...persistedMobile });
  let saving = $state(false);
  let statusText = $state("");
  let saveError = $state("");
  let request = 0;

  let status = $state<MobileStatusDto_Serialize | null>(null);
  let statusLoading = $state(false);
  let statusError = $state<AppError | null>(null);
  let permissionBusy = $state<MobilePermissionDto | null>(null);
  let permissionError = $state<AppError | null>(null);
  let statusRequest = 0;
  let destroyed = false;
  let timer: ReturnType<typeof setInterval> | null = null;

  const isAndroid = $derived(platform === "android");

  const PERMISSIONS: readonly MobilePermissionDto[] = ["notifications", "local_network"];

  const TRANSPORT_KEYS: Record<MobileTransportDto, MessageKey> = {
    none: "settings.mobile.transport.none",
    wifi: "settings.mobile.transport.wifi",
    cellular: "settings.mobile.transport.cellular",
    ethernet: "settings.mobile.transport.ethernet",
    vpn: "settings.mobile.transport.vpn",
    bluetooth: "settings.mobile.transport.bluetooth",
    usb: "settings.mobile.transport.usb",
    other: "settings.mobile.transport.other",
  };

  const BLOCKER_KEYS: Record<MobileBlockerDto, MessageKey> = {
    wifi_only: "settings.mobile.blocker.wifi_only",
    battery: "settings.mobile.blocker.battery",
    low_storage: "settings.mobile.blocker.low_storage",
    device_idle: "settings.mobile.blocker.device_idle",
    other: "settings.mobile.blocker.other",
  };

  const PERMISSION_NAME_KEYS: Record<MobilePermissionDto, MessageKey> = {
    notifications: "settings.mobile.permission.notifications",
    local_network: "settings.mobile.permission.local_network",
  };

  const PERMISSION_REQUEST_KEYS: Record<MobilePermissionDto, MessageKey> = {
    notifications: "settings.mobile.permission.request.notifications",
    local_network: "settings.mobile.permission.request.local_network",
  };

  const PERMISSION_STATE_KEYS: Record<MobilePermissionStateDto, MessageKey> = {
    granted: "settings.mobile.permission.state.granted",
    denied: "settings.mobile.permission.state.denied",
    prompt: "settings.mobile.permission.state.prompt",
    "prompt-with-rationale": "settings.mobile.permission.state.prompt-with-rationale",
    unknown: "settings.mobile.permission.state.unknown",
  };

  const ACTION_KEYS: Readonly<Record<string, MessageKey>> = {
    none: "settings.mobile.foreground.action.none",
    start: "settings.mobile.foreground.action.start",
    stop: "settings.mobile.foreground.action.stop",
    pause: "settings.mobile.foreground.action.pause",
    resume: "settings.mobile.foreground.action.resume",
    timeout: "settings.mobile.foreground.action.timeout",
  };

  function permissionState(
    current: MobileStatusDto_Serialize,
    permission: MobilePermissionDto,
  ): MobilePermissionStateDto {
    return permission === "notifications"
      ? current.permissions.notifications
      : current.permissions.localNetwork;
  }

  function permissionText(
    current: MobileStatusDto_Serialize,
    permission: MobilePermissionDto,
  ): string {
    const state = permissionState(current, permission);
    return t(PERMISSION_STATE_KEYS[state]);
  }

  function canRequestPermission(
    current: MobileStatusDto_Serialize,
    permission: MobilePermissionDto,
  ): boolean {
    const state = permissionState(current, permission);
    return state === "prompt" || state === "prompt-with-rationale";
  }

  function networkText(network: MobileNetworkDto): string {
    return [
      t(TRANSPORT_KEYS[network.transport]),
      t(
        network.connected
          ? "settings.mobile.network.connected"
          : "settings.mobile.network.disconnected",
      ),
      t(network.metered ? "settings.mobile.network.metered" : "settings.mobile.network.unmetered"),
    ].join(" · ");
  }

  function batteryText(battery: MobileBatteryDto_Serialize): string {
    const level =
      battery.percent === null
        ? t("common.unknown")
        : t("settings.mobile.battery.level", { percent: formatNumber(battery.percent) });
    const parts = [
      level,
      t(
        battery.charging
          ? "settings.mobile.battery.charging"
          : "settings.mobile.battery.discharging",
      ),
    ];
    if (battery.saver) {
      parts.push(t("settings.mobile.battery.saver"));
    }
    if (battery.deviceIdle) {
      parts.push(t("settings.mobile.battery.idle"));
    }
    return parts.join(" · ");
  }

  function storageText(storage: MobileStorageDto_Serialize): string {
    const threshold = formatBytes(storage.thresholdBytes);
    const base =
      storage.availableBytes === null
        ? t("settings.mobile.storage.unknown", { threshold })
        : t("settings.mobile.storage.available", {
            available: formatBytes(storage.availableBytes),
            threshold,
          });
    return storage.low ? `${base} · ${t("settings.mobile.storage.low")}` : base;
  }

  function blockersText(blockers: readonly MobileBlockerDto[]): string {
    if (blockers.length === 0) {
      return t("common.none");
    }
    return blockers.map((blocker) => t(BLOCKER_KEYS[blocker])).join(", ");
  }

  function actionText(action: string): string {
    const key = ACTION_KEYS[action];
    return key === undefined ? t("common.unknown") : t(key);
  }

  function foregroundText(foreground: MobileForegroundDto): string {
    return [
      t(
        foreground.running
          ? "settings.mobile.foreground.running"
          : "settings.mobile.foreground.stopped",
      ),
      t(
        foreground.paused
          ? "settings.mobile.foreground.paused"
          : "settings.mobile.foreground.active",
      ),
      t("settings.mobile.foreground.action", { action: actionText(foreground.lastAction) }),
    ].join(" · ");
  }

  async function persist(next: MobileSettingsDto_Deserialize): Promise<void> {
    const previous = desired;
    desired = next;
    request += 1;
    const current = request;
    saving = true;
    statusText = "";
    saveError = "";
    const outcome = await store.saveMobile(next);
    if (current !== request) {
      return;
    }
    saving = false;
    if (outcome.ok) {
      desired = outcome.settings.mobile;
      statusText = t("settings.saved");
    } else {
      desired = store.settings?.mobile ?? previous;
      saveError = describeError(outcome.error);
    }
  }

  function changeWifiOnly(checked: boolean): void {
    void persist({ ...desired, wifiOnly: checked });
  }

  function changeBatteryAware(checked: boolean): void {
    void persist({ ...desired, batteryAware: checked });
  }

  async function refreshStatus(): Promise<void> {
    statusRequest += 1;
    const current = statusRequest;
    statusLoading = true;
    statusError = null;
    const outcome = await store.loadMobileStatus();
    if (destroyed || current !== statusRequest) {
      return;
    }
    statusLoading = false;
    if (outcome.ok) {
      status = outcome.status;
    } else {
      statusError = outcome.error;
    }
  }

  async function requestPermission(permission: MobilePermissionDto): Promise<void> {
    if (permissionBusy !== null) {
      return;
    }
    permissionBusy = permission;
    permissionError = null;
    statusRequest += 1;
    statusLoading = false;
    const outcome = await store.requestMobilePermission(permission);
    if (destroyed) {
      return;
    }
    permissionBusy = null;
    if (outcome.ok) {
      statusRequest += 1;
      status = outcome.status;
      statusError = null;
      statusLoading = false;
    } else {
      permissionError = outcome.error;
    }
  }

  onMount(() => {
    if (!isAndroid) {
      return;
    }
    void refreshStatus();
    timer = setInterval(() => {
      if (permissionBusy === null) {
        void refreshStatus();
      }
    }, STATUS_POLL_MS);
  });

  onDestroy(() => {
    destroyed = true;
    if (timer !== null) {
      clearInterval(timer);
    }
  });
</script>

<section
  class="mobile"
  data-settings-section="mobile"
  data-testid="settings-section-mobile"
  data-platform={platform}
  aria-labelledby={headingId}
>
  <Card variant="outlined">
    <h2 id={headingId} class="mobile__title md-typescale-title-large">
      {t("settings.section.mobile")}
    </h2>
    {#if isAndroid}
      <p class="mobile__hint md-typescale-body-medium">
        {t("settings.section.mobileHint")}
      </p>
      <div class="mobile__toggles">
        <div class="mobile__toggle">
          <Switch
            checked={desired.wifiOnly ?? false}
            label={t("settings.mobile.wifiOnly")}
            disabled={saving}
            onchange={changeWifiOnly}
          />
          <p class="mobile__supporting md-typescale-body-small">
            {t("settings.mobile.wifiOnlySupporting")}
          </p>
        </div>
        <div class="mobile__toggle">
          <Switch
            checked={desired.batteryAware ?? false}
            label={t("settings.mobile.batteryAware")}
            disabled={saving}
            onchange={changeBatteryAware}
          />
          <p class="mobile__supporting md-typescale-body-small">
            {t("settings.mobile.batteryAwareSupporting")}
          </p>
        </div>
      </div>
      <p
        class="mobile__status md-typescale-body-medium"
        role="status"
        aria-live="polite"
        data-testid="settings-status-mobile"
      >
        {saving ? t("settings.saving") : statusText}
      </p>
      {#if saveError !== ""}
        <p
          class="mobile__error md-typescale-body-medium"
          role="alert"
          data-testid="settings-error-mobile"
        >
          {saveError}
        </p>
      {/if}

      <div class="mobile__device">
        <div class="mobile__device-header">
          <h3 class="mobile__subtitle md-typescale-title-medium">
            {t("settings.mobile.statusTitle")}
          </h3>
          <Button
            variant="text"
            size="sm"
            icon="refresh"
            disabled={statusLoading}
            onclick={() => void refreshStatus()}
          >
            {t("settings.mobile.refresh")}
          </Button>
        </div>
        {#if statusLoading && status === null}
          <p
            class="mobile__supporting md-typescale-body-small"
            role="status"
            aria-live="polite"
            data-testid="mobile-status-loading"
          >
            {t("settings.mobile.statusLoading")}
          </p>
        {/if}
        {#if statusError !== null}
          <p
            class="mobile__error md-typescale-body-medium"
            role="alert"
            data-testid="mobile-status-error"
          >
            {describeError(statusError)}
          </p>
        {/if}
        {#if status !== null}
          <dl class="mobile__facts">
            <div class="mobile__fact">
              <dt class="mobile__label md-typescale-label-medium">
                {t("settings.mobile.network")}
              </dt>
              <dd class="mobile__value md-typescale-body-medium" data-testid="mobile-network">
                {networkText(status.network)}
              </dd>
            </div>
            <div class="mobile__fact">
              <dt class="mobile__label md-typescale-label-medium">
                {t("settings.mobile.battery")}
              </dt>
              <dd class="mobile__value md-typescale-body-medium" data-testid="mobile-battery">
                {batteryText(status.battery)}
              </dd>
            </div>
            <div class="mobile__fact">
              <dt class="mobile__label md-typescale-label-medium">
                {t("settings.mobile.storage")}
              </dt>
              <dd class="mobile__value md-typescale-body-medium" data-testid="mobile-storage">
                {storageText(status.storage)}
              </dd>
            </div>
            <div class="mobile__fact">
              <dt class="mobile__label md-typescale-label-medium">
                {t("settings.mobile.blockers")}
              </dt>
              <dd class="mobile__value md-typescale-body-medium" data-testid="mobile-blockers">
                {blockersText(status.blockers)}
              </dd>
            </div>
            <div class="mobile__fact">
              <dt class="mobile__label md-typescale-label-medium">
                {t("settings.mobile.foreground")}
              </dt>
              <dd class="mobile__value md-typescale-body-medium" data-testid="mobile-foreground">
                {foregroundText(status.foreground)}
                {#if status.foreground.timedOut}
                  <span
                    class="mobile__detail md-typescale-body-small"
                    data-testid="mobile-foreground-timeout"
                  >
                    {t("settings.mobile.foreground.timedOut")}
                  </span>
                {/if}
                {#if status.foreground.lastStartError !== ""}
                  <span
                    class="mobile__detail md-typescale-body-small"
                    data-testid="mobile-foreground-start-error"
                  >
                    {t("settings.mobile.foreground.lastStartError", {
                      error: status.foreground.lastStartError,
                    })}
                  </span>
                {/if}
              </dd>
            </div>
            <div class="mobile__fact">
              <dt class="mobile__label md-typescale-label-medium">
                {t("settings.mobile.permissions")}
              </dt>
              <dd class="mobile__value md-typescale-body-medium" data-testid="mobile-permissions">
                <ul class="mobile__permissions">
                  {#each PERMISSIONS as permission (permission)}
                    <li class="mobile__permission" data-testid={`mobile-permission-${permission}`}>
                      <span>
                        {t(PERMISSION_NAME_KEYS[permission])}: {permissionText(status, permission)}
                      </span>
                      {#if canRequestPermission(status, permission)}
                        <Button
                          variant="tonal"
                          size="sm"
                          disabled={permissionBusy !== null}
                          onclick={() => void requestPermission(permission)}
                        >
                          {t(PERMISSION_REQUEST_KEYS[permission])}
                        </Button>
                      {/if}
                    </li>
                  {/each}
                </ul>
              </dd>
            </div>
          </dl>
          {#if permissionError !== null}
            <p
              class="mobile__error md-typescale-body-medium"
              role="alert"
              data-testid="mobile-permission-error"
            >
              {describeError(permissionError)}
            </p>
          {/if}
        {/if}
      </div>
    {:else}
      <p class="mobile__hint md-typescale-body-medium" data-testid="settings-mobile-desktop-note">
        {t("settings.mobile.androidNote")}
      </p>
    {/if}
  </Card>
</section>

<style>
  .mobile {
    min-width: 0;
  }

  .mobile__title,
  .mobile__subtitle,
  .mobile__hint,
  .mobile__supporting,
  .mobile__status,
  .mobile__error,
  .mobile__label,
  .mobile__value {
    margin: 0;
  }

  .mobile__hint,
  .mobile__supporting,
  .mobile__label {
    color: var(--md-sys-color-on-surface-variant);
  }

  .mobile__toggles {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .mobile__toggle {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .mobile__status {
    color: var(--md-sys-color-primary);
  }

  .mobile__error {
    color: var(--md-sys-color-error);
    overflow-wrap: anywhere;
  }

  .mobile__device {
    display: grid;
    gap: var(--md-sys-space-3);
    margin-top: var(--md-sys-space-4);
    padding-top: var(--md-sys-space-4);
    border-top: 1px solid var(--md-sys-color-outline-variant);
  }

  .mobile__device-header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--md-sys-space-2);
  }

  .mobile__facts {
    display: grid;
    gap: var(--md-sys-space-3);
    margin: 0;
  }

  .mobile__fact {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .mobile__value {
    display: grid;
    gap: var(--md-sys-space-1);
    overflow-wrap: anywhere;
  }

  .mobile__detail {
    color: var(--md-sys-color-on-surface-variant);
  }

  .mobile__permissions {
    display: grid;
    gap: var(--md-sys-space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .mobile__permission {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--md-sys-space-2);
  }
</style>
