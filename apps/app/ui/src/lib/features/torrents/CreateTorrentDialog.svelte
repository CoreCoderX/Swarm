<script lang="ts">
  import { Button, Checkbox, TextField } from "@swarm/ui";

  import AdaptiveDialog from "#lib/components/AdaptiveDialog.svelte";
  import { formatBytes } from "#lib/format.ts";
  import { t } from "#lib/i18n/index.svelte.ts";
  import {
    addTorrent,
    createTorrent,
    describeError,
    toAppError,
    type CreatedTorrentDto,
    type TorrentDto_Serialize,
  } from "#lib/ipc/index.ts";

  import { parseOptionalInteger, parseTrackerLines } from "./torrentView.ts";

  interface Props {
    onclose: () => void;
    onadded: (row: TorrentDto_Serialize) => void;
  }

  const { onclose, onadded }: Props = $props();

  const idBase = $props.id();

  let sourcePath = $state("");
  let torrentName = $state("");
  let trackersText = $state("");
  let pieceLengthKib = $state("");
  let outputPath = $state("");
  let privateTorrent = $state(false);
  let errors = $state<Record<string, string>>({});
  let generalError = $state("");
  let busy = $state(false);
  let adding = $state(false);
  let result = $state<CreatedTorrentDto | null>(null);

  const resultSummary = $derived(
    result === null
      ? ""
      : t("create.resultSize", {
          size: formatBytes(result.totalBytes),
          count: result.fileCount,
        }),
  );

  function clearError(field: string): void {
    if (errors[field] !== undefined) {
      const next = { ...errors };
      delete next[field];
      errors = next;
    }
  }

  function applyError(caught: unknown): void {
    const error = toAppError(caught);
    const message = describeError(error);
    const field = error.details.field;
    const targets = new Set(["path", "name", "trackers", "piece_length", "output_path"]);
    if (field !== undefined && targets.has(field)) {
      generalError = "";
      errors = { ...errors, [field]: message };
    } else {
      errors = {};
      generalError = message;
    }
  }

  async function submit(): Promise<void> {
    if (busy || adding) {
      return;
    }
    errors = {};
    generalError = "";
    const pieceRaw = pieceLengthKib.trim();
    let pieceBytes: number | null = null;
    if (pieceRaw.length > 0) {
      const kib = parseOptionalInteger(pieceRaw);
      if (kib === undefined || kib === null || kib <= 0) {
        errors = { piece_length: t("create.error.number") };
        return;
      }
      pieceBytes = kib * 1024;
    }
    busy = true;
    try {
      const created = await createTorrent({
        path: sourcePath.trim(),
        name: torrentName.trim().length > 0 ? torrentName.trim() : null,
        trackers: parseTrackerLines(trackersText),
        pieceLength: pieceBytes,
        outputPath: outputPath.trim(),
        private: privateTorrent,
      });
      result = created;
    } catch (caught) {
      applyError(caught);
    } finally {
      busy = false;
    }
  }

  async function addToQueue(): Promise<void> {
    if (result === null || adding) {
      return;
    }
    adding = true;
    generalError = "";
    try {
      const row = await addTorrent({
        sourceKind: "file",
        source: "",
        fileBytes: result.bytes,
        fileSelection: null,
        filePriorities: null,
        outputFolder: null,
        trackers: [],
        forceStart: false,
      });
      onadded(row);
    } catch (caught) {
      applyError(caught);
    } finally {
      adding = false;
    }
  }
</script>

