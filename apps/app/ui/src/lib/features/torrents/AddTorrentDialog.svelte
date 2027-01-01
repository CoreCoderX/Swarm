<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";

  import { Button, Checkbox, TabPanel, Tabs, TextField, type TabItem } from "@swarm/ui";

  import AdaptiveDialog from "#lib/components/AdaptiveDialog.svelte";
  import { formatBytes } from "#lib/format.ts";
  import { t } from "#lib/i18n/index.svelte.ts";
  import {
    addTorrent,
    describeError,
    previewTorrent,
    toAppError,
    type PreviewRequest_Deserialize,
    type TorrentDto_Serialize,
    type TorrentPreviewDto,
  } from "#lib/ipc/index.ts";

  import {
    FILE_PRIORITIES,
    filePriorityLabelKey,
    isFilePriority,
    parseTrackerLines,
    selectedBytes,
    type FilePriority,
  } from "./torrentView.ts";

  type AddMode = "file" | "magnet" | "url";

  interface InitialSource {
    readonly mode?: AddMode;
    readonly source?: string;
    readonly file?: { readonly name: string; readonly bytes: number[] };
  }

  interface Props {
    initial?: InitialSource | undefined;
    onclose: () => void;
    onadded: (row: TorrentDto_Serialize) => void;
  }

  const { initial, onclose, onadded }: Props = $props();

  const MAX_FILE_BYTES = 16 * 1024 * 1024;
  const idBase = $props.id();

  let mode = $state<AddMode>(untrack(() => initial?.mode ?? "file"));
  let source = $state(untrack(() => initial?.source ?? ""));
  let fileName = $state(untrack(() => initial?.file?.name ?? ""));
  let fileBytes = $state<number[] | null>(untrack(() => initial?.file?.bytes ?? null));
  let trackersText = $state("");
  let outputFolder = $state("");
  let forceStart = $state(false);
  let preview = $state<TorrentPreviewDto | null>(null);
  const selected = new SvelteSet<number>();
  let priorities = $state<Record<number, FilePriority>>({});
  let errors = $state<Record<string, string>>({});
  let generalError = $state("");
  let previewing = $state(false);
  let adding = $state(false);
  let fileInput: HTMLInputElement | undefined = $state();

  const tabs = $derived<TabItem[]>([
    { id: "file", label: t("add.mode.file") },
    { id: "magnet", label: t("add.mode.magnet") },
    { id: "url", label: t("add.mode.url") },
  ]);

  const allSelected = $derived(
    preview !== null && preview.files.length > 0 && selected.size >= preview.files.length,
  );
  const selectionSummary = $derived(
    preview === null
      ? ""
      : t("add.files.selectedSummary", {
          selected: selected.size,
          total: preview.files.length,
          size: formatBytes(selectedBytes(preview.files, selected)),
        }),
  );

  function clearError(field: string): void {
    if (errors[field] !== undefined) {
      const next = { ...errors };
      delete next[field];
      errors = next;
    }
  }

  function invalidatePreview(): void {
    preview = null;
    selected.clear();
    priorities = {};
    clearError("files");
  }

  function priorityFor(index: number): FilePriority {
    if (!selected.has(index)) {
      return "skip";
    }
    const value = priorities[index];
    return value === undefined || value === "skip" ? "normal" : value;
  }

  function setFilePriority(index: number, raw: string): void {
    if (!isFilePriority(raw)) {
      return;
    }
    priorities = { ...priorities, [index]: raw };
    if (raw === "skip") {
      selected.delete(index);
    } else {
      selected.add(index);
    }
    clearError("files");
  }

  function setMode(next: string): void {
    if (next === "file" || next === "magnet" || next === "url") {
      mode = next;
      errors = {};
      generalError = "";
      invalidatePreview();
    }
  }

  function applyError(caught: unknown): void {
    const error = toAppError(caught);
    const message = describeError(error);
    const field = error.details.field;
    let target = "general";
    if (error.code === "invalid_magnet") {
      target = "source";
    } else if (error.code === "invalid_value") {
      target = mode === "file" ? "file" : "source";
    } else if (field === "source" || field === "url") {
      target = "source";
    } else if (field === "file" || field === "torrent") {
      target = mode === "file" ? "file" : "source";
    } else if (field === "output_folder") {
      target = "output_folder";
    } else if (field === "trackers") {
      target = "trackers";
    } else if (field === "file_selection") {
      target = "files";
    }
    if (target === "general") {
      generalError = message;
      errors = {};
    } else {
      generalError = "";
      errors = { ...errors, [target]: message };
    }
  }

  async function loadFile(file: File): Promise<void> {
    clearError("file");
    generalError = "";
    invalidatePreview();
    if (file.size > MAX_FILE_BYTES) {
      errors = { ...errors, file: t("error.rule.too_large") };
      fileName = "";
      fileBytes = null;
      return;
    }
    try {
      const buffer = await file.arrayBuffer();
      fileBytes = Array.from(new Uint8Array(buffer));
      fileName = file.name;
    } catch {
      fileName = "";
      fileBytes = null;
      errors = { ...errors, file: t("error.rule.invalid") };
    }
  }

  async function onFileChange(event: Event & { currentTarget: HTMLInputElement }): Promise<void> {
    const input = event.currentTarget;
    const file = input.files?.[0];
    if (file !== undefined) {
      await loadFile(file);
    }
    input.value = "";
  }

  async function runPreview(): Promise<void> {
    if (previewing || adding) {
      return;
    }
    errors = {};
    generalError = "";
    if (mode === "file" && (fileBytes === null || fileBytes.length === 0)) {
      errors = { file: t("error.rule.empty") };
      return;
    }
    if (mode !== "file" && source.trim().length === 0) {
      errors = { source: t("error.rule.empty") };
      return;
    }
    previewing = true;
    try {
      const request: PreviewRequest_Deserialize = {
        sourceKind: mode,
        source: mode === "file" ? "" : source.trim(),
        fileBytes: mode === "file" ? fileBytes : null,
        outputFolder: outputFolder.trim().length > 0 ? outputFolder.trim() : null,
        trackers: parseTrackerLines(trackersText),
      };
      const result = await previewTorrent(request);
      preview = result;
      selected.clear();
      const initial: Record<number, FilePriority> = {};
      for (const file of result.files) {
        selected.add(file.index);
        initial[file.index] = isFilePriority(file.priority) ? file.priority : "normal";
      }
      priorities = initial;
    } catch (caught) {
      preview = null;
      selected.clear();
      priorities = {};
      applyError(caught);
    } finally {
      previewing = false;
    }
  }

  function toggleFile(index: number, checked: boolean): void {
    if (checked) {
      selected.add(index);
      priorities = {
        ...priorities,
        [index]:
          priorities[index] === "skip" || priorities[index] === undefined
            ? "normal"
            : priorities[index],
      };
    } else {
      selected.delete(index);
      priorities = { ...priorities, [index]: "skip" };
    }
    clearError("files");
  }

  function toggleAll(checked: boolean): void {
    if (preview === null) {
      return;
    }
    selected.clear();
    const next: Record<number, FilePriority> = {};
    for (const file of preview.files) {
      next[file.index] = checked ? "normal" : "skip";
      if (checked) {
        selected.add(file.index);
      }
    }
    priorities = next;
    clearError("files");
  }

  async function submit(): Promise<void> {
    if (adding || previewing) {
      return;
    }
    generalError = "";
    if (preview === null) {
      generalError = t("add.error.previewFirst");
      return;
    }
    if (selected.size === 0) {
      errors = { ...errors, files: t("error.rule.empty") };
      return;
    }
    adding = true;
    try {
      const filePriorities = preview.files.map((file) => priorityFor(file.index));
      const row = await addTorrent({
        sourceKind: mode,
        source: mode === "file" ? "" : source.trim(),
        fileBytes: mode === "file" ? fileBytes : null,
        fileSelection: null,
        filePriorities,
        outputFolder: outputFolder.trim().length > 0 ? outputFolder.trim() : null,
        trackers: parseTrackerLines(trackersText),
        forceStart,
      });
      onadded(row);
    } catch (caught) {
      applyError(caught);
    } finally {
      adding = false;
    }
  }

  onMount(() => {
    const handlePaste = (event: ClipboardEvent): void => {
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        target.closest("input, textarea, [contenteditable='true']") !== null
      ) {
        return;
      }
      const text = event.clipboardData?.getData("text/plain") ?? "";
      const trimmed = text.trim();
      if (trimmed.toLowerCase().startsWith("magnet:")) {
        mode = "magnet";
        source = trimmed;
        errors = {};
        generalError = "";
        invalidatePreview();
        event.preventDefault();
      } else if (/^https?:\/\//iu.test(trimmed)) {
        mode = "url";
        source = trimmed;
        errors = {};
        generalError = "";
        invalidatePreview();
        event.preventDefault();
      }
    };
    const handlePasteEvent = (event: Event): void => {
      handlePaste(event as ClipboardEvent);
    };
    window.addEventListener("paste", handlePasteEvent);
    return () => {
      window.removeEventListener("paste", handlePasteEvent);
    };
  });

  // Keep the compiler aware of the bound file input for the choose button.
  function chooseFile(): void {
    fileInput?.click();
  }
