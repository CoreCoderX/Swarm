//! Platform-independent playback state for the Windows libmpv backend.
//!
//! Everything here is pure data transformation from libmpv property probes to
//! Swarm [`PlayerSnapshot`]s, track identifiers, sidecar lookup, error mapping,
//! and the coalesced event cache. Keeping it free of FFI lets it be unit-tested
//! on every CI operating system.

use swarm_stream::{
    PlayerErrorInfo, PlayerEvent, PlayerSnapshot, PlayerStatus, PlayerTrack, PlayerTrackKind,
};

/// Maximum sidecar subtitles forwarded to libmpv in one load request.
pub const MAX_NATIVE_SUBTITLES: usize = 32;
/// Maximum tracks accepted from a libmpv probe.
pub const MAX_NATIVE_TRACKS: usize = 256;
/// Maximum characters kept from a track label.
pub const MAX_TRACK_LABEL_CHARS: usize = 256;
/// Maximum characters kept from a track language code.
pub const MAX_LANGUAGE_CHARS: usize = 32;
/// Maximum characters kept from a codec description.
pub const MAX_CODEC_CHARS: usize = 64;
/// Maximum events buffered before the newest are dropped (the snapshot still
/// carries the complete authoritative state).
pub const MAX_PENDING_EVENTS: usize = 128;

/// mpv error code for a failed load (`MPV_ERROR_LOADING_FAILED`).
pub const MPV_ERROR_LOADING_FAILED: i32 = -13;
/// mpv error code for a missing audio output (`MPV_ERROR_AO_INIT_FAILED`).
pub const MPV_ERROR_AO_INIT_FAILED: i32 = -14;
/// mpv error code for a missing video output (`MPV_ERROR_VO_INIT_FAILED`).
pub const MPV_ERROR_VO_INIT_FAILED: i32 = -15;
/// mpv error code for an empty playlist (`MPV_ERROR_NOTHING_TO_PLAY`).
pub const MPV_ERROR_NOTHING_TO_PLAY: i32 = -16;
/// mpv error code for an unrecognized container (`MPV_ERROR_UNKNOWN_FORMAT`).
pub const MPV_ERROR_UNKNOWN_FORMAT: i32 = -17;
/// mpv error code for an unsupported feature (`MPV_ERROR_UNSUPPORTED`).
pub const MPV_ERROR_UNSUPPORTED: i32 = -18;

/// Lifecycle phase tracked by the libmpv event thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// No media context exists.
    Idle,
    /// `loadfile` was issued and libmpv has not reported `FILE_LOADED` yet.
    Loading,
    /// The file is loaded; `restarted` becomes true on `PLAYBACK_RESTART`.
    Loaded {
        /// Whether playback has restarted after loading or seeking.
        restarted: bool,
    },
    /// Playback reached end of file (`keep-open` keeps the last frame).
    Ended,
    /// Loading or playback failed with a stable error description.
    Error(PlayerErrorInfo),
}

/// Track kind as reported by libmpv's `track-list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawTrackKind {
    /// Video track.
    Video,
    /// Audio track.
    Audio,
    /// Subtitle track (`type == "sub"`).
    Subtitle,
}

/// One track entry parsed from libmpv's `track-list` property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawTrack {
    /// libmpv numeric track id (used with `aid` / `sid`).
    pub id: i64,
    /// Track kind.
    pub kind: RawTrackKind,
    /// Embedded title, empty when absent.
    pub title: String,
    /// ISO language code, empty when absent.
    pub language: String,
    /// Codec description, empty when absent.
    pub codec: String,
    /// Whether libmpv marks this track as selected.
    pub selected: bool,
    /// Whether this is an external track (added via `sub-files` / `sub-add`).
    pub external: bool,
    /// Whether this is cover art (`albumart`).
    pub albumart: bool,
    /// External filename or URL for external tracks.
    pub external_filename: Option<String>,
}

