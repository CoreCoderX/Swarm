import { describe, expect, test } from "vitest";

import { t } from "#lib/i18n/index.svelte.ts";
import type {
  PlaybackAvailabilityDto,
  PlaybackPlaylistEntryDto,
  PlaybackSnapshotDto_Serialize,
  PlaybackSubtitleDto_Serialize,
  PlaybackTrackDto_Serialize,
} from "#lib/ipc/index.ts";

import {
  audioChoices,
  availabilityPercent,
  backendLabelKey,
  bufferingNoticeKey,
  externalSourceFor,
  hasPlaybackError,
  isTier1Backend,
  isWaitingForPieces,
  playbackErrorKey,
  playbackStatusSummaryKey,
  playerStatusLabelKey,
  playlistNeighbors,
  subtitleChoices,
  trackKindLabelKey,
  trackListEntries,
  trackMenuItems,
} from "./playerView";

function availability(overrides: Partial<PlaybackAvailabilityDto> = {}): PlaybackAvailabilityDto {
  return {
    fileBytes: 1_000,
    presentBytes: 0,
    complete: false,
    pieceLengthBytes: 256,
    positionByte: 0,
    positionPresent: false,
    ...overrides,
  };
}

function snapshot(
  overrides: Partial<PlaybackSnapshotDto_Serialize> = {},
): PlaybackSnapshotDto_Serialize {
  return {
    infoHash: "a".repeat(40),
    fileIndex: 0,
    title: "Episode 1.mp4",
    path: "Show/Episode 1.mp4",
    streamUrl: "http://127.0.0.1:47831/stream/token",
    contentType: "video/mp4",
    backend: "tier1",
    status: "playing",
    positionMs: 0,
    durationMs: 0,
    resumePositionMs: 0,
    seekGeneration: 0,
    autoplay: false,
    tracks: [],
    subtitles: [],
    playlist: [],
    error: null,
    watched: false,
    availability: availability(),
    ...overrides,
  };
}

function track(overrides: Partial<PlaybackTrackDto_Serialize> = {}): PlaybackTrackDto_Serialize {
  return {
    id: "track-1",
    kind: "audio",
    label: "English",
    language: "en",
    codec: "aac",
    selected: false,
    supported: true,
    ...overrides,
  };
}

function subtitle(
  overrides: Partial<PlaybackSubtitleDto_Serialize> = {},
): PlaybackSubtitleDto_Serialize {
  return {
    id: "sidecar-1",
    label: "English",
    language: "en",
    url: "http://127.0.0.1:47831/subtitle/token",
    selected: false,
    ...overrides,
  };
}

function entry(
  index: number,
  overrides: Partial<PlaybackPlaylistEntryDto> = {},
): PlaybackPlaylistEntryDto {
  return {
    infoHash: "a".repeat(40),
    fileIndex: index,
    title: `Episode ${index + 1}.mp4`,
    path: `Show/Episode ${index + 1}.mp4`,
    lengthBytes: 1_000,
    selected: false,
    positionMs: 0,
    durationMs: 0,
    watched: false,
    resumePositionMs: 0,
    ...overrides,
  };
}

