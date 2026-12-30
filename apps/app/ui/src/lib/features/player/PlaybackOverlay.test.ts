import "@testing-library/jest-dom/vitest";

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

import type {
  ExternalHandoffDto,
  PlaybackAvailabilityDto,
  PlaybackControlDto_Deserialize,
  PlaybackPlaylistEntryDto,
  PlaybackReportDto_Deserialize,
  PlaybackSnapshotDto_Serialize,
  PlaybackSubtitleDto_Serialize,
  PlaybackTrackDto_Serialize,
} from "#lib/ipc/index.ts";
import { PlaybackStore, type PlaybackApi } from "#lib/state/playback.svelte.ts";

import PlaybackOverlay from "./PlaybackOverlay.svelte";

const HASH = "a".repeat(40);

interface FakeAudioTrack {
  label: string;
  language: string;
  enabled: boolean;
}

interface FakeTextTrack {
  kind: string;
  label: string;
  language: string;
  mode: string;
}

interface VideoController {
  readonly video: HTMLVideoElement;
  setCurrentTime(seconds: number): void;
  currentTime(): number;
  setDuration(seconds: number): void;
  setPaused(paused: boolean): void;
  setEnded(ended: boolean): void;
  setReadyState(readyState: number): void;
  setError(error: { code: number } | null): void;
  setAudioTracks(tracks: FakeAudioTrack[]): void;
  setTextTracks(tracks: FakeTextTrack[]): void;
}

interface Harness {
  readonly store: PlaybackStore;
  readonly api: PlaybackApi;
  readonly reportError: ReturnType<typeof vi.fn>;
}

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

function playlistEntry(
  overrides: Partial<PlaybackPlaylistEntryDto> = {},
): PlaybackPlaylistEntryDto {
  return {
    infoHash: HASH,
    fileIndex: 0,
    title: "Episode 1.mp4",
    path: "Show/Episode 1.mp4",
    lengthBytes: 1_000,
    selected: false,
    positionMs: 0,
    durationMs: 0,
    watched: false,
    resumePositionMs: 0,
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
    label: "Spanish",
    language: "es",
    url: "http://127.0.0.1:47831/subtitle/mock-token-2",
    selected: false,
    ...overrides,
  };
}

