import { createRawSnippet } from "svelte";
import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";

import {
  AppBar,
  Card,
  List,
  ListItem,
  Navigation,
  NavigationBar,
  NavigationDrawer,
  NavigationRail,
  Toolbar,
  type NavigationItem,
} from "../index.js";

function htmlSnippet(html: string) {
  return createRawSnippet(() => ({ render: () => html }));
}

const navItems: NavigationItem[] = [
  { id: "torrents", label: "Torrents", icon: "download" },
  { id: "search", label: "Search", icon: "search", badge: "3" },
  { id: "settings", label: "Settings", icon: "settings", disabled: true },
];

describe("NavigationBar", () => {
  it("marks the current page, exposes badges, and skips the active and disabled items", async () => {
    const onchange = vi.fn();
    render(NavigationBar, {
      props: { items: navItems, value: "torrents", onchange, label: "Primary" },
    });
    const nav = screen.getByRole("navigation", { name: "Primary" });
    expect(nav).toBeInTheDocument();
    const torrents = screen.getByRole("button", { name: "Torrents" });
    expect(torrents).toHaveAttribute("aria-current", "page");
    const search = screen.getByRole("button", { name: "Search (3)" });
    expect(search).not.toHaveAttribute("aria-current");
    expect(search.querySelector(".nav-bar__badge")).toHaveAttribute("aria-hidden", "true");
    expect(screen.getByRole("button", { name: "Settings" })).toBeDisabled();

    await fireEvent.click(torrents);
    expect(onchange).not.toHaveBeenCalled();
    await fireEvent.click(search);
    expect(onchange).toHaveBeenCalledWith("search");
  });
});

describe("NavigationRail", () => {
  it("renders header and footer slots around labelled destinations", async () => {
    const onchange = vi.fn();
    render(NavigationRail, {
      props: {
        items: navItems,
        value: "search",
        onchange,
        label: "Primary",
        header: htmlSnippet('<span><button type="button">Add torrent</button></span>'),
        footer: htmlSnippet('<span><button type="button">Appearance</button></span>'),
      },
    });
    expect(screen.getByRole("navigation", { name: "Primary" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add torrent" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Appearance" })).toBeInTheDocument();
    const search = screen.getByRole("button", { name: "Search (3)" });
    expect(search).toHaveAttribute("aria-current", "page");
    await fireEvent.click(search);
    expect(onchange).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByRole("button", { name: "Torrents" }));
    expect(onchange).toHaveBeenCalledWith("torrents");
  });
});

describe("NavigationDrawer", () => {
  it("renders headline and footer blocks with expandable destinations", async () => {
    const onchange = vi.fn();
    render(NavigationDrawer, {
      props: {
        items: navItems,
        value: "torrents",
        onchange,
        label: "Primary",
        headline: htmlSnippet("<span>Swarm</span>"),
        footer: htmlSnippet('<span><button type="button">Settings dialog</button></span>'),
      },
    });
    expect(screen.getByRole("navigation", { name: "Primary" })).toBeInTheDocument();
    expect(screen.getByText("Swarm")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Settings dialog" })).toBeInTheDocument();
    const search = screen.getByRole("button", { name: /Search/ });
    expect(search).toHaveTextContent("3");
    expect(screen.getByRole("button", { name: "Torrents" })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(screen.getByRole("button", { name: "Settings" })).toBeDisabled();
    await fireEvent.click(search);
    expect(onchange).toHaveBeenCalledWith("search");
  });
});

describe("Navigation", () => {
  it("switches between bar, rail, and drawer based on window size class", () => {
    const props = { items: navItems, value: "torrents", onchange: vi.fn(), label: "Primary" };
    const compact = render(Navigation, { props: { ...props, size: "compact" } });
    expect(compact.container.querySelector(".nav-bar")).not.toBeNull();
    compact.unmount();

    const medium = render(Navigation, { props: { ...props, size: "medium" } });
    expect(medium.container.querySelector(".nav-rail")).not.toBeNull();
    medium.unmount();

    const expanded = render(Navigation, { props: { ...props, size: "expanded" } });
    expect(expanded.container.querySelector(".nav-drawer")).not.toBeNull();
  });
});

describe("AppBar", () => {
  it("renders headings, subtitles, and action slots at the requested level and size", () => {
    render(AppBar, {
      props: {
        title: "Torrents",
        subtitle: "12 active downloads",
        size: "large",
        color: "primary",
        headingLevel: 2,
        leading: htmlSnippet('<span><button type="button">Open menu</button></span>'),
        actions: htmlSnippet('<span><button type="button">Pause all</button></span>'),
      },
    });
    const heading = screen.getByRole("heading", { level: 2, name: "Torrents" });
    expect(heading).toBeInTheDocument();
    expect(screen.getByText("12 active downloads")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open menu" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Pause all" })).toBeInTheDocument();
    const header = heading.closest("header");
    expect(header).toHaveAttribute("data-size", "large");
    expect(header).toHaveAttribute("data-color", "primary");

    const bold = render(AppBar, { props: { title: "Gallery" } });
    expect(screen.getByRole("heading", { level: 1, name: "Gallery" })).toBeInTheDocument();
    expect(bold.container.querySelector(".appbar")).toHaveAttribute("data-size", "small");
  });
});

