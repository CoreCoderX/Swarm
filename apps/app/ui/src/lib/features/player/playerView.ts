// Pure view helpers for the playback overlay.
//
// These helpers format backend-provided state into localized labels and menu
// structures. They hold no playback rules; Rust remains the source of truth
// for session lifecycle, track selection, and availability.

import type { MenuItem } from "@swarm/ui";

import { t } from "#lib/i18n/index.svelte.ts";
import type { MessageKey } from "#lib/i18n/messages.ts";
import type {
  PlaybackAvailabilityDto,
  PlaybackErrorDto,
  PlaybackExternalSource,
  PlaybackPlaylistEntryDto,
  PlaybackSnapshotDto_Serialize,
  PlaybackSubtitleDto_Serialize,
  PlaybackTrackDto_Serialize,
} from "#lib/ipc/index.ts";

const PLAYER_STATUS_KEYS: Readonly<Record<string, MessageKey>> = {
  idle: "player.status.idle",
  loading: "player.status.loading",
  ready: "player.status.ready",
  playing: "player.status.playing",
  paused: "player.status.paused",
  buffering: "player.status.buffering",
  ended: "player.status.ended",
  error: "player.status.error",
};

/** Catalog key for a playback lifecycle status token. */
export function playerStatusLabelKey(status: string): MessageKey {
  if (!Object.hasOwn(PLAYER_STATUS_KEYS, status)) {
    return "player.status.unknown";
  }
  return PLAYER_STATUS_KEYS[status] ?? "player.status.unknown";
}

/** True when buffering is caused by missing pieces for the current position. */
export function isWaitingForPieces(
  snapshot: Pick<PlaybackSnapshotDto_Serialize, "status" | "availability">,
): boolean {
  return (
    snapshot.status === "buffering" &&
    (!snapshot.availability.complete || !snapshot.availability.positionPresent)
  );
}

/** Catalog key explaining why playback is buffering. */
export function bufferingNoticeKey(
  snapshot: Pick<PlaybackSnapshotDto_Serialize, "status" | "availability">,
): MessageKey {
  return isWaitingForPieces(snapshot)
    ? "player.buffering.waitingForPieces"
    : "player.buffering.generic";
}

/** Catalog key for the polite status announcement describing a snapshot. */
export function playbackStatusSummaryKey(snapshot: PlaybackSnapshotDto_Serialize): MessageKey {
  if (snapshot.status === "buffering") {
    return bufferingNoticeKey(snapshot);
  }
  return playerStatusLabelKey(snapshot.status);
}

/** Catalog key for a player error payload, or null when no error is set. */
export function playbackErrorKey(error: PlaybackErrorDto | null): MessageKey | null {
  if (error === null) {
    return null;
  }
  switch (error.code) {
    case "unsupported":
    case "unsupported_media":
    case "unsupported_track":
      return "player.error.unsupported";
    case "decode":
    case "decoder_failed":
      return "player.error.decode";
    case "network":
      return "player.error.network";
    case "aborted":
      return "player.error.aborted";
    case "autoplay":
      return "player.error.autoplay";
    default:
      return "player.error.unknown";
  }
}

/** True when the snapshot carries a player error or error status. */
export function hasPlaybackError(snapshot: PlaybackSnapshotDto_Serialize): boolean {
  return snapshot.error !== null || snapshot.status === "error";
}

/** Whole-number percentage of the active file present on disk (0-100). */
export function availabilityPercent(availability: PlaybackAvailabilityDto): number {
  if (availability.complete) {
    return 100;
  }
  const { fileBytes, presentBytes } = availability;
  if (
    !Number.isFinite(fileBytes) ||
    fileBytes <= 0 ||
    !Number.isFinite(presentBytes) ||
    presentBytes <= 0
  ) {
    return 0;
  }
  const percent = Math.round((presentBytes / fileBytes) * 100);
  return Math.min(100, Math.max(0, percent));
}

/** Picks the external handoff source that matches local availability. */
export function externalSourceFor(
  snapshot: Pick<PlaybackSnapshotDto_Serialize, "availability">,
): PlaybackExternalSource {
  return snapshot.availability.complete ? "local_file" : "stream";
}

/** True for the built-in HTML video backend rendered by this UI. */
export function isTier1Backend(backend: string): boolean {
  return backend === "tier1";
}

/** True when the native backend renders video inside a reported DOM placeholder. */
export function isNativeSurfaceBackend(backend: string): boolean {
  return backend === "windows_libmpv";
}

/** Catalog key naming a player backend token. */
export function backendLabelKey(backend: string): MessageKey {
  switch (backend) {
    case "tier1":
      return "player.backend.tier1";
    case "android_media3":
      return "player.backend.androidMedia3";
    case "windows_libmpv":
      return "player.backend.windowsLibmpv";
    default:
      return "player.backend.unknown";
  }
}

function trackFallbackLabel(kind: string, index: number): string {
  switch (kind) {
    case "video":
      return t("player.track.videoFallback", { index });
    case "audio":
      return t("player.track.audioFallback", { index });
    case "subtitle":
      return t("player.track.subtitleFallback", { index });
    default:
      return t("player.track.kind.unknown");
  }
}

function displayTrackLabel(track: PlaybackTrackDto_Serialize, index: number): string {
  return track.label.trim() === "" ? trackFallbackLabel(track.kind, index) : track.label;
}

