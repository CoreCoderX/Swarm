import { createRawSnippet } from "svelte";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";

import {
  BottomSheet,
  Dialog,
  Menu,
  SideSheet,
  Snackbar,
  TabPanel,
  Tabs,
  Tooltip,
  dismissTopOverlay,
  type MenuItem,
  type TabItem,
} from "../index.js";

function htmlSnippet(html: string) {
  return createRawSnippet(() => ({ render: () => html }));
}

const menuItems: MenuItem[] = [
  { id: "copy", label: "Copy magnet link" },
  { id: "divider", label: "", kind: "divider" },
  { id: "auto", label: "Start when added", kind: "checkbox", checked: true },
  { id: "limit", label: "Limit download", kind: "radio", checked: false },
  { id: "remove", label: "Remove torrent", disabled: true, danger: true },
];

describe("Menu", () => {
  it("renders nothing while closed", () => {
    render(Menu, {
      props: {
        open: false,
        items: menuItems,
        label: "Torrent actions",
        onclose: vi.fn(),
        onselect: vi.fn(),
      },
    });
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("renders item kinds, focuses the checked item, and navigates with the keyboard", async () => {
    const onselect = vi.fn();
    const onclose = vi.fn();
    render(Menu, {
      props: { open: true, items: menuItems, label: "Torrent actions", onclose, onselect },
    });
    const menu = screen.getByRole("menu", { name: "Torrent actions" });
    expect(screen.getByRole("separator")).toBeInTheDocument();
    expect(screen.getByRole("menuitemcheckbox", { name: "Start when added" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByRole("menuitemradio", { name: "Limit download" })).toHaveAttribute(
      "aria-checked",
      "false",
    );
    expect(screen.getByRole("menuitem", { name: "Remove torrent" })).toBeDisabled();

    const checked = screen.getByRole("menuitemcheckbox", { name: "Start when added" });
    await waitFor(() => expect(checked).toHaveFocus());

    await fireEvent.keyDown(checked, { key: "ArrowDown" });
    const limit = screen.getByRole("menuitemradio", { name: "Limit download" });
    expect(limit).toHaveFocus();

    await fireEvent.keyDown(limit, { key: "ArrowDown" });
    expect(screen.getByRole("menuitem", { name: "Copy magnet link" })).toHaveFocus();

    await fireEvent.keyDown(document.activeElement ?? menu, { key: "ArrowUp" });
    expect(limit).toHaveFocus();

    await fireEvent.keyDown(limit, { key: "Home" });
    expect(screen.getByRole("menuitem", { name: "Copy magnet link" })).toHaveFocus();
    await fireEvent.keyDown(document.activeElement ?? menu, { key: "End" });
    expect(limit).toHaveFocus();

    await fireEvent.keyDown(limit, { key: "c" });
    expect(screen.getByRole("menuitem", { name: "Copy magnet link" })).toHaveFocus();

    await fireEvent.click(limit);
    expect(onselect).toHaveBeenCalledWith(menuItems[3]);
    expect(onclose).toHaveBeenCalledTimes(1);
  });

  it("closes on Escape and restores focus to the previously focused element", async () => {
    const trigger = document.createElement("button");
    trigger.textContent = "Actions";
    document.body.append(trigger);
    trigger.focus();
    const onclose = vi.fn();
    const view = render(Menu, {
      props: { open: true, items: menuItems, label: "Torrent actions", onclose, onselect: vi.fn() },
    });
    const checked = await screen.findByRole("menuitemcheckbox", { name: "Start when added" });
    await waitFor(() => expect(checked).toHaveFocus());
    await fireEvent.keyDown(checked, { key: "Escape" });
    expect(onclose).toHaveBeenCalledTimes(1);

    await view.rerender({
      open: false,
      items: menuItems,
      label: "Torrent actions",
      onclose,
      onselect: vi.fn(),
    });
    await waitFor(() => expect(trigger).toHaveFocus());
    trigger.remove();
  });

  it("closes on outside presses but ignores the owning trigger", async () => {
    const owner = document.createElement("div");
    const ownerButton = document.createElement("button");
    owner.append(ownerButton);
    document.body.append(owner);
    const onclose = vi.fn();
    const view = render(Menu, {
      props: {
        open: true,
        items: menuItems,
        label: "Torrent actions",
        owner,
        onclose,
        onselect: vi.fn(),
      },
    });
    await waitFor(() =>
      expect(screen.getByRole("menuitemcheckbox", { name: "Start when added" })).toHaveFocus(),
    );

    await fireEvent.pointerDown(ownerButton);
    expect(onclose).not.toHaveBeenCalled();

    await fireEvent.pointerDown(document.body);
    expect(onclose).toHaveBeenCalledTimes(1);

    view.unmount();
    owner.remove();
  });
});

describe("Dialog", () => {
  function dialogProps() {
    return {
      open: true,
      title: "Remove torrent?",
      children: htmlSnippet(
        "<p>Delete ubuntu-24.04.1-desktop-amd64.iso and its 5.8 GB of data?</p>",
      ),
      actions: htmlSnippet(
        '<span><button type="button">Keep files</button><button type="button">Remove</button></span>',
      ),
      closeLabel: "Close dialog",
      onclose: vi.fn(),
    };
  }

  it("is a labelled modal that traps focus, closes on Escape, and restores focus", async () => {
    const trigger = document.createElement("button");
    trigger.textContent = "Remove";
    document.body.append(trigger);
    trigger.focus();
    const props = dialogProps();
    const view = render(Dialog, { props });
    const dialog = screen.getByRole("dialog", { name: "Remove torrent?" });
    expect(dialog).toHaveAttribute("aria-modal", "true");
    const inside = within(dialog);
    const close = inside.getByRole("button", { name: "Close dialog" });
    const last = inside.getByRole("button", { name: "Remove" });
    expect(close).toHaveFocus();

    await fireEvent.keyDown(close, { key: "Tab", shiftKey: true });
    expect(last).toHaveFocus();
    await fireEvent.keyDown(last, { key: "Tab" });
    expect(close).toHaveFocus();

    await fireEvent.keyDown(last, { key: "Escape" });
    expect(props.onclose).toHaveBeenCalledTimes(1);

    await fireEvent.click(inside.getByRole("button", { name: "Keep files" }));
    await fireEvent.click(document.querySelector(".scrim__backdrop") ?? dialog);
    expect(props.onclose).toHaveBeenCalledTimes(2);

    view.unmount();
    await waitFor(() => expect(trigger).toHaveFocus());
    trigger.remove();
  });

  it("keeps very long titles accessible in full while the visual title is clamped", () => {
    const longTitle = "Series.S01E01." + "very-long-segment-".repeat(8);
    render(Dialog, { props: { ...dialogProps(), title: longTitle } });
    const heading = screen.getByRole("heading", { level: 2, name: longTitle });
    expect(heading).toHaveAttribute("title", longTitle);
  });

  it("supports non-dismissible alert dialogs", async () => {
    const onclose = vi.fn();
    render(Dialog, {
      props: {
        open: true,
        title: "Download failed",
        role: "alertdialog",
        dismissible: false,
        closeLabel: "Close dialog",
        children: htmlSnippet("<p>The disk is full.</p>"),
        actions: htmlSnippet('<button type="button">Choose another folder</button>'),
        onclose,
      },
    });
    const dialog = screen.getByRole("alertdialog", { name: "Download failed" });
    expect(within(dialog).queryByRole("button", { name: "Close dialog" })).toBeNull();
    const backdrop = document.querySelector(".scrim__backdrop");
    expect(backdrop).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Choose another folder" })).toHaveFocus();
    await fireEvent.keyDown(dialog, { key: "Escape" });
    expect(onclose).not.toHaveBeenCalled();
  });
});

describe("BottomSheet and SideSheet", () => {
  it("renders a labelled bottom sheet that closes via Escape and the close button", async () => {
    const onclose = vi.fn();
    render(BottomSheet, {
      props: {
        open: true,
        title: "File priorities",
        closeLabel: "Close file priorities",
        children: htmlSnippet("<p>Set each file to skip, normal, or high.</p>"),
        onclose,
      },
    });
    const sheet = screen.getByRole("dialog", { name: "File priorities" });
    expect(sheet).toHaveAttribute("aria-modal", "true");
    await fireEvent.keyDown(sheet, { key: "Escape" });
    expect(onclose).toHaveBeenCalledTimes(1);
    await fireEvent.click(within(sheet).getByRole("button", { name: "Close file priorities" }));
    expect(onclose).toHaveBeenCalledTimes(2);
  });

  it("renders footer actions and supports non-dismissible alert bottom sheets", async () => {
    const onclose = vi.fn();
    render(BottomSheet, {
      props: {
        open: true,
        title: "Remove torrent?",
        closeLabel: "Close remove confirmation",
        role: "alertdialog",
        dismissible: false,
        children: htmlSnippet("<p>Delete the downloaded files too?</p>"),
        actions: htmlSnippet(
          '<span><button type="button">Cancel</button><button type="button">Remove</button></span>',
        ),
        onclose,
      },
    });
    const sheet = screen.getByRole("alertdialog", { name: "Remove torrent?" });
    expect(sheet).toHaveAttribute("aria-modal", "true");
    expect(within(sheet).queryByRole("button", { name: "Close remove confirmation" })).toBeNull();
    const footer = sheet.querySelector("footer");
    expect(footer).not.toBeNull();
    expect(
      within(footer as HTMLElement).getByRole("button", { name: "Remove" }),
    ).toBeInTheDocument();
    expect(document.querySelector(".scrim__backdrop")).toBeDisabled();
    expect(within(sheet).getByRole("button", { name: "Cancel" })).toHaveFocus();

    await fireEvent.keyDown(sheet, { key: "Escape" });
    await fireEvent.click(within(sheet).getByRole("button", { name: "Remove" }));
    expect(onclose).not.toHaveBeenCalled();
  });

  it("renders side sheets on either logical edge with footer actions", async () => {
    const onclose = vi.fn();
    const view = render(SideSheet, {
      props: {
        open: true,
        title: "Tracker details",
        closeLabel: "Close tracker details",
        side: "start",
        children: htmlSnippet("<p>udp://tracker.example.invalid:80/announce</p>"),
        actions: htmlSnippet('<button type="button">Copy announce URL</button>'),
        onclose,
      },
    });
    const sheet = screen.getByRole("dialog", { name: "Tracker details" });
    expect(sheet.parentElement?.getAttribute("data-side")).toBe("start");
    expect(screen.getByRole("button", { name: "Copy announce URL" })).toBeInTheDocument();
    await fireEvent.keyDown(sheet, { key: "Escape" });
    expect(onclose).toHaveBeenCalledTimes(1);

    await view.rerender({
      open: false,
      title: "Tracker details",
      closeLabel: "Close tracker details",
      children: htmlSnippet("<p>hidden</p>"),
      onclose,
    });
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("overlay dismissal stack", () => {
  function stackedDialog(title: string, onclose: () => void) {
    return {
      open: true,
      title,
      closeLabel: `Close ${title}`,
      children: htmlSnippet("<p>Body</p>"),
      onclose,
    };
  }

  it("reports when no overlay is open", () => {
    expect(dismissTopOverlay()).toBe("none");
  });

  it("dismisses only the topmost modal and exposes the one below afterwards", () => {
    const lowerClose = vi.fn();
    const upperClose = vi.fn();
    const lower = render(Dialog, { props: stackedDialog("Lower dialog", lowerClose) });
    const upper = render(Dialog, { props: stackedDialog("Upper dialog", upperClose) });

    expect(dismissTopOverlay()).toBe("dismissed");
    expect(upperClose).toHaveBeenCalledTimes(1);
    expect(lowerClose).not.toHaveBeenCalled();

    upper.unmount();
    expect(dismissTopOverlay()).toBe("dismissed");
    expect(lowerClose).toHaveBeenCalledTimes(1);
    lower.unmount();
  });

  it("blocks dismissal for a non-dismissible alert dialog", () => {
    const onclose = vi.fn();
    render(Dialog, {
      props: {
        ...stackedDialog("Blocking alert", onclose),
        role: "alertdialog",
        dismissible: false,
      },
    });

    expect(dismissTopOverlay()).toBe("blocked");
    expect(onclose).not.toHaveBeenCalled();
  });

  it("closes a menu over a dialog before closing the dialog", async () => {
    const dialogClose = vi.fn();
    const menuClose = vi.fn();
    const dialog = render(Dialog, { props: stackedDialog("Player", dialogClose) });
    const menu = render(Menu, {
      props: {
        open: true,
        items: menuItems,
        label: "Track actions",
        onclose: menuClose,
        onselect: vi.fn(),
      },
    });
    const checked = screen.getByRole("menuitemcheckbox", { name: "Start when added" });
    await waitFor(() => expect(checked).toHaveFocus());

    expect(dismissTopOverlay()).toBe("dismissed");
    expect(menuClose).toHaveBeenCalledTimes(1);
    expect(dialogClose).not.toHaveBeenCalled();

    menu.unmount();
    await fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    expect(dialogClose).toHaveBeenCalledTimes(1);
    dialog.unmount();
  });

  it("routes Escape to the topmost modal only", async () => {
    const lowerClose = vi.fn();
    const upperClose = vi.fn();
    const lower = render(Dialog, { props: stackedDialog("Lower dialog", lowerClose) });
    const upper = render(Dialog, { props: stackedDialog("Upper dialog", upperClose) });
    const upperDialog = screen.getAllByRole("dialog")[1];
    if (upperDialog === undefined) {
      throw new Error("upper dialog did not render");
    }
    const upperCloseButton = within(upperDialog).getByRole("button", {
      name: "Close Upper dialog",
    });
    await waitFor(() => expect(upperCloseButton).toHaveFocus());

    await fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    expect(upperClose).toHaveBeenCalledTimes(1);
    expect(lowerClose).not.toHaveBeenCalled();
    upper.unmount();
    lower.unmount();
  });
});

describe("Snackbar", () => {
  it("announces status messages and dispatches action and dismiss handlers", async () => {
    const onaction = vi.fn();
    const ondismiss = vi.fn();
    render(Snackbar, {
      props: {
        open: true,
        message: "ubuntu-24.04.1.iso added to the queue",
        actionLabel: "Show",
        onaction,
        dismissLabel: "Dismiss notification",
        ondismiss,
      },
    });
    const status = screen.getByRole("status");
    expect(status).toHaveAttribute("aria-live", "polite");
    await fireEvent.click(screen.getByRole("button", { name: "Show" }));
    expect(onaction).toHaveBeenCalledTimes(1);
    await fireEvent.click(screen.getByRole("button", { name: "Dismiss notification" }));
    expect(ondismiss).toHaveBeenCalledTimes(1);
  });

  it("uses assertive alerts for errors and renders nothing when closed", () => {
    const view = render(Snackbar, {
      props: { open: true, message: "The disk is full.", role: "alert" },
    });
    expect(screen.getByRole("alert")).toHaveAttribute("aria-live", "assertive");
    view.rerender({ open: false, message: "The disk is full.", role: "alert" });
    return waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });
});

describe("Tooltip", () => {
  it("links the tooltip while open and preserves existing descriptions", async () => {
    render(Tooltip, {
      props: {
        content: "Pause all active downloads",
        placement: "bottom",
        children: htmlSnippet(
          '<button type="button" aria-describedby="external-hint">Pause</button>',
        ),
      },
    });
    const trigger = screen.getByRole("button", { name: "Pause" });
    const tooltip = screen.getByRole("tooltip");
    expect(tooltip).toHaveTextContent("Pause all active downloads");
    expect(tooltip).toHaveAttribute("data-open", "false");
    expect(trigger).toHaveAttribute("aria-describedby", "external-hint");

    await fireEvent.focusIn(trigger);
    expect(tooltip).toHaveAttribute("data-open", "true");
    expect(trigger.getAttribute("aria-describedby")).toBe(`external-hint ${tooltip.id}`);

    await fireEvent.keyDown(trigger, { key: "Escape" });
    expect(tooltip).toHaveAttribute("data-open", "false");
    expect(trigger).toHaveAttribute("aria-describedby", "external-hint");
  });

  it("opens on pointer hover and closes on pointer leave", async () => {
    render(Tooltip, {
      props: {
        content: "Copy magnet link",
        children: htmlSnippet('<button type="button">Copy</button>'),
      },
    });
    const trigger = screen.getByRole("button", { name: "Copy" });
    const tooltip = screen.getByRole("tooltip");
    const anchor = trigger.parentElement;
    if (anchor === null) {
      throw new Error("tooltip anchor missing");
    }
    await fireEvent.pointerEnter(anchor);
    expect(tooltip).toHaveAttribute("data-open", "true");
    expect(trigger).toHaveAttribute("aria-describedby", tooltip.id);
    await fireEvent.pointerLeave(anchor);
    expect(tooltip).toHaveAttribute("data-open", "false");
    expect(trigger).not.toHaveAttribute("aria-describedby");
  });
});

describe("Tabs and TabPanel", () => {
  const tabs: TabItem[] = [
    { id: "general", label: "General" },
    { id: "files", label: "Files" },
    { id: "peers", label: "Peers", disabled: true },
    { id: "trackers", label: "Trackers" },
  ];

  function renderTabs(selected = "general", dir: "ltr" | "rtl" = "ltr") {
    const onselect = vi.fn();
    const wrapper = document.createElement("div");
    wrapper.dir = dir;
    document.body.append(wrapper);
    const view = render(
      Tabs,
      {
        props: {
          idBase: "torrent",
          tabs,
          selected,
          label: "Torrent details",
          onselect,
        },
      },
      { baseElement: wrapper },
    );
    return { ...view, onselect, wrapper };
  }

  it("implements roving tabindex, selection, and arrow key navigation with disabled skipping", async () => {
    const { onselect, wrapper } = renderTabs();
    const tablist = screen.getByRole("tablist", { name: "Torrent details" });
    expect(tablist).toBeInTheDocument();
    const general = screen.getByRole("tab", { name: "General" });
    const files = screen.getByRole("tab", { name: "Files" });
    expect(general).toHaveAttribute("aria-selected", "true");
    expect(general).toHaveAttribute("tabindex", "0");
    expect(files).toHaveAttribute("tabindex", "-1");
    expect(general).toHaveAttribute("aria-controls", "torrent-panel-general");
    expect(screen.getByRole("tab", { name: "Peers" })).toBeDisabled();

    general.focus();
    await fireEvent.keyDown(general, { key: "ArrowRight" });
    expect(onselect).toHaveBeenCalledWith("files");
    expect(files).toHaveFocus();

    await fireEvent.keyDown(files, { key: "ArrowRight" });
    expect(onselect).toHaveBeenLastCalledWith("trackers");
    expect(screen.getByRole("tab", { name: "Trackers" })).toHaveFocus();

    await fireEvent.keyDown(document.activeElement ?? tablist, { key: "Home" });
    expect(onselect).toHaveBeenLastCalledWith("general");
    expect(general).toHaveFocus();

    await fireEvent.keyDown(general, { key: "End" });
    expect(onselect).toHaveBeenLastCalledWith("trackers");
    await fireEvent.click(screen.getByRole("tab", { name: "Files" }));
    expect(onselect).toHaveBeenLastCalledWith("files");
    wrapper.remove();
  });

  it("flips horizontal arrow keys in RTL layouts", async () => {
    const { onselect, wrapper } = renderTabs("files", "rtl");
    const files = screen.getByRole("tab", { name: "Files" });
    files.focus();
    await fireEvent.keyDown(files, { key: "ArrowRight" });
    expect(onselect).toHaveBeenLastCalledWith("general");
    expect(screen.getByRole("tab", { name: "General" })).toHaveFocus();
    await fireEvent.keyDown(document.activeElement ?? files, { key: "ArrowLeft" });
    expect(onselect).toHaveBeenLastCalledWith("files");
    wrapper.remove();
  });

  it("links tabs to a focusable tabpanel", async () => {
    renderTabs();
    render(TabPanel, {
      props: {
        idBase: "torrent",
        tabId: "general",
        active: true,
        children: htmlSnippet("<p>Added 2 minutes ago</p>"),
      },
    });
    const panel = screen.getByRole("tabpanel", { name: "General" });
    expect(panel).toHaveAttribute("id", "torrent-panel-general");
    expect(panel).toHaveAttribute("tabindex", "0");
    expect(panel).toBeVisible();
    await screen.findByText("Added 2 minutes ago");
  });
});