{#snippet dialogActions()}
  {#if result === null}
    <Button variant="text" disabled={busy} onclick={onclose}>
      {t("create.cancel")}
    </Button>
    <Button icon="add" disabled={busy} onclick={() => void submit()}>
      {busy ? t("create.creating") : t("create.submit")}
    </Button>
  {:else}
    <Button variant="text" onclick={onclose}>
      {t("create.cancel")}
    </Button>
    <Button icon="add" disabled={adding} onclick={() => void addToQueue()}>
      {t("create.addToQueue")}
    </Button>
  {/if}
{/snippet}

<AdaptiveDialog
  open={true}
  title={t("create.title")}
  closeLabel={t("create.close")}
  {onclose}
  actions={dialogActions}
  class="create-dialog"
>
  <div class="create" data-create-dialog>
    <p class="create__lede md-typescale-body-medium">{t("create.lede")}</p>

    {#if result === null}
      <div class="create__form">
        <TextField
          label={t("create.source.label")}
          supportingText={t("create.source.supporting")}
          errorText={errors.path}
          value={sourcePath}
          oninput={(value) => {
            sourcePath = value;
            clearError("path");
            generalError = "";
          }}
        />
        <TextField
          label={t("create.name.label")}
          supportingText={t("create.name.supporting")}
          errorText={errors.name}
          value={torrentName}
          oninput={(value) => {
            torrentName = value;
            clearError("name");
            generalError = "";
          }}
        />
        <div class="create__field">
          <label class="create__textarea-label md-typescale-body-small" for={`${idBase}-trackers`}>
            {t("create.trackers.label")}
          </label>
          <textarea
            id={`${idBase}-trackers`}
            class="create__textarea md-typescale-body-medium"
            rows="3"
            aria-describedby={`${idBase}-trackers-supporting`}
            aria-invalid={errors.trackers !== undefined ? true : undefined}
            value={trackersText}
            oninput={(event) => {
              trackersText = event.currentTarget.value;
              clearError("trackers");
              generalError = "";
            }}></textarea>
          {#if errors.trackers !== undefined}
            <p class="create__error md-typescale-body-small" role="alert">
              {errors.trackers}
            </p>
          {:else}
            <p id={`${idBase}-trackers-supporting`} class="create__hint md-typescale-body-small">
              {t("create.trackers.supporting")}
            </p>
          {/if}
        </div>
        <TextField
          label={t("create.pieceLength.label")}
          supportingText={t("create.pieceLength.supporting")}
          errorText={errors.piece_length}
          value={pieceLengthKib}
          oninput={(value) => {
            pieceLengthKib = value;
            clearError("piece_length");
            generalError = "";
          }}
        />
        <TextField
          label={t("create.output.label")}
          supportingText={t("create.output.supporting")}
          errorText={errors.output_path}
          value={outputPath}
          oninput={(value) => {
            outputPath = value;
            clearError("output_path");
            generalError = "";
          }}
        />
        <Checkbox
          checked={privateTorrent}
          label={t("create.private.label")}
          supportingText={t("create.private.supporting")}
          onchange={(checked) => {
            privateTorrent = checked;
          }}
        />
        {#if generalError.length > 0}
          <p class="create__error md-typescale-body-medium" role="alert" data-create-error>
            {generalError}
          </p>
        {/if}
      </div>
    {:else}
      <div class="create__result" role="status" data-create-result>
        <h3 class="md-typescale-title-medium create__result-title">{t("create.resultTitle")}</h3>
        <p class="md-typescale-body-medium">{resultSummary}</p>
        <dl class="create__facts">
          <div>
            <dt class="md-typescale-label-small">{t("create.resultHash")}</dt>
            <dd class="md-typescale-body-medium create__hash" data-created-hash>
              {result.infoHash}
            </dd>
          </div>
          <div>
            <dt class="md-typescale-label-small">{t("create.resultOutput")}</dt>
            <dd class="md-typescale-body-medium" data-created-output>{result.outputPath}</dd>
          </div>
          <div>
            <dt class="md-typescale-label-small">{t("create.resultMagnet")}</dt>
            <dd class="md-typescale-body-medium create__hash" data-created-magnet>
              {result.magnet}
            </dd>
          </div>
        </dl>
        {#if generalError.length > 0}
          <p class="create__error md-typescale-body-medium" role="alert" data-create-error>
            {generalError}
          </p>
        {/if}
      </div>
    {/if}
  </div>
</AdaptiveDialog>

<style>
  .create {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .create__lede,
  .create__hint,
  .create__error,
  .create__result-title {
    margin: 0;
  }

  .create__lede,
  .create__hint {
    color: var(--md-sys-color-on-surface-variant);
  }

  .create__form {
    display: grid;
    gap: var(--md-sys-space-4);
  }

  .create__field {
    display: grid;
    gap: var(--md-sys-space-1);
  }

  .create__textarea-label {
    color: var(--md-sys-color-on-surface-variant);
  }

  .create__textarea {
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

  .create__textarea[aria-invalid="true"] {
    border-color: var(--md-sys-color-error);
  }

  .create__result {
    display: grid;
    gap: var(--md-sys-space-3);
    padding: var(--md-sys-space-4);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface-container);
  }

  .create__facts {
    display: grid;
    gap: var(--md-sys-space-3);
    margin: 0;
  }

  .create__facts dt {
    color: var(--md-sys-color-on-surface-variant);
  }

  .create__facts dd {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .create__hash {
    font-family: ui-monospace, monospace;
  }

  .create__error {
    color: var(--md-sys-color-error);
  }
</style>