/** Shared shape for audio and subtitle menu choices. */
export interface PlaybackChoice {
  /** Stable UI key used as the menu item id. */
  readonly key: string;
  /** Track id sent to the core, or null to disable subtitles. */
  readonly trackId: string | null;
  /** Localized display label. */
  readonly label: string;
  /** Whether this choice is currently active. */
  readonly selected: boolean;
  /** Whether the backend can decode this track. */
  readonly supported: boolean;
}

/** Audio track menu choice with a required track id. */
export interface AudioChoice extends PlaybackChoice {
  readonly trackId: string;
}

/** Subtitle track menu choice; `trackId: null` disables subtitles. */
export type SubtitleChoice = PlaybackChoice;

/** Builds audio track choices from backend-reported tracks. */
export function audioChoices(tracks: readonly PlaybackTrackDto_Serialize[]): AudioChoice[] {
  const choices: AudioChoice[] = [];
  let ordinal = 0;
  for (const track of tracks) {
    if (track.kind !== "audio") {
      continue;
    }
    ordinal += 1;
    choices.push({
      key: `audio-${ordinal - 1}`,
      trackId: track.id,
      label: displayTrackLabel(track, ordinal),
      selected: track.selected,
      supported: track.supported,
    });
  }
  return choices;
}

/** Builds subtitle choices: off, embedded subtitle tracks, then sidecars. */
export function subtitleChoices(
  tracks: readonly PlaybackTrackDto_Serialize[],
  subtitles: readonly PlaybackSubtitleDto_Serialize[],
): SubtitleChoice[] {
  const embeddedSelected = tracks.some((track) => track.kind === "subtitle" && track.selected);
  const sidecarSelected = subtitles.some((subtitle) => subtitle.selected);
  const choices: SubtitleChoice[] = [
    {
      key: "subtitle-off",
      trackId: null,
      label: t("player.track.off"),
      selected: !embeddedSelected && !sidecarSelected,
      supported: true,
    },
  ];
  let embeddedOrdinal = 0;
  for (const track of tracks) {
    if (track.kind !== "subtitle") {
      continue;
    }
    embeddedOrdinal += 1;
    choices.push({
      key: `subtitle-${embeddedOrdinal - 1}`,
      trackId: track.id,
      label: displayTrackLabel(track, embeddedOrdinal),
      selected: track.selected,
      supported: track.supported,
    });
  }
  subtitles.forEach((subtitle, index) => {
    choices.push({
      key: `subtitle-sidecar-${index}`,
      trackId: subtitle.id,
      label:
        subtitle.label.trim() === ""
          ? t("player.track.sidecarFallback", { index: index + 1 })
          : subtitle.label,
      selected: subtitle.selected,
      supported: true,
    });
  });
  return choices;
}

/** Converts choices into radio menu items with unsupported tracks disabled. */
export function trackMenuItems(choices: readonly PlaybackChoice[]): MenuItem[] {
  return choices.map((choice) => ({
    id: choice.key,
    label: choice.supported ? choice.label : t("player.track.unsupported", { label: choice.label }),
    kind: "radio" as const,
    checked: choice.selected,
    disabled: !choice.supported,
  }));
}

/** One display row for a backend-reported track (non Tier 1 backends). */
export interface TrackListEntry {
  readonly key: string;
  readonly kindLabel: string;
  readonly label: string;
  readonly meta: string;
  readonly selected: boolean;
  readonly supported: boolean;
}

/** Catalog key naming a track kind token. */
export function trackKindLabelKey(kind: string): MessageKey {
  switch (kind) {
    case "video":
      return "player.track.kind.video";
    case "audio":
      return "player.track.kind.audio";
    case "subtitle":
      return "player.track.kind.subtitle";
    default:
      return "player.track.kind.unknown";
  }
}

/** Builds read-only track rows for backends that own their native player UI. */
export function trackListEntries(tracks: readonly PlaybackTrackDto_Serialize[]): TrackListEntry[] {
  const counts = new Map<string, number>();
  return tracks.map((track, index) => {
    const ordinal = (counts.get(track.kind) ?? 0) + 1;
    counts.set(track.kind, ordinal);
    const metaParts: string[] = [];
    if (track.language !== null && track.language !== "") {
      metaParts.push(track.language);
    }
    if (track.codec !== null && track.codec !== "") {
      metaParts.push(track.codec);
    }
    return {
      key: `track-${index}`,
      kindLabel: t(trackKindLabelKey(track.kind)),
      label: displayTrackLabel(track, ordinal),
      meta: metaParts.join(" · "),
      selected: track.selected,
      supported: track.supported,
    };
  });
}

/** Adjacent playlist entries for the active file. */
export interface PlaylistNeighbors {
  readonly index: number;
  readonly previous: PlaybackPlaylistEntryDto | null;
  readonly next: PlaybackPlaylistEntryDto | null;
}

/** Finds the active playlist entry and its previous/next neighbors. */
export function playlistNeighbors(
  playlist: readonly PlaybackPlaylistEntryDto[],
  infoHash: string,
  fileIndex: number,
): PlaylistNeighbors {
  const index = playlist.findIndex(
    (entry) => entry.infoHash === infoHash && entry.fileIndex === fileIndex,
  );
  if (index < 0) {
    return { index: -1, previous: null, next: null };
  }
  return {
    index,
    previous: playlist[index - 1] ?? null,
    next: playlist[index + 1] ?? null,
  };
}