/// Latest raw property values read from libmpv by the poller.
///
/// Each boolean mirrors a distinct libmpv property (`pause`,
/// `paused-for-cache`, `seeking`, `eof-reached`, `idle-active`); grouping them
/// into enums would only obscure that one-to-one mapping.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    /// `pause` property.
    pub pause: bool,
    /// `paused-for-cache` property (buffering).
    pub paused_for_cache: bool,
    /// `seeking` property: a playback restart/seek is still in progress.
    ///
    /// libmpv leaves this true while a seek blocked on missing stream data has
    /// not yet restarted playback, which is how a seek into pieces the swarm
    /// has not delivered surfaces as waiting for pieces.
    pub seeking: bool,
    /// `eof-reached` property.
    pub eof_reached: bool,
    /// `idle-active` property.
    pub idle_active: bool,
    /// `time-pos` converted to milliseconds (zero when unavailable).
    pub position_ms: u64,
    /// `duration` converted to milliseconds (zero when unavailable).
    pub duration_ms: u64,
    /// `track-list` entries in libmpv order.
    pub tracks: Vec<RawTrack>,
}

/// Video placeholder rectangle in CSS pixels relative to the WebView viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceRect {
    /// Left offset in CSS pixels.
    pub left: f64,
    /// Top offset in CSS pixels.
    pub top: f64,
    /// Width in CSS pixels.
    pub width: f64,
    /// Height in CSS pixels.
    pub height: f64,
}

impl SurfaceRect {
    /// Validates and bounds a reported placeholder rectangle.
    ///
    /// Non-finite or negative values are rejected; zero width/height hides the
    /// video surface. Valid rectangles are capped at 100,000 CSS pixels per
    /// dimension so hostile UI input cannot overflow window coordinates.
    #[must_use]
    pub fn sanitized(self) -> Option<Self> {
        const MAX: f64 = 100_000.0;
        if !self.left.is_finite()
            || !self.top.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.left < 0.0
            || self.top < 0.0
            || self.width < 0.0
            || self.height < 0.0
            || self.left > MAX
            || self.top > MAX
            || self.width > MAX
            || self.height > MAX
            || self.width < 1.0
            || self.height < 1.0
        {
            return None;
        }
        Some(self)
    }
}

/// Returns whether a sidecar subtitle URL may be passed to libmpv's
/// `sub-files` path-list option on Windows.
///
/// Only loopback HTTP URLs without path-list separators (`;`), quotes,
/// backslashes, whitespace, or control characters are accepted, so a subtitle
/// URL can never inject extra list entries or options.
#[must_use]
pub fn allowed_sidecar_url(url: &str) -> bool {
    const MAX_URL_BYTES: usize = 256;
    url.starts_with("http://127.0.0.1:")
        && url.len() <= MAX_URL_BYTES
        && !url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, ';' | '"' | '\\'))
}

/// Formats a millisecond position as the value of libmpv's `--start` option
/// (seconds with millisecond precision), or `None` for position zero.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn start_option(position_ms: u64) -> Option<String> {
    (position_ms > 0).then(|| format!("{:.3}", position_ms as f64 / 1000.0))
}

/// Builds the argument list for libmpv's `seek` command (absolute seconds).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn seek_args(position_ms: u64) -> [String; 3] {
    [
        "seek".to_owned(),
        format!("{:.3}", position_ms as f64 / 1000.0),
        "absolute".to_owned(),
    ]
}

/// Maps a libmpv error code to a stable Swarm player error description.
#[must_use]
pub fn mpv_error_info(code: i32) -> PlayerErrorInfo {
    match code {
        MPV_ERROR_UNKNOWN_FORMAT | MPV_ERROR_UNSUPPORTED => PlayerErrorInfo {
            code: "unsupported_media".to_owned(),
            unsupported: true,
        },
        MPV_ERROR_LOADING_FAILED | MPV_ERROR_NOTHING_TO_PLAY => PlayerErrorInfo {
            code: "loading_failed".to_owned(),
            unsupported: false,
        },
        // AO/VO initialization failures and every other libmpv error map to a
        // generic playback failure.
        _ => PlayerErrorInfo {
            code: "playback_failed".to_owned(),
            unsupported: false,
        },
    }
}

