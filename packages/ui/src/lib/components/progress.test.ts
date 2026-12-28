import { render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";

import { CircularProgress, LinearProgress, MorphingLoader } from "../index.js";

const originalMatchMedia = window.matchMedia;
const originalRaf = globalThis.requestAnimationFrame;
const originalCancelRaf = globalThis.cancelAnimationFrame;

afterEach(() => {
  Object.defineProperty(window, "matchMedia", {
    configurable: true,
    writable: true,
    value: originalMatchMedia,
  });
  globalThis.requestAnimationFrame = originalRaf;
  globalThis.cancelAnimationFrame = originalCancelRaf;
});

describe("LinearProgress", () => {
  it("renders a clamped determinate flat indicator with a percentage label", () => {
    const view = render(LinearProgress, {
      props: { label: "Download progress", value: 60, showValue: true },
    });
    const bar = screen.getByRole("progressbar", { name: "Download progress" });
    expect(bar).toHaveAttribute("aria-valuemin", "0");
    expect(bar).toHaveAttribute("aria-valuemax", "100");
    expect(bar).toHaveAttribute("aria-valuenow", "60");
    expect(bar).not.toHaveAttribute("aria-valuetext");
    expect(bar).toHaveAttribute("data-state", "determinate");
    expect(bar).toHaveAttribute("data-variant", "flat");
    expect(screen.getByText("Download progress")).toBeInTheDocument();
    expect(screen.getByText("60%")).toBeInTheDocument();
    const fill = view.container.querySelector<HTMLElement>(".linear-progress__fill");
    expect(fill?.style.width).toBe("60%");
    expect(view.container.querySelector(".linear-progress__active")).toBeNull();

    const clamped = render(LinearProgress, {
      props: { label: "Clamped high", value: 180 },
    });
    expect(screen.getByRole("progressbar", { name: "Clamped high" })).toHaveAttribute(
      "aria-valuenow",
      "100",
    );
    expect(
      clamped.container.querySelector<HTMLElement>(".linear-progress__fill")?.style.width,
    ).toBe("100%");

    render(LinearProgress, {
      props: { label: "Clamped low", value: -20 },
    });
    expect(screen.getByRole("progressbar", { name: "Clamped low" })).toHaveAttribute(
      "aria-valuenow",
      "0",
    );
  });

  it("formats progress through formatValue for display and aria-valuetext", () => {
    const formatValue = (percent: number): string => `${Math.round(percent)}% downloaded`;
    const view = render(LinearProgress, {
      props: { label: "Ubuntu ISO", value: 42.6, showValue: true, formatValue },
    });
    const bar = screen.getByRole("progressbar", { name: "Ubuntu ISO" });
    expect(bar).toHaveAttribute("aria-valuenow", "43");
    expect(bar).toHaveAttribute("aria-valuetext", "43% downloaded");
    expect(screen.getByText("43% downloaded")).toBeInTheDocument();
    expect(view.container.querySelector<HTMLElement>(".linear-progress__fill")?.style.width).toBe(
      "42.6%",
    );
  });

  it("renders indeterminate flat progress without claiming a value", () => {
    const view = render(LinearProgress, {
      props: { label: "Checking for updates", showValue: true },
    });
    const bar = screen.getByRole("progressbar", { name: "Checking for updates" });
    expect(bar).toHaveAttribute("data-state", "indeterminate");
    expect(bar).not.toHaveAttribute("aria-valuenow");
    expect(bar).not.toHaveAttribute("aria-valuetext");
    expect(view.container.querySelector(".linear-progress__active")).not.toBeNull();
    expect(view.container.querySelector(".linear-progress__fill")).toBeNull();
    const meta = view.container.querySelector(".linear-progress__meta");
    expect(meta?.children[0]).toHaveTextContent("Checking for updates");
    expect(meta?.children[1]).toHaveTextContent("");
  });

  it("draws measured, round-capped SVG waves for determinate and indeterminate states", () => {
    const determinate = render(LinearProgress, {
      props: { label: "Wavy transfer", value: 50, variant: "wavy" },
    });
    const bar = screen.getByRole("progressbar", { name: "Wavy transfer" });
    expect(bar).toHaveAttribute("data-variant", "wavy");
    const svg = determinate.container.querySelector("svg.linear-progress__svg");
    expect(svg).toHaveAttribute("aria-hidden", "true");
    // Falls back to a deterministic width until a layout engine measures the canvas.
    expect(svg).toHaveAttribute("viewBox", "0 0 240 10");
    expect(svg).toHaveAttribute("width", "240");
    expect(svg).toHaveAttribute("height", "10");
    expect(svg).not.toHaveAttribute("preserveAspectRatio", "none");
    expect(determinate.container.querySelector("clipPath")).toBeNull();
    const fill = determinate.container.querySelector("path.linear-progress__wave-fill");
    expect(fill?.getAttribute("d")).toMatch(/^M.*L/);
    const track = determinate.container.querySelector("path.linear-progress__wave-track");
    expect(track?.getAttribute("d")).toBe("M128.00 5.00L238.00 5.00");
    const stop = determinate.container.querySelector("circle.linear-progress__stop");
    expect(stop).toHaveAttribute("cx", "238");
    expect(stop).toHaveAttribute("r", "2");
    expect(determinate.container.querySelector(".linear-progress__wave-run")).toBeNull();
    expect(determinate.container.querySelector("mask")).toBeNull();

    const complete = render(LinearProgress, {
      props: { label: "Wavy complete", value: 100, variant: "wavy" },
    });
    expect(complete.container.querySelector(".linear-progress__wave-fill")).not.toBeNull();
    expect(complete.container.querySelector(".linear-progress__wave-track")).toBeNull();
    expect(complete.container.querySelector("circle.linear-progress__stop")).toBeNull();

    const empty = render(LinearProgress, {
      props: { label: "Wavy empty", value: 0, variant: "wavy" },
    });
    expect(empty.container.querySelector(".linear-progress__wave-fill")).toBeNull();
    expect(empty.container.querySelector("path.linear-progress__wave-track")).not.toBeNull();

    const indeterminate = render(LinearProgress, {
      props: { label: "Wavy scan", variant: "wavy" },
    });
    const mask = indeterminate.container.querySelector("mask");
    expect(mask?.id).toMatch(/^linear-wave-mask-/);
    const run = indeterminate.container.querySelector(".linear-progress__wave-run");
    expect(run).not.toBeNull();
    expect(run?.getAttribute("stroke-dasharray")).toMatch(/^\d+(?:\.\d+)? \d+(?:\.\d+)?$/);
    expect(indeterminate.container.querySelector(".linear-progress__window")).not.toBeNull();
    expect(indeterminate.container.querySelector(".linear-progress__stop")).toBeNull();
    const second = render(LinearProgress, {
      props: { label: "Second scan", variant: "wavy" },
    });
    const ids = [mask?.id, second.container.querySelector("mask")?.id];
    expect(new Set(ids).size).toBe(2);
  });
});

describe("CircularProgress", () => {
  it("renders a determinate flat ring with dash offset and a value caption", () => {
    const view = render(CircularProgress, {
      props: { label: "Syncing metadata", value: 25, size: 64, showValue: true },
    });
    const ring = screen.getByRole("progressbar", { name: "Syncing metadata" });
    expect(ring).toHaveAttribute("aria-valuenow", "25");
    expect(ring).toHaveAttribute("data-state", "determinate");
    expect(ring).toHaveAttribute("data-variant", "flat");
    expect((ring as HTMLElement).style.getPropertyValue("--circular-size")).toBe("64px");
    expect(screen.getByText("25%")).toBeInTheDocument();
    const svg = view.container.querySelector("svg.circular-progress__svg");
    expect(svg).toHaveAttribute("aria-hidden", "true");
    const fill = view.container.querySelector("circle.circular-progress__fill");
    const circumference = 2 * Math.PI * 20;
    expect(Number(fill?.getAttribute("stroke-dasharray"))).toBeCloseTo(circumference, 5);
    expect(Number(fill?.getAttribute("stroke-dashoffset"))).toBeCloseTo(circumference * 0.75, 5);
    expect(view.container.querySelector(".circular-progress__spin")).toBeNull();
  });

  it("formats determinate values and clamps out-of-range input", () => {
    const formatValue = (percent: number): string => `${Math.round(percent)}% synced`;
    const view = render(CircularProgress, {
      props: { label: "Syncing", value: 120, formatValue, showValue: true },
    });
    const ring = screen.getByRole("progressbar", { name: "Syncing" });
    expect(ring).toHaveAttribute("aria-valuenow", "100");
    expect(ring).toHaveAttribute("aria-valuetext", "100% synced");
    expect(screen.getByText("100% synced")).toBeInTheDocument();
    const negative = render(CircularProgress, {
      props: { label: "Negative", value: -5 },
    });
    expect(screen.getByRole("progressbar", { name: "Negative" })).toHaveAttribute(
      "aria-valuenow",
      "0",
    );
    expect(view.container.querySelector(".circular-progress__spin")).toBeNull();
    expect(negative.container.querySelector(".circular-progress__value")).toBeNull();
  });

  it("renders indeterminate spinning arcs and labels", () => {
    const view = render(CircularProgress, {
      props: { label: "Connecting to peers", showValue: true },
    });
    const ring = screen.getByRole("progressbar", { name: "Connecting to peers" });
    expect(ring).toHaveAttribute("data-state", "indeterminate");
    expect(ring).not.toHaveAttribute("aria-valuenow");
    expect(view.container.querySelector(".circular-progress__spin")).not.toBeNull();
    expect(view.container.querySelector(".circular-progress__value")).toHaveTextContent(
      "Connecting to peers",
    );
  });

  it("renders round-capped wavy ring geometry for determinate and indeterminate states", () => {
    const wavy = render(CircularProgress, {
      props: { label: "Wavy sync", value: 50, variant: "wavy" },
    });
    const svg = wavy.container.querySelector("svg.circular-progress__svg");
    expect(svg).toHaveAttribute("viewBox", "0 0 48 48");
    const path = wavy.container.querySelector("path.circular-progress__wave-fill");
    expect(path?.getAttribute("d")).toMatch(/^M24(?:\.0+)? 4(?:\.0+)?L/);
    expect(path?.getAttribute("d")).not.toContain("NaN");
    const track = wavy.container.querySelector("circle.circular-progress__track");
    expect(Number(track?.getAttribute("stroke-dasharray")?.split(" ")[0])).toBeGreaterThan(0);
    expect(wavy.container.querySelector(".circular-progress__spin")).toBeNull();

    const empty = render(CircularProgress, {
      props: { label: "Wavy empty", value: 0, variant: "wavy" },
    });
    expect(empty.container.querySelector("path.circular-progress__wave-fill")).toBeNull();
    expect(empty.container.querySelector("circle.circular-progress__track")).not.toHaveAttribute(
      "stroke-dasharray",
    );

    const complete = render(CircularProgress, {
      props: { label: "Wavy complete", value: 100, variant: "wavy" },
    });
    expect(complete.container.querySelector("path.circular-progress__wave-fill")).not.toBeNull();
    expect(complete.container.querySelector("circle.circular-progress__track")).toBeNull();

    const wavyIndeterminate = render(CircularProgress, {
      props: { label: "Wavy waiting", variant: "wavy" },
    });
    expect(wavyIndeterminate.container.querySelector(".circular-progress__spin")).not.toBeNull();
    const active = wavyIndeterminate.container.querySelector("path.circular-progress__wave-fill");
    expect(active?.getAttribute("d")).not.toContain("NaN");
    expect(active?.getAttribute("stroke-dasharray")).toMatch(/^\d+(?:\.\d+)? \d+(?:\.\d+)?$/);
    const spinningTrack = wavyIndeterminate.container.querySelector(
      "circle.circular-progress__track",
    );
    expect(spinningTrack).toHaveAttribute("stroke-dasharray");
  });
});

describe("MorphingLoader", () => {
  it("renders a single static shape for determinate progress in plain and contained variants", async () => {
    const first = render(MorphingLoader, {
      props: {
        label: "Loading torrent files",
        value: 50,
        size: 80,
        variant: "contained",
      },
    });
    const loader = screen.getByRole("progressbar", { name: "Loading torrent files" });
    expect(loader).toHaveAttribute("aria-valuemin", "0");
    expect(loader).toHaveAttribute("aria-valuemax", "100");
    expect(loader).toHaveAttribute("aria-valuenow", "50");
    expect(loader).toHaveAttribute("data-component", "morphing-loader");
    expect(loader).toHaveAttribute("data-variant", "contained");
    expect(loader).toHaveAttribute("data-state", "determinate");
    expect(loader).not.toHaveAttribute("data-fps");
    expect((loader as HTMLElement).style.getPropertyValue("--loader-size")).toBe("80px");
    expect(first.container.querySelector(".loader__rotator")).toBeNull();
    const path = first.container.querySelector<SVGPathElement>(".loader__shape");
    const d50 = path?.getAttribute("d") ?? "";
    expect(d50).toMatch(/^M/);
    expect(d50).not.toContain("NaN");

    await first.rerender({
      label: "Loading torrent files",
      value: 50,
      size: 80,
      variant: "contained",
    });
    expect(first.container.querySelector(".loader__shape")?.getAttribute("d")).toBe(d50);

    const plain = render(MorphingLoader, {
      props: { label: "Static shape", value: 100, variant: "plain", size: 48 },
    });
    expect(plain.container.querySelector(".loader__shape")?.getAttribute("d")).not.toBe(d50);
    expect(
      (plain.container.querySelector(".loader") as HTMLElement).style.getPropertyValue(
        "--loader-size",
      ),
    ).toBe("48px");
  });

  it("shows a static shape without rotation or rAF when reduced motion is preferred", async () => {
    const addEventListener = vi.fn();
    const removeEventListener = vi.fn();
    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      writable: true,
      value: vi.fn(() => ({
        matches: true,
        media: "(prefers-reduced-motion: reduce)",
        addEventListener,
        removeEventListener,
      })),
    });
    const raf = vi.fn();
    globalThis.requestAnimationFrame = raf;

    const view = render(MorphingLoader, {
      props: { label: "Reduced motion loader", variant: "plain" },
    });
    await waitFor(() =>
      expect(view.container.querySelector(".loader")).toHaveAttribute(
        "data-reduced-motion",
        "static",
      ),
    );
    const loader = screen.getByRole("progressbar", { name: "Reduced motion loader" });
    expect(loader).toHaveAttribute("data-state", "indeterminate");
    expect(loader).not.toHaveAttribute("aria-valuenow");
    expect(loader).not.toHaveAttribute("data-fps");
    expect(view.container.querySelector(".loader__rotator")).toBeNull();
    expect(view.container.querySelector(".loader__shape")?.getAttribute("d")).toMatch(/^M/);
    expect(raf).not.toHaveBeenCalled();
    expect(addEventListener).toHaveBeenCalledWith("change", expect.any(Function));
    view.unmount();
    expect(removeEventListener).toHaveBeenCalledWith("change", expect.any(Function));
  });

  it("animates via rAF and falls back to 30 fps after sustained slow frames", async () => {
    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      writable: true,
      value: vi.fn(() => ({
        matches: false,
        media: "(prefers-reduced-motion: reduce)",
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      })),
    });
    let nextHandle = 1;
    let scheduled: FrameRequestCallback | null = null;
    const raf = vi.fn((callback: FrameRequestCallback) => {
      scheduled = callback;
      const handle = nextHandle++;
      return handle;
    });
    const cancel = vi.fn();
    globalThis.requestAnimationFrame = raf;
    globalThis.cancelAnimationFrame = cancel;

    const view = render(MorphingLoader, {
      props: { label: "Searching peers", variant: "plain", size: 56 },
    });
    const loader = view.container.querySelector<HTMLElement>(".loader");
    expect(loader).toHaveAttribute("data-state", "indeterminate");
    expect(loader).toHaveAttribute("data-reduced-motion", "animated");
    expect(loader).toHaveAttribute("data-fps", "60");
    expect(view.container.querySelector(".loader__rotator")).not.toBeNull();
    const d = view.container.querySelector(".loader__shape")?.getAttribute("d") ?? "";
    expect(d).toMatch(/^M/);
    expect(raf).toHaveBeenCalledTimes(1);

    const base = performance.now() + 500;
    for (let index = 0; index < 7; index++) {
      const callback = scheduled as FrameRequestCallback | null;
      if (callback === null) {
        throw new Error("rAF callback missing");
      }
      callback(base + index * 30);
    }
    await waitFor(() => expect(loader).toHaveAttribute("data-fps", "30"));
    expect(view.container.querySelector(".loader__rotator")).not.toBeNull();
    view.unmount();
    expect(cancel).toHaveBeenCalled();
  });
});
