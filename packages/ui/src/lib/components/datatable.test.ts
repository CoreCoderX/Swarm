import type { Component } from "svelte";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";

import { DataTable, type TableColumn } from "../index.js";

interface IsoRow {
  readonly id: string;
  readonly name: string;
  readonly size: string;
  readonly sizeBytes: number;
}

type SortState = { columnId: string; direction: "ascending" | "descending" } | null;

interface IsoTableProps {
  label: string;
  columns: readonly TableColumn<IsoRow>[];
  rows: readonly IsoRow[];
  rowHeight?: number;
  height?: number;
  sort?: SortState;
  onsort?: (columnId: string) => void;
  onrowactivate?: (row: IsoRow, index: number) => void;
  onrowselect?: (row: IsoRow, index: number) => void;
  onrangechange?: (start: number, end: number) => void;
  emptyText?: string;
  selectedIndex?: number | null;
  class?: string;
}

const IsoTable = DataTable as unknown as Component<IsoTableProps>;

const columns: readonly TableColumn<IsoRow>[] = [
  { id: "name", header: "Distribution", cell: (row) => row.name, sortable: true, width: "2fr" },
  {
    id: "size",
    header: "Size",
    cell: (row) => row.size,
    numeric: true,
    sortable: true,
    width: "6rem",
  },
  { id: "id", header: "Identifier", cell: (row) => row.id },
];

function makeRows(count: number): IsoRow[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `iso-${String(index + 1).padStart(4, "0")}`,
    name: `Distribution ${index + 1}`,
    size: `${index + 1}.0 GB`,
    sizeBytes: index,
  }));
}

function cellAt(row: number, col: number): HTMLElement {
  const cell = document.querySelector<HTMLElement>(
    `[data-cell-row="${row}"][data-cell-col="${col}"]`,
  );
  if (cell === null) {
    throw new Error(`cell ${row}:${col} is not rendered`);
  }
  return cell;
}

function renderedRows(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>('[role="row"]')).filter(
    (row) => row.getAttribute("aria-rowindex") !== "1",
  );
}