/// Stable backend track id for a libmpv numeric track id.
#[must_use]
pub fn backend_track_id(kind: RawTrackKind, id: i64) -> String {
    let prefix = match kind {
        RawTrackKind::Video => "video-",
        RawTrackKind::Audio => "audio-",
        RawTrackKind::Subtitle => "subtitle-",
    };
    format!("{prefix}{id}")
}

/// Parses a backend track id for `kind`, returning the libmpv numeric id.
#[must_use]
pub fn parse_backend_track_id(track_id: &str, kind: RawTrackKind) -> Option<i64> {
    let prefix = match kind {
        RawTrackKind::Video => "video-",
        RawTrackKind::Audio => "audio-",
        RawTrackKind::Subtitle => "subtitle-",
    };
    track_id.strip_prefix(prefix)?.parse::<i64>().ok()
}

/// Finds the libmpv track id of an external sidecar subtitle by its URL.
#[must_use]
pub fn find_sidecar_track(tracks: &[RawTrack], url: &str) -> Option<i64> {
    tracks
        .iter()
        .find(|track| {
            track.kind == RawTrackKind::Subtitle
                && track.external
                && track.external_filename.as_deref() == Some(url)
        })
        .map(|track| track.id)
}

/// Converts reported libmpv tracks into Swarm tracks.
///
/// External subtitle tracks are excluded because sidecar subtitles travel in
/// the playback snapshot's dedicated subtitle list; cover-art video tracks are
/// excluded because they are not playable video streams.
#[must_use]
pub fn reported_tracks(raw: &[RawTrack]) -> Vec<PlayerTrack> {
    let mut tracks = Vec::new();
    for track in raw {
        if tracks.len() >= MAX_NATIVE_TRACKS {
            break;
        }
        if track.kind == RawTrackKind::Subtitle && track.external {
            continue;
        }
        if track.kind == RawTrackKind::Video && track.albumart {
            continue;
        }
        let title = truncate_chars(track.title.trim(), MAX_TRACK_LABEL_CHARS);
        let language = non_empty(truncate_chars(track.language.trim(), MAX_LANGUAGE_CHARS));
        let codec = non_empty(truncate_chars(track.codec.trim(), MAX_CODEC_CHARS));
        tracks.push(PlayerTrack {
            id: backend_track_id(track.kind, track.id),
            kind: match track.kind {
                RawTrackKind::Video => PlayerTrackKind::Video,
                RawTrackKind::Audio => PlayerTrackKind::Audio,
                RawTrackKind::Subtitle => PlayerTrackKind::Subtitle,
            },
            label: title,
            language,
            codec,
            selected: track.selected,
            supported: true,
        });
    }
    tracks
}

/// Derives a Swarm snapshot from the lifecycle phase, latest probe, and any
/// pending seek target.
#[must_use]
pub fn build_snapshot(
    phase: &Phase,
    probe: &Probe,
    pending_seek_ms: Option<u64>,
) -> PlayerSnapshot {
    let duration_ms = probe.duration_ms;
    let raw_position = pending_seek_ms.unwrap_or(probe.position_ms);
    let position_ms = if matches!(phase, Phase::Ended) && pending_seek_ms.is_none() {
        if duration_ms > 0 {
            duration_ms
        } else {
            raw_position
        }
    } else if duration_ms > 0 {
        raw_position.min(duration_ms)
    } else {
        raw_position
    };
    let (status, error) = match phase {
        Phase::Idle => (PlayerStatus::Idle, None),
        Phase::Loading => (PlayerStatus::Loading, None),
        Phase::Loaded { restarted } => {
            if probe.paused_for_cache || (*restarted && probe.seeking) {
                (PlayerStatus::Buffering, None)
            } else if probe.pause {
                (PlayerStatus::Paused, None)
            } else if *restarted {
                (PlayerStatus::Playing, None)
            } else {
                (PlayerStatus::Loading, None)
            }
        }
        Phase::Ended => (PlayerStatus::Ended, None),
        Phase::Error(info) => (PlayerStatus::Error, Some(info.clone())),
    };
    PlayerSnapshot {
        status,
        position_ms,
        duration_ms,
        tracks: reported_tracks(&probe.tracks),
        error,
    }
}

