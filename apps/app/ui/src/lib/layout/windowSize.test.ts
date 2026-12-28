import { describe, expect, test } from "vitest";

import { COMPACT_MAX_WIDTH, MEDIUM_MAX_WIDTH, windowSizeClass } from "./windowSize";

describe("window size classes", () => {
  test("matches the Material 3 breakpoints", () => {
    expect(COMPACT_MAX_WIDTH).toBe(599);
    expect(MEDIUM_MAX_WIDTH).toBe(839);
  });

  test.each([
    [0, "compact"],
    [320, "compact"],
    [599, "compact"],
    [600, "medium"],
    [720, "medium"],
    [839, "medium"],
    [840, "expanded"],
    [1280, "expanded"],
    [1920, "expanded"],
  ] as const)("maps %i px to %s", (width, expected) => {
    expect(windowSizeClass(width)).toBe(expected);
  });
});