describe("Toolbar", () => {
  function renderToolbar(
    dir: "ltr" | "rtl" = "ltr",
    orientation: "horizontal" | "vertical" = "horizontal",
  ) {
    const wrapper = document.createElement("div");
    wrapper.dir = dir;
    document.body.append(wrapper);
    const view = render(
      Toolbar,
      {
        props: {
          label: "Queue actions",
          variant: "floating",
          orientation,
          children: htmlSnippet(
            '<span><button type="button">Pause</button><button type="button" disabled>Resume</button><button type="button">Copy</button><button type="button">Remove</button></span>',
          ),
        },
      },
      { baseElement: wrapper },
    );
    return { ...view, wrapper };
  }

  it("implements a single-tab-stop roving toolbar with Home and End", async () => {
    const { wrapper } = renderToolbar();
    const toolbar = screen.getByRole("toolbar", { name: "Queue actions" });
    expect(toolbar).toHaveAttribute("aria-orientation", "horizontal");
    expect(toolbar).toHaveAttribute("data-variant", "floating");
    expect(toolbar).toHaveAttribute("data-orientation", "horizontal");

    const pause = screen.getByRole("button", { name: "Pause" });
    const resume = screen.getByRole("button", { name: "Resume" });
    const copy = screen.getByRole("button", { name: "Copy" });
    const remove = screen.getByRole("button", { name: "Remove" });
    expect(pause).toHaveAttribute("tabindex", "0");
    expect(copy).toHaveAttribute("tabindex", "-1");
    expect(remove).toHaveAttribute("tabindex", "-1");
    expect(resume).toBeDisabled();

    pause.focus();
    await fireEvent.keyDown(pause, { key: "ArrowRight" });
    expect(copy).toHaveFocus();
    expect(copy).toHaveAttribute("tabindex", "0");
    expect(pause).toHaveAttribute("tabindex", "-1");
    await fireEvent.keyDown(copy, { key: "ArrowRight" });
    expect(remove).toHaveFocus();
    await fireEvent.keyDown(remove, { key: "ArrowRight" });
    expect(pause).toHaveFocus();
    await fireEvent.keyDown(pause, { key: "ArrowLeft" });
    expect(remove).toHaveFocus();
    await fireEvent.keyDown(remove, { key: "Home" });
    expect(pause).toHaveFocus();
    await fireEvent.keyDown(pause, { key: "End" });
    expect(remove).toHaveFocus();
    await fireEvent.keyDown(remove, { key: "ArrowDown" });
    expect(remove).toHaveFocus();
    wrapper.remove();
  });

  it("flips horizontal arrows in RTL and follows orientation in vertical toolbars", async () => {
    const rtl = renderToolbar("rtl");
    const pause = screen.getByRole("button", { name: "Pause" });
    const remove = screen.getByRole("button", { name: "Remove" });
    pause.focus();
    await fireEvent.keyDown(pause, { key: "ArrowRight" });
    expect(remove).toHaveFocus();
    await fireEvent.keyDown(remove, { key: "ArrowLeft" });
    expect(pause).toHaveFocus();
    rtl.wrapper.remove();

    const vertical = renderToolbar("ltr", "vertical");
    const pauseV = screen.getByRole("button", { name: "Pause" });
    const copyV = screen.getByRole("button", { name: "Copy" });
    expect(screen.getByRole("toolbar", { name: "Queue actions" })).toHaveAttribute(
      "aria-orientation",
      "vertical",
    );
    pauseV.focus();
    await fireEvent.keyDown(pauseV, { key: "ArrowDown" });
    expect(copyV).toHaveFocus();
    await fireEvent.keyDown(copyV, { key: "ArrowUp" });
    expect(pauseV).toHaveFocus();
    vertical.wrapper.remove();
  });
});

