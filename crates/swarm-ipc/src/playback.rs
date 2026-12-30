//! Playback session DTOs, conversions, and error mapping (Phase 5).
//!
//! The wire contract mirrors the core playback snapshot without exposing
//! backend types or local filesystem paths: titles, paths, and track labels
//! are untrusted text the UI renders as plain text, closed enums travel as
//! stable lowercase tokens, and every `u64` counter is rendered as a JSON
//! number. Inbound UI control intents and telemetry reports are validated
//! here before reaching `swarm-core`.

use serde::{Deserialize, Serialize};
use specta::Type;
use swarm_core::{
    CoreError, ExternalHandoff, ExternalPlaybackSource, MAX_PLAYER_TRACKS, PlaybackAvailability,
    PlaybackControl, PlaybackPlaylistEntry, PlaybackProgress, PlaybackReport, PlaybackSnapshot,
    PlaybackSubtitle,
};
use swarm_domain::{AppError, FileIndex};
use swarm_stream::{
    PlayerBackendKind, PlayerErrorInfo, PlayerStatus, PlayerTrack, PlayerTrackKind,
};

use crate::torrent::parse_info_hash;

/// Stable error code for [`CoreError::PlaybackNotActive`].
pub const CODE_PLAYBACK_NOT_ACTIVE: &str = "playback_not_active";

/// Message key for [`CODE_PLAYBACK_NOT_ACTIVE`].
pub const MESSAGE_PLAYBACK_NOT_ACTIVE: &str = "error.playback.not_active";

/// Stable error code for [`CoreError::Stream`].
pub const CODE_PLAYBACK_STREAM_FAILED: &str = "playback_stream_failed";

/// Message key for [`CODE_PLAYBACK_STREAM_FAILED`].
pub const MESSAGE_PLAYBACK_STREAM_FAILED: &str = "error.playback.stream_failed";

/// Stable error code for [`CoreError::External`].
pub const CODE_PLAYBACK_EXTERNAL_REJECTED: &str = "playback_external_rejected";

/// Message key for [`CODE_PLAYBACK_EXTERNAL_REJECTED`].
pub const MESSAGE_PLAYBACK_EXTERNAL_REJECTED: &str = "error.playback.external_rejected";

/// Stable error code for [`CoreError::Player`].
pub const CODE_PLAYBACK_PLAYER_FAILED: &str = "playback_player_failed";

/// Message key for [`CODE_PLAYBACK_PLAYER_FAILED`].
pub const MESSAGE_PLAYBACK_PLAYER_FAILED: &str = "error.playback.player_failed";

/// Stable error code synthesized by the shell when launching an external
/// player fails after validation.
pub const CODE_PLAYBACK_EXTERNAL_LAUNCH_FAILED: &str = "playback_external_launch_failed";

/// Message key for [`CODE_PLAYBACK_EXTERNAL_LAUNCH_FAILED`].
pub const MESSAGE_PLAYBACK_EXTERNAL_LAUNCH_FAILED: &str = "error.playback.external_launch_failed";

/// Piece availability for the active file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackAvailabilityDto {
    /// File length in bytes.
    #[specta(type = specta_typescript::Number)]
    pub file_bytes: u64,
    /// Bytes of this file whose pieces are verified on disk.
    #[specta(type = specta_typescript::Number)]
    pub present_bytes: u64,
    /// Whether every byte of the file is present.
    pub complete: bool,
    /// Torrent piece length in bytes; zero when the piece map is unavailable.
    #[specta(type = specta_typescript::Number)]
    pub piece_length_bytes: u64,
    /// Estimated byte offset corresponding to the current playback position.
    #[specta(type = specta_typescript::Number)]
    pub position_byte: u64,
    /// Whether the piece covering the current playback position is present.
    pub position_present: bool,
}

/// One track reported by the player backend or UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackTrackDto {
    /// Backend-specific opaque track identifier.
    pub id: String,
    /// Track kind token: `video`, `audio`, or `subtitle`.
    pub kind: String,
    /// Display label from the container or track (untrusted text).
    pub label: String,
    /// ISO language code when known.
    pub language: Option<String>,
    /// Codec or MIME description when known.
    pub codec: Option<String>,
    /// Whether this track is currently selected.
    pub selected: bool,
    /// Whether the backend reports it can decode this track.
    pub supported: bool,
}

/// Stable player error code and unsupported flag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackErrorDto {
    /// Stable lowercase error code the UI maps to localized copy.
    pub code: String,
    /// Whether the failure means the backend cannot play this media at all.
    pub unsupported: bool,
}