/// Folds the polled `eof-reached` property into the lifecycle phase.
///
/// With `keep-open=yes` libmpv keeps the last frame open instead of unloading
/// the file, so no `MPV_EVENT_END_FILE` is emitted at end of file; the polled
/// property is the end-of-file signal. Returns `true` when the phase moved to
/// [`Phase::Ended`]. A pending seek suppresses the transition so restarting a
/// finished file does not immediately re-enter the ended phase.
#[must_use]
pub fn settle_eof(phase: &mut Phase, eof_reached: bool, pending_seek_ms: Option<u64>) -> bool {
    if eof_reached
        && pending_seek_ms.is_none()
        && matches!(phase, Phase::Loading | Phase::Loaded { .. })
    {
        *phase = Phase::Ended;
        return true;
    }
    false
}

/// Coalesced backend snapshot plus pending events for `swarm-core`.
#[derive(Debug, Default)]
pub struct Cache {
    /// Latest authoritative snapshot.
    pub snapshot: PlayerSnapshot,
    /// Pending diff events since the last drain.
    pub events: Vec<PlayerEvent>,
}

impl Cache {
    /// Replaces the snapshot and enqueues diff events.
    pub fn update(&mut self, next: PlayerSnapshot) {
        let previous = self.snapshot.clone();
        if previous == next {
            return;
        }
        push_diff_events(&previous, &next, &mut self.events);
        self.snapshot = next;
    }

    /// Replaces the snapshot and clears pending events (new load or stop).
    pub fn reset(&mut self, snapshot: PlayerSnapshot) {
        self.snapshot = snapshot;
        self.events.clear();
    }

    /// Marks the snapshot as failed with a stable error description.
    pub fn fail(&mut self, error: &PlayerErrorInfo) {
        let previous = self.snapshot.clone();
        let next = PlayerSnapshot {
            status: PlayerStatus::Error,
            position_ms: previous.position_ms,
            duration_ms: previous.duration_ms,
            tracks: previous.tracks.clone(),
            error: Some(error.clone()),
        };
        if previous == next {
            return;
        }
        push_diff_events(&previous, &next, &mut self.events);
        self.snapshot = next;
    }

    /// Takes all pending events.
    pub fn drain_events(&mut self) -> Vec<PlayerEvent> {
        std::mem::take(&mut self.events)
    }
}

/// Enqueues diff events between two snapshots.
pub fn push_diff_events(
    previous: &PlayerSnapshot,
    next: &PlayerSnapshot,
    events: &mut Vec<PlayerEvent>,
) {
    if previous.status != next.status {
        push_event(events, PlayerEvent::StateChanged(next.status));
    }
    if previous.position_ms != next.position_ms || previous.duration_ms != next.duration_ms {
        push_event(
            events,
            PlayerEvent::Position {
                position_ms: next.position_ms,
                duration_ms: next.duration_ms,
            },
        );
    }
    if previous.tracks != next.tracks {
        push_event(events, PlayerEvent::TracksChanged(next.tracks.clone()));
    }
    if next.error.is_some()
        && previous.error != next.error
        && let Some(error) = &next.error
    {
        push_event(events, PlayerEvent::Error(error.clone()));
    }
}

