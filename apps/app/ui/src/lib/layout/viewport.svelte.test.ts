import { describe, expect, test, vi } from "vitest";

import { DEFAULT_VIEWPORT_WIDTH, ViewportStore } from "./viewport.svelte";

describe("ViewportStore", () => {
  test("derives the window size class from the width", () => {
    const store = new ViewportStore(480);
    expect(store.width).toBe(480);
    expect(store.size).toBe("compact");

    store.setWidth(599);
    expect(store.size).toBe("compact");
    store.setWidth(600);
    expect(store.size).toBe("medium");
    store.setWidth(839);
    expect(store.size).toBe("medium");
    store.setWidth(840);
    expect(store.size).toBe("expanded");
  });

  test("ignores invalid widths", () => {
    const store = new ViewportStore(700);
    store.setWidth(Number.NaN);
    store.setWidth(Number.POSITIVE_INFINITY);
    store.setWidth(-1);
    expect(store.width).toBe(700);
    expect(store.size).toBe("medium");
  });

  test("tracks resize events from an attached window and detaches cleanly", () => {
    const target = new EventTarget() as EventTarget & { innerWidth: number };
    target.innerWidth = 480;
    const add = vi.spyOn(target, "addEventListener");
    const remove = vi.spyOn(target, "removeEventListener");
    const store = new ViewportStore(DEFAULT_VIEWPORT_WIDTH);

    const detach = store.attach(target);
    expect(store.width).toBe(480);
    expect(store.size).toBe("compact");

    target.innerWidth = 1280;
    target.dispatchEvent(new Event("resize"));
    expect(store.width).toBe(1280);
    expect(store.size).toBe("expanded");

    detach();
    expect(remove).toHaveBeenCalledWith("resize", expect.any(Function));
    target.innerWidth = 700;
    target.dispatchEvent(new Event("resize"));
    expect(store.width).toBe(1280);
    expect(add).toHaveBeenCalledTimes(1);
  });
});