</script>

{#snippet dialogActions()}
  <Button variant="text" disabled={adding || previewing} onclick={onclose}>
    {t("add.cancel")}
  </Button>
  <Button icon="add" disabled={adding || previewing} onclick={() => void submit()}>
    {adding ? t("add.adding") : t("add.submit")}
  </Button>
{/snippet}

<AdaptiveDialog
  open={true}
  title={t("add.title")}
  closeLabel={t("add.close")}
  {onclose}
  actions={dialogActions}
  class="add-dialog"
>
  <div class="add" data-add-dialog>
    <p class="add__lede md-typescale-body-medium">{t("add.stepHint")}</p>

    <Tabs
      idBase={`${idBase}-mode`}
      label={t("add.modeLabel")}
      {tabs}
      selected={mode}
      onselect={setMode}
    />

    <TabPanel idBase={`${idBase}-mode`} tabId="file" active={mode === "file"}>
      <div class="add__panel">
        <input
          bind:this={fileInput}
          class="add__file-input"
          type="file"
          accept=".torrent,application/x-bittorrent"
          aria-label={t("add.file.label")}
          tabindex="-1"
          onchange={(event) => void onFileChange(event)}
        />
        <div class="add__file-row">
          <Button variant="outlined" icon="folder" onclick={chooseFile}>
            {t("add.file.choose")}
          </Button>
          <span class="add__file-name md-typescale-body-medium" data-selected-file>
            {fileName.length > 0
              ? t("add.file.selected", {
                  name: fileName,
                  size: formatBytes(fileBytes?.length ?? 0),
                })
              : t("add.file.none")}
          </span>
        </div>
        {#if errors.file !== undefined}
          <p class="add__error md-typescale-body-small" role="alert" data-file-error>
            {errors.file}
          </p>
        {/if}
        <p class="add__hint md-typescale-body-small">{t("add.file.hint")}</p>
      </div>
    </TabPanel>

    <TabPanel idBase={`${idBase}-mode`} tabId="magnet" active={mode === "magnet"}>
      <div class="add__panel">
        <TextField
          label={t("add.magnet.label")}
          value={source}
          type="url"
          errorText={errors.source}
          oninput={(value) => {
            source = value;
            clearError("source");
            generalError = "";
            invalidatePreview();
          }}
        />
      </div>
    </TabPanel>

    <TabPanel idBase={`${idBase}-mode`} tabId="url" active={mode === "url"}>
      <div class="add__panel">
        <TextField
          label={t("add.url.label")}
          value={source}
          type="url"
          errorText={errors.source}
          oninput={(value) => {
            source = value;
            clearError("source");
            generalError = "";
            invalidatePreview();
          }}
        />
      </div>
    </TabPanel>

    <div class="add__field">
      <label class="add__textarea-label md-typescale-body-small" for={`${idBase}-trackers`}>
        {t("add.trackers.label")}
      </label>
      <textarea
        id={`${idBase}-trackers`}
        class="add__textarea md-typescale-body-medium"
        rows="2"
        aria-describedby={`${idBase}-trackers-supporting`}
        aria-invalid={errors.trackers !== undefined ? true : undefined}
        value={trackersText}
        oninput={(event) => {
          trackersText = event.currentTarget.value;
          clearError("trackers");
          generalError = "";
          invalidatePreview();
        }}></textarea>
      {#if errors.trackers !== undefined}
        <p class="add__error md-typescale-body-small" role="alert" data-trackers-error>
          {errors.trackers}
        </p>
      {:else}
        <p id={`${idBase}-trackers-supporting`} class="add__hint md-typescale-body-small">
          {t("add.trackers.supporting")}
        </p>
      {/if}
    </div>

    <div class="add__preview-row">
      <Button
        variant="tonal"
        icon="search"
        disabled={previewing || adding}
        onclick={() => void runPreview()}
      >
        {previewing ? t("add.previewing") : t("add.preview")}
      </Button>
      <span class="add__hint md-typescale-body-small">{t("add.pasteHint")}</span>
    </div>

    {#if preview !== null}
      <section class="add__preview" aria-label={t("add.previewTitle")} data-add-preview>
        <h3 class="md-typescale-title-medium add__preview-title">{t("add.previewTitle")}</h3>
        <dl class="add__facts">
          <div>
            <dt class="md-typescale-label-small">{t("add.previewName")}</dt>
            <dd class="md-typescale-body-medium" data-preview-name>{preview.name}</dd>
          </div>
          <div>
            <dt class="md-typescale-label-small">{t("add.previewHash")}</dt>
            <dd class="md-typescale-body-medium add__hash" data-preview-hash>{preview.infoHash}</dd>
          </div>
          <div>
            <dt class="md-typescale-label-small">{t("add.previewSize")}</dt>
            <dd class="md-typescale-body-medium" data-preview-size>
              {formatBytes(preview.totalBytes)}
            </dd>
          </div>
          <div class="add__facts-wide">
            <dt class="md-typescale-label-small">{t("add.previewTrackers")}</dt>
            <dd class="md-typescale-body-medium" data-preview-trackers>
              {preview.trackers.length > 0
                ? preview.trackers.join(", ")
                : t("add.previewNoTrackers")}
            </dd>
          </div>
        </dl>

        <div class="add__files">
          <div class="add__files-head">
            <h4 class="md-typescale-title-small add__files-title">
              {t("add.previewFiles", { count: preview.files.length })}
            </h4>
            <p class="add__hint md-typescale-body-small">{t("add.files.hint")}</p>
          </div>
          {#if preview.files.length > 0}
            <Checkbox
              checked={allSelected ? true : selected.size > 0 ? "indeterminate" : false}
              label={t("add.files.selectAll")}
              onchange={toggleAll}
            />
          {/if}
          <div class="add__file-list" data-file-list>
            {#each preview.files as file (file.index)}
              <div class="add__file-row-item">
                <Checkbox
                  checked={selected.has(file.index)}
                  label={file.path}
                  supportingText={formatBytes(file.length)}
                  onchange={(checked) => toggleFile(file.index, checked)}
                />
                <label class="add__priority">
                  <span class="add__priority-label md-typescale-body-small">
                    {t("add.files.priority")}
                  </span>
                  <select
                    class="add__priority-select md-typescale-body-medium"
                    aria-label={t("details.files.priorityLabel", { path: file.path })}
                    value={priorityFor(file.index)}
                    onchange={(event) => setFilePriority(file.index, event.currentTarget.value)}
                  >
                    {#each FILE_PRIORITIES as tier (tier)}
                      <option value={tier}>{t(filePriorityLabelKey(tier))}</option>
                    {/each}
                  </select>
                </label>
              </div>
            {/each}
          </div>
          <p class="add__hint md-typescale-body-small" data-selection-summary>{selectionSummary}</p>
          {#if errors.files !== undefined}
            <p class="add__error md-typescale-body-small" role="alert" data-files-error>
              {errors.files}
            </p>
          {/if}
        </div>
      </section>
    {/if}

    <TextField
      label={t("add.output.label")}
      supportingText={errors.output_folder ?? t("add.output.supporting")}
      errorText={errors.output_folder}
      value={outputFolder}
      oninput={(value) => {
        outputFolder = value;
        clearError("output_folder");
        generalError = "";
        invalidatePreview();
      }}
    />

    <Checkbox
      checked={forceStart}
      label={t("add.forceStart")}
      supportingText={t("add.forceStartSupporting")}
      onchange={(checked) => {
        forceStart = checked;
      }}
    />

    {#if generalError.length > 0}
      <p
        class="add__error add__error--general md-typescale-body-medium"
        role="alert"
        data-add-error
      >
        {generalError}
      </p>
    {/if}
  </div>
</AdaptiveDialog>

<style>
  .add {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .add__lede,
  .add__hint,
  .add__error,
  .add__preview-title,
  .add__files-title {
    margin: 0;
  }

  .add__lede,
  .add__hint {
    color: var(--md-sys-color-on-surface-variant);
  }

  .add__panel {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .add__file-input {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    white-space: nowrap;
    border: 0;
  }

  .add__file-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .add__file-name {
    overflow-wrap: anywhere;
  }

  .add__field {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .add__textarea-label {
    color: var(--md-sys-color-on-surface-variant);
  }

  .add__textarea {
    width: 100%;
    box-sizing: border-box;
    padding: var(--md-sys-space-3);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container-highest);
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
    resize: vertical;
  }

  .add__textarea[aria-invalid="true"] {
    border-color: var(--md-sys-color-error);
  }

  .add__preview-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--md-sys-space-3);
  }

  .add__preview {
    display: grid;
    gap: var(--md-sys-space-3);
    padding: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container);
  }

  .add__facts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 10rem), 1fr));
    gap: var(--md-sys-space-3);
    margin: 0;
  }

  .add__facts dt {
    color: var(--md-sys-color-on-surface-variant);
  }

  .add__facts dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .add__facts-wide {
    grid-column: 1 / -1;
  }

  .add__hash {
    font-family: ui-monospace, monospace;
  }

  .add__files {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .add__files-head {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .add__file-list {
    max-height: 12rem;
    overflow-y: auto;
    display: grid;
    gap: var(--md-sys-space-1);
    padding: var(--md-sys-space-2);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface-container-low);
  }

  .add__file-row-item {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--md-sys-space-2);
  }

  .add__priority {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-2);
    color: var(--md-sys-color-on-surface-variant);
  }

  .add__priority-select {
    padding: var(--md-sys-space-1) var(--md-sys-space-2);
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline);
    border-radius: var(--md-sys-shape-corner-small);
    background: var(--md-sys-color-surface);
    color: var(--md-sys-color-on-surface);
    font-family: inherit;
  }

  .add__error {
    color: var(--md-sys-color-error);
  }

  .add__error--general {
    padding: var(--md-sys-space-3);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-error-container);
    color: var(--md-sys-color-on-error-container);
  }
</style>