/// One converted sidecar subtitle served from the loopback server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSubtitleDto {
    /// Stable sidecar identifier (`sidecar-<file index>`).
    pub id: String,
    /// Display label derived from the sidecar file name (untrusted text).
    pub label: String,
    /// Language suffix when present.
    pub language: Option<String>,
    /// Loopback WebVTT URL served for this subtitle.
    pub url: String,
    /// Whether this subtitle is currently selected.
    pub selected: bool,
}

/// One ordered playlist entry for a torrent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackPlaylistEntryDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// Zero-based file index in torrent metadata order.
    pub file_index: u32,
    /// Display title (file name, untrusted text).
    pub title: String,
    /// Relative path inside the torrent.
    pub path: String,
    /// File length in bytes.
    #[specta(type = specta_typescript::Number)]
    pub length_bytes: u64,
    /// Whether this is the active playlist entry.
    pub selected: bool,
    /// Last stored playback position in milliseconds.
    #[specta(type = specta_typescript::Number)]
    pub position_ms: u64,
    /// Last known duration in milliseconds (zero when unknown).
    #[specta(type = specta_typescript::Number)]
    pub duration_ms: u64,
    /// Whether the entry has been marked watched.
    pub watched: bool,
    /// Resume position the player should start from in milliseconds.
    #[specta(type = specta_typescript::Number)]
    pub resume_position_ms: u64,
}

/// Complete, read-only view of the active playback session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshotDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// Active file index in torrent metadata order.
    pub file_index: u32,
    /// Display title (file name, untrusted text).
    pub title: String,
    /// Relative path inside the torrent.
    pub path: String,
    /// Loopback stream URL carrying the per-session token.
    pub stream_url: String,
    /// HTTP content type for the media file.
    pub content_type: String,
    /// Active player backend token: `tier1`, `android_media3`, or
    /// `windows_libmpv`.
    pub backend: String,
    /// Lifecycle status token: `idle`, `loading`, `ready`, `playing`,
    /// `paused`, `buffering`, `ended`, or `error`.
    pub status: String,
    /// Current playback position in milliseconds.
    #[specta(type = specta_typescript::Number)]
    pub position_ms: u64,
    /// Known duration in milliseconds (zero when unknown).
    #[specta(type = specta_typescript::Number)]
    pub duration_ms: u64,
    /// Resume position computed when the session opened.
    #[specta(type = specta_typescript::Number)]
    pub resume_position_ms: u64,
    /// Monotonic seek generation used to reject stale UI reports.
    #[specta(type = specta_typescript::Number)]
    pub seek_generation: u64,
    /// Whether playback should start automatically once loaded.
    pub autoplay: bool,
    /// Tracks reported by the backend or UI.
    pub tracks: Vec<PlaybackTrackDto>,
    /// Converted sidecar subtitles available for selection.
    pub subtitles: Vec<PlaybackSubtitleDto>,
    /// Natural-sorted playlist for the torrent; empty when unavailable.
    pub playlist: Vec<PlaybackPlaylistEntryDto>,
    /// Last error reported by the player, if any.
    pub error: Option<PlaybackErrorDto>,
    /// Whether the file has reached the watched threshold.
    pub watched: bool,
    /// Piece availability for this file.
    pub availability: PlaybackAvailabilityDto,
}

/// Coalesced progress update for the active playback session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackProgressDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// Active file index.
    pub file_index: u32,
    /// Lifecycle status token.
    pub status: String,
    /// Current playback position in milliseconds.
    #[specta(type = specta_typescript::Number)]
    pub position_ms: u64,
    /// Known duration in milliseconds (zero when unknown).
    #[specta(type = specta_typescript::Number)]
    pub duration_ms: u64,
    /// Piece availability for this file.
    pub availability: PlaybackAvailabilityDto,
    /// Monotonic seek generation.
    #[specta(type = specta_typescript::Number)]
    pub seek_generation: u64,
    /// Whether the file has reached the watched threshold.
    pub watched: bool,
}

/// Tier 1 telemetry report sent by the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackReportDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// Reported file index.
    pub file_index: u32,
    /// Seek generation the report belongs to.
    #[specta(type = specta_typescript::Number)]
    pub seek_generation: u64,
    /// Lifecycle status token observed by the UI.
    pub status: String,
    /// Current playback position in milliseconds.
    #[specta(type = specta_typescript::Number)]
    pub position_ms: u64,
    /// Known duration in milliseconds (zero when unknown).
    #[specta(type = specta_typescript::Number)]
    pub duration_ms: u64,
    /// Tracks reported by the UI.
    pub tracks: Vec<PlaybackTrackDto>,
    /// Last error reported by the UI, if any.
    pub error: Option<PlaybackErrorDto>,
}

