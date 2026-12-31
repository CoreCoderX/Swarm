<script lang="ts" generics="Row">
  import { tick } from "svelte";

  import { Icon, type IconName } from "../icons/index.js";
  import { clamp, isRtl } from "../internal/dom.js";
  import type { TableColumn } from "./types.js";

  interface SortState {
    readonly columnId: string;
    readonly direction: "ascending" | "descending";
  }

  interface Props {
    /** Accessible name of the grid. */
    label: string;
    columns: readonly TableColumn<Row>[];
    rows: readonly Row[];
    /** Fixed row height in CSS pixels; required for windowed virtualization. */
    rowHeight?: number;
    /** Viewport height in CSS pixels. */
    height?: number;
    /** Current sort column and direction (controlled by the caller). */
    sort?: SortState | null;
    /** Called when a sortable column header is activated. */
    onsort?: (columnId: string) => void;
    /** Called on Enter or double-click of a data cell. */
    onrowactivate?: (row: Row, index: number) => void;
    /** Called when a data cell is clicked or focused, for row selection. */
    onrowselect?: (row: Row, index: number) => void;
    /**
     * Called with the half-open `[start, end)` range of data rows currently
     * visible in the scroll viewport, excluding overscan and the active row.
     */
    onrangechange?: (start: number, end: number) => void;
    /** Shown across the table when there are no rows. */
    emptyText?: string;
    /** Zero-based data row to mark selected; `null` disables row selection. */
    selectedIndex?: number | null;
    class?: string;
  }

  const {
    label,
    columns,
    rows,
    rowHeight = 44,
    height = 320,
    sort = null,
    onsort,
    onrowactivate,
    onrowselect,
    onrangechange,
    emptyText,
    selectedIndex = null,
    class: className = "",
  }: Props = $props();

  const uid = $props.id();
  const OVERSCAN = 3;

  let rootEl: HTMLDivElement | undefined = $state();
  let viewportEl: HTMLDivElement | undefined = $state();
  let scrollTop = $state(0);
  // Cell row coordinates: 0 is the sticky header row, 1..n are data rows.
  let activeRow = $state(1);
  let activeCol = $state(0);

  const maxCol = $derived(Math.max(0, columns.length - 1));
  const safeCol = $derived(clamp(activeCol, 0, maxCol));
  const safeRow = $derived(clamp(activeRow, 0, rows.length));
  const ariaRowCount = $derived(rows.length + 1 + (rows.length === 0 ? 1 : 0));
  const gridTemplate = $derived(
    columns.length === 0
      ? "1fr"
      : columns.map((column) => column.width ?? "minmax(8rem, 1fr)").join(" "),
  );

  const visibleRange = $derived.by(() => {
    const total = rows.length;
    const start = clamp(Math.floor(scrollTop / rowHeight), 0, total);
    const end = clamp(Math.ceil((scrollTop + height - rowHeight) / rowHeight), start, total);
    return { start, end };
  });

  const windowIndices = $derived.by(() => {
    const total = rows.length;
    const { start: firstVisible, end: lastVisible } = visibleRange;
    const start = clamp(firstVisible - OVERSCAN, 0, total);
    const end = clamp(lastVisible + OVERSCAN, 0, total);
    const indices: number[] = [];
    for (let index = start; index < end; index++) {
      indices.push(index);
    }
    // Keep the focused row mounted even while wheel scrolling, so keyboard
    // focus is never dropped when its row scrolls out of the window.
    const activeData = safeRow - 1;
    if (activeData >= 0 && activeData < total && (activeData < start || activeData >= end)) {
      indices.push(activeData);
      indices.sort((a, b) => a - b);
    }
    return indices;
  });

  let lastReportedStart = -1;
  let lastReportedEnd = -1;
  $effect(() => {
    const { start, end } = visibleRange;
    if (start === lastReportedStart && end === lastReportedEnd) {
      return;
    }
    lastReportedStart = start;
    lastReportedEnd = end;
    onrangechange?.(start, end);
  });

  function cellDomId(row: number, col: number): string {
    return `${uid}-r${row}-c${col}`;
  }

  function cellElement(row: number, col: number): HTMLElement | null {
    if (rootEl === undefined) {
      return null;
    }
    return rootEl.querySelector<HTMLElement>(`[data-cell-row="${row}"][data-cell-col="${col}"]`);
  }

  function sortDirection(columnId: string): "ascending" | "descending" | "none" {
    if (sort === null || sort.columnId !== columnId) {
      return "none";
    }
    return sort.direction;
  }

  function isSelected(index: number): boolean {
    return selectedIndex !== null && index === selectedIndex;
  }

  function sortIcon(columnId: string): IconName {
    const direction = sortDirection(columnId);
    if (direction === "ascending") {
      return "expand_less";
    }
    if (direction === "descending") {
      return "expand_more";
    }
    return "sort";
  }

  function ensureVisible(row: number): void {
    if (viewportEl === undefined) {
      return;
    }
    if (row === 0) {
      viewportEl.scrollTop = 0;
      scrollTop = 0;
      return;
    }
    const top = rowHeight + (row - 1) * rowHeight;
    const bottom = top + rowHeight;
    if (top < viewportEl.scrollTop + rowHeight) {
      viewportEl.scrollTop = top - rowHeight;
    } else if (bottom > viewportEl.scrollTop + height) {
      viewportEl.scrollTop = bottom - height;
    }
    scrollTop = viewportEl.scrollTop;
  }

  function moveActive(row: number, col: number): void {
    activeRow = row;
    activeCol = col;
    ensureVisible(row);
    void tick().then(() => {
      cellElement(row, col)?.focus();
    });
  }

  function focusCell(row: number, col: number): void {
    activeRow = row;
    activeCol = col;
    ensureVisible(row);
    cellElement(row, col)?.focus();
  }

  function handleScroll(event: Event & { currentTarget: HTMLDivElement }): void {
    scrollTop = event.currentTarget.scrollTop;
  }

  function cellFromTarget(target: EventTarget | null): { row: number; col: number } | null {
    if (!(target instanceof Element) || rootEl === undefined) {
      return null;
    }
    const cell = target.closest<HTMLElement>("[data-cell-row][data-cell-col]");
    if (cell === null || !rootEl.contains(cell)) {
      return null;
    }
    const row = Number(cell.dataset.cellRow);
    const col = Number(cell.dataset.cellCol);
    if (!Number.isInteger(row) || !Number.isInteger(col)) {
      return null;
    }
    return { row, col };
  }

  function handleClick(event: MouseEvent): void {
    const cell = cellFromTarget(event.target);
    if (cell === null) {
      return;
    }
    focusCell(cell.row, cell.col);
    if (cell.row === 0) {
      const column = columns[cell.col];
      if (column?.sortable === true) {
        onsort?.(column.id);
      }
    } else {
      const row = rows[cell.row - 1];
      if (row !== undefined) {
        onrowselect?.(row, cell.row - 1);
      }
    }
  }

  function handleDoubleClick(event: MouseEvent): void {
    const cell = cellFromTarget(event.target);
    if (cell === null || cell.row === 0) {
      return;
    }
    const row = rows[cell.row - 1];
    if (row !== undefined) {
      onrowactivate?.(row, cell.row - 1);
    }
  }

  function handleFocusIn(event: FocusEvent): void {
    const cell = cellFromTarget(event.target);
    if (cell !== null) {
      activeRow = cell.row;
      activeCol = cell.col;
      if (cell.row > 0) {
        const row = rows[cell.row - 1];
        if (row !== undefined) {
          onrowselect?.(row, cell.row - 1);
        }
      }
    }
  }

  function handleKeydown(event: KeyboardEvent): void {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.classList.contains("data-table__cell")) {
      return;
    }
    const row = safeRow;
    const col = safeCol;
    const lastRow = rows.length;
    const pageStep = Math.max(1, Math.floor(height / rowHeight) - 1);
    const rtl = isRtl(rootEl ?? null);
    let nextRow = row;
    let nextCol = col;

    switch (event.key) {
      case "ArrowRight":
        nextCol = clamp(col + (rtl ? -1 : 1), 0, maxCol);
        break;
      case "ArrowLeft":
        nextCol = clamp(col + (rtl ? 1 : -1), 0, maxCol);
        break;
      case "ArrowDown":
        nextRow = clamp(row + 1, 0, lastRow);
        break;
      case "ArrowUp":
        nextRow = clamp(row - 1, 0, lastRow);
        break;
      case "PageDown":
        nextRow = clamp(row + pageStep, 0, lastRow);
        break;
      case "PageUp":
        nextRow = clamp(row - pageStep, 0, lastRow);
        break;
      case "Home":
        if (event.ctrlKey || event.metaKey) {
          nextRow = 0;
          nextCol = 0;
        } else {
          nextCol = 0;
        }
        break;
      case "End":
        if (event.ctrlKey || event.metaKey) {
          nextRow = lastRow;
          nextCol = maxCol;
        } else {
          nextCol = maxCol;
        }
        break;
      case "Enter":
      case " ":
        event.preventDefault();
        if (row === 0) {
          const column = columns[col];
          if (column?.sortable === true) {
            onsort?.(column.id);
          }
        } else {
          const current = rows[row - 1];
          if (current !== undefined) {
            onrowactivate?.(current, row - 1);
          }
        }
        return;
      default:
        return;
    }

    event.preventDefault();
    moveActive(nextRow, nextCol);
  }
