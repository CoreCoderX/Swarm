<script lang="ts">
  import { onMount } from "svelte";
  import { SvelteSet } from "svelte/reactivity";

  import {
    Button,
    Checkbox,
    DataTable,
    IconButton,
    RadioGroup,
    SideSheet,
    TabPanel,
    Tabs,
    TextField,
    type RadioOption,
    type TabItem,
    type TableColumn,
  } from "@swarm/ui";

  import {
    bpsToKib,
    formatBytes,
    formatEta,
    formatPercent,
    formatRatio,
    formatSpeed,
    formatTimestamp,
    kibToBps,
  } from "#lib/format.ts";
  import { formatNumber, t } from "#lib/i18n/index.svelte.ts";
  import {
    describeError,
    getTorrentDetails,
    getTorrentTrackers,
    setFileSelection,
    setTorrentRateLimits,
    setTorrentSeedGoal,
    setTorrentTrackers,
    toAppError,
    type PeerDto_Serialize,
    type SeedGoalDto_Deserialize,
    type TorrentDetailsDto_Serialize,
    type TorrentDto_Serialize,
  } from "#lib/ipc/index.ts";
  import { appearance } from "#lib/state/appearance.svelte.ts";
  import { torrents } from "#lib/state/torrents.svelte.ts";

  import SpeedGraph from "./SpeedGraph.svelte";
  import {
    parseLabelList,
    parseOptionalInteger,
    parseOptionalNumber,
    selectedBytes,
    sortedSelection,
    stateLabelKey,
  } from "./torrentView.ts";

  type DetailTab = "general" | "files" | "peers" | "trackers" | "pieces" | "speed";
  type SeedAction = "pause" | "remove";

  interface Props {
    infoHash: string;
    onclose: () => void;
  }

  const { infoHash, onclose }: Props = $props();
  const idBase = $props.id();

  let activeTab = $state<DetailTab>("general");
  let details = $state<TorrentDetailsDto_Serialize | null>(null);
  let loading = $state(true);
  let loadError = $state("");

  let labelsText = $state("");
  let labelsError = $state("");
  let labelsMessage = $state("");
  let savingLabels = $state(false);

  let seedRatio = $state("");
  let seedTime = $state("");
  let seedAction = $state<SeedAction>("pause");
  let seedErrors = $state<Record<string, string>>({});
  let seedMessage = $state("");
  let savingSeed = $state(false);

  const selectedFiles = new SvelteSet<number>();
  let filesError = $state("");
  let filesMessage = $state("");
  let savingFiles = $state(false);

  let trackerEdits = $state<{ value: string }[]>([]);
  let newTracker = $state("");
  let trackerFieldError = $state("");
  let trackersError = $state("");
  let trackersMessage = $state("");
  let savingTrackers = $state(false);

  let limitDown = $state("");
  let limitUp = $state("");
  let limitErrors = $state<Record<string, string>>({});
  let limitGeneralError = $state("");
  let speedMessage = $state("");
  let savingLimits = $state(false);

  let piecesCanvas: HTMLCanvasElement | undefined = $state();

  const tabs = $derived<TabItem[]>([
    { id: "general", label: t("details.tab.general") },
    { id: "files", label: t("details.tab.files") },
    { id: "peers", label: t("details.tab.peers") },
    { id: "trackers", label: t("details.tab.trackers") },
    { id: "pieces", label: t("details.tab.pieces") },
    { id: "speed", label: t("details.tab.speed") },
  ]);

  const seedActionOptions = $derived<RadioOption[]>([
    { value: "pause", label: t("seeding.action.pause") },
    { value: "remove", label: t("seeding.action.remove") },
  ]);

  const peerColumns = $derived<TableColumn<PeerDto_Serialize>[]>([
    {
      id: "address",
      header: t("details.peers.column.address"),
      cell: (row) => row.address,
      width: "minmax(11rem, 1.5fr)",
    },
    {
      id: "client",
      header: t("details.peers.column.client"),
      cell: (row) => row.clientName ?? t("details.peers.unknown"),
      width: "minmax(8rem, 1fr)",
    },
    {
      id: "connection",
      header: t("details.peers.column.connection"),
      cell: (row) => row.connection ?? t("details.peers.unknown"),
      width: "6.5rem",
    },
    {
      id: "state",
      header: t("details.peers.column.state"),
      cell: (row) => row.state,
      width: "6.5rem",
    },
    {
      id: "downloaded",
      header: t("details.peers.column.downloaded"),
      cell: (row) => formatBytes(row.downloadedBytes),
      numeric: true,
      width: "6.5rem",
    },
    {
      id: "uploaded",
      header: t("details.peers.column.uploaded"),
      cell: (row) => formatBytes(row.uploadedBytes),
      numeric: true,
      width: "6.5rem",
    },
    {
      id: "errors",
      header: t("details.peers.column.errors"),
      cell: (row) => formatNumber(row.errors),
      numeric: true,
      width: "5rem",
    },
  ]);

  const torrent = $derived(details?.torrent ?? null);
  const peerRows = $derived(details?.peers ?? []);
  const isRunning = $derived(
    torrent !== null &&
      (torrent.state === "downloading" ||
        torrent.state === "seeding" ||
        torrent.state === "checking"),
  );
  const allFilesSelected = $derived(
    details !== null && details.files.length > 0 && selectedFiles.size >= details.files.length,
  );
  const filesSummary = $derived(
    details === null
      ? ""
      : t("details.files.summary", {
          selected: selectedFiles.size,
          total: details.files.length,
        }),
  );
  const selectedFileBytes = $derived(
    details === null ? 0 : selectedBytes(details.files, selectedFiles),
  );
  const pieceSummary = $derived.by(() => {
    if (details === null) {
      return "";
    }
    const total = details.pieceMap.totalPieces;
    const have = details.pieceMap.haveCount;
    const percent = total > 0 ? Math.round((have / total) * 100) : 0;
    return t("details.pieces.summary", {
      have: formatNumber(have),
      total: formatNumber(total),
      percent: String(percent),
    });
  });

  function clearFeedback(): void {
    labelsError = "";
    labelsMessage = "";
    seedErrors = {};
    seedMessage = "";
    filesError = "";
    filesMessage = "";
    trackerFieldError = "";
    trackersError = "";
    trackersMessage = "";
    limitErrors = {};
    limitGeneralError = "";
    speedMessage = "";
  }

  function syncSeedFields(row: TorrentDto_Serialize): void {
    seedRatio =
      row.seedGoal.ratio === null || row.seedGoal.ratio === undefined
        ? ""
        : String(row.seedGoal.ratio);
    seedTime =
      row.seedGoal.timeMinutes === null || row.seedGoal.timeMinutes === undefined
        ? ""
        : String(row.seedGoal.timeMinutes);
    seedAction = row.seedGoal.action === "remove" ? "remove" : "pause";
  }

  function syncEditors(result: TorrentDetailsDto_Serialize): void {
    labelsText = result.torrent.labels.join(", ");
    syncSeedFields(result.torrent);
    selectedFiles.clear();
    for (const file of result.files) {
      if (file.selected) {
        selectedFiles.add(file.index);
      }
    }
    trackerEdits = result.trackers.map((value) => ({ value }));
    newTracker = "";
    const limits = result.torrent.rateLimits;
    limitDown =
      limits !== null && limits.downloadBps > 0 ? String(bpsToKib(limits.downloadBps)) : "";
    limitUp = limits !== null && limits.uploadBps > 0 ? String(bpsToKib(limits.uploadBps)) : "";
  }

  async function load(): Promise<void> {
    loading = details === null;
    loadError = "";
    try {
      const result = await getTorrentDetails(infoHash);
      details = result;
      clearFeedback();
      syncEditors(result);
    } catch (caught) {
      loadError = describeError(caught);
    } finally {
      loading = false;
    }
  }

  function updateRow(row: TorrentDto_Serialize): void {
    torrents.upsertLocal(row);
    if (details !== null) {
      details = { ...details, torrent: row };
    }
  }

  function errorInfo(caught: unknown): { field: string | undefined; message: string } {
    const error = toAppError(caught);
    return { field: error.details.field, message: describeError(error) };
  }

  async function applyLabels(): Promise<void> {
    if (savingLabels) {
      return;
    }
    savingLabels = true;
    labelsError = "";
    labelsMessage = "";
    try {
      const labels = parseLabelList(labelsText);
      const row = await torrents.saveLabels(infoHash, labels);
      updateRow(row);
      labelsText = row.labels.join(", ");
      labelsMessage = t("details.general.labelsApplied");
    } catch (caught) {
      labelsError = describeError(caught);
    } finally {
      savingLabels = false;
    }
  }

  async function applySeedGoal(): Promise<void> {
    if (savingSeed) {
      return;
    }
    seedErrors = {};
    seedMessage = "";
    const nextErrors: Record<string, string> = {};
    const ratio = parseOptionalNumber(seedRatio);
    if (ratio === undefined) {
      nextErrors.ratio = t("add.error.ratio");
    }
    const minutes = parseOptionalInteger(seedTime);
    if (minutes === undefined) {
      nextErrors.time_minutes = t("settings.error.invalidInteger");
    }
    if (Object.keys(nextErrors).length > 0) {
      seedErrors = nextErrors;
      return;
    }
    savingSeed = true;
    try {
      const goal: SeedGoalDto_Deserialize = {
        ratio: ratio ?? null,
        timeMinutes: minutes ?? null,
        action: seedAction,
      };
      const row = await setTorrentSeedGoal(infoHash, goal);
      updateRow(row);
      syncSeedFields(row);
      seedMessage = t("seeding.saved");
    } catch (caught) {
      const { field, message } = errorInfo(caught);
      if (field === "ratio" || field === "time_minutes" || field === "action") {
        seedErrors = { [field]: message };
      } else {
        seedErrors = { action: message };
      }
    } finally {
      savingSeed = false;
    }
  }

  async function clearSeedGoal(): Promise<void> {
    if (savingSeed) {
      return;
    }
    savingSeed = true;
    seedErrors = {};
    seedMessage = "";
    try {
      const row = await setTorrentSeedGoal(infoHash, null);
      updateRow(row);
      syncSeedFields(row);
      seedMessage = t("seeding.cleared");
    } catch (caught) {
      seedErrors = { action: describeError(caught) };
    } finally {
      savingSeed = false;
    }
  }

  function toggleFile(index: number, checked: boolean): void {
    if (checked) {
      selectedFiles.add(index);
    } else {
      selectedFiles.delete(index);
    }
    filesError = "";
    filesMessage = "";
  }

  function toggleAllFiles(checked: boolean): void {
    if (details === null) {
      return;
    }
    selectedFiles.clear();
    if (checked) {
      for (const file of details.files) {
        selectedFiles.add(file.index);
      }
    }
    filesError = "";
    filesMessage = "";
  }

  async function applyFileSelection(): Promise<void> {
    if (savingFiles || details === null) {
      return;
    }
    filesError = "";
    filesMessage = "";
    if (selectedFiles.size === 0) {
      filesError = t("error.rule.empty");
      return;
    }
    savingFiles = true;
    try {
      const indices = sortedSelection(selectedFiles);
      const all = indices.length === details.files.length;
      const row = await setFileSelection(infoHash, all ? null : indices);
      torrents.upsertLocal(row);
      details = {
        ...details,
        torrent: row,
        files: details.files.map((file) => ({
          ...file,
          selected: selectedFiles.has(file.index),
        })),
      };
      filesMessage = t("details.files.applied");
    } catch (caught) {
      filesError = describeError(caught);
    } finally {
      savingFiles = false;
    }
  }

  function addTracker(): void {
    const trimmed = newTracker.trim();
    if (trimmed.length === 0) {
      trackerFieldError = t("error.rule.empty");
      return;
    }
    trackerEdits = [...trackerEdits, { value: trimmed }];
    newTracker = "";
    trackerFieldError = "";
    trackersError = "";
    trackersMessage = "";
  }

  function removeTracker(index: number): void {
    trackerEdits = trackerEdits.filter((_entry, position) => position !== index);
    trackersError = "";
    trackersMessage = "";
  }

  function updateTracker(index: number, value: string): void {
    trackerEdits = trackerEdits.map((entry, position) => (position === index ? { value } : entry));
    trackersError = "";
    trackersMessage = "";
  }

  async function saveTrackers(): Promise<void> {
    if (savingTrackers) {
      return;
    }
    savingTrackers = true;
    trackersError = "";
    trackerFieldError = "";
    trackersMessage = "";
    try {
      const row = await setTorrentTrackers(
        infoHash,
        trackerEdits.map((entry) => entry.value),
      );
      torrents.upsertLocal(row);
      const normalized = await getTorrentTrackers(infoHash);
      if (details !== null) {
        details = { ...details, torrent: row, trackers: normalized };
      }
      trackerEdits = normalized.map((value) => ({ value }));
      trackersMessage = t("details.trackers.saved");
    } catch (caught) {
      trackersError = describeError(caught);
    } finally {
      savingTrackers = false;
    }
  }

  async function saveRateLimits(): Promise<void> {
    if (savingLimits) {
      return;
    }
    limitErrors = {};
    limitGeneralError = "";
    speedMessage = "";
    const nextErrors: Record<string, string> = {};
    const downKib = parseOptionalInteger(limitDown);
    if (downKib === undefined) {
      nextErrors.download_bps = t("settings.error.invalidInteger");
    }
    const upKib = parseOptionalInteger(limitUp);
    if (upKib === undefined) {
      nextErrors.upload_bps = t("settings.error.invalidInteger");
    }
    if (Object.keys(nextErrors).length > 0) {
      limitErrors = nextErrors;
      return;
    }
    savingLimits = true;
    try {
      const downBps = kibToBps(downKib ?? 0);
      const upBps = kibToBps(upKib ?? 0);
      const limits =
        downBps === 0 && upBps === 0 ? null : { downloadBps: downBps, uploadBps: upBps };
      const row = await setTorrentRateLimits(infoHash, limits);
      updateRow(row);
      const saved = row.rateLimits;
      limitDown =
        saved !== null && saved.downloadBps > 0 ? String(bpsToKib(saved.downloadBps)) : "";
      limitUp = saved !== null && saved.uploadBps > 0 ? String(bpsToKib(saved.uploadBps)) : "";
      speedMessage = limits === null ? t("details.speed.cleared") : t("details.speed.saved");
    } catch (caught) {
      const { field, message } = errorInfo(caught);
      if (field === "download_bps" || field === "upload_bps") {
        limitErrors = { [field]: message };
      } else {
        limitGeneralError = message;
      }
    } finally {
      savingLimits = false;
    }
  }

  async function clearRateLimits(): Promise<void> {
    if (savingLimits) {
      return;
    }
    savingLimits = true;
    limitErrors = {};
    limitGeneralError = "";
    speedMessage = "";
    try {
      const row = await setTorrentRateLimits(infoHash, null);
      updateRow(row);
      limitDown = "";
      limitUp = "";
      speedMessage = t("details.speed.cleared");
    } catch (caught) {
      limitGeneralError = describeError(caught);
    } finally {
      savingLimits = false;
    }
  }

  function drawPieces(): void {
    if (piecesCanvas === undefined || details === null || !isRunning) {
      return;
    }
    const context = piecesCanvas.getContext("2d");
    if (context === null) {
      return;
    }
    const styles = getComputedStyle(document.documentElement);
    const haveColor = styles.getPropertyValue("--md-sys-color-primary").trim() || "currentColor";
    const missingColor =
      styles.getPropertyValue("--md-sys-color-surface-container-highest").trim() || "transparent";
    const width = 640;
    const height = 180;
    piecesCanvas.width = width;
    piecesCanvas.height = height;
    context.clearRect(0, 0, width, height);
    const map = details.pieceMap;
    const total = map.totalPieces;
    if (total <= 0) {
      context.fillStyle = missingColor;
      context.fillRect(0, 0, width, height);
      return;
    }
    const cols = Math.max(1, Math.ceil(Math.sqrt(total * (width / height))));
    const rows = Math.max(1, Math.ceil(total / cols));
    const cellWidth = width / cols;
    const cellHeight = height / rows;
    for (let index = 0; index < total; index += 1) {
      const col = index % cols;
      const row = Math.floor(index / cols);
      const have = map.pieces[index] === 1;
      context.fillStyle = have ? haveColor : missingColor;
      context.fillRect(
        col * cellWidth,
        row * cellHeight,
        Math.max(1, cellWidth - 0.5),
        Math.max(1, cellHeight - 0.5),
      );
    }
  }

  $effect(() => {
    // Redraw whenever the piece data, canvas mount, running state, or theme changes.
    const _theme = appearance.current.theme;
    const _state = torrent?.state;
    const _map = details?.pieceMap;
    void _theme;
    void _state;
    void _map;
    if (torrent !== null && isRunning) {
      drawPieces();
    }
  });

  onMount(() => {
    void load();
  });
