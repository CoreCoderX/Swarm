import { describe, expect, it } from "vitest";

import { clamp, firstEnabled, focusableElements, isRtl, stepEnabled } from "./dom.js";

describe("dom helpers", () => {
  it("clamps numeric values and falls back to the minimum for non-finite input", () => {
    expect(clamp(5, 0, 10)).toBe(5);
    expect(clamp(-2, 0, 10)).toBe(0);
    expect(clamp(42, 0, 10)).toBe(10);
    expect(clamp(Number.NaN, 3, 10)).toBe(3);
    expect(clamp(Number.POSITIVE_INFINITY, 3, 10)).toBe(3);
  });

  it("steps through enabled entries with optional looping", () => {
    const enabled = [true, false, true, true];
    expect(stepEnabled(enabled, 0, 1)).toBe(2);
    expect(stepEnabled(enabled, 2, 1)).toBe(3);
    expect(stepEnabled(enabled, 3, 1)).toBe(0);
    expect(stepEnabled(enabled, 0, -1)).toBe(3);
    expect(stepEnabled(enabled, 3, 1, false)).toBe(-1);
    expect(stepEnabled(enabled, 0, -1, false)).toBe(-1);
    expect(stepEnabled([false, false], 0, 1)).toBe(-1);
    expect(stepEnabled([], 0, 1)).toBe(-1);
    expect(firstEnabled(enabled)).toBe(0);
    expect(firstEnabled([false, true])).toBe(1);
    expect(firstEnabled([false])).toBe(-1);
  });

  it("resolves direction from the nearest dir ancestor and falls back to the document", () => {
    const host = document.createElement("div");
    host.dir = "rtl";
    const child = document.createElement("span");
    host.append(child);
    const ltr = document.createElement("div");
    ltr.dir = "ltr";
    ltr.append(host);
    document.body.append(ltr);

    expect(isRtl(child)).toBe(true);
    expect(isRtl(ltr)).toBe(false);
    expect(isRtl(null)).toBe(false);
    expect(isRtl(document.createElement("span"))).toBe(false);

    const detached = document.createElement("div");
    const detachedChild = document.createElement("span");
    detached.dir = "rtl";
    detached.append(detachedChild);
    expect(isRtl(detachedChild)).toBe(true);
    ltr.remove();
  });

  it("lists focusable, visible, enabled descendants in DOM order", () => {
    const root = document.createElement("div");
    root.innerHTML = `
      <button type="button" id="first">First</button>
      <button type="button" disabled>Disabled</button>
      <a href="/docs">Docs</a>
      <a>No href</a>
      <input type="hidden" />
      <input type="text" />
      <div tabindex="-1">Programmatic only</div>
      <button type="button" hidden>Hidden</button>
      <button type="button" aria-hidden="true">Aria hidden</button>
      <div role="toolbar"><button type="button" id="nested">Nested</button></div>
    `;
    const ids = focusableElements(root).map((element) => element.id || element.tagName);
    expect(ids).toEqual(["first", "A", "INPUT", "nested"]);
  });
});
