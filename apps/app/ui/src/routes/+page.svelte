<script lang="ts">
  import { onMount } from "svelte";

  import {
    formatError,
    getLaunchConfig,
    getStatus,
    pauseTorrent,
    refreshStatus,
    requestLocalNetwork,
    requestNotifications,
    resumeTorrent,
    runSampleRoundtrip,
    setWifiOnly,
    startTorrent,
    stopTorrent,
    type HelloStatus,
    type LaunchConfig,
    type PermissionState,
    type SampleRun,
  } from "#lib/ipc/index.ts";

  let status = $state<HelloStatus | null>(null);
  let launch = $state<LaunchConfig | null>(null);
  let urlInput = $state("");
  let rateLimitInput = $state("");
  let busy = $state(false);
  let errorMessage = $state<string | null>(null);
  let pollError = $state<string | null>(null);
  let sampleBusy = $state(false);
  let sampleRun = $state<SampleRun | null>(null);
  let sampleError = $state<string | null>(null);

  const isAndroid = $derived(status?.storage?.platform === "android");
  const percent = $derived.by(() => {
    const current = status;
    if (current === null || current.totalBytes <= 0) return 0;
    return Math.min(100, Math.floor((current.progressBytes * 100) / current.totalBytes));
  });
  const events = $derived.by(() => (status === null ? [] : [...status.recentEvents].reverse()));

  function formatBytes(bytes: number): string {
    if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GiB`;
    if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MiB`;
    if (bytes >= 1024) return `${Math.round(bytes / 1024)} KiB`;
    return `${bytes} B`;
  }

  function formatUptime(ms: number): string {
    const seconds = Math.floor(ms / 1000);
    const minutes = Math.floor(seconds / 60);
    const hours = Math.floor(minutes / 60);
    if (hours > 0) return `${hours}h ${minutes % 60}m ${seconds % 60}s`;
    if (minutes > 0) return `${minutes}m ${seconds % 60}s`;
    return `${seconds}s`;
  }

  function permissionLabel(state: PermissionState | undefined): string {
    switch (state) {
      case "granted":
        return "granted";
      case "denied":
        return "denied";
      case "prompt":
        return "not requested yet";
      case "prompt-with-rationale":
        return "needs rationale before prompting";
      default:
        return "unknown";
    }
  }

  async function runStatusAction(action: () => Promise<HelloStatus>): Promise<void> {
    busy = true;
    errorMessage = null;
    try {
      status = await action();
      pollError = null;
    } catch (error) {
      errorMessage = formatError(error);
    } finally {
      busy = false;
    }
  }

  async function runPermissionRequest(action: () => Promise<unknown>): Promise<void> {
    busy = true;
    errorMessage = null;
    try {
      await action();
      status = await getStatus();
      pollError = null;
    } catch (error) {
      errorMessage = formatError(error);
    } finally {
      busy = false;
    }
  }

  function handleStart(): void {
    const trimmed = urlInput.trim();
    const parsedRate = Number.parseInt(rateLimitInput.trim(), 10);
    const rate = Number.isFinite(parsedRate) && parsedRate > 0 ? parsedRate : null;
    void runStatusAction(() => startTorrent(trimmed === "" ? null : trimmed, rate));
  }

  function handleWifiToggle(event: Event): void {
    const target = event.currentTarget;
    if (target instanceof HTMLInputElement) {
      const enabled = target.checked;
      void runStatusAction(() => setWifiOnly(enabled));
    }
  }

  async function handleSampleRun(): Promise<void> {
    sampleBusy = true;
    sampleError = null;
    try {
      sampleRun = await runSampleRoundtrip({ label: "swarm", increment: 7 });
    } catch (error) {
      sampleRun = null;
      sampleError = formatError(error);
    } finally {
      sampleBusy = false;
    }
  }

  onMount(() => {
    let disposed = false;

    async function poll(): Promise<void> {
      if (busy) return;
      try {
        const next = await getStatus();
        if (disposed) return;
        status = next;
        pollError = null;
        if (urlInput === "" && next.torrentUrl !== null) urlInput = next.torrentUrl;
      } catch (error) {
        if (disposed) return;
        pollError = `Cannot reach the Swarm shell: ${formatError(error)}`;
      }
    }

    void getLaunchConfig()
      .then((config) => {
        if (disposed) return;
        launch = config;
        if (config.url !== "" && urlInput === "") urlInput = config.url;
      })
      .catch((error: unknown) => {
        if (disposed) return;
        pollError = `Cannot read launch configuration: ${formatError(error)}`;
      });

    void poll();
    const timer = window.setInterval(() => {
      void poll();
    }, 1000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  });
</script>

<main class="shell">
  <header>
    <h1>Swarm</h1>
    <p class="subtitle">T0.3 hello-torrent spike · {status?.phase ?? "connecting"}</p>
  </header>

  {#if errorMessage}
    <p class="banner" role="alert">{errorMessage}</p>
  {/if}
  {#if pollError}
    <p class="banner" role="status">{pollError}</p>
  {/if}

  {#if status}
    <section class="card">
      <h2>Download</h2>
      <div class="field">
        <label for="hello-url">Torrent URL</label>
        <input
          id="hello-url"
          type="url"
          placeholder="http://10.0.2.2:8080/hello.torrent"
          bind:value={urlInput}
          disabled={busy}
        />
      </div>
      <div class="field">
        <label for="hello-rate">Download limit in bytes/s (blank = unlimited)</label>
        <input
          id="hello-rate"
          type="text"
          inputmode="numeric"
          placeholder="Unlimited"
          bind:value={rateLimitInput}
          disabled={busy}
        />
      </div>
      <div class="actions">
        <button type="button" onclick={handleStart} disabled={busy || urlInput.trim() === ""}>
          Start
        </button>
        <button
          type="button"
          onclick={() => void runStatusAction(pauseTorrent)}
          disabled={busy || status.torrentState === "none"}
        >
          Pause
        </button>
        <button
          type="button"
          onclick={() => void runStatusAction(resumeTorrent)}
          disabled={busy || (status.torrentState === "none" && status.torrentUrl === null)}
        >
          Resume
        </button>
        <button
          type="button"
          onclick={() => void runStatusAction(stopTorrent)}
          disabled={busy || (status.torrentState === "none" && !status.active)}
        >
          Stop
        </button>
        <button
          type="button"
          class="ghost"
          onclick={() => void runStatusAction(refreshStatus)}
          disabled={busy}
        >
          Refresh
        </button>
      </div>

      <div class="progress-head">
        <span class="phase">{status.phase}</span>
        <span>{percent}%</span>
      </div>
      <progress max="100" value={percent} aria-label="Download progress"></progress>

      <dl class="facts">
        <dt>Torrent</dt>
        <dd>{status.torrentName ?? "—"}</dd>
        <dt>Info hash</dt>
        <dd><code>{status.infoHash ?? "—"}</code></dd>
        <dt>Progress</dt>
        <dd>
          {formatBytes(status.progressBytes)} / {formatBytes(status.totalBytes)}
        </dd>
        <dt>Speed</dt>
        <dd>{formatBytes(status.downloadBps)}/s</dd>
        <dt>Uploaded</dt>
        <dd>{formatBytes(status.uploadedBytes)}</dd>
        <dt>Engine state</dt>
        <dd>{status.torrentState}</dd>
        <dt>User paused</dt>
        <dd>{status.userPaused ? "yes" : "no"}</dd>
        <dt>Rate limit</dt>
        <dd>
          {status.rateLimitBps === null ? "unlimited" : `${status.rateLimitBps} B/s`}
        </dd>
        <dt>Restored</dt>
        <dd>{status.restoredFromPersistence ? "yes, from session persistence" : "no"}</dd>
        <dt>Applied limit from launch</dt>
        <dd>
          {launch === null || launch.rateLimitBps === 0 ? "none" : `${launch.rateLimitBps} B/s`}
        </dd>
        <dt>Uptime</dt>
        <dd>{formatUptime(status.uptimeMs)}</dd>
      </dl>
      {#if status.lastError}
        <p class="inline-error">{formatError(status.lastError)}</p>
      {/if}
    </section>

    <section class="card">
      <h2>Connectivity</h2>
      {#if status.network}
        <dl class="facts">
          <dt>Transport</dt>
          <dd>{status.network.transport}</dd>
          <dt>Connected</dt>
          <dd>{status.network.connected ? "yes" : "no"}</dd>
          <dt>Validated</dt>
          <dd>{status.network.validated ? "yes" : "no"}</dd>
          <dt>Metered</dt>
          <dd>{status.network.metered ? "yes" : "no"}</dd>
          <dt>VPN active</dt>
          <dd>{status.network.vpnActive ? "yes" : "no"}</dd>
          <dt>Transports</dt>
          <dd>{status.network.availableTransports.join(", ") || "none"}</dd>
        </dl>
      {:else}
        <p class="muted">
          {isAndroid
            ? "Waiting for Android network status…"
            : "Network transport detection is Android-only."}
        </p>
      {/if}
      <label class="toggle">
        <input
          type="checkbox"
          checked={status.wifiOnly}
          disabled={busy || !isAndroid}
          onchange={handleWifiToggle}
        />
        <span>
          Wi-Fi only (pause downloads on non-Wi-Fi transports
          {status.wifiPaused ? "· currently paused by policy" : ""})
        </span>
      </label>
    </section>

    {#if isAndroid}
      <section class="card">
        <h2>Permissions</h2>
        {#if status.permissions}
          <dl class="facts">
            <dt>Notifications</dt>
            <dd>{permissionLabel(status.permissions.postNotification)}</dd>
            <dt>Local network</dt>
            <dd>{permissionLabel(status.permissions.localNetwork)}</dd>
          </dl>
        {/if}
        <div class="actions">
          <button
            type="button"
            onclick={() => void runPermissionRequest(() => requestNotifications())}
            disabled={busy}
          >
            Allow notifications
          </button>
          {#if status.device && status.device.apiLevel >= 37}
            <button
              type="button"
              onclick={() => void runPermissionRequest(() => requestLocalNetwork())}
              disabled={busy}
            >
              Allow local network
            </button>
          {:else if status.device}
            <span class="muted">
              Local-network access is granted through INTERNET below API 37 (device is API
              {status.device.apiLevel}).
            </span>
          {/if}
        </div>
      </section>
    {/if}

    <section class="card">
      <h2>Storage</h2>
      {#if status.storage}
        <dl class="facts">
          <dt>Platform</dt>
          <dd>{status.storage.platform}</dd>
          <dt>Root</dt>
          <dd><code>{status.rootDir ?? "—"}</code></dd>
          <dt>Downloads</dt>
          <dd><code>{status.downloadDir ?? "—"}</code></dd>
          <dt>Session</dt>
          <dd><code>{status.sessionDir ?? "—"}</code></dd>
          <dt>App external dir</dt>
          <dd><code>{status.storage.appSpecificExternalDir ?? "not available"}</code></dd>
          <dt>Internal files dir</dt>
          <dd><code>{status.storage.internalFilesDir}</code></dd>
          <dt>External state</dt>
          <dd>{status.storage.externalStorageState}</dd>
          <dt>External emulated</dt>
          <dd>
            {status.storage.externalStorageEmulated === null
              ? "n/a"
              : String(status.storage.externalStorageEmulated)}
          </dd>
          <dt>External free / total</dt>
          <dd>
            {status.storage.externalAvailableBytes === null
              ? "n/a"
              : formatBytes(status.storage.externalAvailableBytes)} /
            {status.storage.externalTotalBytes === null
              ? "n/a"
              : formatBytes(status.storage.externalTotalBytes)}
          </dd>
          <dt>Internal free / total</dt>
          <dd>
            {status.storage.internalAvailableBytes === null
              ? "n/a"
              : formatBytes(status.storage.internalAvailableBytes)} /
            {status.storage.internalTotalBytes === null
              ? "n/a"
              : formatBytes(status.storage.internalTotalBytes)}
          </dd>
          <dt>All external dirs</dt>
          <dd><code>{status.storage.externalFilesDirs.join(", ") || "none"}</code></dd>
        </dl>
      {/if}
    </section>

    {#if isAndroid}
      <section class="card">
        <h2>Service &amp; notification</h2>
        <dl class="facts">
          <dt>Foreground service</dt>
          <dd>{status.service.running ? "running" : "stopped"}</dd>
          <dt>Notification action</dt>
          <dd>{status.service.lastAction}</dd>
          <dt>Starts / stops</dt>
          <dd>{status.service.startCount} / {status.service.stopCount}</dd>
          <dt>Destroyed</dt>
          <dd>{status.service.destroyedCount}</dd>
          <dt>Timed out</dt>
          <dd>{status.service.timedOut ? "yes" : "no"} ({status.service.timeoutCount})</dd>
          <dt>Title</dt>
          <dd>{status.service.title || "—"}</dd>
          <dt>Text</dt>
          <dd>{status.service.text || "—"}</dd>
          {#if status.service.lastStartError}
            <dt>Last start error</dt>
            <dd>{status.service.lastStartError}</dd>
          {/if}
        </dl>
        <p class="muted">
          Android 15+ limits background dataSync foreground services to 6 hours per 24 hours; the
          system calls onTimeout and the engine pauses, leaving the service stopped.
        </p>
      </section>

      <section class="card">
        <h2>Device &amp; launch</h2>
        <dl class="facts">
          <dt>Device</dt>
          <dd>
            {status.device ? `${status.device.manufacturer} ${status.device.model}` : "—"}
          </dd>
          <dt>Android</dt>
          <dd>
            {status.device ? `${status.device.release} (API ${status.device.apiLevel})` : "—"}
          </dd>
          <dt>Launch action</dt>
          <dd>{launch?.action || "—"}</dd>
          <dt>Launch extras</dt>
          <dd>{launch?.hasExtras ? "yes" : "no"}</dd>
          <dt>Auto start extra</dt>
          <dd>{launch?.autoStart ? "yes" : "no"}</dd>
        </dl>
      </section>
    {/if}

    <section class="card">
      <h2>IPC contract self-test</h2>
      <p class="muted">
        Runs the generated sample command and projects its snapshot and delta envelopes.
      </p>
      <div class="actions">
        <button type="button" onclick={() => void handleSampleRun()} disabled={sampleBusy}>
          Run sample command
        </button>
      </div>
      {#if sampleError}
        <p class="inline-error" role="alert">{sampleError}</p>
      {/if}
      {#if sampleRun}
        <dl class="facts">
          <dt>Projection</dt>
          <dd>
            {sampleRun.projection.status}{sampleRun.rejection === null
              ? ""
              : ` (${sampleRun.rejection})`}
          </dd>
          <dt>Label</dt>
          <dd>{sampleRun.projection.label ?? "—"}</dd>
          <dt>Counter</dt>
          <dd>{sampleRun.projection.counter ?? "—"}</dd>
          <dt>Last sequence</dt>
          <dd>{sampleRun.projection.lastSeq}</dd>
          <dt>Attempts / envelopes</dt>
          <dd>{sampleRun.attempts} / {sampleRun.events}</dd>
        </dl>
      {/if}
    </section>

    <section class="card">
      <h2>Recent events</h2>
      {#if events.length === 0}
        <p class="muted">No events yet.</p>
      {:else}
        <ol class="events">
          {#each events as event, index (events.length - index)}
            <li><code>{event}</code></li>
          {/each}
        </ol>
      {/if}
    </section>
  {:else if !pollError}
    <p class="muted">Connecting to the Swarm shell…</p>
  {/if}
</main>

<style>
  .shell {
    max-width: 46rem;
    margin: 0 auto;
    padding: 1.5rem 1rem 4rem;
    font-family: system-ui, sans-serif;
    line-height: 1.45;
  }

  header {
    margin-bottom: 1rem;
  }

  h1 {
    font-size: 1.75rem;
    margin: 0 0 0.25rem;
  }

  h2 {
    font-size: 1.05rem;
    margin: 0 0 0.75rem;
    letter-spacing: 0.01em;
  }

  .subtitle,
  .muted {
    color: #cac4d0;
  }

  .subtitle {
    margin: 0;
  }

  .card {
    background: #1d1b20;
    border: 1px solid #322f37;
    border-radius: 0.75rem;
    padding: 1rem;
    margin: 0 0 1rem;
  }

  .banner {
    background: #4a1f24;
    border: 1px solid #8c1d2b;
    border-radius: 0.5rem;
    padding: 0.6rem 0.75rem;
    margin: 0 0 1rem;
    overflow-wrap: anywhere;
  }

  .inline-error {
    color: #ffb4ab;
    margin: 0.75rem 0 0;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    margin-bottom: 0.75rem;
  }

  label {
    font-size: 0.9rem;
    color: #cac4d0;
  }

  input[type="url"],
  input[type="text"] {
    background: #141218;
    color: inherit;
    border: 1px solid #49454f;
    border-radius: 0.5rem;
    padding: 0.55rem 0.65rem;
    font: inherit;
    min-width: 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
    margin: 0.5rem 0 1rem;
  }

  button {
    background: #d0bcff;
    color: #381e72;
    border: none;
    border-radius: 999px;
    padding: 0.5rem 1rem;
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }

  button:disabled {
    opacity: 0.45;
    cursor: default;
  }

  button.ghost {
    background: transparent;
    color: #d0bcff;
    border: 1px solid #49454f;
  }

  .progress-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin-bottom: 0.35rem;
  }

  .phase {
    text-transform: uppercase;
    letter-spacing: 0.06em;
    font-size: 0.8rem;
    color: #d0bcff;
  }

  progress {
    width: 100%;
    height: 0.6rem;
    accent-color: #d0bcff;
    margin-bottom: 0.75rem;
  }

  .facts {
    display: grid;
    grid-template-columns: minmax(8rem, 12rem) 1fr;
    gap: 0.3rem 0.75rem;
    margin: 0 0 0.75rem;
  }

  .facts dt {
    color: #cac4d0;
    font-size: 0.88rem;
  }

  .facts dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  code {
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 0.85em;
    overflow-wrap: anywhere;
  }

  .toggle {
    display: flex;
    gap: 0.55rem;
    align-items: flex-start;
    margin-top: 0.25rem;
  }

  .toggle input {
    width: 1.1rem;
    height: 1.1rem;
    margin-top: 0.15rem;
    accent-color: #d0bcff;
  }

  .events {
    margin: 0;
    padding-left: 1.25rem;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
  }

  @media (max-width: 30rem) {
    .facts {
      grid-template-columns: 1fr;
      gap: 0.1rem;
    }

    .facts dd {
      margin-bottom: 0.45rem;
    }
  }
</style>