/// Playback control intent dispatched by the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PlaybackControlDto {
    /// Resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Seek to an absolute position in milliseconds.
    Seek {
        /// Target position in milliseconds.
        #[specta(type = specta_typescript::Number)]
        position_ms: u64,
    },
    /// Select an audio track by backend-reported id.
    SelectAudio {
        /// Track identifier.
        track_id: String,
    },
    /// Select a subtitle track, or disable subtitles with `null`.
    SelectSubtitle {
        /// Subtitle identifier (sidecar or backend-reported), or `null`.
        track_id: Option<String>,
    },
}

/// Video placeholder rectangle in CSS pixels relative to the WebView viewport.
///
/// The Windows libmpv backend positions its native video surface over this
/// rectangle; the shell sanitizes and applies it, and `null` hides it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlaybackSurfaceRectDto {
    /// Left offset in CSS pixels.
    #[specta(type = specta_typescript::Number)]
    pub left: f64,
    /// Top offset in CSS pixels.
    #[specta(type = specta_typescript::Number)]
    pub top: f64,
    /// Width in CSS pixels.
    #[specta(type = specta_typescript::Number)]
    pub width: f64,
    /// Height in CSS pixels.
    #[specta(type = specta_typescript::Number)]
    pub height: f64,
}

/// Validated external-player handoff returned to the UI after launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExternalHandoffDto {
    /// Canonical v1 info hash (lowercase hex).
    pub info_hash: String,
    /// File index.
    pub file_index: u32,
    /// Display title (untrusted text).
    pub title: String,
    /// Target kind token: `loopback_url` or `local_file`.
    pub target_kind: String,
}

/// Payload of an [`crate::EventEnvelope`] on the playback channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum PlaybackStreamEvent {
    /// First message on the channel; replaces the playback projection.
    Snapshot {
        /// Active playback snapshot, or `null` when no session is active.
        snapshot: Option<PlaybackSnapshotDto>,
    },
    /// Active session opened, changed, or closed.
    Changed {
        /// Active playback snapshot, or `null` when playback closed.
        snapshot: Option<PlaybackSnapshotDto>,
        /// Epoch milliseconds of the change.
        #[specta(type = specta_typescript::Number)]
        at_ms: u64,
    },
    /// Coalesced position and availability progress (at most 4 Hz).
    Progress {
        /// Latest progress sample.
        progress: PlaybackProgressDto,
        /// Epoch milliseconds of the sample.
        #[specta(type = specta_typescript::Number)]
        at_ms: u64,
    },
}

/// Converts piece availability into its wire DTO.
#[must_use]
pub fn availability_to_dto(availability: &PlaybackAvailability) -> PlaybackAvailabilityDto {
    PlaybackAvailabilityDto {
        file_bytes: availability.file_bytes,
        present_bytes: availability.present_bytes,
        complete: availability.complete,
        piece_length_bytes: availability.piece_length_bytes,
        position_byte: availability.position_byte,
        position_present: availability.position_present,
    }
}

/// Converts one backend track into its wire DTO.
#[must_use]
pub fn track_to_dto(track: &PlayerTrack) -> PlaybackTrackDto {
    PlaybackTrackDto {
        id: track.id.clone(),
        kind: track_kind_token(track.kind).to_owned(),
        label: track.label.clone(),
        language: track.language.clone(),
        codec: track.codec.clone(),
        selected: track.selected,
        supported: track.supported,
    }
}

/// Converts player error info into its wire DTO.
#[must_use]
pub fn error_to_dto(error: &PlayerErrorInfo) -> PlaybackErrorDto {
    PlaybackErrorDto {
        code: error.code.clone(),
        unsupported: error.unsupported,
    }
}

/// Converts one sidecar subtitle into its wire DTO.
#[must_use]
pub fn subtitle_to_dto(subtitle: &PlaybackSubtitle) -> PlaybackSubtitleDto {
    PlaybackSubtitleDto {
        id: subtitle.id.clone(),
        label: subtitle.label.clone(),
        language: subtitle.language.clone(),
        url: subtitle.url.clone(),
        selected: subtitle.selected,
    }
}

