import { createRawSnippet } from "svelte";
import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";

import {
  Button,
  ButtonGroup,
  Fab,
  FabMenu,
  IconButton,
  SplitButton,
  type ButtonGroupItem,
  type FabAction,
  type SplitAction,
} from "../index.js";

function labelSnippet(text: string) {
  return createRawSnippet(() => ({ render: () => `<span>${text}</span>` }));
}

describe("Button", () => {
  it("renders its label and dispatches clicks", async () => {
    const onclick = vi.fn();
    render(Button, { props: { children: labelSnippet("Add torrent"), onclick } });
    const button = screen.getByRole("button", { name: "Add torrent" });
    await fireEvent.click(button);
    expect(onclick).toHaveBeenCalledTimes(1);
    expect(button.getAttribute("data-variant")).toBe("filled");
    expect(button.getAttribute("data-size")).toBe("md");
  });

  it("does not dispatch clicks while disabled", async () => {
    const onclick = vi.fn();
    render(Button, {
      props: { children: labelSnippet("Pause"), disabled: true, onclick, variant: "tonal" },
    });
    const button = screen.getByRole("button", { name: "Pause" });
    expect(button).toBeDisabled();
    await fireEvent.click(button);
    expect(onclick).not.toHaveBeenCalled();
    expect(button.getAttribute("data-variant")).toBe("tonal");
  });

  it("exposes toggle state with aria-pressed and supports icons", () => {
    render(Button, {
      props: {
        children: labelSnippet("Select all"),
        icon: "check",
        pressed: true,
        size: "sm",
        ariaLabel: "Select all visible torrents",
      },
    });
    const button = screen.getByRole("button", { name: "Select all visible torrents" });
    expect(button).toHaveAttribute("aria-pressed", "true");
    expect(button.getAttribute("data-size")).toBe("sm");
    expect(button.querySelector("svg.md-icon")).not.toBeNull();
  });

  it("renders an anchor when href is set", async () => {
    const onclick = vi.fn();
    render(Button, {
      props: { children: labelSnippet("Open docs"), href: "/docs", onclick, variant: "outlined" },
    });
    const link = screen.getByRole("link", { name: "Open docs" });
    expect(link).toHaveAttribute("href", "/docs");
    expect(link).not.toHaveAttribute("aria-pressed");
    await fireEvent.click(link);
    expect(onclick).toHaveBeenCalledTimes(1);
  });

  it("falls back to a disabled button when an href button is disabled", () => {
    render(Button, {
      props: { children: labelSnippet("Unavailable"), href: "/docs", disabled: true },
    });
    expect(screen.queryByRole("link")).toBeNull();
    expect(screen.getByRole("button", { name: "Unavailable" })).toBeDisabled();
  });
});

describe("IconButton", () => {
  it("requires an accessible label and toggles aria-pressed", async () => {
    const onclick = vi.fn();
    render(IconButton, {
      props: {
        icon: "play_arrow",
        label: "Resume download",
        selected: false,
        variant: "filled",
        onclick,
      },
    });
    const button = screen.getByRole("button", { name: "Resume download" });
    expect(button).toHaveAttribute("aria-pressed", "false");
    await fireEvent.click(button);
    expect(onclick).toHaveBeenCalledTimes(1);
  });

  it("exposes menu popup state and disabled state", () => {
    render(IconButton, {
      props: {
        icon: "more_vert",
        label: "More actions",
        hasPopup: "menu",
        expanded: true,
        disabled: true,
      },
    });
    const button = screen.getByRole("button", { name: "More actions" });
    expect(button).toHaveAttribute("aria-haspopup", "menu");
    expect(button).toHaveAttribute("aria-expanded", "true");
    expect(button).toBeDisabled();
  });
});

