<script lang="ts">
  import { t } from "#lib/i18n/index.svelte.ts";
  import type { SpeedPointDto } from "#lib/ipc/index.ts";

  interface Props {
    points: readonly SpeedPointDto[];
    label: string;
    legendDownload: string;
    legendUpload: string;
    emptyText?: string;
  }

  const { points, label, legendDownload, legendUpload, emptyText }: Props = $props();

  const WIDTH = 600;
  const HEIGHT = 140;
  const PADDING = 8;

  const maxValue = $derived(
    Math.max(1, ...points.flatMap((point) => [point.downloadBps, point.uploadBps])),
  );

  function toPolyline(pick: (point: SpeedPointDto) => number): string {
    if (points.length === 0) {
      return "";
    }
    const step = points.length > 1 ? (WIDTH - PADDING * 2) / (points.length - 1) : 0;
    return points
      .map((point, index) => {
        const x = PADDING + index * step + (points.length === 1 ? (WIDTH - PADDING * 2) / 2 : 0);
        const y = HEIGHT - PADDING - (pick(point) / maxValue) * (HEIGHT - PADDING * 2);
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
  }

  const downloadPoints = $derived(toPolyline((point) => point.downloadBps));
  const uploadPoints = $derived(toPolyline((point) => point.uploadBps));
  const latest = $derived(points.length > 0 ? points[points.length - 1] : undefined);

  function latestX(): number {
    return points.length === 1 ? WIDTH / 2 : WIDTH - PADDING;
  }

  function latestY(value: number): number {
    return HEIGHT - PADDING - (value / maxValue) * (HEIGHT - PADDING * 2);
  }
</script>

<figure class="graph" data-speed-graph>
  <figcaption class="graph__caption md-typescale-label-medium">{label}</figcaption>
  {#if points.length === 0}
    <p class="graph__empty md-typescale-body-small" data-speed-graph-empty>
      {emptyText ?? t("common.notAvailable")}
    </p>
  {:else}
    <svg
      class="graph__plot"
      viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={label}
    >
      <title>{label}</title>
      <line
        class="graph__axis"
        x1={PADDING}
        y1={HEIGHT - PADDING}
        x2={WIDTH - PADDING}
        y2={HEIGHT - PADDING}
      ></line>
      <polyline class="graph__line graph__line--download" points={downloadPoints}></polyline>
      <polyline class="graph__line graph__line--upload" points={uploadPoints}></polyline>
      {#if latest !== undefined}
        <circle
          class="graph__dot graph__dot--download"
          cx={latestX()}
          cy={latestY(latest.downloadBps)}
          r="3"
        ></circle>
        <circle
          class="graph__dot graph__dot--upload"
          cx={latestX()}
          cy={latestY(latest.uploadBps)}
          r="3"
        ></circle>
      {/if}
    </svg>
    <div class="graph__legend md-typescale-body-small">
      <span class="graph__legend-item">
        <span class="graph__swatch graph__swatch--download" aria-hidden="true"></span>
        {legendDownload}
      </span>
      <span class="graph__legend-item">
        <span class="graph__swatch graph__swatch--upload" aria-hidden="true"></span>
        {legendUpload}
      </span>
    </div>
  {/if}
</figure>

<style>
  .graph {
    display: grid;
    gap: var(--md-sys-space-2);
    margin: 0;
    min-width: 0;
  }

  .graph__caption {
    color: var(--md-sys-color-on-surface-variant);
  }

  .graph__plot {
    display: block;
    width: 100%;
    height: 6.5rem;
    overflow: visible;
  }

  .graph__axis {
    stroke: var(--md-sys-color-outline-variant);
    stroke-width: 1;
    vector-effect: non-scaling-stroke;
  }

  .graph__line {
    fill: none;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
    vector-effect: non-scaling-stroke;
  }

  .graph__line--download {
    stroke: var(--md-sys-color-primary);
  }

  .graph__line--upload {
    stroke: var(--md-sys-color-tertiary);
  }

  .graph__dot--download {
    fill: var(--md-sys-color-primary);
  }

  .graph__dot--upload {
    fill: var(--md-sys-color-tertiary);
  }

  .graph__legend {
    display: flex;
    flex-wrap: wrap;
    gap: var(--md-sys-space-3);
    color: var(--md-sys-color-on-surface-variant);
  }

  .graph__legend-item {
    display: inline-flex;
    align-items: center;
    gap: var(--md-sys-space-1);
  }

  .graph__swatch {
    width: 0.75rem;
    height: 0.1875rem;
    border-radius: var(--md-sys-shape-corner-full);
  }

  .graph__swatch--download {
    background: var(--md-sys-color-primary);
  }

  .graph__swatch--upload {
    background: var(--md-sys-color-tertiary);
  }

  .graph__empty {
    margin: 0;
    color: var(--md-sys-color-on-surface-variant);
  }
</style>