/// Converts a playlist entry into its wire DTO.
#[must_use]
pub fn playlist_entry_to_dto(entry: &PlaybackPlaylistEntry) -> PlaybackPlaylistEntryDto {
    PlaybackPlaylistEntryDto {
        info_hash: entry.info_hash.to_hex(),
        file_index: entry.file_index.get(),
        title: entry.title.clone(),
        path: entry.path.clone(),
        length_bytes: entry.length_bytes,
        selected: entry.selected,
        position_ms: entry.position_ms,
        duration_ms: entry.duration_ms,
        watched: entry.watched,
        resume_position_ms: entry.resume_position_ms,
    }
}

/// Converts a playback snapshot into its wire DTO.
#[must_use]
pub fn snapshot_to_dto(snapshot: &PlaybackSnapshot) -> PlaybackSnapshotDto {
    PlaybackSnapshotDto {
        info_hash: snapshot.info_hash.to_hex(),
        file_index: snapshot.file_index.get(),
        title: snapshot.title.clone(),
        path: snapshot.path.clone(),
        stream_url: snapshot.stream_url.clone(),
        content_type: snapshot.content_type.clone(),
        backend: backend_token(snapshot.backend).to_owned(),
        status: snapshot.status.as_str().to_owned(),
        position_ms: snapshot.position_ms,
        duration_ms: snapshot.duration_ms,
        resume_position_ms: snapshot.resume_position_ms,
        seek_generation: snapshot.seek_generation,
        autoplay: snapshot.autoplay,
        tracks: snapshot.tracks.iter().map(track_to_dto).collect(),
        subtitles: snapshot.subtitles.iter().map(subtitle_to_dto).collect(),
        playlist: snapshot
            .playlist
            .iter()
            .map(playlist_entry_to_dto)
            .collect(),
        error: snapshot.error.as_ref().map(error_to_dto),
        watched: snapshot.watched,
        availability: availability_to_dto(&snapshot.availability),
    }
}

/// Converts a playback progress sample into its wire DTO.
#[must_use]
pub fn progress_to_dto(progress: &PlaybackProgress) -> PlaybackProgressDto {
    PlaybackProgressDto {
        info_hash: progress.info_hash.to_hex(),
        file_index: progress.file_index.get(),
        status: progress.status.as_str().to_owned(),
        position_ms: progress.position_ms,
        duration_ms: progress.duration_ms,
        availability: availability_to_dto(&progress.availability),
        seek_generation: progress.seek_generation,
        watched: progress.watched,
    }
}

/// Converts a validated external handoff into its wire DTO.
///
/// The local path or loopback URL is intentionally not returned to the
/// WebView; the shell launches it directly after validation.
#[must_use]
pub fn external_handoff_to_dto(handoff: &ExternalHandoff) -> ExternalHandoffDto {
    ExternalHandoffDto {
        info_hash: handoff.info_hash.to_hex(),
        file_index: handoff.file_index.get(),
        title: handoff.title.clone(),
        target_kind: if handoff.target.is_loopback_url() {
            "loopback_url"
        } else {
            "local_file"
        }
        .to_owned(),
    }
}

/// Parses an inbound playback control DTO.
#[must_use]
pub fn control_from_dto(control: PlaybackControlDto) -> PlaybackControl {
    match control {
        PlaybackControlDto::Play => PlaybackControl::Play,
        PlaybackControlDto::Pause => PlaybackControl::Pause,
        PlaybackControlDto::Seek { position_ms } => PlaybackControl::Seek { position_ms },
        PlaybackControlDto::SelectAudio { track_id } => PlaybackControl::SelectAudio { track_id },
        PlaybackControlDto::SelectSubtitle { track_id } => {
            PlaybackControl::SelectSubtitle { track_id }
        }
    }
}

/// Parses an inbound external-playback source token.
///
/// # Errors
///
/// Returns `invalid_request` with field `source` when the token is unknown.
pub fn parse_external_source(source: &str) -> Result<ExternalPlaybackSource, AppError> {
    match source {
        "stream" => Ok(ExternalPlaybackSource::Stream),
        "local_file" => Ok(ExternalPlaybackSource::LocalFile),
        _ => Err(AppError::invalid_request("source", "invalid")),
    }
}