describe("playback status helpers", () => {
  test("maps lifecycle tokens to localized labels", () => {
    expect(playerStatusLabelKey("loading")).toBe("player.status.loading");
    expect(playerStatusLabelKey("playing")).toBe("player.status.playing");
    expect(playerStatusLabelKey("ended")).toBe("player.status.ended");
    expect(playerStatusLabelKey("unknown-token")).toBe("player.status.unknown");
    expect(playerStatusLabelKey("__proto__")).toBe("player.status.unknown");
  });

  test("identifies waiting-for-pieces buffering", () => {
    expect(
      isWaitingForPieces({
        status: "buffering",
        availability: availability({ complete: false, positionPresent: true }),
      }),
    ).toBe(true);
    expect(
      isWaitingForPieces({
        status: "buffering",
        availability: availability({ complete: true, positionPresent: false }),
      }),
    ).toBe(true);
    expect(
      isWaitingForPieces({
        status: "buffering",
        availability: availability({ complete: true, positionPresent: true }),
      }),
    ).toBe(false);
    expect(
      isWaitingForPieces({
        status: "playing",
        availability: availability({ complete: false, positionPresent: false }),
      }),
    ).toBe(false);
  });

  test("selects the buffering notice key", () => {
    expect(
      bufferingNoticeKey({
        status: "buffering",
        availability: availability({ complete: false }),
      }),
    ).toBe("player.buffering.waitingForPieces");
    expect(
      bufferingNoticeKey({
        status: "buffering",
        availability: availability({ complete: true, positionPresent: true }),
      }),
    ).toBe("player.buffering.generic");
  });

  test("summarizes buffering with its notice and other states with their status label", () => {
    expect(
      playbackStatusSummaryKey(
        snapshot({
          status: "buffering",
          availability: availability({ complete: true, positionPresent: false }),
        }),
      ),
    ).toBe("player.buffering.waitingForPieces");
    expect(
      playbackStatusSummaryKey(
        snapshot({
          status: "buffering",
          availability: availability({ complete: true, positionPresent: true }),
        }),
      ),
    ).toBe("player.buffering.generic");
    expect(playbackStatusSummaryKey(snapshot({ status: "paused" }))).toBe("player.status.paused");
    expect(playbackStatusSummaryKey(snapshot({ status: "error" }))).toBe("player.status.error");
  });

  test("maps error payloads and detects error states", () => {
    expect(playbackErrorKey(null)).toBeNull();
    expect(playbackErrorKey({ code: "unsupported", unsupported: true })).toBe(
      "player.error.unsupported",
    );
    expect(playbackErrorKey({ code: "decode", unsupported: true })).toBe("player.error.decode");
    expect(playbackErrorKey({ code: "network", unsupported: false })).toBe("player.error.network");
    expect(playbackErrorKey({ code: "aborted", unsupported: false })).toBe("player.error.aborted");
    expect(playbackErrorKey({ code: "autoplay", unsupported: false })).toBe(
      "player.error.autoplay",
    );
    expect(playbackErrorKey({ code: "new-code", unsupported: false })).toBe("player.error.unknown");
    expect(hasPlaybackError(snapshot({ error: { code: "decode", unsupported: true } }))).toBe(true);
    expect(hasPlaybackError(snapshot({ status: "error" }))).toBe(true);
    expect(hasPlaybackError(snapshot({ status: "playing" }))).toBe(false);
  });
});

describe("availability and backend helpers", () => {
  test("computes whole percentages defensively", () => {
    expect(availabilityPercent(availability({ complete: true, presentBytes: 0 }))).toBe(100);
    expect(availabilityPercent(availability({ fileBytes: 0, presentBytes: 0 }))).toBe(0);
    expect(availabilityPercent(availability({ fileBytes: 1_000, presentBytes: 500 }))).toBe(50);
    expect(availabilityPercent(availability({ fileBytes: 1_000, presentBytes: 505 }))).toBe(51);
    expect(availabilityPercent(availability({ fileBytes: 1_000, presentBytes: 2_000 }))).toBe(100);
    expect(availabilityPercent(availability({ fileBytes: 1_000, presentBytes: -5 }))).toBe(0);
    expect(availabilityPercent(availability({ fileBytes: Number.NaN, presentBytes: 100 }))).toBe(0);
    expect(
      availabilityPercent(availability({ fileBytes: Number.POSITIVE_INFINITY, presentBytes: 100 })),
    ).toBe(0);
  });

  test("chooses the external source from availability and recognizes backends", () => {
    expect(externalSourceFor({ availability: availability({ complete: true }) })).toBe(
      "local_file",
    );
    expect(externalSourceFor({ availability: availability({ complete: false }) })).toBe("stream");
    expect(isTier1Backend("tier1")).toBe(true);
    expect(isTier1Backend("android_media3")).toBe(false);
    expect(backendLabelKey("tier1")).toBe("player.backend.tier1");
    expect(backendLabelKey("android_media3")).toBe("player.backend.androidMedia3");
    expect(backendLabelKey("windows_libmpv")).toBe("player.backend.windowsLibmpv");
    expect(backendLabelKey("other")).toBe("player.backend.unknown");
  });
});

