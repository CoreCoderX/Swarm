<script lang="ts">
  import { onMount } from "svelte";

  import {
    Button,
    Card,
    Chip,
    DataTable,
    IconButton,
    Menu,
    SearchBar,
    type IconName,
    type MenuItem,
    type TableColumn,
  } from "@swarm/ui";

  import AdaptiveDialog from "#lib/components/AdaptiveDialog.svelte";
  import { formatBytes, formatEta, formatPercent, formatRatio, formatSpeed } from "#lib/format.ts";
  import { formatNumber, t, type MessageKey } from "#lib/i18n/index.svelte.ts";
  import { toAppError, type TorrentDto_Serialize } from "#lib/ipc/index.ts";
  import { viewport } from "#lib/layout/viewport.svelte.ts";
  import { errorToasts } from "#lib/state/errors.svelte.ts";
  import { externalSources } from "#lib/state/externalSources.svelte.ts";
  import { torrents } from "#lib/state/torrents.svelte.ts";

  import AddTorrentDialog from "./AddTorrentDialog.svelte";
  import CreateTorrentDialog from "./CreateTorrentDialog.svelte";
  import LabelDialog from "./LabelDialog.svelte";
  import SpeedGraph from "./SpeedGraph.svelte";
  import TorrentDetailsSheet from "./TorrentDetailsSheet.svelte";
  import {
    COMPACT_OVERFLOW_ACTIONS,
    TORRENT_STATE_FILTERS,
    classifyTorrentSource,
    compactOverflowMenu,
    filterTorrents,
    stateLabelKey,
    torrentActionEnabled,
    torrentTableColumns,
    type CompactOverflowActionId,
  } from "./torrentView.ts";

  type AddMode = "file" | "magnet" | "url";
  interface AddInitial {
    readonly mode?: AddMode;
    readonly source?: string;
    readonly file?: { readonly name: string; readonly bytes: number[] };
  }

  const MAX_TORRENT_BYTES = 16 * 1024 * 1024;

  let query = $state("");
  let stateFilter = $state<string | null>(null);
  let labelFilter = $state<string | null>(null);
  let addOpen = $state(false);
  let addInitial = $state<AddInitial | undefined>(undefined);
  let addSession = $state(0);
  let createOpen = $state(false);
  let detailsHash = $state<string | null>(null);
  let labelHash = $state<string | null>(null);
  let removeHash = $state<string | null>(null);
  let dragActive = $state(false);
  let removeBusy = $state(false);
  let tableHeight = $state(460);
  let lastAnnounced = $state("");
  let visibleStart = $state(0);
  let visibleEnd = $state(0);
  let rangeReported = $state(false);
  let overflowOpen = $state(false);
  let overflowTrigger = $state<HTMLElement | null>(null);

  const compact = $derived(viewport.size === "compact");
  const filteredRows = $derived(filterTorrents(torrents.rows, query, stateFilter, labelFilter));
  const selected = $derived(torrents.selected);
  const selectedIndex = $derived(
    selected === undefined
      ? null
      : filteredRows.findIndex((row) => row.infoHash === selected.infoHash),
  );
  const queueIndex = $derived(
    selected === undefined
      ? -1
      : torrents.rows.findIndex((row) => row.infoHash === selected.infoHash),
  );
  const selectionLabel = $derived(
    selected === undefined
      ? t("torrents.row.none")
      : t("torrents.row.selected", { name: selected.name }),
  );
  const stats = $derived(torrents.stats);
  const history = $derived(stats?.history ?? []);
  const listEmptyText = $derived(
    torrents.rows.length === 0 ? t("torrents.list.empty") : t("torrents.list.emptyFiltered"),
  );
  const removeTarget = $derived(
    removeHash === null ? undefined : torrents.rows.find((row) => row.infoHash === removeHash),
  );
  const labelTarget = $derived(
    labelHash === null ? undefined : torrents.rows.find((row) => row.infoHash === labelHash),
  );

  const stateFilters = $derived([
    { id: TORRENT_STATE_FILTERS[0], label: t("torrents.filter.downloading") },
    { id: TORRENT_STATE_FILTERS[1], label: t("torrents.filter.seeding") },
    { id: TORRENT_STATE_FILTERS[2], label: t("torrents.filter.paused") },
    { id: TORRENT_STATE_FILTERS[3], label: t("torrents.filter.queued") },
    { id: TORRENT_STATE_FILTERS[4], label: t("torrents.filter.failed") },
    { id: TORRENT_STATE_FILTERS[5], label: t("torrents.filter.checking") },
  ]);

  const allColumns = $derived<TableColumn<TorrentDto_Serialize>[]>([
    {
      id: "name",
      header: t("torrents.columns.name"),
      cell: (row) => row.name,
      width: "minmax(10rem, 2fr)",
    },
    {
      id: "status",
      header: t("torrents.columns.status"),
      cell: (row) => t(stateLabelKey(row.state)),
      width: "7.5rem",
    },
    {
      id: "progress",
      header: t("torrents.columns.progress"),
      cell: (row) => formatPercent(row.progress),
      numeric: true,
      width: "6rem",
    },
    {
      id: "size",
      header: t("torrents.columns.size"),
      cell: (row) => formatBytes(row.totalBytes),
      numeric: true,
      width: "6.5rem",
    },
    {
      id: "download",
      header: t("torrents.columns.download"),
      cell: (row) => formatSpeed(row.downloadSpeedBps),
      numeric: true,
      width: "7.5rem",
    },
    {
      id: "upload",
      header: t("torrents.columns.upload"),
      cell: (row) => formatSpeed(row.uploadSpeedBps),
      numeric: true,
      width: "7.5rem",
    },
    {
      id: "eta",
      header: t("torrents.columns.eta"),
      cell: (row) => formatEta(row.etaSeconds),
      numeric: true,
      width: "7.75rem",
    },
    {
      id: "ratio",
      header: t("torrents.columns.ratio"),
      cell: (row) => formatRatio(row.ratio),
      numeric: true,
      width: "5rem",
    },
    {
      id: "labels",
      header: t("torrents.columns.labels"),
      cell: (row) => (row.labels.length > 0 ? row.labels.join(", ") : "—"),
      width: "8.25rem",
    },
  ]);
  const columns = $derived(torrentTableColumns(allColumns, compact));

  const OVERFLOW_LABEL_KEYS: Record<CompactOverflowActionId, MessageKey> = {
    forceStart: "torrents.actions.forceStart",
    recheck: "torrents.actions.recheck",
    labels: "torrents.columns.labels",
    moveUp: "torrents.actions.moveUp",
    moveDown: "torrents.actions.moveDown",
    remove: "torrents.actions.remove",
  };
  const OVERFLOW_ICONS: Record<CompactOverflowActionId, IconName> = {
    forceStart: "play_arrow",
    recheck: "refresh",
    labels: "star",
    moveUp: "expand_less",
    moveDown: "expand_more",
    remove: "delete",
  };
  const overflowItems = $derived<MenuItem[]>(
    compactOverflowMenu(selected, queueIndex, torrents.rows.length).flatMap((entry) => {
      const item: MenuItem = {
        id: entry.id,
        label: t(OVERFLOW_LABEL_KEYS[entry.id]),
        icon: OVERFLOW_ICONS[entry.id],
        disabled: !entry.enabled,
        danger: entry.id === "remove",
      };
      return entry.id === "remove"
        ? [{ id: "overflow-divider", label: "", kind: "divider" }, item]
        : [item];
    }),
  );

  $effect(() => {
    if (!compact) {
      overflowOpen = false;
    }
  });

  function updateTableHeight(): void {
    if (typeof window === "undefined") {
      tableHeight = 460;
      return;
    }
    tableHeight = Math.max(220, Math.min(460, window.innerHeight - 440));
  }

  function modalOpen(): boolean {
    return (
      addOpen || createOpen || detailsHash !== null || labelHash !== null || removeHash !== null
    );
  }

  function openAdd(initial?: AddInitial): void {
    addInitial = initial;
    addOpen = true;
    addSession += 1;
  }

  $effect(() => {
    if (!rangeReported) {
      return;
    }
    const hashes: string[] = [];
    const end = Math.min(visibleEnd, filteredRows.length);
    for (let index = Math.max(0, visibleStart); index < end; index += 1) {
      const row = filteredRows[index];
      if (row !== undefined) {
        hashes.push(row.infoHash);
      }
    }
    // Open overlays and the selected row stay live even when scrolled away.
    for (const hash of [torrents.selectedHash, detailsHash, labelHash, removeHash]) {
      if (hash !== null) {
        hashes.push(hash);
      }
    }
    torrents.setViewport(hashes);
  });

  $effect(() => {
    const source = externalSources.next;
    if (source === undefined || modalOpen()) {
      return;
    }
    externalSources.shift();
    if (source.kind === "magnet") {
      openAdd({ mode: "magnet", source: source.text });
    } else if (source.fileName !== null && source.fileBytes !== null) {
      openAdd({ mode: "file", file: { name: source.fileName, bytes: source.fileBytes } });
    }
  });

  function closeAdd(): void {
    addOpen = false;
    addInitial = undefined;
  }

  function announce(message: string): void {
    // Repeating the same text is re-announced by clearing then setting.
    if (message === lastAnnounced) {
      torrents.announce("");
    }
    lastAnnounced = message;
    torrents.announce(message);
  }

  function handleAdded(row: TorrentDto_Serialize): void {
    addOpen = false;
    createOpen = false;
    addInitial = undefined;
    torrents.upsertLocal(row);
    torrents.select(row.infoHash);
    announce(t("torrents.status.added", { name: row.name }));
    void torrents.refreshSideData();
  }

  async function runAction(action: () => Promise<unknown>, message: string): Promise<void> {
    try {
      await action();
      announce(message);
    } catch (caught) {
      errorToasts.push(toAppError(caught));
    }
  }

  function pauseSelected(): void {
    const row = selected;
    if (row === undefined) {
      return;
    }
    void runAction(
      () => torrents.pause(row.infoHash),
      t("torrents.status.paused", { name: row.name }),
    );
  }

  function resumeSelected(): void {
    const row = selected;
    if (row === undefined) {
      return;
    }
    void runAction(
      () => torrents.resume(row.infoHash),
      t("torrents.status.resumed", { name: row.name }),
    );
  }

  function forceStartSelected(): void {
    const row = selected;
    if (row === undefined) {
      return;
    }
    void runAction(
      () => torrents.forceStart(row.infoHash),
      t("torrents.status.forceStarted", { name: row.name }),
    );
  }

  function recheckSelected(): void {
    const row = selected;
    if (row === undefined) {
      return;
    }
    void runAction(
      () => torrents.recheck(row.infoHash),
      t("torrents.status.rechecked", { name: row.name }),
    );
  }

  function moveSelected(delta: -1 | 1): void {
    const row = selected;
    if (row === undefined) {
      return;
    }
    void (async () => {
      try {
        const moved = await torrents.moveQueue(row.infoHash, delta);
        if (moved) {
          announce(t("torrents.status.queueReordered"));
        }
      } catch (caught) {
        errorToasts.push(toAppError(caught));
      }
    })();
  }

  async function confirmRemove(deleteFiles: boolean): Promise<void> {
    const row = removeTarget;
    if (row === undefined || removeBusy) {
      return;
    }
    removeBusy = true;
    try {
      await torrents.remove(row.infoHash, deleteFiles);
      removeHash = null;
      announce(t("torrents.status.removed", { name: row.name }));
    } catch (caught) {
      errorToasts.push(toAppError(caught));
    } finally {
      removeBusy = false;
    }
  }

  function openDetails(row: TorrentDto_Serialize): void {
    torrents.select(row.infoHash);
    detailsHash = row.infoHash;
  }

  function isCompactOverflowAction(id: string): id is CompactOverflowActionId {
    return (COMPACT_OVERFLOW_ACTIONS as readonly string[]).includes(id);
  }

  function runCompactAction(id: CompactOverflowActionId): void {
    switch (id) {
      case "forceStart":
        forceStartSelected();
        break;
      case "recheck":
        recheckSelected();
        break;
      case "labels":
        if (selected !== undefined) {
          labelHash = selected.infoHash;
        }
        break;
      case "moveUp":
        moveSelected(-1);
        break;
      case "moveDown":
        moveSelected(1);
        break;
      case "remove":
        if (selected !== undefined) {
          removeHash = selected.infoHash;
        }
        break;
    }
  }

  function handleOverflowSelect(item: MenuItem): void {
    if (isCompactOverflowAction(item.id)) {
      runCompactAction(item.id);
    }
  }

  function hasAcceptedDrag(data: DataTransfer | null): boolean {
    if (data === null) {
      return false;
    }
    if (data.files.length > 0) {
      return true;
    }
    const types = Array.from(data.types ?? []);
    return (
      types.includes("Files") || types.includes("text/uri-list") || types.includes("text/plain")
    );
  }

  async function handleDrop(event: DragEvent): Promise<void> {
    dragActive = false;
    if (modalOpen()) {
      return;
    }
    const data = event.dataTransfer;
    if (data === null) {
      return;
    }
    const files = Array.from(data.files).filter((file) =>
      file.name.toLowerCase().endsWith(".torrent"),
    );
    if (files.length > 0) {
      const file = files[0];
      if (file === undefined) {
        return;
      }
      if (file.size > MAX_TORRENT_BYTES) {
        errorToasts.push(
          toAppError({
            code: "invalid_request",
            message_key: "error.ipc.invalid_request",
            details: { field: "file", rule: "too_large" },
          }),
        );
        return;
      }
      try {
        const buffer = await file.arrayBuffer();
        openAdd({
          mode: "file",
          file: { name: file.name, bytes: Array.from(new Uint8Array(buffer)) },
        });
        if (files.length > 1) {
          announce(t("torrents.files.dropped", { count: files.length }));
        }
      } catch (caught) {
        errorToasts.push(toAppError(caught));
      }
      return;
    }
    const text = data.getData("text/uri-list") || data.getData("text/plain");
    for (const line of text.split(/\r?\n/u)) {
      const trimmed = line.trim();
      if (trimmed.length === 0 || trimmed.startsWith("#")) {
        continue;
      }
      const classified = classifyTorrentSource(trimmed);
      if (classified !== null) {
        openAdd({ mode: classified.mode, source: classified.source });
        return;
      }
    }
  }

  function handlePaste(event: ClipboardEvent): void {
    if (modalOpen()) {
      return;
    }
    const target = event.target;
    if (
      target instanceof HTMLElement &&
      target.closest("input, textarea, [contenteditable='true']") !== null
    ) {
      return;
    }
    const text = event.clipboardData?.getData("text/plain") ?? "";
    const classified = classifyTorrentSource(text);
    if (classified !== null) {
      event.preventDefault();
      openAdd({ mode: classified.mode, source: classified.source });
    }
  }

  onMount(() => {
    void torrents.start();
    updateTableHeight();

    const handleDragEnter = (event: DragEvent): void => {
      if (modalOpen() || !hasAcceptedDrag(event.dataTransfer)) {
        return;
      }
      event.preventDefault();
      dragActive = true;
    };
    const handleDragOver = (event: DragEvent): void => {
      if (modalOpen() || !hasAcceptedDrag(event.dataTransfer)) {
        return;
      }
      event.preventDefault();
      if (event.dataTransfer !== null) {
        event.dataTransfer.dropEffect = "copy";
      }
      if (!dragActive) {
        dragActive = true;
      }
    };
    const handleDragLeave = (event: DragEvent): void => {
      if (event.relatedTarget === null) {
        dragActive = false;
      }
    };
    const handleDropEvent = (event: DragEvent): void => {
      event.preventDefault();
      void handleDrop(event);
    };
    const handlePasteEvent = (event: Event): void => {
      handlePaste(event as ClipboardEvent);
    };
    const handleResize = (): void => {
      updateTableHeight();
    };

    window.addEventListener("dragenter", handleDragEnter);
    window.addEventListener("dragover", handleDragOver);
    window.addEventListener("dragleave", handleDragLeave);
    window.addEventListener("drop", handleDropEvent);
    window.addEventListener("paste", handlePasteEvent);
    window.addEventListener("resize", handleResize);
    return () => {
      window.removeEventListener("dragenter", handleDragEnter);
      window.removeEventListener("dragover", handleDragOver);
      window.removeEventListener("dragleave", handleDragLeave);
      window.removeEventListener("drop", handleDropEvent);
      window.removeEventListener("paste", handlePasteEvent);
      window.removeEventListener("resize", handleResize);
      torrents.stop();
    };
  });
