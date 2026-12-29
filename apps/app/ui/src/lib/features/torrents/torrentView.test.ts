import { describe, expect, test } from "vitest";

import type { TorrentDto_Serialize } from "#lib/ipc/index.ts";

import {
  classifyTorrentSource,
  filePriorityLabelKey,
  filterTorrents,
  isFilePriority,
  parseLabelList,
  parseOptionalInteger,
  parseOptionalNumber,
  parseTrackerLines,
  pieceAvailabilityStats,
  selectedBytes,
  sortedSelection,
  stateLabelKey,
  trackerStateLabelKey,
  trackerStatusDetail,
  webSeedStateLabelKey,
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
    downloadedBytes: 300,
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

  test("maps file priority and tracker status tokens", () => {
    expect(isFilePriority("skip")).toBe(true);
    expect(isFilePriority("normal")).toBe(true);
    expect(isFilePriority("urgent")).toBe(false);
    expect(filePriorityLabelKey("skip")).toBe("filePriority.skip");
    expect(filePriorityLabelKey("low")).toBe("filePriority.low");
    expect(filePriorityLabelKey("high")).toBe("filePriority.high");
    expect(filePriorityLabelKey("other")).toBe("filePriority.normal");
    expect(trackerStateLabelKey("disabled")).toBe("details.trackers.state.disabled");
    expect(trackerStateLabelKey("working")).toBe("details.trackers.state.working");
    expect(trackerStateLabelKey("weird")).toBe("details.trackers.state.unknown");
    expect(trackerStatusDetail("disabled_for_proxy")).toEqual({
      key: "details.trackers.detail.disabledForProxy",
    });
    expect(trackerStatusDetail("http_status_404")).toEqual({
      key: "details.trackers.detail.httpStatus",
      values: { status: "404" },
    });
    expect(trackerStatusDetail("tracker_failure: nope")).toEqual({
      key: "details.trackers.detail.trackerFailure",
      values: { reason: "nope" },
    });
    expect(trackerStatusDetail("something_else")).toEqual({
      key: "details.trackers.detail.failed",
    });
    expect(trackerStatusDetail(null)).toBeNull();
    expect(webSeedStateLabelKey("idle")).toBe("details.webSeed.state.idle");
    expect(webSeedStateLabelKey("downloading")).toBe("details.webSeed.state.downloading");
    expect(webSeedStateLabelKey("backing_off")).toBe("details.webSeed.state.backingOff");
    expect(webSeedStateLabelKey("disabled")).toBe("details.webSeed.state.disabled");
    expect(webSeedStateLabelKey("paused")).toBe("details.webSeed.state.unknown");
  });

  test("summarizes piece availability from peer counts", () => {
    expect(pieceAvailabilityStats([0, 1, 3, 2])).toEqual({ available: 3, max: 3 });
    expect(pieceAvailabilityStats([])).toEqual({ available: 0, max: 0 });
  });
});
