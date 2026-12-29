import { describe, expect, test } from "vitest";

import type { TorrentDto_Serialize } from "#lib/ipc/index.ts";

import {
  classifyTorrentSource,
  filterTorrents,
  parseLabelList,
  parseOptionalInteger,
  parseOptionalNumber,
  parseTrackerLines,
  selectedBytes,
  sortedSelection,
  stateLabelKey,
} from "./torrentView";

function row(overrides: Partial<TorrentDto_Serialize>): TorrentDto_Serialize {
  return {
    infoHash: "a".repeat(40),
    name: "Ubuntu ISO",
    outputFolder: "/downloads",
    queuePosition: 0,
    state: "downloading",
    forceStart: false,
    totalBytes: 1000,
    progressBytes: 250,
    uploadedBytes: 100,
    downloadSpeedBps: 100,
    uploadSpeedBps: 50,
    finished: false,
    progress: 25,
    ratio: 0.4,
    etaSeconds: 10,
    seedGoal: { ratio: null, timeMinutes: null, action: "pause" },
    seedGoalReached: false,
    labels: [],
    addedAtMs: 1,
    rateLimits: null,
    ...overrides,
  };
}

describe("torrent view helpers", () => {
  test("maps lifecycle states to catalog keys and falls back for unknown tokens", () => {
    expect(stateLabelKey("downloading")).toBe("torrents.state.downloading");
    expect(stateLabelKey("seeding")).toBe("torrents.state.seeding");
    expect(stateLabelKey("paused")).toBe("torrents.state.paused");
    expect(stateLabelKey("stalled")).toBe("torrents.state.unknown");
  });

  test("filters by query, state, and label while preserving order", () => {
    const rows = [
      row({ infoHash: "1".repeat(40), name: "Debian ISO", labels: ["linux"] }),
      row({ infoHash: "2".repeat(40), state: "seeding", name: "Sintel", labels: ["video"] }),
      row({ infoHash: "3".repeat(40), name: "Fedora", labels: ["Linux", "iso"] }),
    ];
    expect(filterTorrents(rows, "", null, null).map((item) => item.infoHash)).toEqual([
      "1".repeat(40),
      "2".repeat(40),
      "3".repeat(40),
    ]);
    expect(filterTorrents(rows, "iso", null, null)).toHaveLength(2);
    expect(filterTorrents(rows, "", "seeding", null).map((item) => item.name)).toEqual(["Sintel"]);
    expect(filterTorrents(rows, "", null, "linux").map((item) => item.name)).toEqual([
      "Debian ISO",
      "Fedora",
    ]);
    expect(filterTorrents(rows, "missing", null, null)).toEqual([]);
  });

  test("parses tracker and label text inputs", () => {
    expect(
      parseTrackerLines(" udp://tracker.example:6969/announce \r\n\n https://b.example/a "),
    ).toEqual(["udp://tracker.example:6969/announce", "https://b.example/a"]);
    expect(parseLabelList(" linux, ISO ,linux, , movies ")).toEqual(["linux", "ISO", "movies"]);
  });

  test("parses optional numeric inputs strictly", () => {
    expect(parseOptionalInteger("")).toBeNull();
    expect(parseOptionalInteger(" 42 ")).toBe(42);
    expect(parseOptionalInteger("4.2")).toBeUndefined();
    expect(parseOptionalInteger("-1")).toBeUndefined();
    expect(parseOptionalNumber("")).toBeNull();
    expect(parseOptionalNumber("1.5")).toBe(1.5);
    expect(parseOptionalNumber("1e3")).toBeUndefined();
    expect(parseOptionalNumber("abc")).toBeUndefined();
  });

  test("summarizes file selection", () => {
    const files = [
      { index: 0, length: 100 },
      { index: 1, length: 200 },
      { index: 2, length: 300 },
    ];
    const selected = new Set([2, 0]);
    expect(selectedBytes(files, selected)).toBe(400);
    expect(sortedSelection(selected)).toEqual([0, 2]);
  });

  test("classifies pasted magnet links and URLs", () => {
    expect(classifyTorrentSource(" magnet:?xt=urn:btih:abc ")).toEqual({
      mode: "magnet",
      source: "magnet:?xt=urn:btih:abc",
    });
    expect(classifyTorrentSource("https://example.org/a.torrent")).toEqual({
      mode: "url",
      source: "https://example.org/a.torrent",
    });
    expect(classifyTorrentSource("not a link")).toBeNull();
    expect(classifyTorrentSource("ftp://example.org/a.torrent")).toBeNull();
  });
});