fn push_event(events: &mut Vec<PlayerEvent>, event: PlayerEvent) {
    if events.len() < MAX_PENDING_EVENTS {
        events.push(event);
    }
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(id: i64, kind: RawTrackKind) -> RawTrack {
        RawTrack {
            id,
            kind,
            title: String::new(),
            language: String::new(),
            codec: String::new(),
            selected: false,
            external: false,
            albumart: false,
            external_filename: None,
        }
    }

    #[test]
    fn snapshot_status_covers_every_phase() {
        let probe = Probe {
            duration_ms: 10_000,
            position_ms: 2_500,
            ..Probe::default()
        };
        let mut current = probe.clone();
        current.pause = true;

        let idle = build_snapshot(&Phase::Idle, &probe, None);
        assert_eq!(idle.status, PlayerStatus::Idle);

        let loading = build_snapshot(&Phase::Loading, &probe, None);
        assert_eq!(loading.status, PlayerStatus::Loading);

        let playing = build_snapshot(&Phase::Loaded { restarted: true }, &probe, None);
        assert_eq!(playing.status, PlayerStatus::Playing);
        assert_eq!(playing.position_ms, 2_500);
        assert_eq!(playing.duration_ms, 10_000);

        let paused = build_snapshot(&Phase::Loaded { restarted: true }, &current, None);
        assert_eq!(paused.status, PlayerStatus::Paused);

        let mut buffering_probe = current.clone();
        buffering_probe.paused_for_cache = true;
        let buffering = build_snapshot(&Phase::Loaded { restarted: true }, &buffering_probe, None);
        assert_eq!(buffering.status, PlayerStatus::Buffering);

        let mut seeking_probe = probe.clone();
        seeking_probe.seeking = true;
        let seeking = build_snapshot(&Phase::Loaded { restarted: true }, &seeking_probe, None);
        assert_eq!(seeking.status, PlayerStatus::Buffering);
        let initial_seek =
            build_snapshot(&Phase::Loaded { restarted: false }, &seeking_probe, None);
        assert_eq!(initial_seek.status, PlayerStatus::Loading);
        let paused_while_seeking_probe = Probe {
            pause: true,
            ..seeking_probe
        };
        let paused_while_seeking = build_snapshot(
            &Phase::Loaded { restarted: true },
            &paused_while_seeking_probe,
            None,
        );
        assert_eq!(paused_while_seeking.status, PlayerStatus::Buffering);

        let waiting = build_snapshot(&Phase::Loaded { restarted: false }, &probe, None);
        assert_eq!(waiting.status, PlayerStatus::Loading);

        let ended = build_snapshot(&Phase::Ended, &probe, None);
        assert_eq!(ended.status, PlayerStatus::Ended);
        assert_eq!(ended.position_ms, 10_000);

        let error = PlayerErrorInfo {
            code: "unsupported_media".to_owned(),
            unsupported: true,
        };
        let failed = build_snapshot(&Phase::Error(error.clone()), &probe, None);
        assert_eq!(failed.status, PlayerStatus::Error);
        assert_eq!(failed.error, Some(error));
    }

    #[test]
    fn polled_eof_settles_loaded_phase_only_without_a_pending_seek() {
        let probe = Probe {
            eof_reached: true,
            pause: true,
            position_ms: 24_000,
            duration_ms: 24_021,
            ..Probe::default()
        };

        let mut loaded = Phase::Loaded { restarted: true };
        assert!(settle_eof(&mut loaded, probe.eof_reached, None));
        assert_eq!(loaded, Phase::Ended);
        assert_eq!(
            build_snapshot(&loaded, &probe, None).status,
            PlayerStatus::Ended
        );

        let mut restarting = Phase::Loaded { restarted: true };
        assert!(!settle_eof(&mut restarting, probe.eof_reached, Some(0)));
        assert_eq!(restarting, Phase::Loaded { restarted: true });

        let mut loading = Phase::Loading;
        assert!(settle_eof(&mut loading, probe.eof_reached, None));
        assert_eq!(loading, Phase::Ended);

        let mut failed = Phase::Error(PlayerErrorInfo {
            code: "playback_failed".to_owned(),
            unsupported: false,
        });
        assert!(!settle_eof(&mut failed, probe.eof_reached, None));
        assert!(matches!(failed, Phase::Error(_)));

        let mut playing = Phase::Loaded { restarted: true };
        assert!(!settle_eof(&mut playing, false, None));
        assert_eq!(playing, Phase::Loaded { restarted: true });
    }

    #[test]
    fn pending_seek_overrides_reported_position_until_restart() {
        let probe = Probe {
            duration_ms: 10_000,
            position_ms: 1_000,
            ..Probe::default()
        };
        let snapshot = build_snapshot(&Phase::Loaded { restarted: true }, &probe, Some(7_000));
        assert_eq!(snapshot.position_ms, 7_000);

        let clamped = build_snapshot(&Phase::Loaded { restarted: true }, &probe, Some(50_000));
        assert_eq!(clamped.position_ms, 10_000);
    }

    #[test]
    fn reported_tracks_skip_external_subtitles_and_cover_art() {
        let mut video = raw(1, RawTrackKind::Video);
        video.title = "  Main video  ".to_owned();
        video.codec = "h264".to_owned();
        video.selected = true;
        let mut cover = raw(2, RawTrackKind::Video);
        cover.albumart = true;
        let mut audio_a = raw(1, RawTrackKind::Audio);
        audio_a.language = "eng".to_owned();
        audio_a.title = "Director".to_owned();
        let mut audio_b = raw(2, RawTrackKind::Audio);
        audio_b.language = "fra".to_owned();
        audio_b.selected = true;
        let mut embedded_sub = raw(1, RawTrackKind::Subtitle);
        embedded_sub.language = "eng".to_owned();
        let mut sidecar = raw(2, RawTrackKind::Subtitle);
        sidecar.external = true;
        sidecar.external_filename = Some("http://127.0.0.1:4000/subtitle/token".to_owned());

        let tracks = reported_tracks(&[
            video,
            cover,
            audio_a,
            audio_b,
            embedded_sub,
            sidecar.clone(),
        ]);
        assert_eq!(tracks.len(), 4);
        let first = tracks
            .first()
            .map(|t| (t.id.as_str(), t.kind, t.label.as_str()));
        assert_eq!(
            first,
            Some(("video-1", PlayerTrackKind::Video, "Main video"))
        );
        let ids: Vec<&str> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["video-1", "audio-1", "audio-2", "subtitle-1"]);
        let selected_audio = tracks.get(2);
        assert_eq!(
            selected_audio.map(|t| (t.selected, t.language.as_deref(), t.label.as_str())),
            Some((true, Some("fra"), ""))
        );
        assert_eq!(
            find_sidecar_track(&[sidecar], "http://127.0.0.1:4000/subtitle/token"),
            Some(2)
        );
        assert_eq!(
            find_sidecar_track(&[], "http://127.0.0.1:4000/subtitle/token"),
            None
        );
    }

    #[test]
    fn backend_track_ids_round_trip_and_reject_other_kinds() {
        assert_eq!(
            parse_backend_track_id("audio-2", RawTrackKind::Audio),
            Some(2)
        );
        assert_eq!(
            parse_backend_track_id("subtitle-14", RawTrackKind::Subtitle),
            Some(14)
        );
        assert_eq!(parse_backend_track_id("audio-2", RawTrackKind::Video), None);
        assert_eq!(parse_backend_track_id("audio-x", RawTrackKind::Audio), None);
        assert_eq!(backend_track_id(RawTrackKind::Video, 3), "video-3");
    }

    #[test]
    fn mpv_errors_map_to_stable_codes() {
        assert_eq!(
            mpv_error_info(MPV_ERROR_UNKNOWN_FORMAT),
            PlayerErrorInfo {
                code: "unsupported_media".to_owned(),
                unsupported: true,
            }
        );
        assert!(mpv_error_info(MPV_ERROR_UNSUPPORTED).unsupported);
        assert_eq!(
            mpv_error_info(MPV_ERROR_LOADING_FAILED).code,
            "loading_failed"
        );
        assert_eq!(
            mpv_error_info(MPV_ERROR_NOTHING_TO_PLAY).code,
            "loading_failed"
        );
        assert_eq!(
            mpv_error_info(MPV_ERROR_VO_INIT_FAILED).code,
            "playback_failed"
        );
        assert_eq!(mpv_error_info(-99).code, "playback_failed");
    }

    #[test]
    fn surface_rect_validation_bounds_and_hides_zero_sizes() {
        let good = SurfaceRect {
            left: 10.0,
            top: 20.0,
            width: 640.0,
            height: 360.0,
        };
        assert_eq!(good.sanitized(), Some(good));
        let zero = SurfaceRect { width: 0.0, ..good };
        assert_eq!(zero.sanitized(), None);
        let negative = SurfaceRect { top: -1.0, ..good };
        assert_eq!(negative.sanitized(), None);
        let nan = SurfaceRect {
            left: f64::NAN,
            ..good
        };
        assert_eq!(nan.sanitized(), None);
        let huge = SurfaceRect {
            width: 100_001.0,
            ..good
        };
        assert_eq!(huge.sanitized(), None);
    }

    #[test]
    fn sidecar_urls_reject_list_separators_and_non_loopback_hosts() {
        let good = "http://127.0.0.1:47831/subtitle/0123456789abcdef";
        assert!(allowed_sidecar_url(good));
        assert!(!allowed_sidecar_url("http://example.com/subtitle/token"));
        assert!(!allowed_sidecar_url(
            "https://127.0.0.1:47831/subtitle/token"
        ));
        assert!(!allowed_sidecar_url(
            "http://127.0.0.1:47831/subtitle/a;http://127.0.0.1:1/x"
        ));
        assert!(!allowed_sidecar_url("http://127.0.0.1:47831/subtitle/a b"));
        assert!(!allowed_sidecar_url("http://127.0.0.1:47831/subtitle/a\"b"));
        assert!(!allowed_sidecar_url("http://127.0.0.1:47831/subtitle/a\nb"));
    }

    #[test]
    fn start_and_seek_format_seconds_with_millisecond_precision() {
        assert_eq!(start_option(0), None);
        assert_eq!(start_option(12_500), Some("12.500".to_owned()));
        assert_eq!(start_option(1), Some("0.001".to_owned()));
        assert_eq!(
            seek_args(7_250),
            ["seek".to_owned(), "7.250".to_owned(), "absolute".to_owned()]
        );
    }

    #[test]
    fn cache_emits_diff_events_once_and_caps_the_queue() {
        let mut cache = Cache::default();
        let next = PlayerSnapshot {
            status: PlayerStatus::Playing,
            position_ms: 100,
            duration_ms: 500,
            tracks: vec![PlayerTrack {
                id: "audio-1".to_owned(),
                kind: PlayerTrackKind::Audio,
                label: "English".to_owned(),
                language: Some("en".to_owned()),
                codec: None,
                selected: true,
                supported: true,
            }],
            error: Some(PlayerErrorInfo {
                code: "loading_failed".to_owned(),
                unsupported: false,
            }),
        };
        cache.update(next.clone());
        let events = cache.drain_events();
        assert_eq!(events.len(), 4);
        assert!(matches!(
            events.first(),
            Some(PlayerEvent::StateChanged(PlayerStatus::Playing))
        ));
        assert!(matches!(events.get(1), Some(PlayerEvent::Position { .. })));
        assert!(matches!(events.get(2), Some(PlayerEvent::TracksChanged(_))));
        assert!(matches!(events.get(3), Some(PlayerEvent::Error(_))));

        cache.update(next);
        assert_eq!(cache.drain_events().len(), 0);

        let mut bounded = Vec::new();
        for index in 0..(MAX_PENDING_EVENTS + 10) {
            push_event(
                &mut bounded,
                PlayerEvent::Position {
                    position_ms: u64::try_from(index).unwrap_or(0),
                    duration_ms: 0,
                },
            );
        }
        assert_eq!(bounded.len(), MAX_PENDING_EVENTS);
    }
}