function snapshot(
  overrides: Partial<PlaybackSnapshotDto_Serialize> = {},
): PlaybackSnapshotDto_Serialize {
  return {
    infoHash: HASH,
    fileIndex: 0,
    title: "Episode 1.mp4",
    path: "Show/Episode 1.mp4",
    streamUrl: "http://127.0.0.1:47831/stream/mock-token-1",
    contentType: "video/mp4",
    backend: "tier1",
    status: "loading",
    positionMs: 0,
    durationMs: 60_000,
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

const handoff: ExternalHandoffDto = {
  infoHash: HASH,
  fileIndex: 0,
  title: "Episode 1.mp4",
  targetKind: "loopback_url",
};

function makeHarness(
  initial: PlaybackSnapshotDto_Serialize | null,
  overrides: Partial<PlaybackApi> = {},
): Harness {
  const api: PlaybackApi = {
    subscribePlayback: vi.fn(() => Promise.resolve({ snapshot: initial, close: vi.fn() })),
    playbackPlaylist: vi.fn(() => Promise.resolve([])),
    playbackOpen: vi.fn(() => Promise.resolve(initial === null ? snapshot() : initial)),
    playbackClose: vi.fn(() => Promise.resolve()),
    playbackControl: vi.fn(() => Promise.resolve(initial === null ? snapshot() : initial)),
    playbackReport: vi.fn(() => Promise.resolve(null)),
    playbackExternal: vi.fn(() => Promise.resolve(handoff)),
    playbackSurface: vi.fn(() => Promise.resolve()),
    ...overrides,
  };
  const reportError = vi.fn();
  const store = new PlaybackStore({ api, reportError });
  store.snapshot = initial;
  return { store, api, reportError };
}

function installVideo(
  video: HTMLVideoElement,
  options: {
    currentTime?: number;
    duration?: number;
    paused?: boolean;
    ended?: boolean;
    readyState?: number;
    error?: { code: number } | null;
    audioTracks?: FakeAudioTrack[];
    textTracks?: FakeTextTrack[];
  } = {},
): VideoController {
  let currentTime = options.currentTime ?? 0;
  let duration = options.duration ?? 60;
  let paused = options.paused ?? true;
  let ended = options.ended ?? false;
  let readyState = options.readyState ?? 0;
  let error: { code: number } | null = options.error ?? null;
  let audioTracks: FakeAudioTrack[] | undefined = options.audioTracks;
  let textTracks: FakeTextTrack[] = options.textTracks ?? [];

  Object.defineProperty(video, "currentTime", {
    configurable: true,
    get: () => currentTime,
    set: (value: number) => {
      currentTime = value;
    },
  });
  Object.defineProperty(video, "duration", {
    configurable: true,
    get: () => duration,
  });
  Object.defineProperty(video, "paused", {
    configurable: true,
    get: () => paused,
  });
  Object.defineProperty(video, "ended", {
    configurable: true,
    get: () => ended,
  });
  Object.defineProperty(video, "readyState", {
    configurable: true,
    get: () => readyState,
  });
  Object.defineProperty(video, "error", {
    configurable: true,
    get: () => error,
  });
  Object.defineProperty(video, "audioTracks", {
    configurable: true,
    get: () => audioTracks,
  });
  Object.defineProperty(video, "textTracks", {
    configurable: true,
    get: () => textTracks,
  });

  return {
    video,
    setCurrentTime: (seconds: number) => {
      currentTime = seconds;
    },
    currentTime: () => currentTime,
    setDuration: (seconds: number) => {
      duration = seconds;
    },
    setPaused: (value: boolean) => {
      paused = value;
    },
    setEnded: (value: boolean) => {
      ended = value;
    },
    setReadyState: (value: number) => {
      readyState = value;
    },
    setError: (value: { code: number } | null) => {
      error = value;
    },
    setAudioTracks: (tracks: FakeAudioTrack[]) => {
      audioTracks = tracks;
    },
    setTextTracks: (tracks: FakeTextTrack[]) => {
      textTracks = tracks;
    },
  };
}

function overrideTrackElement(element: HTMLTrackElement, textTrack: FakeTextTrack): void {
  Object.defineProperty(element, "track", {
    configurable: true,
    get: () => textTrack as unknown as TextTrack,
  });
}

function reportedCalls(api: PlaybackApi): PlaybackReportDto_Deserialize[] {
  const calls = vi.mocked(api.playbackReport).mock.calls;
  return calls.map((entry) => entry[0]);
}

function lastReport(api: PlaybackApi): PlaybackReportDto_Deserialize | undefined {
  const calls = reportedCalls(api);
  return calls[calls.length - 1];
}

function controlCalls(api: PlaybackApi): PlaybackControlDto_Deserialize[] {
  const calls = vi.mocked(api.playbackControl).mock.calls;
  return calls.map((entry) => entry[0]);
}

let playSpy: ReturnType<typeof vi.fn>;
let pauseSpy: ReturnType<typeof vi.fn>;
let originalPlay: PropertyDescriptor | undefined;
let originalPause: PropertyDescriptor | undefined;

beforeEach(() => {
  originalPlay = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "play");
  originalPause = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "pause");
  playSpy = vi.fn(() => Promise.resolve());
  pauseSpy = vi.fn();
  Object.defineProperty(HTMLMediaElement.prototype, "play", {
    configurable: true,
    writable: true,
    value: playSpy,
  });
  Object.defineProperty(HTMLMediaElement.prototype, "pause", {
    configurable: true,
    writable: true,
    value: pauseSpy,
  });
});

afterEach(() => {
  cleanup();
  if (originalPlay !== undefined) {
    Object.defineProperty(HTMLMediaElement.prototype, "play", originalPlay);
  }
  if (originalPause !== undefined) {
    Object.defineProperty(HTMLMediaElement.prototype, "pause", originalPause);
  }
  vi.restoreAllMocks();
});

