<script lang="ts">
  import { untrack } from "svelte";

  import { Button, TextField } from "@swarm/ui";

  import AdaptiveDialog from "#lib/components/AdaptiveDialog.svelte";
  import { t } from "#lib/i18n/index.svelte.ts";
  import { describeError, toAppError, type TorrentDto_Serialize } from "#lib/ipc/index.ts";
  import { torrents } from "#lib/state/torrents.svelte.ts";

  import { parseLabelList } from "./torrentView.ts";

  interface Props {
    row: TorrentDto_Serialize;
    onclose: () => void;
    onupdated: (row: TorrentDto_Serialize, labels: string[]) => void;
  }

  const { row, onclose, onupdated }: Props = $props();

  let text = $state(untrack(() => row.labels.join(", ")));
  let error = $state("");
  let busy = $state(false);

  async function submit(): Promise<void> {
    if (busy) {
      return;
    }
    busy = true;
    error = "";
    try {
      const labels = parseLabelList(text);
      const updated = await torrents.saveLabels(row.infoHash, labels);
      onupdated(updated, labels);
    } catch (caught) {
      error = describeError(toAppError(caught));
    } finally {
      busy = false;
    }
  }
</script>

{#snippet dialogActions()}
  <Button variant="text" disabled={busy} onclick={onclose}>{t("add.cancel")}</Button>
  <Button icon="check" disabled={busy} onclick={() => void submit()}>
    {t("details.general.labelsApply")}
  </Button>
{/snippet}

<AdaptiveDialog
  open={true}
  title={t("details.general.labels")}
  closeLabel={t("details.close")}
  {onclose}
  actions={dialogActions}
>
  <div class="labels" data-label-dialog>
    <TextField
      label={t("details.general.labels")}
      supportingText={t("details.general.labelsSupporting")}
      errorText={error.length > 0 ? error : undefined}
      value={text}
      oninput={(value) => {
        text = value;
        error = "";
      }}
    />
    {#if error.length > 0}
      <p class="labels__error md-typescale-body-small" role="alert" data-labels-error>{error}</p>
    {/if}
  </div>
</AdaptiveDialog>

<style>
  .labels {
    display: grid;
    gap: var(--md-sys-space-2);
  }

  .labels__error {
    margin: 0;
    color: var(--md-sys-color-error);
  }
</style>