</script>

<div
  bind:this={rootEl}
  class="data-table {className}"
  role="grid"
  tabindex="-1"
  aria-label={label}
  aria-rowcount={ariaRowCount}
  aria-colcount={columns.length}
  onclick={handleClick}
  ondblclick={handleDoubleClick}
  onfocusin={handleFocusIn}
  onkeydown={handleKeydown}
>
  <div
    bind:this={viewportEl}
    class="data-table__viewport"
    style:height={`${height}px`}
    onscroll={handleScroll}
  >
    <div
      class="data-table__header"
      role="row"
      aria-rowindex={1}
      style:grid-template-columns={gridTemplate}
      style:height={`${rowHeight}px`}
    >
      {#each columns as column, colIndex (column.id)}
        {const active = $derived(safeRow === 0 && safeCol === colIndex)}
        <div
          role="columnheader"
          class="data-table__cell data-table__cell--header md-typescale-label-large {column.numeric ===
          true
            ? 'data-table__cell--numeric'
            : ''}"
          data-col={colIndex}
          data-column-id={column.id}
          data-cell-row={0}
          data-cell-col={colIndex}
          data-sortable={column.sortable === true ? "true" : undefined}
          id={cellDomId(0, colIndex)}
          tabindex={active ? 0 : -1}
          aria-colindex={colIndex + 1}
          aria-sort={column.sortable === true ? sortDirection(column.id) : undefined}
        >
          <span class="data-table__header-label">{column.header}</span>
          {#if column.sortable === true}
            <span class="data-table__sort" aria-hidden="true">
              <Icon name={sortIcon(column.id)} size="sm" />
            </span>
          {/if}
        </div>
      {/each}
    </div>

    {#if rows.length > 0}
      <div class="data-table__body" style:height={`${rows.length * rowHeight}px`}>
        {#each windowIndices as rowIndex (rowIndex)}
          {const row = $derived(rows[rowIndex])}
          {#if row !== undefined}
            {const gridRow = rowIndex + 1}
            <div
              class="data-table__row {isSelected(rowIndex) ? 'data-table__row--selected' : ''}"
              role="row"
              aria-rowindex={gridRow + 1}
              aria-selected={selectedIndex !== null ? isSelected(rowIndex) : undefined}
              style:grid-template-columns={gridTemplate}
              style:height={`${rowHeight}px`}
              style:transform={`translateY(${rowIndex * rowHeight}px)`}
            >
              {#each columns as column, colIndex (column.id)}
                {const active = $derived(safeRow === gridRow && safeCol === colIndex)}
                {const value = $derived(column.cell(row))}
                <div
                  role="gridcell"
                  class="data-table__cell md-typescale-body-medium {column.numeric === true
                    ? 'data-table__cell--numeric'
                    : ''}"
                  data-col={colIndex}
                  data-cell-row={gridRow}
                  data-cell-col={colIndex}
                  id={cellDomId(gridRow, colIndex)}
                  tabindex={active ? 0 : -1}
                  aria-colindex={colIndex + 1}
                  title={value}
                >
                  {value}
                </div>
              {/each}
            </div>
          {/if}
        {/each}
      </div>
    {:else}
      <div class="data-table__empty" role="row" aria-rowindex={2}>
        <div
          class="data-table__empty-cell md-typescale-body-medium"
          role="gridcell"
          aria-colspan={Math.max(1, columns.length)}
        >
          {emptyText ?? ""}
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  .data-table {
    position: relative;
    width: 100%;
    min-width: 0;
    border: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    border-radius: var(--md-sys-shape-corner-medium);
    background: var(--md-sys-color-surface);
    color: var(--md-sys-color-on-surface);
    overflow: hidden;
  }

  .data-table__viewport {
    position: relative;
    overflow: auto;
    overscroll-behavior: contain;
    scrollbar-width: thin;
  }

  .data-table__header,
  .data-table__row {
    display: grid;
    align-items: center;
  }

  .data-table__header {
    position: sticky;
    inset-block-start: 0;
    z-index: 2;
    background: var(--md-sys-color-surface-container);
    border-block-end: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
  }

  .data-table__body {
    position: relative;
    min-height: 0;
  }

  .data-table__row {
    position: absolute;
    inset-inline: 0;
    inset-block-start: 0;
    background: var(--md-sys-color-surface);
    border-block-end: var(--md-comp-outline-width) solid var(--md-sys-color-outline-variant);
    will-change: transform;
  }

  .data-table__row:hover {
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 50%),
      var(--md-sys-color-surface)
    );
  }

  .data-table__row--selected,
  .data-table__row--selected:hover {
    background: color-mix(
      in srgb,
      var(--md-sys-color-primary) calc(var(--md-sys-state-focus-opacity) * 100%),
      var(--md-sys-color-surface)
    );
  }

  .data-table__cell {
    display: flex;
    align-items: center;
    min-width: 0;
    height: 100%;
    padding-inline: var(--md-sys-space-4);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    outline-offset: calc(var(--md-comp-focus-ring-offset) * -1);
  }

  .data-table__cell:focus-visible {
    position: relative;
    z-index: 1;
  }

  .data-table__cell--numeric {
    justify-content: flex-end;
    font-variant-numeric: tabular-nums lining-nums;
  }

  .data-table__cell--header {
    gap: var(--md-sys-space-1);
    color: var(--md-sys-color-on-surface-variant);
    user-select: none;
  }

  .data-table__cell--header[data-sortable="true"] {
    cursor: pointer;
  }

  .data-table__cell--header[data-sortable="true"]:hover {
    color: var(--md-sys-color-on-surface);
    background: color-mix(
      in srgb,
      var(--md-sys-color-on-surface) calc(var(--md-sys-state-hover-opacity) * 100%),
      transparent
    );
  }

  .data-table__header-label {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .data-table__sort {
    display: inline-flex;
    flex: none;
    color: var(--md-sys-color-on-surface-variant);
  }

  .data-table__empty {
    padding: var(--md-sys-space-6) var(--md-sys-space-4);
    text-align: center;
  }

  .data-table__empty-cell {
    color: var(--md-sys-color-on-surface-variant);
    overflow-wrap: anywhere;
  }
</style>