describe("track choices and lists", () => {
  test("builds audio choices with fallback labels for blank labels", () => {
    const tracks = [
      track({ id: "v1", kind: "video", label: "Main video" }),
      track({ id: "a1", label: "English", selected: true }),
      track({ id: "a2", label: "  ", language: null, supported: false }),
      track({ id: "s1", kind: "subtitle", label: "Embedded" }),
    ];
    expect(audioChoices(tracks)).toEqual([
      {
        key: "audio-0",
        trackId: "a1",
        label: "English",
        selected: true,
        supported: true,
      },
      {
        key: "audio-1",
        trackId: "a2",
        label: t("player.track.audioFallback", { index: 2 }),
        selected: false,
        supported: false,
      },
    ]);
    expect(trackMenuItems(audioChoices(tracks))).toEqual([
      { id: "audio-0", label: "English", kind: "radio", checked: true, disabled: false },
      {
        id: "audio-1",
        label: t("player.track.unsupported", {
          label: t("player.track.audioFallback", { index: 2 }),
        }),
        kind: "radio",
        checked: false,
        disabled: true,
      },
    ]);
  });

  test("builds subtitle choices with off, embedded, then sidecar entries", () => {
    const tracks = [
      track({ id: "s1", kind: "subtitle", label: "English CC", selected: false }),
      track({ id: "s2", kind: "subtitle", label: "", selected: true, supported: false }),
    ];
    const subtitles = [
      subtitle({ id: "sidecar-1", label: "Spanish", selected: false }),
      subtitle({ id: "sidecar-2", label: " ", selected: false }),
    ];
    expect(subtitleChoices(tracks, subtitles)).toEqual([
      {
        key: "subtitle-off",
        trackId: null,
        label: t("player.track.off"),
        selected: false,
        supported: true,
      },
      {
        key: "subtitle-0",
        trackId: "s1",
        label: "English CC",
        selected: false,
        supported: true,
      },
      {
        key: "subtitle-1",
        trackId: "s2",
        label: t("player.track.subtitleFallback", { index: 2 }),
        selected: true,
        supported: false,
      },
      {
        key: "subtitle-sidecar-0",
        trackId: "sidecar-1",
        label: "Spanish",
        selected: false,
        supported: true,
      },
      {
        key: "subtitle-sidecar-1",
        trackId: "sidecar-2",
        label: t("player.track.sidecarFallback", { index: 2 }),
        selected: false,
        supported: true,
      },
    ]);

    const offSelected = subtitleChoices(
      [track({ id: "s1", kind: "subtitle", selected: false })],
      [subtitle({ selected: false })],
    );
    expect(offSelected[0]?.selected).toBe(true);

    const sidecarSelected = subtitleChoices(
      [track({ id: "s1", kind: "subtitle", selected: false })],
      [subtitle({ selected: true })],
    );
    expect(sidecarSelected[0]?.selected).toBe(false);
    expect(sidecarSelected[2]?.selected).toBe(true);
  });

  test("maps track kind tokens and builds native track rows", () => {
    expect(trackKindLabelKey("video")).toBe("player.track.kind.video");
    expect(trackKindLabelKey("audio")).toBe("player.track.kind.audio");
    expect(trackKindLabelKey("subtitle")).toBe("player.track.kind.subtitle");
    expect(trackKindLabelKey("data")).toBe("player.track.kind.unknown");

    const entries = trackListEntries([
      track({
        id: "v1",
        kind: "video",
        label: "Main",
        language: null,
        codec: "h264",
        selected: true,
        supported: true,
      }),
      track({
        id: "a1",
        kind: "audio",
        label: "  ",
        language: "en",
        codec: null,
        selected: false,
        supported: true,
      }),
      track({
        id: "a2",
        kind: "audio",
        label: "Commentary",
        language: "",
        codec: "aac",
        selected: false,
        supported: false,
      }),
      track({
        id: "x1",
        kind: "data",
        label: "",
        language: null,
        codec: null,
        selected: false,
        supported: true,
      }),
    ]);
    expect(entries).toEqual([
      {
        key: "track-0",
        kindLabel: "Video",
        label: "Main",
        meta: "h264",
        selected: true,
        supported: true,
      },
      {
        key: "track-1",
        kindLabel: "Audio",
        label: t("player.track.audioFallback", { index: 1 }),
        meta: "en",
        selected: false,
        supported: true,
      },
      {
        key: "track-2",
        kindLabel: "Audio",
        label: "Commentary",
        meta: "aac",
        selected: false,
        supported: false,
      },
      {
        key: "track-3",
        kindLabel: "Track",
        label: t("player.track.kind.unknown"),
        meta: "",
        selected: false,
        supported: true,
      },
    ]);
  });

  test("finds playlist neighbors for the active entry", () => {
    const entries = [entry(0), entry(1), entry(2)];
    expect(playlistNeighbors(entries, "a".repeat(40), 1)).toEqual({
      index: 1,
      previous: entries[0],
      next: entries[2],
    });
    expect(playlistNeighbors(entries, "a".repeat(40), 0)).toEqual({
      index: 0,
      previous: null,
      next: entries[1],
    });
    expect(playlistNeighbors(entries, "a".repeat(40), 2)).toEqual({
      index: 2,
      previous: entries[1],
      next: null,
    });
    expect(playlistNeighbors(entries, "a".repeat(40), 9)).toEqual({
      index: -1,
      previous: null,
      next: null,
    });
    expect(playlistNeighbors(entries, "b".repeat(40), 1)).toEqual({
      index: -1,
      previous: null,
      next: null,
    });
    expect(playlistNeighbors([], "a".repeat(40), 0)).toEqual({
      index: -1,
      previous: null,
      next: null,
    });
  });
});