/// Validates and converts an inbound Tier 1 telemetry report.
///
/// # Errors
///
/// Returns `invalid_request` for an invalid info hash, status token, track
/// kind, or an oversized track list.
pub fn report_from_dto(report: PlaybackReportDto) -> Result<PlaybackReport, AppError> {
    if report.tracks.len() > MAX_PLAYER_TRACKS {
        return Err(AppError::invalid_request("tracks", "too_many"));
    }
    let status = parse_player_status(&report.status)?;
    let tracks = report
        .tracks
        .into_iter()
        .map(track_from_dto)
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(PlaybackReport {
        info_hash: parse_info_hash(&report.info_hash)?,
        file_index: FileIndex::new(report.file_index),
        seek_generation: report.seek_generation,
        status,
        position_ms: report.position_ms,
        duration_ms: report.duration_ms,
        tracks,
        error: report.error.map(|error| PlayerErrorInfo {
            code: error.code,
            unsupported: error.unsupported,
        }),
    })
}

fn track_from_dto(track: PlaybackTrackDto) -> Result<PlayerTrack, AppError> {
    let kind = match track.kind.as_str() {
        "video" => PlayerTrackKind::Video,
        "audio" => PlayerTrackKind::Audio,
        "subtitle" => PlayerTrackKind::Subtitle,
        _ => return Err(AppError::invalid_request("tracks", "invalid")),
    };
    Ok(PlayerTrack {
        id: track.id,
        kind,
        label: track.label,
        language: track.language,
        codec: track.codec,
        selected: track.selected,
        supported: track.supported,
    })
}

/// Parses a lowercase player lifecycle status token.
///
/// # Errors
///
/// Returns `invalid_request` with field `status` when the token is unknown.
pub fn parse_player_status(status: &str) -> Result<PlayerStatus, AppError> {
    match status {
        "idle" => Ok(PlayerStatus::Idle),
        "loading" => Ok(PlayerStatus::Loading),
        "ready" => Ok(PlayerStatus::Ready),
        "playing" => Ok(PlayerStatus::Playing),
        "paused" => Ok(PlayerStatus::Paused),
        "buffering" => Ok(PlayerStatus::Buffering),
        "ended" => Ok(PlayerStatus::Ended),
        "error" => Ok(PlayerStatus::Error),
        _ => Err(AppError::invalid_request("status", "invalid")),
    }
}

/// Stable token for a player backend kind.
#[must_use]
pub const fn backend_token(kind: PlayerBackendKind) -> &'static str {
    kind.as_str()
}

/// Stable token for a track kind.
#[must_use]
pub const fn track_kind_token(kind: PlayerTrackKind) -> &'static str {
    match kind {
        PlayerTrackKind::Video => "video",
        PlayerTrackKind::Audio => "audio",
        PlayerTrackKind::Subtitle => "subtitle",
    }
}

