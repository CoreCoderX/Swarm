<script lang="ts">
  import { CircularProgress, DataTable, LinearProgress, MorphingLoader } from "@swarm/ui";

  import { createIsoColumns, createIsoRows, type IsoRow } from "#lib/gallery/samples.ts";
  import { t } from "#lib/i18n/index.svelte.ts";

  interface SortState {
    readonly columnId: string;
    readonly direction: "ascending" | "descending";
  }

  const isoRows: readonly IsoRow[] = createIsoRows();
  const isoColumns = createIsoColumns();

  let sort = $state<SortState>({ columnId: "distro", direction: "ascending" });

  function handleSort(columnId: string): void {
    if (sort.columnId === columnId) {
      sort = {
        columnId,
        direction: sort.direction === "ascending" ? "descending" : "ascending",
      };
    } else {
      sort = { columnId, direction: "ascending" };
    }
  }

  const sortedRows = $derived.by(() => {
    const column = isoColumns.find((candidate) => candidate.id === sort.columnId);
    if (column === undefined) {
      return isoRows;
    }
    const valueOf = column.sortValue ?? column.cell;
    const factor = sort.direction === "ascending" ? 1 : -1;
    return [...isoRows].sort((a, b) => {
      const left = valueOf(a);
      const right = valueOf(b);
      if (typeof left === "number" && typeof right === "number") {
        return (left - right) * factor;
      }
      return String(left).localeCompare(String(right)) * factor;
    });
  });

  const sortColumn = $derived(isoColumns.find((candidate) => candidate.id === sort.columnId));
  const sortStatus = $derived(
    t("gallery.data.sortStatus", {
      column: sortColumn?.header ?? "",
      direction:
        sort.direction === "ascending"
          ? t("gallery.data.sortAscending")
          : t("gallery.data.sortDescending"),
    }),
  );

  let rowStatus = $state(t("gallery.data.rowIdle"));

  function activateRow(row: IsoRow): void {
    rowStatus = t("gallery.data.rowActivated", { name: row.fileName });
  }

  const circularFormat = (percent: number): string =>
    t("gallery.data.circularFormat", { value: Math.round(percent) });
</script>

<section class="gallery-section" aria-labelledby="data-title" data-gallery-section="data">
  <header class="gallery-section__header">
    <h2 id="data-title" class="md-typescale-headline-medium gallery-section__title">
      {t("gallery.data.title")}
    </h2>
    <p class="md-typescale-body-medium gallery-section__lede">{t("gallery.data.lede")}</p>
  </header>

  <article class="gallery-panel" data-gallery-component="data-table">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.data.table")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.data.tableHint")}
    </p>
    <div class="gallery-row">
      <span class="gallery-specimen__label md-typescale-label-large">
        {t("gallery.data.tableCaption")}
      </span>
      <span class="gallery-status md-typescale-body-small" data-gallery-sort-status>
        {sortStatus}
      </span>
    </div>
    <DataTable
      label={t("gallery.data.tableLabel")}
      columns={isoColumns}
      rows={sortedRows}
      rowHeight={52}
      height={360}
      {sort}
      onsort={handleSort}
      onrowactivate={activateRow}
    />
    <p class="gallery-status md-typescale-body-medium" role="status" aria-live="polite">
      {rowStatus}
    </p>
    <div class="gallery-row">
      <span class="gallery-specimen__label md-typescale-label-large">
        {t("gallery.data.emptyCaption")}
      </span>
    </div>
    <DataTable
      label={t("gallery.data.emptyTableLabel")}
      columns={isoColumns}
      rows={[]}
      rowHeight={52}
      height={140}
      {sort}
      onsort={handleSort}
      emptyText={t("gallery.data.emptyText")}
    />
  </article>

  <article class="gallery-panel" data-gallery-component="linear-progress">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.data.linear")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.data.linearHint")}
    </p>
    <div class="gallery-grid">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionFlat")} · {t("gallery.data.captionDeterminate")}
        </span>
        <LinearProgress
          label={t("gallery.data.downloadLabel")}
          value={68}
          showValue
          variant="flat"
        />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionFlat")} · {t("gallery.data.captionIndeterminate")}
        </span>
        <LinearProgress label={t("gallery.data.verifyLabel")} variant="flat" />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionWavy")} · {t("gallery.data.captionDeterminate")}
        </span>
        <LinearProgress label={t("gallery.data.serverLabel")} value={42} showValue variant="wavy" />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionWavy")} · {t("gallery.data.captionIndeterminate")}
        </span>
        <LinearProgress label={t("gallery.data.scanLabel")} variant="wavy" />
      </div>
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="circular-progress">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.data.circular")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.data.circularHint")}
    </p>
    <div class="gallery-grid">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionFlat")} · {t("gallery.data.captionDeterminate")}
        </span>
        <CircularProgress
          label={t("gallery.data.syncLabel")}
          value={64}
          size={56}
          showValue
          formatValue={circularFormat}
          variant="flat"
        />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionFlat")} · {t("gallery.data.captionIndeterminate")}
        </span>
        <CircularProgress label={t("gallery.data.indexLabel")} size={56} variant="flat" />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionWavy")} · {t("gallery.data.captionDeterminate")}
        </span>
        <CircularProgress
          label={t("gallery.data.trackerLabel")}
          value={75}
          size={56}
          showValue
          variant="wavy"
        />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionWavy")} · {t("gallery.data.captionIndeterminate")}
        </span>
        <CircularProgress label={t("gallery.data.peerLabel")} size={56} variant="wavy" />
      </div>
    </div>
  </article>

  <article class="gallery-panel" data-gallery-component="morphing-loader">
    <h3 class="md-typescale-title-large gallery-panel__title">{t("gallery.data.loader")}</h3>
    <p class="gallery-panel__hint md-typescale-body-medium">
      {t("gallery.data.loaderHint")}
    </p>
    <div class="gallery-grid">
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionPlain")} · {t("gallery.data.captionDeterminate")}
        </span>
        <MorphingLoader
          label={t("gallery.data.loaderDeterminateLabel")}
          value={65}
          size={96}
          variant="plain"
        />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionContained")} · {t("gallery.data.captionDeterminate")}
        </span>
        <MorphingLoader
          label={t("gallery.data.loaderDeterminateLabel")}
          value={40}
          size={96}
          variant="contained"
        />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionPlain")} · {t("gallery.data.captionIndeterminate")}
        </span>
        <MorphingLoader
          label={t("gallery.data.loaderIndeterminateLabel")}
          size={96}
          variant="plain"
        />
      </div>
      <div class="gallery-specimen">
        <span class="gallery-specimen__label md-typescale-label-medium">
          {t("gallery.data.captionContained")} · {t("gallery.data.captionIndeterminate")}
        </span>
        <MorphingLoader
          label={t("gallery.data.loaderIndeterminateLabel")}
          size={96}
          variant="contained"
        />
      </div>
    </div>
  </article>
</section>
