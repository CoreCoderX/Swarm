import "@testing-library/jest-dom/vitest";

import { createRawSnippet } from "svelte";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, describe, expect, test, vi } from "vitest";

import { viewport } from "#lib/layout/viewport.svelte.ts";

import AdaptiveDialog from "./AdaptiveDialog.svelte";
import AdaptiveSheet from "./AdaptiveSheet.svelte";

function htmlSnippet(html: string) {
  return createRawSnippet(() => ({ render: () => html }));
}

function dialogProps(overrides: Record<string, unknown> = {}) {
  return {
    open: true,
    title: "Remove torrent?",
    closeLabel: "Close remove",
    children: htmlSnippet("<p>Delete the downloaded files too?</p>"),
    actions: htmlSnippet(
      '<span><button type="button">Cancel</button><button type="button">Remove</button></span>',
    ),
    onclose: vi.fn(),
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  viewport.setWidth(1280);
});

describe("AdaptiveDialog", () => {
  test.each([700, 1280])("uses a centered dialog at %i CSS pixels", (width) => {
    viewport.setWidth(width);
    const props = dialogProps();
    const { container } = render(AdaptiveDialog, { props });
    const dialog = screen.getByRole("dialog", { name: "Remove torrent?" });
    expect(container.querySelector(".dialog")).not.toBeNull();
    expect(container.querySelector(".sheet")).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Remove" })).toBeInTheDocument();
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(props.onclose).toHaveBeenCalledTimes(1);
  });

  test("uses a bottom sheet on compact windows with footer actions intact", () => {
    viewport.setWidth(480);
    const props = dialogProps();
    const { container } = render(AdaptiveDialog, { props });
    const sheet = screen.getByRole("dialog", { name: "Remove torrent?" });
    expect(container.querySelector(".sheet")).not.toBeNull();
    expect(container.querySelector(".dialog")).toBeNull();
    expect(sheet).toHaveAttribute("aria-modal", "true");
    expect(within(sheet).getByRole("button", { name: "Cancel" })).toBeInTheDocument();
    expect(within(sheet).getByRole("button", { name: "Remove" })).toBeInTheDocument();
    fireEvent.keyDown(sheet, { key: "Escape" });
    expect(props.onclose).toHaveBeenCalledTimes(1);
  });

  test("forwards alertdialog and non-dismissible semantics to the compact sheet", async () => {
    viewport.setWidth(480);
    const props = dialogProps({ role: "alertdialog", dismissible: false });
    render(AdaptiveDialog, { props });
    const sheet = screen.getByRole("alertdialog", { name: "Remove torrent?" });
    expect(within(sheet).queryByRole("button", { name: "Close remove" })).toBeNull();
    const backdrop = document.querySelector(".scrim__backdrop");
    expect(backdrop).toBeDisabled();
    await fireEvent.keyDown(sheet, { key: "Escape" });
    await fireEvent.click(backdrop ?? sheet);
    expect(props.onclose).not.toHaveBeenCalled();
    expect(within(sheet).getByRole("button", { name: "Cancel" })).toHaveFocus();
  });

  test("swaps the surface when the shared viewport crosses the compact breakpoint", async () => {
    viewport.setWidth(1280);
    const { container } = render(AdaptiveDialog, { props: dialogProps() });
    expect(container.querySelector(".dialog")).not.toBeNull();

    viewport.setWidth(480);
    await waitFor(() => expect(container.querySelector(".sheet")).not.toBeNull());
    expect(container.querySelector(".dialog")).toBeNull();

    viewport.setWidth(700);
    await waitFor(() => expect(container.querySelector(".dialog")).not.toBeNull());
    expect(container.querySelector(".sheet")).toBeNull();
  });
});

describe("AdaptiveSheet", () => {
  test("uses a side sheet on medium and expanded windows", async () => {
    viewport.setWidth(1280);
    const onclose = vi.fn();
    const { container } = render(AdaptiveSheet, {
      props: dialogProps({ side: "start", closeLabel: "Close details", onclose }),
    });
    const sheet = screen.getByRole("dialog", { name: "Remove torrent?" });
    expect(container.querySelector(".side-sheet")).not.toBeNull();
    expect(container.querySelector(".sheet")).toBeNull();
    expect(sheet.parentElement?.getAttribute("data-side")).toBe("start");
    expect(within(sheet).getByRole("button", { name: "Remove" })).toBeInTheDocument();
    await fireEvent.click(within(sheet).getByRole("button", { name: "Close details" }));
    expect(onclose).toHaveBeenCalledTimes(1);
  });

  test("uses a bottom sheet on compact windows", () => {
    viewport.setWidth(480);
    const props = dialogProps();
    const { container } = render(AdaptiveSheet, { props });
    const sheet = screen.getByRole("dialog", { name: "Remove torrent?" });
    expect(container.querySelector(".sheet")).not.toBeNull();
    expect(container.querySelector(".side-sheet")).toBeNull();
    expect(within(sheet).getByRole("button", { name: "Remove" })).toBeInTheDocument();
    fireEvent.keyDown(sheet, { key: "Escape" });
    expect(props.onclose).toHaveBeenCalledTimes(1);
  });
});