describe("PlaybackOverlay rendering", () => {
  test("renders nothing while no session is active", () => {
    const { store } = makeHarness(null);
    const view = render(PlaybackOverlay, { props: { store } });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(view.container.querySelector("video")).toBeNull();
  });

  test("reports the native placeholder rectangle for windows_libmpv and hides it on unmount", async () => {
    const initial = snapshot({ backend: "windows_libmpv", status: "playing", autoplay: true });
    const playbackSurface = vi.fn(() => Promise.resolve());
    const { store } = makeHarness(initial, { playbackSurface });
    const zero = {
      left: 0,
      top: 0,
      width: 0,
      height: 0,
      right: 0,
      bottom: 0,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    } as DOMRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
      this: HTMLElement,
    ) {
      if (!this.hasAttribute("data-native-surface")) {
        return zero;
      }
      return {
        ...zero,
        left: 10.126,
        top: 20,
        width: 640,
        height: 360,
        right: 650.126,
        bottom: 380,
        x: 10.126,
        y: 20,
      } as DOMRect;
    });

    const view = render(PlaybackOverlay, { props: { store } });
    expect(view.container.querySelector("[data-native-surface]")).not.toBeNull();
    expect(view.container.querySelector("video")).toBeNull();
    expect(screen.queryByText(/HTML/i)).toBeNull();

    await waitFor(() =>
      expect(playbackSurface).toHaveBeenCalledWith({
        left: 10.13,
        top: 20,
        width: 640,
        height: 360,
      }),
    );

    view.unmount();
    expect(playbackSurface).toHaveBeenLastCalledWith(null);
  });

  test("clips the native placeholder rectangle to the viewport and hides it when scrolled out", async () => {
    vi.spyOn(window, "innerWidth", "get").mockReturnValue(800);
    vi.spyOn(window, "innerHeight", "get").mockReturnValue(600);
    const initial = snapshot({ backend: "windows_libmpv", status: "playing", autoplay: true });
    const playbackSurface = vi.fn(() => Promise.resolve());
    const { store } = makeHarness(initial, { playbackSurface });
    let rect = {
      left: -50,
      top: -100,
      width: 500,
      height: 300,
      right: 450,
      bottom: 200,
      x: -50,
      y: -100,
      toJSON: () => ({}),
    } as DOMRect;
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (
      this: HTMLElement,
    ) {
      return this.hasAttribute("data-native-surface") ? rect : ({} as DOMRect);
    });

    const view = render(PlaybackOverlay, { props: { store } });
    await waitFor(() =>
      expect(playbackSurface).toHaveBeenCalledWith({
        left: 0,
        top: 0,
        width: 450,
        height: 200,
      }),
    );

    rect = {
      ...rect,
      left: 0,
      top: -400,
      right: 500,
      bottom: -100,
      x: 0,
      y: -400,
    };
    window.dispatchEvent(new Event("resize"));
    await waitFor(() => expect(playbackSurface).toHaveBeenLastCalledWith(null));

    view.unmount();
  });

  test("renders a custom Tier 1 video, applies resume, reports ready once, and autoplays once", async () => {
    const initial = snapshot({
      status: "loading",
      autoplay: true,
      resumePositionMs: 15_000,
      durationMs: 60_000,
      subtitles: [subtitle()],
    });
    const { store, api } = makeHarness(initial, {
      playbackReport: vi.fn(() => Promise.resolve(null)),
    });
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    expect(video).not.toBeNull();
    if (video === null) {
      throw new Error("missing video element");
    }
    expect(video).not.toHaveAttribute("controls");
    const source = video.querySelector("source");
    expect(source).not.toBeNull();
    expect(source?.getAttribute("src")).toBe(initial.streamUrl);
    expect(source?.getAttribute("type")).toBe("video/mp4");
    const trackElement = video.querySelector("track");
    expect(trackElement?.getAttribute("kind")).toBe("subtitles");
    expect(trackElement?.getAttribute("src")).toBe(initial.subtitles[0]?.url);
    expect(trackElement?.getAttribute("srclang")).toBe("es");
    expect(trackElement?.getAttribute("label")).toBe("Spanish");

    const controller = installVideo(video, { duration: 60, paused: true });
    expect(playSpy).not.toHaveBeenCalled();
    await fireEvent(video, new Event("loadedmetadata"));
    expect(controller.currentTime()).toBe(15);
    expect(playSpy).toHaveBeenCalledTimes(1);
    expect(reportedCalls(api)).toHaveLength(1);
    await waitFor(() => {
      expect(lastReport(api)).toEqual({
        infoHash: HASH,
        fileIndex: 0,
        seekGeneration: 0,
        status: "ready",
        positionMs: 15_000,
        durationMs: 60_000,
        tracks: [],
        error: null,
      });
    });

    await fireEvent(video, new Event("canplay"));
    expect(playSpy).toHaveBeenCalledTimes(1);
    expect(reportedCalls(api)).toHaveLength(1);
  });

  test("bounds resume seeks and re-applies a new seek generation exactly once", async () => {
    const initial = snapshot({
      status: "loading",
      resumePositionMs: 30_000,
      durationMs: 20_000,
      seekGeneration: 0,
    });
    const { store } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    const controller = installVideo(video, { duration: 10, paused: true });
    await fireEvent(video, new Event("loadedmetadata"));
    expect(controller.currentTime()).toBe(10);

    store.snapshot = snapshot({
      status: "paused",
      resumePositionMs: 30_000,
      durationMs: 20_000,
      positionMs: 4_000,
      seekGeneration: 1,
    });
    await tick();
    expect(controller.currentTime()).toBe(4);

    controller.setCurrentTime(3);
    store.snapshot = snapshot({
      status: "paused",
      resumePositionMs: 30_000,
      durationMs: 20_000,
      positionMs: 8_000,
      seekGeneration: 1,
    });
    await tick();
    expect(controller.currentTime()).toBe(3);
  });

  test("falls back to the snapshot duration when media duration is unknown", async () => {
    const initial = snapshot({
      status: "loading",
      resumePositionMs: 70_000,
      durationMs: 60_000,
    });
    const { store } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    const controller = installVideo(video, {
      duration: Number.NaN,
      paused: true,
    });
    await fireEvent(video, new Event("loadedmetadata"));
    expect(controller.currentTime()).toBe(60);
  });

  test("collects audio and embedded subtitle tracks while keeping sidecars separate", async () => {
    const initial = snapshot({
      status: "loading",
      tracks: [
        track({ id: "tier1-audio-0", selected: false }),
        track({ id: "tier1-audio-1", selected: true, label: "French", language: "fr" }),
        track({
          id: "tier1-text-0",
          kind: "subtitle",
          selected: true,
          label: "Embedded CC",
          language: "de",
        }),
      ],
      subtitles: [subtitle({ selected: true })],
    });
    const { store, api } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    const audioTracks: FakeAudioTrack[] = [
      { label: "English", language: "en", enabled: true },
      { label: "French", language: "fr", enabled: false },
    ];
    const sidecarTrack: FakeTextTrack = {
      kind: "subtitles",
      label: "Sidecar",
      language: "es",
      mode: "disabled",
    };
    const embeddedTrack: FakeTextTrack = {
      kind: "subtitles",
      label: "Embedded CC",
      language: "de",
      mode: "disabled",
    };
    const chaptersTrack: FakeTextTrack = {
      kind: "chapters",
      label: "Chapters",
      language: "",
      mode: "disabled",
    };
    const trackElement = video.querySelector("track");
    if (trackElement === null) {
      throw new Error("missing track element");
    }
    // Loopback media and subtitle sessions are cross-origin to the Tauri page;
    // WebView2 only loads cross-origin `<track>` sources when the parent
    // `<video>` opts into anonymous CORS (the track element has no crossorigin
    // content attribute in HTML).
    expect(video.getAttribute("crossorigin")).toBe("anonymous");
    expect(trackElement.hasAttribute("crossorigin")).toBe(false);
    overrideTrackElement(trackElement, sidecarTrack);
    const controller = installVideo(video, {
      duration: 60,
      paused: true,
      audioTracks,
      textTracks: [sidecarTrack, embeddedTrack, chaptersTrack],
    });

    await fireEvent(video, new Event("loadedmetadata"));
    expect(audioTracks[0]?.enabled).toBe(false);
    expect(audioTracks[1]?.enabled).toBe(true);
    expect(sidecarTrack.mode).toBe("showing");
    expect(embeddedTrack.mode).toBe("showing");
    expect(chaptersTrack.mode).toBe("disabled");

    controller.setAudioTracks(audioTracks);
    await waitFor(() => {
      expect(lastReport(api)?.tracks).toEqual([
        {
          id: "tier1-audio-0",
          kind: "audio",
          label: "English",
          language: "en",
          codec: null,
          selected: false,
          supported: true,
        },
        {
          id: "tier1-audio-1",
          kind: "audio",
          label: "French",
          language: "fr",
          codec: null,
          selected: true,
          supported: true,
        },
        {
          id: "tier1-text-0",
          kind: "subtitle",
          label: "Embedded CC",
          language: "de",
          codec: null,
          selected: true,
          supported: true,
        },
      ]);
    });
  });
});