</script>

{#snippet removeActions()}
  <Button
    variant="text"
    disabled={removeBusy}
    onclick={() => {
      removeHash = null;
    }}
  >
    {t("torrents.remove.cancel")}
  </Button>
  <Button variant="outlined" disabled={removeBusy} onclick={() => void confirmRemove(false)}>
    {t("torrents.remove.keep")}
  </Button>
  <Button disabled={removeBusy} onclick={() => void confirmRemove(true)}>
    {t("torrents.remove.delete")}
  </Button>
{/snippet}

<div class="torrents" data-torrents data-selected={selected?.infoHash ?? ""}>
  <Card variant="outlined" class="torrents__stats">
    <div class="torrents__stats-body">
      <div class="torrents__stats-facts">
        <h2 class="torrents__stats-title md-typescale-title-small">
          {t("torrents.stats.label")}
        </h2>
        <dl class="torrents__stat-grid">
          <div class="torrents__stat">
            <dt class="md-typescale-label-small">{t("torrents.stats.download")}</dt>
            <dd class="md-typescale-title-medium md-numeric" data-stat="download">
              {formatSpeed(stats?.downloadBps ?? 0)}
            </dd>
          </div>
          <div class="torrents__stat">
            <dt class="md-typescale-label-small">{t("torrents.stats.upload")}</dt>
            <dd class="md-typescale-title-medium md-numeric" data-stat="upload">
              {formatSpeed(stats?.uploadBps ?? 0)}
            </dd>
          </div>
          <div class="torrents__stat">
            <dt class="md-typescale-label-small">{t("torrents.stats.downloading")}</dt>
            <dd class="md-typescale-body-medium md-numeric" data-stat="downloading">
              {stats?.downloading ?? 0}
            </dd>
          </div>
          <div class="torrents__stat">
            <dt class="md-typescale-label-small">{t("torrents.stats.seeding")}</dt>
            <dd class="md-typescale-body-medium md-numeric" data-stat="seeding">
              {stats?.seeding ?? 0}
            </dd>
          </div>
          <div class="torrents__stat">
            <dt class="md-typescale-label-small">{t("torrents.stats.paused")}</dt>
            <dd class="md-typescale-body-medium md-numeric" data-stat="paused">
              {stats?.paused ?? 0}
            </dd>
          </div>
          <div class="torrents__stat">
            <dt class="md-typescale-label-small">{t("torrents.stats.queued")}</dt>
            <dd class="md-typescale-body-medium md-numeric" data-stat="queued">
              {stats?.queued ?? 0}
            </dd>
          </div>
          <div class="torrents__stat">
            <dt class="md-typescale-label-small">{t("torrents.stats.total")}</dt>
            <dd class="md-typescale-body-medium md-numeric" data-stat="total">
              {formatNumber(stats?.torrentCount ?? torrents.rows.length)}
            </dd>
          </div>
        </dl>
      </div>
      <div class="torrents__stats-graph">
        <SpeedGraph
          points={history}
          label={t("torrents.stats.graphLabel")}
          legendDownload={t("torrents.stats.legendDownload")}
          legendUpload={t("torrents.stats.legendUpload")}
        />
      </div>
    </div>
  </Card>

  <div class="torrents__search-row">
    <div class="torrents__search">
      <SearchBar
        value={query}
        label={t("torrents.search.label")}
        placeholder={t("torrents.search.placeholder")}
        clearLabel={t("torrents.search.clear")}
        oninput={(value) => {
          query = value;
        }}
        onclear={() => {
          query = "";
        }}
      />
    </div>
    <div class="torrents__primary-actions">
      <Button icon="add" onclick={() => openAdd()}>{t("torrents.actions.add")}</Button>
      <Button variant="tonal" icon="upload" onclick={() => (createOpen = true)}>
        {t("torrents.actions.create")}
      </Button>
    </div>
  </div>

  <div class="torrents__filters" role="group" aria-label={t("torrents.filter.label")}>
    <Chip
      label={t("torrents.filter.all")}
      variant="filter"
      selected={stateFilter === null && labelFilter === null}
      onclick={() => {
        stateFilter = null;
        labelFilter = null;
      }}
    />
    {#each stateFilters as option (option.id)}
      <Chip
        label={option.label}
        variant="filter"
        selected={stateFilter === option.id}
        onclick={() => {
          stateFilter = stateFilter === option.id ? null : option.id;
        }}
      />
    {/each}
  </div>

  {#if torrents.labels.length > 0}
    <div class="torrents__filters" role="group" aria-label={t("torrents.columns.labels")}>
      {#each torrents.labels as label (label.name)}
        <Chip
          label={t("torrents.filter.labelPrefix", { label: label.name })}
          variant="filter"
          selected={labelFilter === label.name}
          onclick={() => {
            labelFilter = labelFilter === label.name ? null : label.name;
          }}
        />
      {/each}
    </div>
  {/if}

  <div class="torrents__selection-row">
    <p class="torrents__selection md-typescale-body-medium" data-selection-label>
      {selectionLabel}
    </p>
    <div class="torrents__actions" role="toolbar" aria-label={t("torrents.actions.label")}>
      {#if compact}
        <Button
          variant="text"
          size="sm"
          icon="pause"
          disabled={!torrentActionEnabled("pause", selected, queueIndex, torrents.rows.length)}
          onclick={pauseSelected}
        >
          {t("torrents.actions.pause")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="play_arrow"
          disabled={!torrentActionEnabled("resume", selected, queueIndex, torrents.rows.length)}
          onclick={resumeSelected}
        >
          {t("torrents.actions.resume")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="info"
          disabled={!torrentActionEnabled("details", selected, queueIndex, torrents.rows.length)}
          onclick={() => {
            if (selected !== undefined) {
              detailsHash = selected.infoHash;
            }
          }}
        >
          {t("torrents.actions.details")}
        </Button>
        <span class="torrents__overflow-anchor" bind:this={overflowTrigger}>
          <IconButton
            icon="more_vert"
            label={t("torrents.actions.more")}
            hasPopup="menu"
            expanded={overflowOpen}
            onclick={() => {
              overflowOpen = !overflowOpen;
            }}
          />
        </span>
      {:else}
        <Button
          variant="text"
          size="sm"
          icon="pause"
          disabled={selected === undefined || selected.state === "paused"}
          onclick={pauseSelected}
        >
          {t("torrents.actions.pause")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="play_arrow"
          disabled={selected === undefined ||
            selected.state === "downloading" ||
            selected.state === "seeding" ||
            selected.state === "checking"}
          onclick={resumeSelected}
        >
          {t("torrents.actions.resume")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="play_arrow"
          disabled={selected === undefined || selected.forceStart}
          onclick={forceStartSelected}
        >
          {t("torrents.actions.forceStart")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="refresh"
          disabled={selected === undefined}
          onclick={recheckSelected}
        >
          {t("torrents.actions.recheck")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="info"
          disabled={selected === undefined}
          onclick={() => {
            if (selected !== undefined) {
              detailsHash = selected.infoHash;
            }
          }}
        >
          {t("torrents.actions.details")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="star"
          disabled={selected === undefined}
          onclick={() => {
            if (selected !== undefined) {
              labelHash = selected.infoHash;
            }
          }}
        >
          {t("torrents.columns.labels")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="expand_less"
          disabled={selected === undefined || queueIndex <= 0}
          onclick={() => moveSelected(-1)}
        >
          {t("torrents.actions.moveUp")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="expand_more"
          disabled={selected === undefined ||
            queueIndex < 0 ||
            queueIndex >= torrents.rows.length - 1}
          onclick={() => moveSelected(1)}
        >
          {t("torrents.actions.moveDown")}
        </Button>
        <Button
          variant="text"
          size="sm"
          icon="delete"
          disabled={selected === undefined}
          onclick={() => {
            if (selected !== undefined) {
              removeHash = selected.infoHash;
            }
          }}
        >
          {t("torrents.actions.remove")}
        </Button>
      {/if}
      <Menu
        open={compact && overflowOpen}
        items={overflowItems}
        label={t("torrents.actions.menu")}
        placement="bottom-end"
        owner={overflowTrigger ?? null}
        onclose={() => {
          overflowOpen = false;
        }}
        onselect={handleOverflowSelect}
      />
    </div>
  </div>

  <div class="torrents__table" data-torrents-table>
    <DataTable
      label={t("torrents.list.label")}
      {columns}
      rows={filteredRows}
      rowHeight={44}
      height={tableHeight}
      {selectedIndex}
      emptyText={listEmptyText}
      onrangechange={(start, end) => {
        visibleStart = start;
        visibleEnd = end;
        rangeReported = true;
      }}
      onrowselect={(row) => {
        torrents.select(row.infoHash);
      }}
      onrowactivate={(row) => {
        openDetails(row);
      }}
    />
  </div>

  <div class="torrents__status-row">
    <p
      class="torrents__status md-typescale-body-small"
      role="status"
      aria-live="polite"
      data-torrent-status
    >
      {torrents.status}
    </p>
    <p class="torrents__paste-hint md-typescale-body-small">{t("torrents.paste.hint")}</p>
  </div>

  {#if dragActive}
    <div class="torrents__drop" data-drop-overlay>
      <div class="torrents__drop-card">
        <p class="md-typescale-title-medium">{t("torrents.drop.active")}</p>
        <p class="md-typescale-body-medium">{t("torrents.drop.hint")}</p>
      </div>
    </div>
  {/if}
</div>

{#if addOpen}
  {#key addSession}
    <AddTorrentDialog initial={addInitial} onclose={closeAdd} onadded={handleAdded} />
  {/key}
{/if}

{#if createOpen}
  <CreateTorrentDialog
    onclose={() => {
      createOpen = false;
    }}
    onadded={handleAdded}
  />
{/if}

{#if detailsHash !== null}
  {#key detailsHash}
    <TorrentDetailsSheet
      infoHash={detailsHash}
      onclose={() => {
        detailsHash = null;
      }}
    />
  {/key}
{/if}

{#if labelTarget !== undefined}
  <LabelDialog
    row={labelTarget}
    onclose={() => {
      labelHash = null;
    }}
    onupdated={(row) => {
      labelHash = null;
      announce(t("torrents.status.labelsUpdated", { name: row.name }));
    }}
  />
{/if}

{#if removeTarget !== undefined}
  <AdaptiveDialog
    open={true}
    title={t("torrents.remove.title")}
    closeLabel={t("torrents.remove.cancel")}
    onclose={() => {
      removeHash = null;
    }}
    actions={removeActions}
    role="alertdialog"
  >
    <p class="torrents__remove-body md-typescale-body-medium">
      {t("torrents.remove.body", { name: removeTarget.name })}
    </p>
  </AdaptiveDialog>
{/if}

<style>
  .torrents {
    display: grid;
    gap: var(--md-sys-space-3);
    min-width: 0;
  }

  .torrents__stats-body {
    display: grid;
    grid-template-columns: minmax(0, 1.35fr) minmax(14rem, 1fr);
    gap: var(--md-sys-space-4);
    align-items: center;
  }

  .torrents__stats-facts {
    display: grid;
    gap: var(--md-sys-space-2);
    min-width: 0;
  }

  .torrents__stats-title {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
  }

  .torrents__stat-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 5.5rem), 1fr));
    gap: var(--md-sys-space-2) var(--md-sys-space-4);
    margin: 0;
  }

  .torrents__stat {
    display: grid;
    gap: var(--md-sys-space-1);
    min-width: 0;
  }

  .torrents__stat dt {
    color: var(--md-sys-color-on-surface-variant);
  }

  .torrents__stat dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .torrents__stats-graph {
    min-width: 0;
  }

  .torrents__search-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .torrents__search {
    flex: 1 1 18rem;
    min-width: 0;
  }

  .torrents__search :global(.search-bar) {
    width: 100%;
    box-sizing: border-box;
  }

  .torrents__primary-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-2);
  }

  .torrents__filters {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-2);
  }

  .torrents__selection-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--md-sys-space-2);
  }

  .torrents__selection {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }

  .torrents__actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-1);
  }

  .torrents__overflow-anchor {
    display: inline-flex;
  }

  .torrents__table {
    min-width: 0;
  }

  .torrents__status-row {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--md-sys-space-2);
    min-height: 1.25rem;
  }

  .torrents__status,
  .torrents__paste-hint {
    margin: 0;
  }

  .torrents__status {
    color: var(--md-sys-color-primary);
  }

  .torrents__paste-hint {
    color: var(--md-sys-color-on-surface-variant);
  }

  .torrents__drop {
    position: fixed;
    inset: 0;
    z-index: 55;
    display: grid;
    place-items: center;
    padding: var(--md-sys-space-5);
    background: color-mix(in srgb, var(--md-sys-color-primary) 18%, transparent);
    pointer-events: none;
  }

  .torrents__drop-card {
    display: grid;
    gap: var(--md-sys-space-2);
    max-width: 26rem;
    padding: var(--md-sys-space-6);
    border: var(--md-comp-outline-width) dashed var(--md-sys-color-primary);
    border-radius: var(--md-sys-shape-corner-large);
    background: var(--md-sys-color-surface-container-high);
    color: var(--md-sys-color-on-surface);
    text-align: center;
    box-shadow: var(--md-sys-elevation-level2);
  }

  .torrents__drop-card p {
    margin: 0;
  }

  .torrents__remove-body {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
  }

  @media (max-width: 56rem) {
    .torrents__stats-body {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
