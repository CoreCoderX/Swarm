import { DEFAULT_APPEARANCE } from "@swarm/ui";
import { describe, expect, test } from "vitest";

import { parseAppearance, readAppearanceAttributes } from "./appearance";

function query(entries: Record<string, string>): { get(name: string): string | null } {
  return {
    get(name: string) {
      return entries[name] ?? null;
    },
  };
}

describe("gallery appearance parameters", () => {
  test("reads valid theme, density and direction parameters", () => {
    expect(parseAppearance(query({ theme: "dark", density: "compact", dir: "rtl" }))).toEqual({
      theme: "dark",
      density: "compact",
      direction: "rtl",
    });
  });

  test("ignores unknown values and falls back to the supplied appearance", () => {
    const base = { theme: "amoled", density: "compact", direction: "rtl" } as const;

    expect(parseAppearance(query({ theme: "neon", dir: "ttb" }), base)).toEqual(base);
    expect(parseAppearance(query({}), base)).toEqual(base);
    expect(parseAppearance(query({}))).toEqual(DEFAULT_APPEARANCE);
  });

  test("reads the attributes applied to the document root", () => {
    const attributes: Record<string, string> = {
      "data-theme": "dark",
      "data-density": "compact",
      dir: "rtl",
    };
    const root = {
      getAttribute(name: string) {
        return attributes[name] ?? null;
      },
    };

    expect(readAppearanceAttributes(root)).toEqual({
      theme: "dark",
      density: "compact",
      direction: "rtl",
    });
    expect(readAppearanceAttributes({ getAttribute: () => null })).toEqual(DEFAULT_APPEARANCE);
  });
});