describe("PlaybackOverlay telemetry", () => {
  test("maps media lifecycle events to telemetry statuses", async () => {
    const initial = snapshot({
      status: "playing",
      seekGeneration: 2,
      positionMs: 0,
      durationMs: 60_000,
      autoplay: false,
    });
    const { store, api } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    const controller = installVideo(video, {
      duration: 60,
      currentTime: 5,
      paused: false,
      ended: false,
      readyState: 4,
    });
    await fireEvent(video, new Event("loadedmetadata"));
    expect(reportedCalls(api)).toHaveLength(0);
    controller.setCurrentTime(5);

    await fireEvent(video, new Event("playing"));
    expect(lastReport(api)).toMatchObject({
      status: "playing",
      positionMs: 5_000,
      durationMs: 60_000,
      seekGeneration: 2,
      error: null,
    });

    await fireEvent(video, new Event("waiting"));
    expect(lastReport(api)?.status).toBe("buffering");

    controller.setPaused(true);
    await fireEvent(video, new Event("pause"));
    expect(lastReport(api)?.status).toBe("paused");

    const beforeEndedPause = reportedCalls(api).length;
    controller.setEnded(true);
    await fireEvent(video, new Event("pause"));
    expect(reportedCalls(api)).toHaveLength(beforeEndedPause);

    await fireEvent(video, new Event("timeupdate"));
    expect(lastReport(api)?.status).toBe("ended");

    await fireEvent(video, new Event("ended"));
    expect(lastReport(api)?.status).toBe("ended");

    controller.setEnded(false);
    controller.setPaused(false);
    controller.setReadyState(4);
    await fireEvent(video, new Event("timeupdate"));
    expect(lastReport(api)?.status).toBe("playing");

    await fireEvent(video, new Event("seeking"));
    expect(lastReport(api)?.status).toBe("playing");
    await fireEvent(video, new Event("seeked"));
    expect(lastReport(api)?.status).toBe("playing");

    store.snapshot = snapshot({
      status: "buffering",
      seekGeneration: 2,
      positionMs: 0,
      durationMs: 60_000,
      autoplay: false,
    });
    await tick();
    controller.setReadyState(2);
    await fireEvent(video, new Event("timeupdate"));
    expect(lastReport(api)?.status).toBe("buffering");
    controller.setReadyState(3);
    await fireEvent(video, new Event("timeupdate"));
    expect(lastReport(api)?.status).toBe("playing");

    controller.setPaused(true);
    await fireEvent(video, new Event("timeupdate"));
    expect(lastReport(api)?.status).toBe("paused");
  });

  test("maps MediaError codes to stable playback error payloads", async () => {
    const initial = snapshot({ status: "playing", durationMs: 60_000 });
    const { store, api } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    const controller = installVideo(video, { duration: 60, paused: false, readyState: 4 });
    await fireEvent(video, new Event("loadedmetadata"));

    const cases: Array<[number, string, boolean]> = [
      [4, "unsupported", true],
      [3, "decode", true],
      [2, "network", false],
      [1, "aborted", false],
      [0, "unknown", false],
    ];
    for (const [code, expectedCode, unsupported] of cases) {
      controller.setError({ code });
      await fireEvent(video, new Event("error"));
      expect(lastReport(api)).toMatchObject({
        status: "error",
        error: { code: expectedCode, unsupported },
      });
    }
    controller.setError(null);
    await fireEvent(video, new Event("error"));
    expect(lastReport(api)).toMatchObject({
      status: "error",
      error: { code: "unknown", unsupported: false },
    });
  });

  test("forwards source load failures as unsupported playback errors", async () => {
    const initial = snapshot({ status: "loading", durationMs: 0 });
    const { store, api } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    const source = video.querySelector("source");
    if (source === null) {
      throw new Error("missing source element");
    }
    installVideo(video, { duration: 0, paused: true, readyState: 0 });
    await fireEvent(source, new Event("error"));
    expect(lastReport(api)).toMatchObject({
      status: "error",
      positionMs: 0,
      error: { code: "unsupported", unsupported: true },
    });
  });

  test("reports an autoplay error when play is rejected or throws", async () => {
    playSpy.mockImplementationOnce(() => Promise.reject(new Error("blocked")));
    const initial = snapshot({ status: "loading", autoplay: true });
    const { store, api } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    installVideo(video, { duration: 60, paused: true });
    await fireEvent(video, new Event("loadedmetadata"));
    await waitFor(() => {
      expect(lastReport(api)).toMatchObject({
        status: "error",
        error: { code: "autoplay", unsupported: false },
      });
    });
    cleanup();

    playSpy.mockImplementationOnce(() => {
      throw new Error("blocked");
    });
    const second = makeHarness(snapshot({ status: "loading", autoplay: true }));
    const secondView = render(PlaybackOverlay, { props: { store: second.store } });
    const secondVideo = secondView.container.querySelector("video");
    if (secondVideo === null) {
      throw new Error("missing video element");
    }
    installVideo(secondVideo, { duration: 60, paused: true });
    await fireEvent(secondVideo, new Event("loadedmetadata"));
    expect(lastReport(second.api)).toMatchObject({
      status: "error",
      error: { code: "autoplay", unsupported: false },
    });
  });
});

