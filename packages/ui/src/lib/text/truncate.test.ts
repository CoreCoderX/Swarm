import { describe, expect, it } from "vitest";

import { truncateText } from "./truncate.js";

describe("truncateText", () => {
  it("returns short text unchanged", () => {
    expect(truncateText("Ubuntu 26.04", 20)).toBe("Ubuntu 26.04");
  });

  it("returns text with exactly the limit unchanged", () => {
    expect(truncateText("abcde", 5)).toBe("abcde");
  });

  it("truncates long text and appends an ellipsis", () => {
    expect(truncateText("abcdefghij", 4)).toBe("abcd…");
  });

  it("does not split combining marks", () => {
    const text = "e\u0301e\u0301e\u0301";
    expect(truncateText(text, 2)).toBe("e\u0301e\u0301…");
  });

  it("does not split emoji ZWJ sequences", () => {
    const family = "\u{1F468}\u200D\u{1F469}\u200D\u{1F467}";
    const text = `${family}${family}${family}`;
    expect(truncateText(text, 2)).toBe(`${family}${family}…`);
  });

  it("handles hostile bidirectional control characters as plain text", () => {
    const text = "\u202Egnp.exe\u202C";
    expect(truncateText(text, 4, "...")).toBe("\u202Egnp...");
  });

  it("rejects a non-positive or fractional limit", () => {
    expect(() => truncateText("abc", 0)).toThrow(RangeError);
    expect(() => truncateText("abc", 1.5)).toThrow(RangeError);
  });
});
