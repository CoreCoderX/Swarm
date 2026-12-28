import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";

import {
  Checkbox,
  Chip,
  RadioGroup,
  SearchBar,
  SearchView,
  Slider,
  Switch,
  TextField,
  type RadioOption,
  type SearchResultItem,
} from "../index.js";

describe("Chip", () => {
  it("dispatches activation for assist chips and removes input chips", async () => {
    const onclick = vi.fn();
    const onremove = vi.fn();
    render(Chip, { props: { label: "Add torrent file", icon: "upload", onclick } });
    await fireEvent.click(screen.getByRole("button", { name: "Add torrent file" }));
    expect(onclick).toHaveBeenCalledTimes(1);

    render(Chip, {
      props: {
        label: "ubuntu-24.04.1.iso",
        variant: "input",
        onremove,
        removeLabel: "Remove ubuntu-24.04.1.iso",
      },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Remove ubuntu-24.04.1.iso" }));
    expect(onremove).toHaveBeenCalledTimes(1);
  });

  it("exposes filter selection state and respects disabled", async () => {
    const onclick = vi.fn();
    render(Chip, {
      props: {
        label: "Seeding",
        variant: "filter",
        selected: true,
        disabled: true,
        onclick,
      },
    });
    const chip = screen.getByRole("button", { name: "Seeding" });
    expect(chip).toHaveAttribute("aria-pressed", "true");
    expect(chip).toBeDisabled();
    expect(chip.querySelector("svg.md-icon")).not.toBeNull();
    await fireEvent.click(chip);
    expect(onclick).not.toHaveBeenCalled();
  });
});

describe("Switch", () => {
  it("reports toggles through onchange and reflects aria-checked", async () => {
    const onchange = vi.fn();
    render(Switch, { props: { checked: false, label: "Start on login", onchange } });
    const toggle = screen.getByRole("switch", { name: "Start on login" });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    await fireEvent.click(toggle);
    expect(onchange).toHaveBeenCalledWith(true);
  });

  it("supports hidden labels, checked state, and disabled state", async () => {
    const onchange = vi.fn();
    render(Switch, {
      props: { checked: true, label: "Wi-Fi only", hideLabel: true, disabled: true, onchange },
    });
    const toggle = screen.getByRole("switch", { name: "Wi-Fi only" });
    expect(toggle).toHaveAttribute("aria-checked", "true");
    expect(toggle).toBeDisabled();
    await fireEvent.click(toggle);
    expect(onchange).not.toHaveBeenCalled();
  });
});

describe("Checkbox", () => {
  it("toggles checked state and distinguishes supporting text from the label", async () => {
    const onchange = vi.fn();
    render(Checkbox, {
      props: {
        checked: false,
        label: "Start immediately",
        supportingText: "Skip the metadata preview for magnet links",
        onchange,
      },
    });
    const checkbox = screen.getByRole("checkbox", { name: "Start immediately" });
    expect(checkbox).not.toBeChecked();
    expect(checkbox).toHaveAccessibleDescription("Skip the metadata preview for magnet links");
    await fireEvent.click(checkbox);
    expect(onchange).toHaveBeenCalledWith(true);
  });

  it("renders the indeterminate state and blocks disabled input", async () => {
    const onchange = vi.fn();
    render(Checkbox, {
      props: { checked: "indeterminate", label: "All files", disabled: true, onchange },
    });
    const checkbox = screen.getByRole("checkbox", { name: "All files" });
    expect((checkbox as HTMLInputElement).indeterminate).toBe(true);
    expect(checkbox).not.toBeChecked();
    expect(checkbox).toBeDisabled();
    await fireEvent.click(checkbox);
    expect(onchange).not.toHaveBeenCalled();
  });
});

describe("RadioGroup", () => {
  const options: RadioOption[] = [
    { value: "all", label: "All files", supportingText: "Prioritise every file equally" },
    { value: "video", label: "Video only" },
    { value: "none", label: "None", disabled: true },
  ];

  it("renders a labelled radiogroup and dispatches selection changes", async () => {
    const onchange = vi.fn();
    render(RadioGroup, {
      props: { name: "files", label: "Download selection", options, value: "all", onchange },
    });
    expect(screen.getByRole("radiogroup", { name: "Download selection" })).toBeInTheDocument();
    const all = screen.getByRole("radio", { name: "All files" });
    expect(all).toBeChecked();
    expect(all).toHaveAccessibleDescription("Prioritise every file equally");
    expect(screen.getByRole("radio", { name: "None" })).toBeDisabled();

    await fireEvent.click(screen.getByRole("radio", { name: "Video only" }));
    expect(onchange).toHaveBeenCalledWith("video");
  });
});

describe("Slider", () => {
  it("reports numeric changes and formats the displayed value", async () => {
    const onchange = vi.fn();
    const formatValue = (value: number): string => `${value} KiB/s`;
    render(Slider, {
      props: {
        value: 250,
        min: 0,
        max: 1000,
        step: 50,
        label: "Download limit",
        showValue: true,
        formatValue,
        onchange,
      },
    });
    const slider = screen.getByRole("slider", { name: "Download limit" });
    expect(slider).toHaveAttribute("aria-valuetext", "250 KiB/s");
    expect(screen.getByText("250 KiB/s")).toBeInTheDocument();
    await fireEvent.input(slider, { target: { value: "600" } });
    expect(onchange).toHaveBeenCalledWith(600);
  });

  it("clamps out-of-range values and hides the value text by default", () => {
    render(Slider, {
      props: {
        value: 250,
        max: 100,
        label: "Upload limit",
        disabled: true,
        onchange: vi.fn(),
      },
    });
    const slider = screen.getByRole("slider", { name: "Upload limit" });
    expect((slider as HTMLInputElement).value).toBe("100");
    expect(slider).toBeDisabled();
    expect(slider).not.toHaveAttribute("aria-valuetext");
  });
});

describe("TextField", () => {
  it("associates its label, reports input, and exposes supporting text", async () => {
    const oninput = vi.fn();
    render(TextField, {
      props: {
        value: "~/Downloads",
        label: "Save path",
        supportingText: "Files are written to this folder",
        leadingIcon: "folder",
        oninput,
      },
    });
    const input = screen.getByLabelText("Save path");
    expect(input).toHaveValue("~/Downloads");
    expect(input).toHaveAccessibleDescription("Files are written to this folder");
    await fireEvent.input(input, { target: { value: "/data/isos" } });
    expect(oninput).toHaveBeenCalledWith("/data/isos");
    expect(document.querySelector(".field__icon--leading svg")).not.toBeNull();
  });

  it("shows error text with aria-invalid and clears through the trailing button", async () => {
    const oninput = vi.fn();
    render(TextField, {
      props: {
        value: "not a url",
        label: "Prowlarr URL",
        variant: "outlined",
        errorText: "Enter a full http or https URL",
        clearable: true,
        clearLabel: "Clear Prowlarr URL",
        oninput,
      },
    });
    const input = screen.getByLabelText("Prowlarr URL");
    expect(input).toHaveAttribute("aria-invalid", "true");
    expect(input).toHaveAccessibleDescription("Enter a full http or https URL");
    const clear = screen.getByRole("button", { name: "Clear Prowlarr URL" });
    await fireEvent.click(clear);
    expect(oninput).toHaveBeenCalledWith("");
  });

  it("omits the clear button when empty and respects disabled and readonly", () => {
    const { rerender } = render(TextField, {
      props: { value: "", label: "API key", type: "password", clearable: true, required: true },
    });
    expect(screen.queryByRole("button")).toBeNull();
    const input = screen.getByLabelText("API key");
    expect(input).toHaveAttribute("type", "password");
    expect(input).toBeRequired();

    rerender({
      value: "secret",
      label: "API key",
      type: "password",
      clearable: true,
      readonly: true,
    });
    return waitFor(() => {
      expect(screen.queryByRole("button")).toBeNull();
      expect(screen.getByLabelText("API key")).toHaveAttribute("readonly");
    });
  });
});

describe("SearchBar", () => {
  it("submits the current query and emits input changes", async () => {
    const oninput = vi.fn();
    const onsubmit = vi.fn();
    render(SearchBar, {
      props: {
        value: "ubuntu",
        label: "Search torrents",
        placeholder: "Search torrents",
        oninput,
        onsubmit,
      },
    });
    const form = screen.getByRole("search", { name: "Search torrents" });
    const input = screen.getByRole("searchbox", { name: "Search torrents" });
    expect(input).toHaveValue("ubuntu");
    await fireEvent.input(input, { target: { value: "fedora" } });
    expect(oninput).toHaveBeenCalledWith("fedora");
    await fireEvent.submit(form);
    expect(onsubmit).toHaveBeenCalledWith("ubuntu");
  });

  it("clears only when a clear label is provided", async () => {
    const oninput = vi.fn();
    const onclear = vi.fn();
    render(SearchBar, {
      props: {
        value: "debian",
        label: "Search files",
        clearLabel: "Clear search",
        oninput,
        onclear,
      },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(oninput).toHaveBeenCalledWith("");
    expect(onclear).toHaveBeenCalledTimes(1);
  });

  it("does not render a clear button without a clear label", () => {
    render(SearchBar, { props: { value: "debian", label: "Search files" } });
    expect(screen.queryByRole("button")).toBeNull();
  });
});

describe("SearchView", () => {
  const results: SearchResultItem[] = [
    { id: "ubuntu", title: "ubuntu-24.04.1-desktop-amd64.iso", supporting: "5.8 GB · Ubuntu" },
    { id: "fedora", title: "Fedora-Workstation-Live-x86_64-41.iso", supporting: "2.3 GB · Fedora" },
  ];

  interface ViewOverrides {
    open?: boolean;
    loading?: boolean;
    results?: readonly SearchResultItem[];
    query?: string;
  }

  function renderView(overrides: ViewOverrides = {}) {
    const onclose = vi.fn();
    const onselect = vi.fn();
    const oninput = vi.fn();
    const view = render(SearchView, {
      props: {
        open: true,
        query: "linux",
        label: "Search torrents",
        backLabel: "Back",
        clearLabel: "Clear search",
        results,
        emptyText: "No matching torrents",
        loadingLabel: "Searching torrents",
        oninput,
        onclose,
        onselect,
        ...overrides,
      },
    });
    return { ...view, onclose, onselect, oninput };
  }

  it("renders a modal search dialog, focuses the input, and selects results", async () => {
    const { onselect } = renderView();
    const dialog = screen.getByRole("dialog", { name: "Search torrents" });
    expect(dialog).toHaveAttribute("aria-modal", "true");
    await waitFor(() => expect(screen.getByRole("searchbox")).toHaveFocus());
    await fireEvent.click(screen.getByRole("button", { name: /ubuntu-24\.04\.1/ }));
    expect(onselect).toHaveBeenCalledWith("ubuntu");
  });

  it("moves focus between results with arrow keys and closes on Escape", async () => {
    const { onclose, oninput } = renderView();
    const input = screen.getByRole("searchbox");
    await waitFor(() => expect(input).toHaveFocus());
    await fireEvent.keyDown(input, { key: "ArrowDown" });
    const first = screen.getByRole("button", { name: /ubuntu-24\.04\.1/ });
    expect(first).toHaveFocus();
    await fireEvent.keyDown(first, { key: "ArrowDown" });
    const second = screen.getByRole("button", { name: /Fedora-Workstation/ });
    expect(second).toHaveFocus();
    await fireEvent.keyDown(second, { key: "ArrowDown" });
    expect(first).toHaveFocus();
    await fireEvent.keyDown(first, { key: "ArrowUp" });
    expect(second).toHaveFocus();

    await fireEvent.keyDown(second, { key: "Escape" });
    expect(onclose).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(oninput).toHaveBeenCalledWith("");
  });

  it("shows loading and empty states with localized text", () => {
    const loading = renderView({ loading: true, results: [] });
    expect(screen.getByRole("status")).toHaveTextContent("Searching torrents");
    loading.unmount();

    renderView({ query: "", results: [] });
    expect(screen.getByText("No matching torrents")).toBeInTheDocument();
  });

  it("renders nothing when closed", () => {
    renderView({ open: false });
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});