describe("List and ListItem", () => {
  it("renders an accessible list container", () => {
    render(List, {
      props: { label: "Completed downloads", children: htmlSnippet('<li class="row">One</li>') },
    });
    const list = screen.getByRole("list", { name: "Completed downloads" });
    expect(list.tagName).toBe("UL");
  });

  it("renders non-interactive list items without aria-current", () => {
    const { container } = render(ListItem, {
      props: {
        headline: "ubuntu-24.04.1-desktop-amd64.iso",
        supporting: "5.8 GB · Ubuntu",
        overline: "Completed",
        trailingText: "100%",
        leadingIcon: "download",
        selected: true,
      },
    });
    const surface = container.querySelector(".list-item__surface");
    expect(surface?.tagName).toBe("DIV");
    expect(screen.getByText("Completed")).toBeInTheDocument();
    expect(screen.getByText("ubuntu-24.04.1-desktop-amd64.iso")).toBeInTheDocument();
    expect(screen.getByText("5.8 GB · Ubuntu")).toBeInTheDocument();
    expect(screen.getByText("100%")).toBeInTheDocument();
    expect(container.querySelector(".list-item__leading")).toHaveAttribute("aria-hidden", "true");
    expect(container.querySelector(".list-item__leading svg")).not.toBeNull();
    expect(container.querySelector("[aria-current]")).toBeNull();
    expect(container.querySelector("button, a")).toBeNull();
  });

  it("renders a button for clickable items and an anchor for href items", async () => {
    const onclick = vi.fn();
    const view = render(ListItem, {
      props: {
        headline: "fedora-workstation",
        supporting: "Seeding",
        selected: true,
        onclick,
        trailing: htmlSnippet('<span><button type="button">Actions</button></span>'),
      },
    });
    const button = screen.getByRole("button", { name: /fedora-workstation/ });
    expect(button).toHaveAttribute("aria-current", "true");
    expect(view.container.querySelector(".list-item")).toHaveAttribute("data-interactive", "true");
    await fireEvent.click(button);
    expect(onclick).toHaveBeenCalledTimes(1);
    expect(onclick.mock.calls[0]?.[0]).toBeInstanceOf(MouseEvent);
    expect(screen.getByRole("button", { name: "Actions" })).toBeInTheDocument();

    const onlinkclick = vi.fn();
    const linkView = render(ListItem, {
      props: { headline: "debian-netinst", href: "/torrents/debian", onclick: onlinkclick },
    });
    const link = screen.getByRole("link", { name: /debian-netinst/ });
    expect(link).toHaveAttribute("href", "/torrents/debian");
    await fireEvent.click(link);
    expect(onlinkclick).toHaveBeenCalledTimes(1);
    linkView.unmount();
  });

  it("renders disabled rows as inert surfaces without controls", async () => {
    const onclick = vi.fn();
    const view = render(ListItem, {
      props: {
        headline: "Arch Linux",
        supporting: "Paused",
        disabled: true,
        onclick,
        selected: true,
      },
    });
    expect(screen.queryByRole("button")).toBeNull();
    expect(view.container.querySelector(".list-item__surface")?.tagName).toBe("DIV");
    expect(view.container.querySelector("[aria-current]")).toBeNull();
    expect(view.container.querySelector(".list-item")).toHaveAttribute("data-disabled", "true");
    await fireEvent.click(screen.getByText("Arch Linux"));
    expect(onclick).not.toHaveBeenCalled();
  });
});

describe("Card", () => {
  it("renders variants without button semantics until onclick is provided", async () => {
    const view = render(Card, {
      props: {
        variant: "outlined",
        children: htmlSnippet("<span><h3>Seed ratio</h3><p>2.0 target</p></span>"),
      },
    });
    const card = view.container.querySelector(".card");
    expect(card).toHaveAttribute("data-variant", "outlined");
    expect(card).not.toHaveAttribute("role");
    expect(card).not.toHaveAttribute("tabindex");
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.getByRole("heading", { level: 3, name: "Seed ratio" })).toBeInTheDocument();
  });

  it("becomes a keyboard-operable button that ignores clicks on nested content", async () => {
    const onclick = vi.fn();
    render(Card, {
      props: {
        onclick,
        ariaLabel: "Open Blender open movie",
        children: htmlSnippet("<span><strong>Blender</strong> open movie</span>"),
      },
    });
    const card = screen.getByRole("button", { name: "Open Blender open movie" });
    expect(card).toHaveAttribute("tabindex", "0");
    expect(card).toHaveAttribute("data-interactive", "true");
    await fireEvent.click(card);
    expect(onclick).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByText("open movie"));
    expect(onclick).toHaveBeenCalledTimes(2);

    await fireEvent.keyDown(card, { key: "Enter" });
    expect(onclick).toHaveBeenCalledTimes(3);
    await fireEvent.keyDown(card, { key: " " });
    expect(onclick).toHaveBeenCalledTimes(4);
    await fireEvent.keyDown(card, { key: "Escape" });
    expect(onclick).toHaveBeenCalledTimes(4);
    expect(onclick.mock.calls[0]?.[0]).toBeInstanceOf(MouseEvent);
    expect(onclick.mock.calls[2]?.[0]).toBeInstanceOf(KeyboardEvent);
  });

  it("ignores clicks that originate on nested interactive controls", async () => {
    const onclick = vi.fn();
    const nested = vi.fn();
    render(Card, {
      props: {
        onclick,
        ariaLabel: "Card with nested control",
        children: createRawSnippet(() => ({
          render: () => '<span><button type="button">Nested</button></span>',
          setup: (element: Element) => {
            element.querySelector("button")?.addEventListener("click", nested);
          },
        })),
      },
    });
    const card = screen.getByRole("button", { name: "Card with nested control" });
    await fireEvent.click(screen.getByRole("button", { name: "Nested" }));
    expect(nested).toHaveBeenCalledTimes(1);
    expect(onclick).not.toHaveBeenCalled();
    await fireEvent.click(card);
    expect(onclick).toHaveBeenCalledTimes(1);
  });
});