</script>

{#snippet sheetActions()}
  <Button variant="text" icon="refresh" onclick={() => void load()}>
    {t("details.refresh")}
  </Button>
{/snippet}

<SideSheet
  open={true}
  title={t("details.title")}
  closeLabel={t("details.close")}
  {onclose}
  actions={sheetActions}
  class="details-sheet"
>
  <div class="details" data-details-sheet>
    {#if loading}
      <p class="details__state md-typescale-body-medium" role="status" data-details-loading>
        {t("details.loading")}
      </p>
    {:else if loadError.length > 0}
      <div class="details__error-panel" role="alert" data-details-error>
        <p class="md-typescale-body-medium">{loadError || t("details.general.loadError")}</p>
        <Button variant="outlined" icon="refresh" onclick={() => void load()}>
          {t("settings.retry")}
        </Button>
      </div>
    {:else if details !== null && torrent !== null}
      <Tabs
        idBase={`${idBase}-details`}
        label={t("details.tabs.label")}
        {tabs}
        selected={activeTab}
        onselect={(id) => {
          if (
            id === "general" ||
            id === "files" ||
            id === "peers" ||
            id === "trackers" ||
            id === "pieces" ||
            id === "speed"
          ) {
            activeTab = id;
          }
        }}
      />

      <TabPanel idBase={`${idBase}-details`} tabId="general" active={activeTab === "general"}>
        <div class="details__pane" data-tab-pane="general">
          <dl class="details__facts">
            <div class="details__fact details__fact--wide">
              <dt class="md-typescale-label-small">{t("details.general.infoHash")}</dt>
              <dd class="details__hash md-typescale-body-medium" data-detail-hash>
                {torrent.infoHash}
              </dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.state")}</dt>
              <dd class="md-typescale-body-medium" data-detail-state>
                {t(stateLabelKey(torrent.state))}
              </dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.size")}</dt>
              <dd class="md-typescale-body-medium">{formatBytes(torrent.totalBytes)}</dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.progress")}</dt>
              <dd class="md-typescale-body-medium">{formatPercent(torrent.progress)}</dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.ratio")}</dt>
              <dd class="md-typescale-body-medium">{formatRatio(torrent.ratio)}</dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.downloaded")}</dt>
              <dd class="md-typescale-body-medium">{formatBytes(torrent.progressBytes)}</dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.uploaded")}</dt>
              <dd class="md-typescale-body-medium">{formatBytes(torrent.uploadedBytes)}</dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.queuePosition")}</dt>
              <dd class="md-typescale-body-medium">
                {formatNumber(torrent.queuePosition + 1)}
              </dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.tab.speed")}</dt>
              <dd class="md-typescale-body-medium">
                {formatSpeed(torrent.downloadSpeedBps)} / {formatSpeed(torrent.uploadSpeedBps)}
              </dd>
            </div>
            <div class="details__fact">
              <dt class="md-typescale-label-small">{t("details.general.added")}</dt>
              <dd class="md-typescale-body-medium">{formatTimestamp(torrent.addedAtMs)}</dd>
            </div>
            <div class="details__fact details__fact--wide">
              <dt class="md-typescale-label-small">{t("details.general.savePath")}</dt>
              <dd class="md-typescale-body-medium">{torrent.outputFolder}</dd>
            </div>
            {#if torrent.etaSeconds !== null && torrent.etaSeconds !== undefined}
              <div class="details__fact">
                <dt class="md-typescale-label-small">{t("torrents.columns.eta")}</dt>
                <dd class="md-typescale-body-medium">{formatEta(torrent.etaSeconds)}</dd>
              </div>
            {/if}
          </dl>

          <section class="details__section" aria-label={t("details.general.labels")}>
            <div class="details__section-fields">
              <TextField
                label={t("details.general.labels")}
                supportingText={t("details.general.labelsSupporting")}
                errorText={labelsError.length > 0 ? labelsError : undefined}
                value={labelsText}
                oninput={(value) => {
                  labelsText = value;
                  labelsError = "";
                  labelsMessage = "";
                }}
              />
              <div class="details__actions">
                <Button
                  variant="outlined"
                  icon="check"
                  disabled={savingLabels}
                  onclick={() => void applyLabels()}
                >
                  {t("details.general.labelsApply")}
                </Button>
              </div>
              {#if labelsMessage.length > 0}
                <p
                  class="details__message md-typescale-body-small"
                  role="status"
                  data-labels-message
                >
                  {labelsMessage}
                </p>
              {/if}
            </div>
          </section>

          <section class="details__section" aria-label={t("details.general.seedGoalCustom")}>
            <h3 class="details__section-title md-typescale-title-small">
              {t("details.general.seedGoalCustom")}
            </h3>
            <p class="details__hint md-typescale-body-small">
              {t("details.general.seedGoalHint")}
            </p>
            <div class="details__section-fields">
              <TextField
                label={t("seeding.ratio")}
                supportingText={t("seeding.ratioSupporting")}
                errorText={seedErrors.ratio}
                value={seedRatio}
                oninput={(value) => {
                  seedRatio = value;
                  seedErrors = {};
                  seedMessage = "";
                }}
              />
              <TextField
                label={t("seeding.time")}
                supportingText={t("seeding.timeSupporting")}
                errorText={seedErrors.time_minutes}
                value={seedTime}
                oninput={(value) => {
                  seedTime = value;
                  seedErrors = {};
                  seedMessage = "";
                }}
              />
              <RadioGroup
                name={`${idBase}-seed-action`}
                label={t("seeding.action")}
                options={seedActionOptions}
                value={seedAction}
                onchange={(value) => {
                  seedAction = value === "remove" ? "remove" : "pause";
                  seedErrors = {};
                  seedMessage = "";
                }}
              />
              {#if seedErrors.action !== undefined}
                <p class="details__field-error md-typescale-body-small" role="alert">
                  {seedErrors.action}
                </p>
              {/if}
              <div class="details__actions">
                <Button icon="check" disabled={savingSeed} onclick={() => void applySeedGoal()}>
                  {t("details.seedGoal.apply")}
                </Button>
                <Button variant="text" disabled={savingSeed} onclick={() => void clearSeedGoal()}>
                  {t("details.seedGoal.clear")}
                </Button>
              </div>
              {#if seedMessage.length > 0}
                <p class="details__message md-typescale-body-small" role="status" data-seed-message>
                  {seedMessage}
                </p>
              {/if}
            </div>
          </section>
        </div>
      </TabPanel>

      <TabPanel idBase={`${idBase}-details`} tabId="files" active={activeTab === "files"}>
        <div class="details__pane" data-tab-pane="files">
          {#if details.files.length === 0}
            <p class="md-typescale-body-medium">{t("details.files.empty")}</p>
          {:else}
            <p class="details__hint md-typescale-body-small" data-files-summary>
              {filesSummary} · {formatBytes(selectedFileBytes)}
            </p>
            <Checkbox
              checked={allFilesSelected ? true : selectedFiles.size > 0 ? "indeterminate" : false}
              label={t("add.files.selectAll")}
              onchange={toggleAllFiles}
            />
            <div class="details__file-list">
              {#each details.files as file (file.index)}
                <Checkbox
                  checked={selectedFiles.has(file.index)}
                  label={file.path}
                  supportingText={formatBytes(file.length)}
                  onchange={(checked) => toggleFile(file.index, checked)}
                />
              {/each}
            </div>
            {#if filesError.length > 0}
              <p class="details__field-error md-typescale-body-small" role="alert" data-files-error>
                {filesError}
              </p>
            {/if}
            <div class="details__actions">
              <Button icon="check" disabled={savingFiles} onclick={() => void applyFileSelection()}>
                {t("details.files.apply")}
              </Button>
            </div>
            {#if filesMessage.length > 0}
              <p class="details__message md-typescale-body-small" role="status" data-files-message>
                {filesMessage}
              </p>
            {/if}
          {/if}
        </div>
      </TabPanel>

      <TabPanel idBase={`${idBase}-details`} tabId="peers" active={activeTab === "peers"}>
        <div class="details__pane" data-tab-pane="peers">
          <DataTable
            label={t("details.peers.label")}
            columns={peerColumns}
            rows={peerRows}
            rowHeight={40}
            height={300}
            emptyText={t("details.peers.empty")}
          />
        </div>
      </TabPanel>

      <TabPanel idBase={`${idBase}-details`} tabId="trackers" active={activeTab === "trackers"}>
        <div class="details__pane" data-tab-pane="trackers">
          {#if trackerEdits.length === 0}
            <p class="details__hint md-typescale-body-medium">{t("details.trackers.empty")}</p>
          {/if}
          <div class="details__tracker-list">
            {#each trackerEdits as tracker, index (index)}
              <div class="details__tracker-row">
                <TextField
                  label={t("details.trackers.entryLabel", { index: index + 1 })}
                  value={tracker.value}
                  oninput={(value) => updateTracker(index, value)}
                />
                <IconButton
                  icon="delete"
                  label={t("details.trackers.remove", { tracker: tracker.value })}
                  onclick={() => removeTracker(index)}
                />
              </div>
            {/each}
          </div>
          <div class="details__tracker-add">
            <TextField
              label={t("details.trackers.addLabel")}
              value={newTracker}
              errorText={trackerFieldError.length > 0 ? trackerFieldError : undefined}
              oninput={(value) => {
                newTracker = value;
                trackerFieldError = "";
              }}
            />
            <Button variant="outlined" icon="add" onclick={addTracker}>
              {t("details.trackers.add")}
            </Button>
          </div>
          {#if trackersError.length > 0}
            <p
              class="details__field-error md-typescale-body-small"
              role="alert"
              data-trackers-error
            >
              {trackersError}
            </p>
          {/if}
          <div class="details__actions">
            <Button icon="check" disabled={savingTrackers} onclick={() => void saveTrackers()}>
              {t("details.trackers.apply")}
            </Button>
          </div>
          {#if trackersMessage.length > 0}
            <p class="details__message md-typescale-body-small" role="status" data-trackers-message>
              {trackersMessage}
            </p>
          {/if}
        </div>
      </TabPanel>

      <TabPanel idBase={`${idBase}-details`} tabId="pieces" active={activeTab === "pieces"}>
        <div class="details__pane" data-tab-pane="pieces">
          {#if !isRunning}
            <p class="details__hint md-typescale-body-medium" data-pieces-unavailable>
              {t("details.pieces.unavailable")}
            </p>
          {:else}
            <p class="md-typescale-body-medium" data-pieces-summary>{pieceSummary}</p>
            <p class="details__hint md-typescale-body-small">
              {t("details.pieces.pieceLength", {
                size: formatBytes(details.pieceMap.pieceLength),
              })}
            </p>
            <div class="details__pieces-wrap" role="img" aria-label={t("details.pieces.label")}>
              <canvas bind:this={piecesCanvas} class="details__pieces-canvas"></canvas>
            </div>
            <div class="details__legend md-typescale-body-small">
              <span class="details__legend-item">
                <span class="details__swatch details__swatch--have" aria-hidden="true"></span>
                {t("details.pieces.have")}
              </span>
              <span class="details__legend-item">
                <span class="details__swatch details__swatch--missing" aria-hidden="true"></span>
                {t("details.pieces.missing")}
              </span>
            </div>
          {/if}
        </div>
      </TabPanel>

      <TabPanel idBase={`${idBase}-details`} tabId="speed" active={activeTab === "speed"}>
        <div class="details__pane" data-tab-pane="speed">
          <SpeedGraph
            points={details.speedHistory}
            label={t("details.speed.graphLabel")}
            legendDownload={t("torrents.stats.legendDownload")}
            legendUpload={t("torrents.stats.legendUpload")}
            emptyText={t("details.speed.empty")}
          />
          <section class="details__section" aria-label={t("details.speed.limitsTitle")}>
            <h3 class="details__section-title md-typescale-title-small">
              {t("details.speed.limitsTitle")}
            </h3>
            <p class="details__hint md-typescale-body-small">
              {t("details.speed.limitsHint")}
            </p>
            <div class="details__section-fields">
              <TextField
                label={t("details.speed.downloadLabel")}
                errorText={limitErrors.download_bps}
                value={limitDown}
                oninput={(value) => {
                  limitDown = value;
                  limitErrors = {};
                  limitGeneralError = "";
                  speedMessage = "";
                }}
              />
              <TextField
                label={t("details.speed.uploadLabel")}
                errorText={limitErrors.upload_bps}
                value={limitUp}
                oninput={(value) => {
                  limitUp = value;
                  limitErrors = {};
                  limitGeneralError = "";
                  speedMessage = "";
                }}
              />
              {#if limitGeneralError.length > 0}
                <p class="details__field-error md-typescale-body-small" role="alert">
                  {limitGeneralError}
                </p>
              {/if}
              <div class="details__actions">
                <Button icon="check" disabled={savingLimits} onclick={() => void saveRateLimits()}>
                  {t("details.speed.apply")}
                </Button>
                <Button
                  variant="text"
                  disabled={savingLimits}
                  onclick={() => void clearRateLimits()}
                >
                  {t("details.speed.clear")}
                </Button>
              </div>
              {#if speedMessage.length > 0}
                <p
                  class="details__message md-typescale-body-small"
                  role="status"
                  data-speed-message
                >
                  {speedMessage}
                </p>
              {/if}
            </div>
          </section>
        </div>
      </TabPanel>
    {/if}
  </div>
</SideSheet>

<style>
  .details {
    display: grid;
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  .details__state,
  .details__hint,
  .details__message,
  .details__section-title,
  .details__field-error {
    margin: 0;
  }

  .details__hint {
    color: var(--md-sys-color-on-surface-variant);
  }

  .details__error-panel {
    display: grid;
    justify-items: start;
    gap: var(--md-sys-space-3);
    padding: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-error-container);
    color: var(--md-sys-color-on-error-container);
  }

  .details__error-panel p {
    margin: 0;
  }

  .details__pane {
    display: grid;
    gap: var(--md-sys-space-4);
    min-width: 0;
  }

  .details__facts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 9rem), 1fr));
    gap: var(--md-sys-space-3);
    margin: 0;
  }

  .details__fact {
    display: grid;
    gap: var(--md-sys-space-1);
    min-width: 0;
  }

  .details__fact--wide {
    grid-column: 1 / -1;
  }

  .details__fact dt {
    color: var(--md-sys-color-on-surface-variant);
  }

  .details__fact dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .details__hash {
    font-family: ui-monospace, monospace;
  }

  .details__section {
    display: grid;
    gap: var(--md-sys-space-2);
    padding: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container);
  }

  .details__section-fields {
    display: grid;
    gap: var(--md-sys-space-3);
  }

  .details__actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-2);
  }

  .details__message {
    color: var(--md-sys-color-primary);
  }

  .details__field-error {
    color: var(--md-sys-color-error);
  }

  .details__file-list {
    display: grid;
    gap: var(--md-sys-space-1);
    max-height: 16rem;
    overflow-y: auto;
    padding: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container);
  }

  .details__tracker-list {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .details__tracker-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--md-sys-space-2);
  }

  .details__tracker-add {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: start;
    gap: var(--md-sys-space-2);
  }

  .details__pieces-wrap {
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container);
  }

  .details__pieces-canvas {
    display: block;
    width: 100%;
    height: 11.25rem;
    border-radius: var(--md-sys-shape-corner-small);
  }

  .details__legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-4);
    color: var(--md-sys-color-on-surface-variant);
  }

  .details__legend-item {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-2);
  }

  .details__swatch {
    width: 0.875rem;
    height: 0.875rem;
    border-radius: var(--md-sys-shape-corner-extra-small);
  }

  .details__swatch--have {
    background: var(--md-sys-color-primary);
  }

  .details__swatch--missing {
    background: var(--md-sys-color-surface-container-highest);
  }
</style>