describe("PlaybackOverlay controls", () => {
  test("toggles playback and dispatches seek controls", async () => {
    const playing = snapshot({
      status: "playing",
      durationMs: 60_000,
      positionMs: 10_000,
    });
    const { store, api } = makeHarness(playing);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    const controller = installVideo(video, { duration: 60, paused: false });

    await fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(pauseSpy).toHaveBeenCalledTimes(1);
    expect(controlCalls(api)).toEqual([{ type: "pause" }]);

    store.snapshot = snapshot({
      status: "paused",
      durationMs: 60_000,
      positionMs: 10_000,
    });
    await tick();
    await fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(playSpy).toHaveBeenCalledTimes(1);
    expect(controlCalls(api)).toEqual([{ type: "pause" }, { type: "play" }]);

    const slider = screen.getByRole("slider", { name: "Seek position" });
    expect(slider).toBeEnabled();
    (slider as HTMLInputElement).value = "30000";
    await fireEvent.input(slider);
    expect(controller.currentTime()).toBe(30);
    expect(controlCalls(api)).toEqual([
      { type: "pause" },
      { type: "play" },
      { type: "seek", positionMs: 30_000 },
    ]);
  });

  test("disables seeking when duration is unknown", async () => {
    const initial = snapshot({
      status: "paused",
      durationMs: 0,
      positionMs: 0,
    });
    const { store, api } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    const video = view.container.querySelector("video");
    if (video === null) {
      throw new Error("missing video element");
    }
    installVideo(video, { duration: Number.NaN, paused: true });
    const slider = screen.getByRole("slider", { name: "Seek position" });
    expect(slider).toBeDisabled();
    await fireEvent.input(slider);
    expect(controlCalls(api)).toEqual([]);
    expect(screen.getByText("0:00 / 0:00")).toBeInTheDocument();
  });

  test("selects audio and subtitle options and ignores unsupported choices", async () => {
    const initial = snapshot({
      status: "playing",
      tracks: [
        track({ id: "a1", label: "English", selected: true }),
        track({ id: "a2", label: "French", language: "fr", selected: false }),
        track({
          id: "a3",
          label: "Japanese",
          language: "ja",
          selected: false,
          supported: false,
        }),
        track({ id: "s1", kind: "subtitle", label: "Embedded", selected: false }),
      ],
      subtitles: [
        subtitle({ id: "sidecar-1", label: "Spanish", selected: false }),
        subtitle({ id: "sidecar-2", label: "German", language: "de", selected: true }),
      ],
    });
    const { store, api } = makeHarness(initial);
    render(PlaybackOverlay, { props: { store } });

    await fireEvent.click(screen.getByRole("button", { name: "Audio track" }));
    const audioMenu = screen.getByRole("menu", { name: "Audio track" });
    const english = within(audioMenu).getByRole("menuitemradio", { name: "English" });
    expect(english).toHaveAttribute("aria-checked", "true");
    const unsupported = within(audioMenu).getByRole("menuitemradio", {
      name: "Japanese (unsupported)",
    });
    expect(unsupported).toBeDisabled();
    await fireEvent.click(unsupported);
    expect(controlCalls(api)).toEqual([]);
    await fireEvent.click(within(audioMenu).getByRole("menuitemradio", { name: "French" }));
    expect(controlCalls(api)).toEqual([{ type: "select_audio", trackId: "a2" }]);
    expect(screen.queryByRole("menu", { name: "Audio track" })).toBeNull();

    await fireEvent.click(screen.getByRole("button", { name: "Subtitles" }));
    const subtitleMenu = screen.getByRole("menu", { name: "Subtitles" });
    expect(within(subtitleMenu).getByRole("menuitemradio", { name: "German" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await fireEvent.click(within(subtitleMenu).getByRole("menuitemradio", { name: "Off" }));
    expect(controlCalls(api)).toEqual([
      { type: "select_audio", trackId: "a2" },
      { type: "select_subtitle", trackId: null },
    ]);

    await fireEvent.click(screen.getByRole("button", { name: "Subtitles" }));
    const reopened = screen.getByRole("menu", { name: "Subtitles" });
    await fireEvent.click(within(reopened).getByRole("menuitemradio", { name: "Spanish" }));
    expect(controlCalls(api)).toEqual([
      { type: "select_audio", trackId: "a2" },
      { type: "select_subtitle", trackId: null },
      { type: "select_subtitle", trackId: "sidecar-1" },
    ]);
  });

  test("hides menus when no selectable tracks exist", () => {
    const { store } = makeHarness(snapshot());
    render(PlaybackOverlay, { props: { store } });
    expect(screen.queryByRole("button", { name: "Audio track" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Subtitles" })).toBeNull();
  });

  test("opens adjacent playlist entries and disables unavailable directions", async () => {
    const playlist = [
      playlistEntry({ fileIndex: 0, title: "Episode 1.mp4", path: "Show/Episode 1.mp4" }),
      playlistEntry({
        fileIndex: 1,
        title: "Episode 2.mp4",
        path: "Show/Episode 2.mp4",
        selected: true,
      }),
      playlistEntry({ fileIndex: 2, title: "Episode 3.mp4", path: "Show/Episode 3.mp4" }),
    ];
    const initial = snapshot({ fileIndex: 1, title: "Episode 2.mp4", playlist });
    const { store, api } = makeHarness(initial);
    render(PlaybackOverlay, { props: { store } });

    const previous = screen.getByRole("button", { name: "Previous episode" });
    const next = screen.getByRole("button", { name: "Next episode" });
    expect(previous).toBeEnabled();
    expect(next).toBeEnabled();
    await fireEvent.click(next);
    expect(api.playbackOpen).toHaveBeenLastCalledWith(HASH, 2, true);
    await fireEvent.click(previous);
    expect(api.playbackOpen).toHaveBeenLastCalledWith(HASH, 0, true);

    store.snapshot = snapshot({ fileIndex: 0, title: "Episode 1.mp4", playlist });
    await tick();
    expect(screen.getByRole("button", { name: "Previous episode" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Next episode" })).toBeEnabled();

    store.snapshot = snapshot({ fileIndex: 2, title: "Episode 3.mp4", playlist });
    await tick();
    expect(screen.getByRole("button", { name: "Previous episode" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Next episode" })).toBeDisabled();
  });

  test("renders playlist navigation only for multi-entry playlists", () => {
    const { store } = makeHarness(snapshot({ playlist: [playlistEntry({ selected: true })] }));
    render(PlaybackOverlay, { props: { store } });
    expect(screen.queryByRole("button", { name: "Previous episode" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Next episode" })).toBeNull();
  });

  test("closes the session through the dialog close action", async () => {
    const { store, api } = makeHarness(snapshot({ status: "paused" }));
    render(PlaybackOverlay, { props: { store } });
    const dialog = screen.getByRole("dialog");
    await fireEvent.click(within(dialog).getByRole("button", { name: "Close player" }));
    await waitFor(() => expect(api.playbackClose).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(store.snapshot).toBeNull();
  });
});

describe("PlaybackOverlay status and errors", () => {
  test("explains piece-waiting buffering and shows availability only when useful", async () => {
    const { store } = makeHarness(
      snapshot({
        status: "buffering",
        durationMs: 60_000,
        availability: availability({
          complete: false,
          fileBytes: 1_000,
          presentBytes: 250,
          positionPresent: false,
        }),
      }),
    );
    render(PlaybackOverlay, { props: { store } });
    expect(screen.getByText("Waiting for pieces...")).toBeInTheDocument();
    expect(screen.getByText("Streaming from peers")).toBeInTheDocument();
    const progress = screen.getByRole("progressbar", { name: "File availability" });
    expect(progress).toHaveAttribute("aria-valuenow", "25");

    store.snapshot = snapshot({
      status: "buffering",
      durationMs: 60_000,
      availability: availability({ complete: true, presentBytes: 1_000, positionPresent: true }),
    });
    await tick();
    expect(screen.getByText("Buffering...")).toBeInTheDocument();
    expect(screen.getByText("Fully downloaded")).toBeInTheDocument();

    store.snapshot = snapshot({
      status: "playing",
      durationMs: 60_000,
      availability: availability({ complete: true, presentBytes: 1_000, positionPresent: true }),
    });
    await tick();
    expect(screen.getByText("Playing")).toBeInTheDocument();
    expect(screen.queryByRole("progressbar", { name: "File availability" })).toBeNull();
  });

  test("shows a localized fallback alert for player errors", async () => {
    const { store } = makeHarness(
      snapshot({
        status: "error",
        error: { code: "decode", unsupported: true },
      }),
    );
    render(PlaybackOverlay, { props: { store } });
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("Built-in playback unavailable");
    expect(alert).toHaveTextContent("The video could not be decoded. Try opening it externally.");
  });
});

describe("PlaybackOverlay external handoff", () => {
  test("hands off an incomplete file as a stream without closing the session", async () => {
    const initial = snapshot({
      status: "buffering",
      availability: availability({ complete: false }),
    });
    const { store, api } = makeHarness(initial);
    render(PlaybackOverlay, { props: { store } });
    await fireEvent.click(screen.getByRole("button", { name: "Open externally" }));
    await waitFor(() => {
      expect(api.playbackExternal).toHaveBeenCalledWith(HASH, 0, "stream");
    });
    expect(await screen.findByText("Opened in an external player.")).toBeInTheDocument();
    expect(api.playbackClose).not.toHaveBeenCalled();
    expect(store.snapshot).toEqual(initial);
  });

  test("hands off a complete file as a local file", async () => {
    const { store, api } = makeHarness(
      snapshot({ availability: availability({ complete: true, presentBytes: 1_000 }) }),
    );
    render(PlaybackOverlay, { props: { store } });
    await fireEvent.click(screen.getByRole("button", { name: "Open externally" }));
    await waitFor(() => {
      expect(api.playbackExternal).toHaveBeenCalledWith(HASH, 0, "local_file");
    });
  });

  test("ignores repeated clicks while busy and reports failures without a note", async () => {
    let resolveHandoff: ((value: ExternalHandoffDto) => void) | undefined;
    const pending = new Promise<ExternalHandoffDto>((resolve) => {
      resolveHandoff = resolve;
    });
    const api = {
      playbackExternal: vi.fn(() => pending),
    };
    const { store } = makeHarness(
      snapshot({ availability: availability({ complete: false }) }),
      api,
    );
    render(PlaybackOverlay, { props: { store } });
    const button = screen.getByRole("button", { name: "Open externally" });
    await fireEvent.click(button);
    expect(button).toBeDisabled();
    await fireEvent.click(button);
    expect(api.playbackExternal).toHaveBeenCalledTimes(1);
    resolveHandoff?.(handoff);
    await waitFor(() => expect(button).toBeEnabled());
    expect(await screen.findByText("Opened in an external player.")).toBeInTheDocument();
    expect(api.playbackExternal).toHaveBeenCalledTimes(1);
  });

  test("does not show the opened note when the handoff fails", async () => {
    const { store, api, reportError } = makeHarness(
      snapshot({ availability: availability({ complete: false }) }),
      { playbackExternal: vi.fn(() => Promise.reject(new Error("launch failed"))) },
    );
    render(PlaybackOverlay, { props: { store } });
    await fireEvent.click(screen.getByRole("button", { name: "Open externally" }));
    await waitFor(() => expect(reportError).toHaveBeenCalledTimes(1));
    expect(screen.queryByText("Opened in an external player.")).toBeNull();
    expect(api.playbackExternal).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Open externally" })).toBeEnabled();
  });
});

describe("PlaybackOverlay non Tier 1 backends", () => {
  test("renders the native backend panel, reported tracks, and shared controls", async () => {
    const initial = snapshot({
      backend: "android_media3",
      status: "playing",
      durationMs: 60_000,
      positionMs: 12_000,
      availability: availability({ complete: true, presentBytes: 1_000 }),
      tracks: [
        track({
          id: "v1",
          kind: "video",
          label: "Main video",
          language: "en",
          codec: "h264",
          selected: true,
        }),
        track({
          id: "a1",
          kind: "audio",
          label: "Commentary",
          language: "en",
          codec: "opus",
          selected: false,
          supported: false,
        }),
      ],
    });
    const { store, api } = makeHarness(initial);
    const view = render(PlaybackOverlay, { props: { store } });
    expect(view.container.querySelector("video")).toBeNull();
    const nativePanel = view.container.querySelector("[data-native-player]");
    expect(nativePanel).not.toBeNull();
    expect(screen.getByText("Android Media3 player")).toBeInTheDocument();
    expect(
      screen.getByText("Playback is handled by the system player backend."),
    ).toBeInTheDocument();
    const list = screen.getByRole("list", { name: "Tracks" });
    expect(within(list).getByText("Main video")).toBeInTheDocument();
    expect(within(list).getByText("Selected")).toBeInTheDocument();
    expect(within(list).getByText("Commentary")).toBeInTheDocument();
    expect(within(list).getByText("Unsupported")).toBeInTheDocument();
    expect(within(list).getByText("en · h264")).toBeInTheDocument();
    expect(within(list).getByText("en · opus")).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(controlCalls(api)).toEqual([{ type: "pause" }]);
    const slider = screen.getByRole("slider", { name: "Seek position" });
    (slider as HTMLInputElement).value = "45000";
    await fireEvent.input(slider);
    expect(controlCalls(api)).toEqual([{ type: "pause" }, { type: "seek", positionMs: 45_000 }]);

    await fireEvent.click(screen.getByRole("button", { name: "Open externally" }));
    await waitFor(() => {
      expect(api.playbackExternal).toHaveBeenCalledWith(HASH, 0, "local_file");
    });
  });
});