/// Builds the `core_error` mapping for playback-specific [`CoreError`]
/// variants, or `None` for other errors.
#[must_use]
pub fn playback_core_error(error: &CoreError) -> Option<AppError> {
    match error {
        CoreError::PlaybackNotActive => Some(AppError::new(
            CODE_PLAYBACK_NOT_ACTIVE,
            MESSAGE_PLAYBACK_NOT_ACTIVE,
        )),
        CoreError::Stream { operation, rule } => Some(
            AppError::new(CODE_PLAYBACK_STREAM_FAILED, MESSAGE_PLAYBACK_STREAM_FAILED)
                .with_detail("operation", *operation)
                .with_detail("rule", *rule),
        ),
        CoreError::External { rule } => Some(
            AppError::new(
                CODE_PLAYBACK_EXTERNAL_REJECTED,
                MESSAGE_PLAYBACK_EXTERNAL_REJECTED,
            )
            .with_detail("rule", *rule),
        ),
        CoreError::Player { code } => Some(
            AppError::new(CODE_PLAYBACK_PLAYER_FAILED, MESSAGE_PLAYBACK_PLAYER_FAILED)
                .with_detail("code", code.as_str()),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swarm_core::PlaybackPlaylistEntry;
    use swarm_domain::InfoHash;

    fn hash() -> InfoHash {
        InfoHash::from_bytes([7; 20])
    }

    fn at<'a>(value: &'a serde_json::Value, key: &str) -> &'a serde_json::Value {
        value.get(key).unwrap_or(&serde_json::Value::Null)
    }

    fn first(value: &serde_json::Value) -> &serde_json::Value {
        value
            .as_array()
            .and_then(|items| items.first())
            .unwrap_or(&serde_json::Value::Null)
    }

    fn sample_snapshot() -> PlaybackSnapshot {
        PlaybackSnapshot {
            info_hash: hash(),
            file_index: FileIndex::new(2),
            title: "episode 1 <script>.mkv".to_owned(),
            path: "Season 1/episode 1 <script>.mkv".to_owned(),
            stream_url: "http://127.0.0.1:40000/stream/token".to_owned(),
            content_type: "video/x-matroska".to_owned(),
            backend: PlayerBackendKind::Tier1,
            status: PlayerStatus::Playing,
            position_ms: 1500,
            duration_ms: 60000,
            resume_position_ms: 1000,
            seek_generation: 3,
            autoplay: true,
            tracks: vec![PlayerTrack {
                id: "audio-1".to_owned(),
                kind: PlayerTrackKind::Audio,
                label: "English".to_owned(),
                language: Some("en".to_owned()),
                codec: Some("aac".to_owned()),
                selected: true,
                supported: true,
            }],
            subtitles: vec![PlaybackSubtitle {
                id: "sidecar-2".to_owned(),
                label: "English".to_owned(),
                language: Some("en".to_owned()),
                url: "http://127.0.0.1:40000/subtitle/token2".to_owned(),
                selected: false,
            }],
            playlist: vec![PlaybackPlaylistEntry {
                info_hash: hash(),
                file_index: FileIndex::new(2),
                title: "episode 1.mkv".to_owned(),
                path: "Season 1/episode 1.mkv".to_owned(),
                length_bytes: 1000,
                selected: true,
                position_ms: 1500,
                duration_ms: 60000,
                watched: false,
                resume_position_ms: 1500,
            }],
            error: Some(PlayerErrorInfo {
                code: "decode".to_owned(),
                unsupported: true,
            }),
            watched: false,
            availability: PlaybackAvailability {
                file_bytes: 1000,
                present_bytes: 500,
                complete: false,
                piece_length_bytes: 256,
                position_byte: 25,
                position_present: true,
            },
        }
    }

    #[test]
    fn surface_rect_dto_round_trips_camel_case_and_rejects_unknown_fields() {
        let dto = PlaybackSurfaceRectDto {
            left: 12.5,
            top: 40.0,
            width: 640.0,
            height: 360.0,
        };
        let value = serde_json::to_value(dto).expect("serialize rect");
        assert_eq!(
            value,
            serde_json::json!({ "left": 12.5, "top": 40.0, "width": 640.0, "height": 360.0 })
        );
        let parsed: PlaybackSurfaceRectDto =
            serde_json::from_value(value).expect("deserialize rect");
        assert_eq!(parsed, dto);
        let extra = serde_json::json!({
            "left": 0.0, "top": 0.0, "width": 1.0, "height": 1.0, "scale": 2.0
        });
        assert!(serde_json::from_value::<PlaybackSurfaceRectDto>(extra).is_err());
    }

    #[test]
    fn snapshot_dto_uses_camel_case_tokens_and_numbers() {
        let dto = snapshot_to_dto(&sample_snapshot());
        let value = serde_json::to_value(&dto).expect("serialize snapshot");
        assert_eq!(at(&value, "infoHash"), &serde_json::json!(hash().to_hex()));
        assert_eq!(at(&value, "fileIndex"), 2);
        assert_eq!(at(&value, "backend"), "tier1");
        assert_eq!(at(&value, "status"), "playing");
        let track = first(at(&value, "tracks"));
        assert_eq!(at(track, "kind"), "audio");
        assert_eq!(at(track, "selected"), true);
        let availability = at(&value, "availability");
        assert_eq!(at(availability, "positionPresent"), true);
        assert_eq!(
            at(&value, "error").get("code"),
            Some(&serde_json::json!("decode"))
        );
        assert_eq!(
            at(&value, "error").get("unsupported"),
            Some(&serde_json::json!(true))
        );
        assert_eq!(at(first(at(&value, "subtitles")), "id"), "sidecar-2");
        assert_eq!(at(first(at(&value, "playlist")), "resumePositionMs"), 1500);
        assert!(at(&value, "seekGeneration").is_number());
        assert!(at(availability, "pieceLengthBytes").is_number());
        let roundtrip: PlaybackSnapshotDto =
            serde_json::from_value(value).expect("deserialize snapshot");
        assert_eq!(roundtrip, dto);
    }

    #[test]
    fn progress_dto_carries_availability_and_tokens() {
        let progress = PlaybackProgress {
            info_hash: hash(),
            file_index: FileIndex::new(0),
            status: PlayerStatus::Buffering,
            position_ms: 250,
            duration_ms: 1000,
            availability: PlaybackAvailability {
                file_bytes: 2000,
                present_bytes: 1000,
                complete: false,
                piece_length_bytes: 512,
                position_byte: 500,
                position_present: false,
            },
            seek_generation: 4,
            watched: false,
        };
        let dto = progress_to_dto(&progress);
        let value = serde_json::to_value(&dto).expect("serialize progress");
        assert_eq!(at(&value, "status"), "buffering");
        assert_eq!(at(at(&value, "availability"), "positionPresent"), false);
        assert_eq!(at(&value, "seekGeneration"), 4);
    }

    #[test]
    fn control_dto_roundtrips_tagged_intents() {
        let json = r#"{"type":"seek","positionMs":1200}"#;
        let control: PlaybackControlDto = serde_json::from_str(json).expect("parse seek");
        assert_eq!(
            control_from_dto(control),
            PlaybackControl::Seek { position_ms: 1200 }
        );
        let json = r#"{"type":"select_subtitle","trackId":null}"#;
        let control: PlaybackControlDto = serde_json::from_str(json).expect("parse subtitle");
        assert_eq!(
            control_from_dto(control),
            PlaybackControl::SelectSubtitle { track_id: None }
        );
        let json = r#"{"type":"select_audio","trackId":"aac-1"}"#;
        let control: PlaybackControlDto = serde_json::from_str(json).expect("parse audio");
        assert_eq!(
            control_from_dto(control),
            PlaybackControl::SelectAudio {
                track_id: "aac-1".to_owned()
            }
        );
        assert_eq!(
            serde_json::from_str::<PlaybackControlDto>(r#"{"type":"play"}"#)
                .map(control_from_dto)
                .expect("parse play"),
            PlaybackControl::Play
        );
        assert_eq!(
            serde_json::from_str::<PlaybackControlDto>(r#"{"type":"pause"}"#)
                .map(control_from_dto)
                .expect("parse pause"),
            PlaybackControl::Pause
        );
    }

    #[test]
    fn report_dto_validates_tokens_and_converts() {
        let dto = PlaybackReportDto {
            info_hash: hash().to_hex(),
            file_index: 1,
            seek_generation: 2,
            status: "paused".to_owned(),
            position_ms: 100,
            duration_ms: 500,
            tracks: vec![PlaybackTrackDto {
                id: "sub-1".to_owned(),
                kind: "subtitle".to_owned(),
                label: "English".to_owned(),
                language: None,
                codec: None,
                selected: false,
                supported: true,
            }],
            error: Some(PlaybackErrorDto {
                code: "network".to_owned(),
                unsupported: false,
            }),
        };
        let report = report_from_dto(dto).expect("valid report");
        assert_eq!(report.info_hash, hash());
        assert_eq!(report.file_index, FileIndex::new(1));
        assert_eq!(report.status, PlayerStatus::Paused);
        assert_eq!(report.tracks.len(), 1);
        assert_eq!(
            report.tracks.first().map(|track| track.kind),
            Some(PlayerTrackKind::Subtitle)
        );
        assert_eq!(
            report.error,
            Some(PlayerErrorInfo {
                code: "network".to_owned(),
                unsupported: false,
            })
        );
    }

    #[test]
    fn report_dto_rejects_invalid_status_and_tracks() {
        let base = PlaybackReportDto {
            info_hash: hash().to_hex(),
            file_index: 0,
            seek_generation: 0,
            status: "paused".to_owned(),
            position_ms: 0,
            duration_ms: 0,
            tracks: Vec::new(),
            error: None,
        };
        let bad_status = PlaybackReportDto {
            status: "stopped".to_owned(),
            ..base.clone()
        };
        assert_eq!(
            report_from_dto(bad_status).map(|_| ()),
            Err(AppError::invalid_request("status", "invalid"))
        );
        let bad_hash = PlaybackReportDto {
            info_hash: "nope".to_owned(),
            ..base.clone()
        };
        assert_eq!(
            report_from_dto(bad_hash).map(|_| ()),
            Err(AppError::invalid_request("info_hash", "invalid"))
        );
        let bad_track = PlaybackReportDto {
            tracks: vec![PlaybackTrackDto {
                id: "x".to_owned(),
                kind: "menu".to_owned(),
                label: "x".to_owned(),
                language: None,
                codec: None,
                selected: false,
                supported: true,
            }],
            ..base.clone()
        };
        assert_eq!(
            report_from_dto(bad_track).map(|_| ()),
            Err(AppError::invalid_request("tracks", "invalid"))
        );
        let too_many = PlaybackReportDto {
            tracks: vec![
                PlaybackTrackDto {
                    id: "x".to_owned(),
                    kind: "video".to_owned(),
                    label: "x".to_owned(),
                    language: None,
                    codec: None,
                    selected: false,
                    supported: true,
                };
                MAX_PLAYER_TRACKS + 1
            ],
            ..base
        };
        assert_eq!(
            report_from_dto(too_many).map(|_| ()),
            Err(AppError::invalid_request("tracks", "too_many"))
        );
    }

    #[test]
    fn external_source_tokens_parse() {
        assert_eq!(
            parse_external_source("stream"),
            Ok(ExternalPlaybackSource::Stream)
        );
        assert_eq!(
            parse_external_source("local_file"),
            Ok(ExternalPlaybackSource::LocalFile)
        );
        assert_eq!(
            parse_external_source("https"),
            Err(AppError::invalid_request("source", "invalid"))
        );
    }

    #[test]
    fn playback_core_errors_keep_stable_codes_and_details() {
        let error = crate::torrent::core_error(&CoreError::PlaybackNotActive);
        assert_eq!(error.code, CODE_PLAYBACK_NOT_ACTIVE);
        assert_eq!(error.message_key, MESSAGE_PLAYBACK_NOT_ACTIVE);
        assert!(error.details.is_empty());

        let error = crate::torrent::core_error(&CoreError::Stream {
            operation: "start",
            rule: "io",
        });
        assert_eq!(error.code, CODE_PLAYBACK_STREAM_FAILED);
        assert_eq!(
            error.details.get("operation").map(String::as_str),
            Some("start")
        );
        assert_eq!(error.details.get("rule").map(String::as_str), Some("io"));

        let error = crate::torrent::core_error(&CoreError::External {
            rule: "missing_file",
        });
        assert_eq!(error.code, CODE_PLAYBACK_EXTERNAL_REJECTED);
        assert_eq!(
            error.details.get("rule").map(String::as_str),
            Some("missing_file")
        );

        let error = crate::torrent::core_error(&CoreError::Player {
            code: "decode".to_owned(),
        });
        assert_eq!(error.code, CODE_PLAYBACK_PLAYER_FAILED);
        assert_eq!(
            error.details.get("code").map(String::as_str),
            Some("decode")
        );
    }

    #[test]
    fn external_handoff_dto_reports_target_kind_without_path() {
        let target = swarm_stream::ExternalTarget::loopback_url(
            "http://127.0.0.1:40000/stream/token",
            "http://127.0.0.1:40000/stream/token",
        )
        .expect("valid loopback target");
        let handoff = ExternalHandoff {
            info_hash: hash(),
            file_index: FileIndex::new(0),
            title: "clip.mp4".to_owned(),
            target,
        };
        let dto = external_handoff_to_dto(&handoff);
        assert_eq!(dto.info_hash, hash().to_hex());
        assert_eq!(dto.file_index, 0);
        assert_eq!(dto.title, "clip.mp4");
        assert_eq!(dto.target_kind, "loopback_url");
    }

    #[test]
    fn stream_event_is_tagged_with_type() {
        let event = PlaybackStreamEvent::Changed {
            snapshot: Some(snapshot_to_dto(&sample_snapshot())),
            at_ms: 42,
        };
        let value = serde_json::to_value(&event).expect("serialize event");
        assert_eq!(at(&value, "type"), "changed");
        assert_eq!(at(&value, "atMs"), 42);
        assert_eq!(at(at(&value, "snapshot"), "fileIndex"), 2);
        let snapshot_event = PlaybackStreamEvent::Snapshot { snapshot: None };
        let value = serde_json::to_value(&snapshot_event).expect("serialize snapshot event");
        assert_eq!(at(&value, "type"), "snapshot");
        assert!(at(&value, "snapshot").is_null());
    }

    #[test]
    fn report_roundtrip_matches_core_type() {
        let dto = PlaybackReportDto {
            info_hash: hash().to_hex(),
            file_index: 3,
            seek_generation: 7,
            status: "ended".to_owned(),
            position_ms: 900,
            duration_ms: 1000,
            tracks: Vec::new(),
            error: None,
        };
        let report: PlaybackReport = report_from_dto(dto).expect("report converts");
        assert_eq!(report.status, PlayerStatus::Ended);
        assert_eq!(report.seek_generation, 7);
        assert_eq!(report.file_index, FileIndex::new(3));
        assert!(report.error.is_none());
    }
}