describe("DataTable", () => {
  it("renders an ARIA grid with sortable headers and windowed data rows", () => {
    const rows = makeRows(1000);
    render(IsoTable, {
      props: { label: "Linux ISO catalogue", columns, rows, height: 320, rowHeight: 44 },
    });

    const grid = screen.getByRole("grid", { name: "Linux ISO catalogue" });
    expect(grid).toHaveAttribute("aria-rowcount", "1001");
    expect(grid).toHaveAttribute("aria-colcount", "3");

    const headers = screen.getAllByRole("columnheader");
    expect(headers).toHaveLength(3);
    expect(headers[0]).toHaveAttribute("aria-colindex", "1");
    expect(headers[0]).toHaveAttribute("aria-sort", "none");
    expect(headers[2]).not.toHaveAttribute("aria-sort");
    expect(headers[1]).toHaveClass("data-table__cell--numeric");
    expect(headers[0]?.parentElement).toHaveAttribute("aria-rowindex", "1");

    const visible = renderedRows();
    expect(visible.length).toBeGreaterThan(0);
    expect(visible.length).toBeLessThan(30);
    expect(visible[0]).toHaveAttribute("aria-rowindex", "2");
    expect(visible[0]).toHaveTextContent("Distribution 1");
    expect(visible[0]).toHaveAttribute("role", "row");
    expect(cellAt(1, 0)).toHaveTextContent("Distribution 1");
    expect(cellAt(1, 0)).toHaveAttribute("title", "Distribution 1");
    expect(cellAt(1, 1)).toHaveClass("data-table__cell--numeric");
    expect(cellAt(1, 0)).toHaveAttribute("aria-colindex", "1");
    expect(cellAt(1, 2)).toHaveAttribute("aria-colindex", "3");
    expect(grid.querySelector('[aria-rowindex="202"]')).toBeNull();
  });

  it("marks the selected data row for assistive technology and styling", () => {
    const rows = makeRows(10);
    render(IsoTable, {
      props: { label: "Linux ISO catalogue", columns, rows, selectedIndex: 1 },
    });
    const selected = document.querySelector('[aria-selected="true"]');
    expect(selected).not.toBeNull();
    expect(selected).toHaveAttribute("aria-rowindex", "3");
    expect(selected).toHaveClass("data-table__row--selected");
    expect(document.querySelector('[aria-selected="false"]')).toHaveAttribute("aria-rowindex", "2");
  });

  it("windows rows on scroll while keeping aria-rowcount stable", async () => {
    const rows = makeRows(1000);
    render(IsoTable, { props: { label: "Linux ISO catalogue", columns, rows } });
    const viewport = document.querySelector<HTMLElement>(".data-table__viewport");
    if (viewport === null) {
      throw new Error("viewport missing");
    }
    expect(document.querySelector('[aria-rowindex="2"]')).not.toBeNull();
    expect(document.querySelector('[aria-rowindex="202"]')).toBeNull();

    viewport.scrollTop = 200 * 44;
    await fireEvent.scroll(viewport);

    await waitFor(() => expect(document.querySelector('[aria-rowindex="202"]')).not.toBeNull());
    expect(document.querySelector('[aria-rowindex="101"]')).toBeNull();
    // The initial active row (data row 1) stays mounted even though it is
    // scrolled out of the window, so keyboard focus is never lost.
    expect(document.querySelector('[aria-rowindex="2"]')).not.toBeNull();
    expect(renderedRows().length).toBeLessThan(30);
    expect(screen.getByRole("grid")).toHaveAttribute("aria-rowcount", "1001");
  });

  it("reports the visible half-open row range as the viewport scrolls", async () => {
    const rows = makeRows(100);
    const onrangechange = vi.fn();
    render(IsoTable, {
      props: {
        label: "Linux ISO catalogue",
        columns,
        rows,
        height: 320,
        rowHeight: 44,
        onrangechange,
      },
    });
    await waitFor(() => expect(onrangechange).toHaveBeenLastCalledWith(0, 7));

    const viewport = document.querySelector<HTMLElement>(".data-table__viewport");
    if (viewport === null) {
      throw new Error("viewport missing");
    }
    const callsBeforeScroll = onrangechange.mock.calls.length;
    viewport.scrollTop = 50 * 44;
    await fireEvent.scroll(viewport);
    await waitFor(() => expect(onrangechange).toHaveBeenLastCalledWith(50, 57));

    // Repeating the same range does not notify again.
    await fireEvent.scroll(viewport);
    expect(onrangechange).toHaveBeenCalledTimes(callsBeforeScroll + 1);
  });

  it("clamps the visible range for empty and short tables", async () => {
    const empty = vi.fn();
    const view = render(IsoTable, {
      props: {
        label: "Linux ISO catalogue",
        columns,
        rows: [],
        height: 320,
        rowHeight: 44,
        onrangechange: empty,
      },
    });
    await waitFor(() => expect(empty).toHaveBeenLastCalledWith(0, 0));

    const short = vi.fn();
    await view.rerender({
      label: "Linux ISO catalogue",
      columns,
      rows: makeRows(3),
      height: 320,
      rowHeight: 44,
      onrangechange: short,
    });
    await waitFor(() => expect(short).toHaveBeenLastCalledWith(0, 3));
  });

  it("reports row selection on click and focus without firing on the header", async () => {
    const rows = makeRows(10);
    const onrowselect = vi.fn();
    render(IsoTable, {
      props: { label: "Linux ISO catalogue", columns, rows, onrowselect },
    });
    await fireEvent.click(cellAt(2, 1));
    expect(onrowselect).toHaveBeenLastCalledWith(rows[1], 1);
    const callsAfterClick = onrowselect.mock.calls.length;
    await fireEvent.click(cellAt(0, 0));
    expect(onrowselect).toHaveBeenCalledTimes(callsAfterClick);
  });

  it("supports grid keyboard movement, paging, and Ctrl+Home/End navigation", async () => {
    const rows = makeRows(1000);
    render(IsoTable, { props: { label: "Linux ISO catalogue", columns, rows } });

    await fireEvent.click(cellAt(1, 0));
    expect(cellAt(1, 0)).toHaveFocus();
    expect(cellAt(1, 0)).toHaveAttribute("tabindex", "0");
    expect(cellAt(1, 1)).toHaveAttribute("tabindex", "-1");

    await fireEvent.keyDown(cellAt(1, 0), { key: "ArrowRight" });
    await waitFor(() => expect(cellAt(1, 1)).toHaveFocus());
    expect(cellAt(1, 1)).toHaveAttribute("tabindex", "0");
    expect(cellAt(1, 0)).toHaveAttribute("tabindex", "-1");

    await fireEvent.keyDown(cellAt(1, 1), { key: "ArrowDown" });
    await waitFor(() => expect(cellAt(2, 1)).toHaveFocus());

    await fireEvent.keyDown(cellAt(2, 1), { key: "ArrowRight" });
    await waitFor(() => expect(cellAt(2, 2)).toHaveFocus());
    await fireEvent.keyDown(cellAt(2, 2), { key: "ArrowRight" });
    await waitFor(() => expect(cellAt(2, 2)).toHaveFocus());

    await fireEvent.keyDown(cellAt(2, 2), { key: "Home" });
    await waitFor(() => expect(cellAt(2, 0)).toHaveFocus());
    await fireEvent.keyDown(cellAt(2, 0), { key: "End" });
    await waitFor(() => expect(cellAt(2, 2)).toHaveFocus());

    await fireEvent.keyDown(cellAt(2, 2), { key: "PageDown" });
    await waitFor(() => expect(cellAt(8, 2)).toHaveFocus());
    await fireEvent.keyDown(cellAt(8, 2), { key: "PageUp" });
    await waitFor(() => expect(cellAt(2, 2)).toHaveFocus());

    await fireEvent.keyDown(cellAt(2, 2), { key: "ArrowUp" });
    await waitFor(() => expect(cellAt(1, 2)).toHaveFocus());
    await fireEvent.keyDown(cellAt(1, 2), { key: "ArrowUp" });
    await waitFor(() => expect(cellAt(0, 2)).toHaveFocus());

    await fireEvent.keyDown(cellAt(0, 2), { key: "ArrowDown" });
    await waitFor(() => expect(cellAt(1, 2)).toHaveFocus());
    await fireEvent.keyDown(cellAt(1, 2), { key: "Home", ctrlKey: true });
    await waitFor(() => expect(cellAt(0, 0)).toHaveFocus());

    await fireEvent.keyDown(cellAt(0, 0), { key: "End", metaKey: true });
    await waitFor(() => expect(cellAt(1000, 2)).toHaveFocus());
    expect(document.querySelector('[aria-rowindex="1001"]')).not.toBeNull();
    expect(renderedRows().length).toBeLessThan(30);
  });

  it("flips horizontal arrow keys inside RTL containers", async () => {
    const rows = makeRows(20);
    const wrapper = document.createElement("div");
    wrapper.dir = "rtl";
    document.body.append(wrapper);
    render(
      IsoTable,
      { props: { label: "Linux ISO catalogue", columns, rows } },
      { baseElement: wrapper },
    );

    await fireEvent.click(cellAt(1, 1));
    await fireEvent.keyDown(cellAt(1, 1), { key: "ArrowRight" });
    await waitFor(() => expect(cellAt(1, 0)).toHaveFocus());
    await fireEvent.keyDown(cellAt(1, 0), { key: "ArrowRight" });
    await waitFor(() => expect(cellAt(1, 0)).toHaveFocus());
    await fireEvent.keyDown(cellAt(1, 0), { key: "ArrowLeft" });
    await waitFor(() => expect(cellAt(1, 1)).toHaveFocus());
    wrapper.remove();
  });

  it("sorts on header click, Enter, and Space, and reflects controlled sort state", async () => {
    const rows = makeRows(10);
    const onsort = vi.fn();
    const view = render(IsoTable, {
      props: {
        label: "Linux ISO catalogue",
        columns,
        rows,
        sort: { columnId: "size", direction: "descending" },
        onsort,
      },
    });
    expect(cellAt(0, 1)).toHaveAttribute("aria-sort", "descending");
    expect(cellAt(0, 0)).toHaveAttribute("aria-sort", "none");

    await fireEvent.click(cellAt(0, 0));
    expect(onsort).toHaveBeenLastCalledWith("name");
    await fireEvent.click(cellAt(0, 2));
    expect(onsort).toHaveBeenCalledTimes(1);

    cellAt(0, 1).focus();
    await fireEvent.keyDown(cellAt(0, 1), { key: "Enter" });
    expect(onsort).toHaveBeenLastCalledWith("size");
    cellAt(0, 0).focus();
    await fireEvent.keyDown(cellAt(0, 0), { key: " " });
    expect(onsort).toHaveBeenLastCalledWith("name");
    await fireEvent.keyDown(cellAt(0, 0), { key: "Tab" });
    expect(onsort).toHaveBeenCalledTimes(3);

    await view.rerender({
      label: "Linux ISO catalogue",
      columns,
      rows,
      sort: { columnId: "name", direction: "ascending" },
      onsort,
    });
    await waitFor(() => expect(cellAt(0, 0)).toHaveAttribute("aria-sort", "ascending"));
    expect(cellAt(0, 1)).toHaveAttribute("aria-sort", "none");
  });

  it("activates rows with Enter, Space, and double-click", async () => {
    const rows = makeRows(10);
    const onrowactivate = vi.fn();
    render(IsoTable, {
      props: { label: "Linux ISO catalogue", columns, rows, onrowactivate },
    });

    cellAt(3, 1).focus();
    await fireEvent.keyDown(cellAt(3, 1), { key: "Enter" });
    expect(onrowactivate).toHaveBeenLastCalledWith(rows[2], 2);
    await fireEvent.keyDown(cellAt(3, 1), { key: " " });
    expect(onrowactivate).toHaveBeenLastCalledWith(rows[2], 2);

    await fireEvent.dblClick(cellAt(4, 0));
    expect(onrowactivate).toHaveBeenLastCalledWith(rows[3], 3);
    await fireEvent.dblClick(cellAt(0, 0));
    expect(onrowactivate).toHaveBeenCalledTimes(3);

    await fireEvent.dblClick(screen.getByRole("grid"));
    expect(onrowactivate).toHaveBeenCalledTimes(3);
  });

  it("renders a localized empty state spanning all columns", () => {
    render(IsoTable, {
      props: {
        label: "Linux ISO catalogue",
        columns,
        rows: [],
        emptyText: "No distributions match the filters",
      },
    });
    const grid = screen.getByRole("grid", { name: "Linux ISO catalogue" });
    expect(grid).toHaveAttribute("aria-rowcount", "2");
    expect(screen.getAllByRole("row")).toHaveLength(2);
    const emptyRow = screen.getByRole("row", { name: "No distributions match the filters" });
    expect(emptyRow).toHaveAttribute("aria-rowindex", "2");
    const cell = within(emptyRow).getByRole("gridcell");
    expect(cell).toHaveAttribute("aria-colspan", "3");
    expect(cell).toHaveTextContent("No distributions match the filters");
    expect(screen.queryByRole("gridcell", { name: /Distribution/ })).toBeNull();
  });
});