describe("ButtonGroup", () => {
  const items: ButtonGroupItem[] = [
    { id: "all", label: "All" },
    { id: "active", label: "Active", icon: "download" },
    { id: "done", label: "Completed", disabled: true },
  ];

  it("selects a single option and ignores the current or disabled ones", async () => {
    const onchange = vi.fn();
    render(ButtonGroup, {
      props: { items, value: ["all"], onchange, label: "Filter torrents" },
    });
    const group = screen.getByRole("group", { name: "Filter torrents" });
    expect(group.querySelectorAll("button")).toHaveLength(3);
    expect(screen.getByRole("button", { name: "All" })).toHaveAttribute("aria-pressed", "true");

    await fireEvent.click(screen.getByRole("button", { name: "All" }));
    await fireEvent.click(screen.getByRole("button", { name: "Completed" }));
    expect(onchange).not.toHaveBeenCalled();

    await fireEvent.click(screen.getByRole("button", { name: "Active" }));
    expect(onchange).toHaveBeenCalledWith(["active"]);
  });

  it("toggles independent options in multiple selection mode", async () => {
    const onchange = vi.fn();
    render(ButtonGroup, {
      props: {
        items: items.slice(0, 2),
        value: ["all"],
        onchange,
        label: "Columns",
        selection: "multiple",
      },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Active" }));
    expect(onchange).toHaveBeenCalledWith(["all", "active"]);
    await fireEvent.click(screen.getByRole("button", { name: "All" }));
    expect(onchange).toHaveBeenCalledWith([]);
  });
});

describe("SplitButton", () => {
  const actions: SplitAction[] = [
    { id: "pause", label: "Pause all" },
    { id: "resume", label: "Resume all" },
    { id: "remove", label: "Remove completed", disabled: true },
  ];

  it("dispatches the primary action and opens the secondary menu", async () => {
    const onprimary = vi.fn();
    const onselect = vi.fn();
    render(SplitButton, {
      props: {
        label: "Start all",
        menuLabel: "More queue actions",
        menuListLabel: "Queue actions",
        actions,
        onprimary,
        onselect,
        icon: "play_arrow",
      },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Start all" }));
    expect(onprimary).toHaveBeenCalledTimes(1);

    const trigger = screen.getByRole("button", { name: "More queue actions" });
    expect(trigger).toHaveAttribute("aria-expanded", "false");
    await fireEvent.click(trigger);
    expect(trigger).toHaveAttribute("aria-expanded", "true");
    const menu = screen.getByRole("menu", { name: "Queue actions" });
    expect(menu).toBeInTheDocument();

    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("menuitem", { name: "Pause all" })),
    );
    await fireEvent.click(screen.getByRole("menuitem", { name: "Resume all" }));
    expect(onselect).toHaveBeenCalledWith(actions[1]);
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("closes on Escape and returns focus to the menu trigger", async () => {
    render(SplitButton, {
      props: {
        label: "Start all",
        menuLabel: "More queue actions",
        menuListLabel: "Queue actions",
        actions,
        onprimary: vi.fn(),
        onselect: vi.fn(),
        variant: "outlined",
      },
    });
    const trigger = screen.getByRole("button", { name: "More queue actions" });
    trigger.focus();
    await fireEvent.click(trigger);
    const menu = await screen.findByRole("menu", { name: "Queue actions" });
    await waitFor(() => expect(menu.contains(document.activeElement)).toBe(true));
    await fireEvent.keyDown(document.activeElement ?? menu, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });
});

describe("Fab and FabMenu", () => {
  it("renders a labeled FAB and supports an extended label", async () => {
    const onclick = vi.fn();
    render(Fab, {
      props: {
        icon: "add",
        label: "Add torrent",
        color: "tertiary",
        size: "lg",
        onclick,
      },
    });
    const fab = screen.getByRole("button", { name: "Add torrent" });
    expect(fab.getAttribute("data-color")).toBe("tertiary");
    expect(fab.getAttribute("data-size")).toBe("lg");
    await fireEvent.click(fab);
    expect(onclick).toHaveBeenCalledTimes(1);

    render(Fab, {
      props: { icon: "add", label: "Create torrent", children: labelSnippet("Create") },
    });
    const extended = screen.getByRole("button", { name: "Create torrent" });
    expect(extended.getAttribute("data-extended")).toBe("true");
    expect(extended).toHaveTextContent("Create");
  });

  it("opens an action menu from a FAB and dispatches the chosen action", async () => {
    const actions: FabAction[] = [
      { id: "file", label: "Add torrent file", icon: "upload" },
      { id: "magnet", label: "Add magnet link", icon: "download" },
    ];
    const onselect = vi.fn();
    render(FabMenu, {
      props: {
        icon: "add",
        label: "Add torrent",
        menuLabel: "Add torrent actions",
        actions,
        onselect,
      },
    });
    const trigger = screen.getByRole("button", { name: "Add torrent" });
    await fireEvent.click(trigger);
    expect(screen.getByRole("menu", { name: "Add torrent actions" })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("menuitem", { name: "Add magnet link" }));
    expect(onselect).toHaveBeenCalledWith(actions[1]);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(trigger).toHaveAttribute("aria-expanded", "false");
  });
});
