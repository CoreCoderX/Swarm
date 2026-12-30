//! Playback session orchestration (T5.3-T5.6).
//!
//! [`PlaybackManager`] owns the single active playback session: it lazily
//! starts the loopback stream server, registers the media source and converted
//! sidecar WebVTT tracks, drives an injected [`PlayerBackend`] or Tier 1
//! intents, coalesces playback events, persists resume positions and watched
//! flags, autoplays the next playlist entry, and validates external handoff
//! targets. Only `swarm-core` calls it, from the actor task, so no locks are
//! held across `.await` and every mutation is serialized.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use tokio::io::AsyncReadExt;
use tokio::sync::broadcast;

use swarm_domain::{FileIndex, InfoHash};
use swarm_engine::{PieceMap, TorrentEngine, TorrentFile};
use swarm_store::{PlaybackPosition, Store};
use swarm_stream::{
    ExternalLaunchError, ExternalTarget, MAX_SIDECAR_SUBTITLES, MAX_SUBTITLE_INPUT_BYTES,
    PlayerBackend, PlayerBackendKind, PlayerError, PlayerErrorInfo, PlayerEvent, PlayerLoadRequest,
    PlayerSnapshot, PlayerStatus, PlayerSubtitleSource, PlayerTrack, PlayerTrackKind,
    SidecarSubtitle, StreamError, StreamReader, StreamServer, StreamSource, SubtitleFormat,
    build_playlist, convert_to_vtt, detect_sidecar_subtitles, is_playable_media, is_watched,
    media_content_type, next_entry_index, resume_position_ms,
};

use crate::error::CoreError;
use crate::events::CoreEvent;

/// Maximum number of tracks accepted from a player report.
pub const MAX_PLAYER_TRACKS: usize = 256;

/// Maximum interval between periodic resume-position persistence writes while
/// playback advances without a large position jump.
pub const PLAYBACK_PERSIST_INTERVAL_MS: u64 = 5_000;

/// Minimum position advance that triggers a persistence write regardless of
/// the periodic interval.
pub const PLAYBACK_PERSIST_POSITION_DELTA_MS: u64 = 1_000;

/// Maximum bytes accepted for a backend track identifier.
const MAX_TRACK_ID_BYTES: usize = 128;

/// Maximum characters kept from a track label or subtitle label.
const MAX_TRACK_LABEL_CHARS: usize = 256;

/// Maximum characters kept from a track language code.
const MAX_TRACK_LANGUAGE_CHARS: usize = 32;

/// Maximum characters kept from a codec description.
const MAX_TRACK_CODEC_CHARS: usize = 64;

/// Timeout for reading one complete sidecar subtitle from the engine.
const SIDECAR_READ_TIMEOUT: Duration = Duration::from_secs(3);

/// Minimum interval between coalesced playback progress events (4 Hz).
const PLAYBACK_PROGRESS_MIN_INTERVAL_MS: u64 = 250;

/// Progress/availability information for one playable file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackAvailability {
    /// File length in bytes.
    pub file_bytes: u64,
    /// Bytes of this file whose pieces are verified on disk.
    pub present_bytes: u64,
    /// Whether every byte of the file is present.
    pub complete: bool,
    /// Torrent piece length in bytes (zero when the piece map is unavailable).
    pub piece_length_bytes: u64,
    /// Estimated byte offset within this file corresponding to the current
    /// playback position.
    pub position_byte: u64,
    /// Whether the piece covering [`Self::position_byte`] is present.
    pub position_present: bool,
}

/// One sidecar subtitle exposed to the UI for the active session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackSubtitle {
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackPlaylistEntry {
    /// Torrent that owns the file.
    pub info_hash: InfoHash,
    /// Zero-based file index in torrent metadata order.
    pub file_index: FileIndex,
    /// Display title (file name, untrusted text).
    pub title: String,
    /// Relative path inside the torrent.
    pub path: String,
    /// File length in bytes.
    pub length_bytes: u64,
    /// Whether this is the active playlist entry.
    pub selected: bool,
    /// Last stored playback position in milliseconds.
    pub position_ms: u64,
    /// Last known duration in milliseconds (zero when unknown).
    pub duration_ms: u64,
    /// Whether the entry has been marked watched.
    pub watched: bool,
    /// Resume position the player should start from in milliseconds.
    pub resume_position_ms: u64,
}

/// Complete, read-only view of the active playback session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackSnapshot {
    /// Torrent that owns the active media file.
    pub info_hash: InfoHash,
    /// Active file index in torrent metadata order.
    pub file_index: FileIndex,
    /// Display title (file name, untrusted text).
    pub title: String,
    /// Relative path inside the torrent.
    pub path: String,
    /// Loopback stream URL carrying the per-session token.
    pub stream_url: String,
    /// HTTP content type for the media file.
    pub content_type: String,
    /// Active player backend.
    pub backend: PlayerBackendKind,
    /// Lifecycle status.
    pub status: PlayerStatus,
    /// Current playback position in milliseconds.
    pub position_ms: u64,
    /// Known duration in milliseconds (zero when unknown).
    pub duration_ms: u64,
    /// Resume position computed when the session opened.
    pub resume_position_ms: u64,
    /// Monotonic seek generation used to reject stale UI reports.
    pub seek_generation: u64,
    /// Whether playback should start automatically once loaded.
    pub autoplay: bool,
    /// Tracks reported by the backend or UI.
    pub tracks: Vec<PlayerTrack>,
    /// Converted sidecar subtitles available for selection.
    pub subtitles: Vec<PlaybackSubtitle>,
    /// Natural-sorted playlist for the torrent; empty when unavailable.
    pub playlist: Vec<PlaybackPlaylistEntry>,
    /// Last error reported by the player, if any.
    pub error: Option<PlayerErrorInfo>,
    /// Whether the file has reached the watched threshold.
    pub watched: bool,
    /// Piece availability for this file.
    pub availability: PlaybackAvailability,
}

/// Coalesced progress update for the active playback session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackProgress {
    /// Torrent that owns the active media file.
    pub info_hash: InfoHash,
    /// Active file index.
    pub file_index: FileIndex,
    /// Lifecycle status.
    pub status: PlayerStatus,
    /// Current playback position in milliseconds.
    pub position_ms: u64,
    /// Known duration in milliseconds (zero when unknown).
    pub duration_ms: u64,
    /// Piece availability for this file.
    pub availability: PlaybackAvailability,
    /// Monotonic seek generation.
    pub seek_generation: u64,
    /// Whether the file has reached the watched threshold.
    pub watched: bool,
}

/// Telemetry report sent by the UI for the Tier 1 `<video>` element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackReport {
    /// Torrent that owns the reported file.
    pub info_hash: InfoHash,
    /// Reported file index.
    pub file_index: FileIndex,
    /// Seek generation the report belongs to.
    pub seek_generation: u64,
    /// Lifecycle status observed by the UI.
    pub status: PlayerStatus,
    /// Current playback position in milliseconds.
    pub position_ms: u64,
    /// Known duration in milliseconds (zero when unknown).
    pub duration_ms: u64,
    /// Tracks reported by the UI/backend.
    pub tracks: Vec<PlayerTrack>,
    /// Last error reported by the UI, if any.
    pub error: Option<PlayerErrorInfo>,
}

/// Playback control intent dispatched by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackControl {
    /// Resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Seek to an absolute position in milliseconds.
    Seek {
        /// Target position in milliseconds.
        position_ms: u64,
    },
    /// Select an audio track by backend-reported id.
    SelectAudio {
        /// Track identifier.
        track_id: String,
    },
    /// Select a subtitle track, or disable subtitles with `None`.
    SelectSubtitle {
        /// Subtitle identifier (sidecar or backend-reported).
        track_id: Option<String>,
    },
}

/// Source used for external-player handoff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalPlaybackSource {
    /// The active loopback stream URL.
    Stream,
    /// The fully downloaded local media file.
    LocalFile,
}

/// Validated external-player handoff returned to the platform shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalHandoff {
    /// Torrent that owns the file.
    pub info_hash: InfoHash,
    /// File index.
    pub file_index: FileIndex,
    /// Display title (untrusted text).
    pub title: String,
    /// Validated target for the platform launcher.
    pub target: ExternalTarget,
}

struct EngineStreamSource {
    engine: Arc<dyn TorrentEngine>,
    info_hash: InfoHash,
    file_index: FileIndex,
}

#[async_trait]
impl StreamSource for EngineStreamSource {
    async fn open(&self) -> Result<Box<dyn StreamReader>, StreamError> {
        let stream = self
            .engine
            .open_stream(self.info_hash, self.file_index)
            .await
            .map_err(|_| StreamError::Source)?;
        Ok(Box::new(stream))
    }
}

struct ActiveSession {
    info_hash: InfoHash,
    file_index: FileIndex,
    title: String,
    path: String,
    length_bytes: u64,
    file_offset: u64,
    stream_token: String,
    stream_url: String,
    backend: PlayerBackendKind,
    status: PlayerStatus,
    position_ms: u64,
    duration_ms: u64,
    resume_position_ms: u64,
    seek_generation: u64,
    autoplay: bool,
    tracks: Vec<PlayerTrack>,
    subtitles: Vec<PlaybackSubtitle>,
    subtitle_tokens: Vec<String>,
    playlist: Vec<PlaybackPlaylistEntry>,
    error: Option<PlayerErrorInfo>,
    watched: bool,
    availability: PlaybackAvailability,
    persisted: PersistedBaseline,
    last_persist_ms: Option<u64>,
    last_progress_emit_ms: Option<u64>,
    last_progress: Option<PlaybackProgress>,
    changed_pending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PersistedBaseline {
    had_stored_position: bool,
    position_ms: u64,
    duration_ms: u64,
    watched: bool,
}

impl ActiveSession {
    fn snapshot(&self) -> PlaybackSnapshot {
        let mut playlist = self.playlist.clone();
        for entry in &mut playlist {
            if entry.info_hash == self.info_hash && entry.file_index == self.file_index {
                entry.selected = true;
                entry.position_ms = self.position_ms;
                entry.duration_ms = self.duration_ms;
                entry.watched = self.watched;
                entry.resume_position_ms =
                    resume_position_ms(self.position_ms, self.duration_ms, self.watched);
            } else {
                entry.selected = false;
            }
        }
        PlaybackSnapshot {
            info_hash: self.info_hash,
            file_index: self.file_index,
            title: self.title.clone(),
            path: self.path.clone(),
            stream_url: self.stream_url.clone(),
            content_type: media_content_type(&self.path).to_owned(),
            backend: self.backend,
            status: self.status,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            resume_position_ms: self.resume_position_ms,
            seek_generation: self.seek_generation,
            autoplay: self.autoplay,
            tracks: self.tracks.clone(),
            subtitles: self.subtitles.clone(),
            playlist,
            error: self.error.clone(),
            watched: self.watched,
            availability: self.availability.clone(),
        }
    }

    fn progress(&self) -> PlaybackProgress {
        PlaybackProgress {
            info_hash: self.info_hash,
            file_index: self.file_index,
            status: self.status,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            availability: self.availability.clone(),
            seek_generation: self.seek_generation,
            watched: self.watched,
        }
    }
}

/// Owns the active playback session and stream server for the core actor.
pub(crate) struct PlaybackManager {
    engine: Arc<dyn TorrentEngine>,
    store: Arc<dyn Store>,
    player: Option<Arc<dyn PlayerBackend>>,
    events: broadcast::Sender<CoreEvent>,
    server: Option<StreamServer>,
    session: Option<ActiveSession>,
}

impl PlaybackManager {
    pub(crate) fn new(
        engine: Arc<dyn TorrentEngine>,
        store: Arc<dyn Store>,
        player: Option<Arc<dyn PlayerBackend>>,
        events: broadcast::Sender<CoreEvent>,
    ) -> Self {
        Self {
            engine,
            store,
            player,
            events,
            server: None,
            session: None,
        }
    }

    /// Returns the active session snapshot, if any, after refreshing piece
    /// availability.
    pub(crate) fn state(&mut self) -> Option<PlaybackSnapshot> {
        self.refresh_availability();
        self.session.as_ref().map(ActiveSession::snapshot)
    }

    /// Returns the natural-sorted playlist for a torrent with stored positions.
    pub(crate) async fn playlist(
        &self,
        info_hash: InfoHash,
        files: &[TorrentFile],
    ) -> Result<Vec<PlaybackPlaylistEntry>, CoreError> {
        let stored = self
            .store
            .list_playback_positions(info_hash)
            .await
            .map_err(CoreError::Store)?;
        Ok(build_playlist_entries(info_hash, files, None, &stored))
    }

    /// Opens a playback session for one playable torrent file.
    ///
    /// Any previous session is closed and persisted first. On failure the
    /// active session becomes `None` and `PlaybackChanged(None)` is emitted.
    pub(crate) async fn open(
        &mut self,
        info_hash: InfoHash,
        file_index: FileIndex,
        autoplay: bool,
        now: u64,
    ) -> Result<PlaybackSnapshot, CoreError> {
        if let Err(error) = self.close_internal(now, true).await {
            tracing::warn!(
                operation = "playback.close_previous",
                rule = "store_failed",
                error = %error,
                "previous playback session could not be persisted while opening a new file"
            );
        }
        match self.open_inner(info_hash, file_index, autoplay).await {
            Ok(snapshot) => {
                self.emit_changed(now);
                self.maybe_emit_progress(now, true);
                Ok(snapshot)
            }
            Err(error) => {
                self.emit_closed(now);
                Err(error)
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    async fn open_inner(
        &mut self,
        info_hash: InfoHash,
        file_index: FileIndex,
        autoplay: bool,
    ) -> Result<PlaybackSnapshot, CoreError> {
        let summary = self.engine.summary(info_hash).map_err(CoreError::Engine)?;
        let file = summary
            .files
            .iter()
            .find(|candidate| candidate.index == file_index)
            .cloned()
            .ok_or(CoreError::InvalidInput {
                field: "file_index",
                rule: "not_found",
            })?;
        let path_string = file.path.as_str().to_owned();
        if !is_playable_media(Path::new(&path_string)) {
            return Err(CoreError::InvalidInput {
                field: "file_index",
                rule: "not_playable",
            });
        }
        let title = file_title(&file);
        let file_bytes = file.length.get();
        let file_offset = file_offset(&summary.files, file_index);

        let stored = self
            .store
            .get_playback_position(info_hash, file_index)
            .await
            .map_err(CoreError::Store)?;
        let stored_positions = self
            .store
            .list_playback_positions(info_hash)
            .await
            .map_err(CoreError::Store)?;
        let playlist = build_playlist_entries(
            info_hash,
            &summary.files,
            Some(file_index),
            &stored_positions,
        );

        let stored_position = stored.as_ref().map_or(0, |position| position.position_ms);
        let stored_duration = stored.as_ref().map_or(0, |position| position.duration_ms);
        let watched = stored.as_ref().is_some_and(|position| {
            position.watched || is_watched(position.position_ms, position.duration_ms)
        });
        let resume = resume_position_ms(stored_position, stored_duration, watched);
        let mut duration_ms = stored_duration;
        let mut position_ms = resume;
        let mut status = PlayerStatus::Loading;
        let mut tracks = Vec::new();
        let mut error = None;

        let piece_map = self.engine.piece_map(info_hash).ok();
        self.ensure_server().await?;
        let source: Arc<dyn StreamSource> = Arc::new(EngineStreamSource {
            engine: Arc::clone(&self.engine),
            info_hash,
            file_index,
        });
        let media_session = self
            .server
            .as_ref()
            .ok_or(CoreError::Stream {
                operation: "register_source",
                rule: "unavailable",
            })?
            .register_source(media_content_type(&path_string), source, file_bytes)
            .map_err(|error| stream_error("register_source", &error))?;

        let (subtitles, subtitle_tokens) = {
            let Some(server) = self.server.as_ref() else {
                return Err(CoreError::Stream {
                    operation: "register_subtitle",
                    rule: "unavailable",
                });
            };
            self.register_sidecar_subtitles(
                server,
                info_hash,
                &summary.files,
                &file,
                &path_string,
                piece_map.as_ref(),
            )
            .await
        };

        if let Some(player) = &self.player {
            let sources: Vec<PlayerSubtitleSource> = subtitles
                .iter()
                .map(|subtitle| PlayerSubtitleSource {
                    id: subtitle.id.clone(),
                    label: subtitle.label.clone(),
                    language: subtitle.language.clone(),
                    url: subtitle.url.clone(),
                })
                .collect();
            let request = PlayerLoadRequest {
                url: media_session.url.clone(),
                title: title.clone(),
                start_position_ms: resume,
                autoplay,
                audio_track_id: None,
                subtitle_track_id: None,
                subtitles: sources,
            };
            match player.load(request).await {
                Ok(()) => {
                    let snapshot = player.snapshot();
                    let (next_status, next_position, next_duration, next_tracks, next_error) =
                        initial_backend_state(&snapshot, duration_ms, resume);
                    status = next_status;
                    position_ms = next_position;
                    duration_ms = next_duration;
                    tracks = next_tracks;
                    error = next_error;
                }
                Err(load_error) => {
                    status = PlayerStatus::Error;
                    error = Some(PlayerErrorInfo {
                        code: sanitize_code(&load_error.code),
                        unsupported: load_error.unsupported,
                    });
                }
            }
        }

        let watched = watched || is_watched(position_ms, duration_ms);
        let availability = compute_availability(
            file_offset,
            file_bytes,
            position_ms,
            duration_ms,
            piece_map.as_ref(),
        );
        let backend = self
            .player
            .as_ref()
            .map_or(PlayerBackendKind::Tier1, |backend| backend.kind());
        let session = ActiveSession {
            info_hash,
            file_index,
            title,
            path: path_string,
            length_bytes: file_bytes,
            file_offset,
            stream_token: media_session.token,
            stream_url: media_session.url,
            backend,
            status,
            position_ms,
            duration_ms,
            resume_position_ms: resume,
            seek_generation: 0,
            autoplay,
            tracks,
            subtitles,
            subtitle_tokens,
            playlist,
            error,
            watched,
            availability,
            persisted: PersistedBaseline {
                had_stored_position: stored.is_some(),
                position_ms: stored_position,
                duration_ms: stored_duration,
                watched: stored.as_ref().is_some_and(|position| position.watched),
            },
            last_persist_ms: None,
            last_progress_emit_ms: None,
            last_progress: None,
            changed_pending: true,
        };
        let snapshot = session.snapshot();
        self.session = Some(session);
        Ok(snapshot)
    }

    async fn ensure_server(&mut self) -> Result<(), CoreError> {
        if self.server.is_none() {
            let server = StreamServer::start()
                .await
                .map_err(|error| stream_error("start", &error))?;
            self.server = Some(server);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn register_sidecar_subtitles(
        &self,
        server: &StreamServer,
        info_hash: InfoHash,
        files: &[TorrentFile],
        media_file: &TorrentFile,
        media_path: &str,
        piece_map: Option<&PieceMap>,
    ) -> (Vec<PlaybackSubtitle>, Vec<String>) {
        let candidates: Vec<PathBuf> = files
            .iter()
            .filter(|file| SubtitleFormat::from_path(Path::new(file.path.as_str())).is_some())
            .map(|file| PathBuf::from(file.path.as_str()))
            .collect();
        let sidecars = detect_sidecar_subtitles(Path::new(media_path), candidates);
        let mut subtitles = Vec::new();
        let mut tokens = Vec::new();
        for sidecar in sidecars {
            if subtitles.len() >= MAX_SIDECAR_SUBTITLES {
                break;
            }
            let Some(file) = files
                .iter()
                .find(|candidate| Path::new(candidate.path.as_str()) == sidecar.path.as_path())
            else {
                continue;
            };
            if file.length.get() > u64::try_from(MAX_SUBTITLE_INPUT_BYTES).unwrap_or(u64::MAX) {
                continue;
            }
            let offset = file_offset(files, file.index);
            let availability = compute_availability(offset, file.length.get(), 0, 0, piece_map);
            if !availability.complete {
                continue;
            }
            let Some(bytes) = read_torrent_file(
                &self.engine,
                info_hash,
                file.index,
                MAX_SUBTITLE_INPUT_BYTES,
            )
            .await
            else {
                tracing::debug!(
                    operation = "playback.subtitle",
                    rule = "read_failed",
                    info_hash = %info_hash,
                    file_index = file.index.get(),
                    "complete sidecar subtitle could not be read"
                );
                continue;
            };
            let vtt = match convert_to_vtt(sidecar.format, &bytes) {
                Ok(vtt) => vtt,
                Err(subtitle_error) => {
                    tracing::debug!(
                        operation = "playback.subtitle",
                        rule = "convert_failed",
                        info_hash = %info_hash,
                        file_index = file.index.get(),
                        error = %subtitle_error,
                        "sidecar subtitle could not be converted"
                    );
                    continue;
                }
            };
            match server.register_subtitle(Bytes::from(vtt.into_bytes())) {
                Ok(session) => {
                    tokens.push(session.token);
                    subtitles.push(sidecar_subtitle(media_file, file, sidecar, session.url));
                }
                Err(stream_error) => {
                    tracing::warn!(
                        operation = "playback.subtitle",
                        rule = stream_rule(&stream_error),
                        "sidecar subtitle could not be registered"
                    );
                    break;
                }
            }
        }
        (subtitles, tokens)
    }

    /// Dispatches one playback control intent to the active session/backend.
    pub(crate) async fn control(
        &mut self,
        control: PlaybackControl,
        now: u64,
    ) -> Result<PlaybackSnapshot, CoreError> {
        if self.session.is_none() {
            return Err(CoreError::PlaybackNotActive);
        }
        let force_persist = matches!(&control, PlaybackControl::Pause);
        match control {
            PlaybackControl::Play => self.control_play().await?,
            PlaybackControl::Pause => self.control_pause().await?,
            PlaybackControl::Seek { position_ms } => self.control_seek(position_ms).await?,
            PlaybackControl::SelectAudio { track_id } => {
                self.control_select_audio(track_id).await?;
            }
            PlaybackControl::SelectSubtitle { track_id } => {
                self.control_select_subtitle(track_id).await?;
            }
        }
        self.refresh_availability();
        if let Err(error) = self.persist_if_due(now, force_persist).await {
            tracing::warn!(
                operation = "playback.persist",
                rule = "store_failed",
                error = %error,
                "playback position could not be persisted after control"
            );
        }
        self.maybe_emit_progress(now, true);
        self.emit_changed(now);
        self.session
            .as_ref()
            .map(ActiveSession::snapshot)
            .ok_or(CoreError::PlaybackNotActive)
    }

    async fn control_play(&mut self) -> Result<(), CoreError> {
        if let Some(backend) = &self.player {
            backend.play().await.map_err(|error| player_error(&error))?;
        }
        let session = self.session.as_mut().ok_or(CoreError::PlaybackNotActive)?;
        session.status = PlayerStatus::Playing;
        session.autoplay = true;
        session.changed_pending = true;
        Ok(())
    }

    async fn control_pause(&mut self) -> Result<(), CoreError> {
        if let Some(backend) = &self.player {
            backend
                .pause()
                .await
                .map_err(|error| player_error(&error))?;
        }
        let session = self.session.as_mut().ok_or(CoreError::PlaybackNotActive)?;
        session.status = PlayerStatus::Paused;
        session.autoplay = false;
        session.changed_pending = true;
        Ok(())
    }

    async fn control_seek(&mut self, position_ms: u64) -> Result<(), CoreError> {
        let target = {
            let session = self.session.as_ref().ok_or(CoreError::PlaybackNotActive)?;
            clamp_position(position_ms, session.duration_ms)
        };
        if let Some(backend) = &self.player {
            backend
                .seek(target)
                .await
                .map_err(|error| player_error(&error))?;
        }
        let session = self.session.as_mut().ok_or(CoreError::PlaybackNotActive)?;
        session.seek_generation = session.seek_generation.saturating_add(1);
        session.position_ms = target;
        session.watched |= is_watched(target, session.duration_ms);
        session.changed_pending = true;
        Ok(())
    }

    async fn control_select_audio(&mut self, track_id: String) -> Result<(), CoreError> {
        validate_track_id(&track_id)?;
        if let Some(backend) = &self.player {
            backend
                .select_audio(&track_id)
                .await
                .map_err(|error| player_error(&error))?;
        }
        let tier1 = self
            .player
            .as_ref()
            .is_none_or(|backend| backend.kind() == PlayerBackendKind::Tier1);
        let session = self.session.as_mut().ok_or(CoreError::PlaybackNotActive)?;
        let matched = session
            .tracks
            .iter()
            .any(|track| track.kind == PlayerTrackKind::Audio && track.id == track_id);
        if tier1 && !matched {
            return Err(CoreError::InvalidInput {
                field: "track_id",
                rule: "unknown",
            });
        }
        if matched {
            for track in session
                .tracks
                .iter_mut()
                .filter(|track| track.kind == PlayerTrackKind::Audio)
            {
                track.selected = track.id == track_id;
            }
            session.changed_pending = true;
        }
        Ok(())
    }

    async fn control_select_subtitle(&mut self, track_id: Option<String>) -> Result<(), CoreError> {
        if let Some(id) = &track_id {
            validate_track_id(id)?;
        }
        let tier1 = self
            .player
            .as_ref()
            .is_none_or(|backend| backend.kind() == PlayerBackendKind::Tier1);
        let (sidecar_match, embedded_match) = {
            let session = self.session.as_ref().ok_or(CoreError::PlaybackNotActive)?;
            let sidecar = track_id
                .as_ref()
                .is_some_and(|id| session.subtitles.iter().any(|subtitle| &subtitle.id == id));
            let embedded = track_id.as_ref().is_some_and(|id| {
                session
                    .tracks
                    .iter()
                    .any(|track| track.kind == PlayerTrackKind::Subtitle && &track.id == id)
            });
            (sidecar, embedded)
        };
        if tier1 && track_id.is_some() && !sidecar_match && !embedded_match {
            return Err(CoreError::InvalidInput {
                field: "track_id",
                rule: "unknown",
            });
        }
        if let Some(backend) = &self.player {
            backend
                .select_subtitle(track_id.as_deref())
                .await
                .map_err(|error| player_error(&error))?;
        }
        let session = self.session.as_mut().ok_or(CoreError::PlaybackNotActive)?;
        let selected_id = track_id.as_deref();
        for subtitle in &mut session.subtitles {
            subtitle.selected = selected_id == Some(subtitle.id.as_str());
        }
        for track in session
            .tracks
            .iter_mut()
            .filter(|track| track.kind == PlayerTrackKind::Subtitle)
        {
            track.selected = selected_id == Some(track.id.as_str());
        }
        session.changed_pending = true;
        Ok(())
    }

    /// Applies a UI telemetry report for the Tier 1 `<video>` element.
    ///
    /// Reports for an inactive session, a stale seek generation, or an invalid
    /// position/duration pair are ignored and return `None`.
    pub(crate) async fn report(
        &mut self,
        report: PlaybackReport,
        now: u64,
    ) -> Result<Option<PlaybackSnapshot>, CoreError> {
        if self.player.is_some() {
            return Ok(None);
        }
        let (became_ended, became_paused, changed) = {
            let Some(session) = self.session.as_mut() else {
                return Ok(None);
            };
            if session.backend != PlayerBackendKind::Tier1 {
                return Ok(None);
            }
            if session.info_hash != report.info_hash || session.file_index != report.file_index {
                return Ok(None);
            }
            if report.seek_generation != session.seek_generation {
                return Ok(None);
            }
            if report.duration_ms > 0 && report.position_ms > report.duration_ms {
                return Ok(None);
            }
            let tracks = sanitize_tracks(report.tracks);
            let error = report.error.as_ref().map(sanitize_error_info);
            let old_status = session.status;
            let old_tracks = session.tracks.clone();
            let old_error = session.error.clone();
            let old_duration = session.duration_ms;
            let old_watched = session.watched;
            session.status = report.status;
            if report.duration_ms > 0 {
                session.duration_ms = report.duration_ms;
            }
            let mut position = clamp_position(report.position_ms, session.duration_ms);
            if report.status == PlayerStatus::Ended {
                if session.duration_ms > 0 {
                    position = session.duration_ms;
                }
                session.watched = true;
            }
            session.position_ms = position;
            session.watched |= is_watched(position, session.duration_ms);
            session.tracks = tracks;
            session.error = error;
            let became_ended =
                report.status == PlayerStatus::Ended && old_status != PlayerStatus::Ended;
            let became_paused =
                report.status == PlayerStatus::Paused && old_status != PlayerStatus::Paused;
            if became_ended {
                session.autoplay = false;
            }
            let changed = old_status != session.status
                || old_tracks != session.tracks
                || old_error != session.error
                || old_duration != session.duration_ms
                || old_watched != session.watched;
            if changed {
                session.changed_pending = true;
            }
            (became_ended, became_paused, changed)
        };
        self.refresh_availability();
        if became_ended {
            self.handle_ended(now).await;
            return Ok(self.session.as_ref().map(ActiveSession::snapshot));
        }
        if changed {
            self.emit_changed(now);
        }
        if let Err(error) = self.persist_if_due(now, became_paused).await {
            tracing::warn!(
                operation = "playback.persist",
                rule = "store_failed",
                error = %error,
                "playback position could not be persisted after report"
            );
        }
        self.maybe_emit_progress(now, false);
        Ok(self.session.as_ref().map(ActiveSession::snapshot))
    }

    /// Polls the backend, refreshes availability, coalesces events, and
    /// persists throttled resume positions. Called once per core sample.
    pub(crate) async fn tick(&mut self, now: u64) {
        let Some(info_hash) = self.session.as_ref().map(|session| session.info_hash) else {
            return;
        };
        let player = self.player.clone();
        let events = player
            .as_ref()
            .map_or_else(Vec::new, |backend| backend.drain_events());
        let snapshot = player.as_ref().map(|backend| backend.snapshot());
        let piece_map = self.engine.piece_map(info_hash).ok();
        let mut became_ended = false;
        let mut changed = false;
        if let Some(session) = self.session.as_mut() {
            let old_status = session.status;
            for event in events {
                if apply_player_event(session, event) {
                    changed = true;
                }
            }
            if let Some(snapshot) = snapshot
                && apply_backend_snapshot(session, snapshot)
            {
                changed = true;
            }
            let availability = compute_availability(
                session.file_offset,
                session.length_bytes,
                session.position_ms,
                session.duration_ms,
                piece_map.as_ref(),
            );
            if availability != session.availability {
                session.availability = availability;
                changed = true;
            }
            became_ended =
                session.status == PlayerStatus::Ended && old_status != PlayerStatus::Ended;
            if became_ended {
                session.autoplay = false;
            }
            if changed {
                session.changed_pending = true;
            }
        }
        if became_ended {
            self.handle_ended(now).await;
            return;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.changed_pending)
        {
            self.emit_changed(now);
        }
        if let Err(error) = self.persist_if_due(now, false).await {
            tracing::warn!(
                operation = "playback.persist",
                rule = "store_failed",
                error = %error,
                "playback position could not be persisted during sample"
            );
        }
        self.maybe_emit_progress(now, false);
    }

    /// Closes the active playback session and persists its position.
    pub(crate) async fn close(&mut self, now: u64, emit: bool) -> Result<(), CoreError> {
        let had_session = self.session.is_some();
        let result = self.close_internal(now, true).await;
        if had_session && emit {
            self.emit_closed(now);
        }
        result.map(|_| ())
    }

    /// Closes an active session owned by a torrent being removed without
    /// persisting its position (the store row is deleted with the torrent).
    pub(crate) async fn clear_for_torrent(&mut self, info_hash: InfoHash, now: u64) {
        let matches = self
            .session
            .as_ref()
            .is_some_and(|session| session.info_hash == info_hash);
        if !matches {
            return;
        }
        match self.close_internal(now, false).await {
            Ok(true) => self.emit_closed(now),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(
                    operation = "playback.clear",
                    rule = "close_failed",
                    error = %error,
                    "playback session cleanup failed before torrent removal"
                );
            }
        }
    }

    /// Stops the backend, persists the active session, and shuts the loopback
    /// server down before the engine shuts down.
    pub(crate) async fn shutdown(&mut self, now: u64) {
        if let Err(error) = self.close(now, true).await {
            tracing::warn!(
                operation = "playback.shutdown",
                rule = "persist_failed",
                error = %error,
                "active playback position could not be persisted during teardown"
            );
        }
        if let Some(server) = self.server.take()
            && let Err(error) = server.shutdown().await
        {
            tracing::warn!(
                operation = "playback.shutdown",
                rule = "stream_server_shutdown_failed",
                error = %error,
                "loopback stream server failed to shut down cleanly"
            );
        }
    }

    async fn close_internal(&mut self, now: u64, persist: bool) -> Result<bool, CoreError> {
        let Some(mut session) = self.session.take() else {
            return Ok(false);
        };
        if let Some(backend) = &self.player
            && let Err(error) = backend.stop().await
        {
            tracing::warn!(
                operation = "playback.stop",
                rule = "backend_error",
                code = %sanitize_code(&error.code),
                "player backend stop returned an error"
            );
        }
        let persist_result = if persist {
            persist_session(&self.store, &mut session, now).await
        } else {
            Ok(())
        };
        if let Some(server) = &self.server {
            if !server.unregister(&session.stream_token) {
                tracing::trace!(
                    operation = "playback.unregister",
                    "media stream session was already absent"
                );
            }
            for token in &session.subtitle_tokens {
                server.unregister(token);
            }
        }
        persist_result.map(|()| true)
    }

    async fn handle_ended(&mut self, now: u64) {
        let next = {
            let Some(session) = self.session.as_mut() else {
                return;
            };
            session.status = PlayerStatus::Ended;
            session.autoplay = false;
            if session.duration_ms > 0 {
                session.position_ms = session.duration_ms;
            }
            session.watched = true;
            session.changed_pending = true;
            session
                .playlist
                .iter()
                .position(|entry| {
                    entry.info_hash == session.info_hash && entry.file_index == session.file_index
                })
                .and_then(|index| next_entry_index(index, session.playlist.len()))
                .and_then(|index| session.playlist.get(index))
                .map(|entry| (entry.info_hash, entry.file_index))
        };
        self.emit_changed(now);
        self.maybe_emit_progress(now, true);
        if let Err(error) = self.persist_if_due(now, true).await {
            tracing::warn!(
                operation = "playback.persist",
                rule = "store_failed",
                error = %error,
                "watched playback state could not be persisted"
            );
        }
        let Some((info_hash, file_index)) = next else {
            return;
        };
        if let Err(error) = self.close_internal(now, false).await {
            tracing::warn!(
                operation = "playback.autoplay",
                rule = "close_failed",
                error = %error,
                "previous playback session could not be closed before autoplay"
            );
        }
        match self.open_inner(info_hash, file_index, true).await {
            Ok(_) => {
                self.emit_changed(now);
                self.maybe_emit_progress(now, true);
            }
            Err(error) => {
                tracing::warn!(
                    operation = "playback.autoplay",
                    rule = "open_failed",
                    error = %error,
                    "next playlist entry could not be opened for autoplay"
                );
                self.emit_closed(now);
            }
        }
    }

    fn refresh_availability(&mut self) {
        let Some((info_hash, file_offset, file_bytes, position_ms, duration_ms)) =
            self.session.as_ref().map(|session| {
                (
                    session.info_hash,
                    session.file_offset,
                    session.length_bytes,
                    session.position_ms,
                    session.duration_ms,
                )
            })
        else {
            return;
        };
        let piece_map = self.engine.piece_map(info_hash).ok();
        let availability = compute_availability(
            file_offset,
            file_bytes,
            position_ms,
            duration_ms,
            piece_map.as_ref(),
        );
        if let Some(session) = self.session.as_mut()
            && session.availability != availability
        {
            session.availability = availability;
        }
    }

    async fn persist_if_due(&mut self, now: u64, force: bool) -> Result<(), CoreError> {
        let Some(session) = self.session.as_mut() else {
            return Ok(());
        };
        if !force && !persist_due(session, now) {
            return Ok(());
        }
        persist_session(&self.store, session, now).await?;
        session.last_persist_ms = Some(now);
        Ok(())
    }

    fn maybe_emit_progress(&mut self, now: u64, force: bool) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let progress = session.progress();
        let due = force
            || match session.last_progress_emit_ms {
                None => true,
                Some(last) => {
                    now < last || now.saturating_sub(last) >= PLAYBACK_PROGRESS_MIN_INTERVAL_MS
                }
            };
        if !due || session.last_progress.as_ref() == Some(&progress) {
            return;
        }
        session.last_progress_emit_ms = Some(now);
        session.last_progress = Some(progress.clone());
        self.emit(CoreEvent::PlaybackProgress {
            progress,
            at_ms: now,
        });
    }

    fn emit_changed(&mut self, now: u64) {
        let snapshot = self
            .session
            .as_ref()
            .map(ActiveSession::snapshot)
            .map(Box::new);
        if let Some(session) = self.session.as_mut() {
            session.changed_pending = false;
        }
        self.emit(CoreEvent::PlaybackChanged {
            snapshot,
            at_ms: now,
        });
    }

    fn emit_closed(&self, now: u64) {
        self.emit(CoreEvent::PlaybackChanged {
            snapshot: None,
            at_ms: now,
        });
    }

    fn emit(&self, event: CoreEvent) {
        if self.events.receiver_count() == 0 {
            return;
        }
        if self.events.send(event).is_err() {
            tracing::trace!(
                operation = "playback.emit_event",
                "playback event dropped after subscribers left"
            );
        }
    }

    /// Validates and resolves an external-player handoff target (T5.6).
    pub(crate) async fn external(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
        source: ExternalPlaybackSource,
    ) -> Result<ExternalHandoff, CoreError> {
        let summary = self.engine.summary(info_hash).map_err(CoreError::Engine)?;
        let file = summary
            .files
            .iter()
            .find(|candidate| candidate.index == file_index)
            .cloned()
            .ok_or(CoreError::InvalidInput {
                field: "file_index",
                rule: "not_found",
            })?;
        let title = file_title(&file);
        let target = match source {
            ExternalPlaybackSource::Stream => {
                let Some(session) = self.session.as_ref().filter(|session| {
                    session.info_hash == info_hash && session.file_index == file_index
                }) else {
                    return Err(CoreError::PlaybackNotActive);
                };
                ExternalTarget::loopback_url(&session.stream_url, &session.stream_url)
                    .map_err(|error| external_error(&error))?
            }
            ExternalPlaybackSource::LocalFile => {
                let piece_map = self
                    .engine
                    .piece_map(info_hash)
                    .map_err(CoreError::Engine)?;
                let file_bytes = file.length.get();
                let offset = file_offset(&summary.files, file_index);
                let availability = compute_availability(offset, file_bytes, 0, 0, Some(&piece_map));
                if file_bytes == 0 || !availability.complete {
                    return Err(CoreError::External {
                        rule: "incomplete_file",
                    });
                }
                let mut path = summary.output_folder.clone();
                for component in file.path.components() {
                    path.push(component);
                }
                let root = summary.output_folder.clone();
                let resolved =
                    tokio::task::spawn_blocking(move || ExternalTarget::local_file(&path, &root))
                        .await
                        .map_err(|_| CoreError::External {
                            rule: "resolve_failed",
                        })?;
                resolved.map_err(|error| external_error(&error))?
            }
        };
        Ok(ExternalHandoff {
            info_hash,
            file_index,
            title,
            target,
        })
    }
}

fn build_playlist_entries(
    info_hash: InfoHash,
    files: &[TorrentFile],
    current: Option<FileIndex>,
    stored: &[PlaybackPosition],
) -> Vec<PlaybackPlaylistEntry> {
    let candidates = files.iter().map(|file| swarm_stream::MediaCandidate {
        info_hash,
        file_index: file.index,
        path: file.path.as_str().to_owned(),
        title: file_title(file),
        length_bytes: file.length.get(),
    });
    build_playlist(candidates)
        .into_iter()
        .map(|entry| {
            let position = stored
                .iter()
                .find(|position| position.file_index == entry.file_index);
            let stored_position = position.map_or(0, |position| position.position_ms);
            let duration_ms = position.map_or(0, |position| position.duration_ms);
            let watched = position.is_some_and(|position| {
                position.watched || is_watched(position.position_ms, position.duration_ms)
            });
            let resume = resume_position_ms(stored_position, duration_ms, watched);
            PlaybackPlaylistEntry {
                info_hash: entry.info_hash,
                file_index: entry.file_index,
                title: entry.title,
                path: entry.path,
                length_bytes: entry.length_bytes,
                selected: current == Some(entry.file_index),
                position_ms: stored_position,
                duration_ms,
                watched,
                resume_position_ms: resume,
            }
        })
        .collect()
}

fn sidecar_subtitle(
    media_file: &TorrentFile,
    sidecar_file: &TorrentFile,
    sidecar: SidecarSubtitle,
    url: String,
) -> PlaybackSubtitle {
    let id = format!("sidecar-{}", sidecar_file.index.get());
    let fallback = media_file
        .path
        .components()
        .last()
        .cloned()
        .unwrap_or_else(|| "Subtitle".to_owned());
    let label = if sidecar.label.is_empty() || sidecar.label == "Default" {
        fallback
    } else {
        sidecar.label
    };
    PlaybackSubtitle {
        id,
        label: sanitize_text(&label, MAX_TRACK_LABEL_CHARS),
        language: sidecar
            .language
            .map(|language| sanitize_text(&language, MAX_TRACK_LANGUAGE_CHARS))
            .filter(|language| !language.is_empty()),
        url,
        selected: false,
    }
}

fn initial_backend_state(
    snapshot: &PlayerSnapshot,
    stored_duration_ms: u64,
    resume_position_ms: u64,
) -> (
    PlayerStatus,
    u64,
    u64,
    Vec<PlayerTrack>,
    Option<PlayerErrorInfo>,
) {
    let status = if snapshot.status == PlayerStatus::Idle {
        PlayerStatus::Loading
    } else {
        snapshot.status
    };
    let duration_ms = if snapshot.duration_ms > 0 {
        snapshot.duration_ms
    } else {
        stored_duration_ms
    };
    let position_ms = if snapshot.position_ms > 0 || snapshot.duration_ms > 0 {
        clamp_position(snapshot.position_ms, duration_ms)
    } else {
        clamp_position(resume_position_ms, duration_ms)
    };
    (
        status,
        position_ms,
        duration_ms,
        sanitize_tracks(snapshot.tracks.clone()),
        snapshot.error.as_ref().map(sanitize_error_info),
    )
}

fn apply_player_event(session: &mut ActiveSession, event: PlayerEvent) -> bool {
    match event {
        PlayerEvent::StateChanged(status) => {
            if session.status == status {
                false
            } else {
                session.status = status;
                if status == PlayerStatus::Ended {
                    if session.duration_ms > 0 {
                        session.position_ms = session.duration_ms;
                    }
                    session.watched = true;
                }
                true
            }
        }
        PlayerEvent::Position {
            position_ms,
            duration_ms,
        } => {
            let old_position = session.position_ms;
            let old_duration = session.duration_ms;
            let old_watched = session.watched;
            if duration_ms > 0 {
                session.duration_ms = duration_ms;
            }
            session.position_ms = clamp_position(position_ms, session.duration_ms);
            session.watched |= is_watched(session.position_ms, session.duration_ms);
            old_position != session.position_ms
                || old_duration != session.duration_ms
                || old_watched != session.watched
        }
        PlayerEvent::TracksChanged(tracks) => {
            let sanitized = sanitize_tracks(tracks);
            if session.tracks == sanitized {
                false
            } else {
                session.tracks = sanitized;
                true
            }
        }
        PlayerEvent::Error(error) => {
            let sanitized = sanitize_error_info(&error);
            let changed =
                session.status != PlayerStatus::Error || session.error.as_ref() != Some(&sanitized);
            session.status = PlayerStatus::Error;
            session.error = Some(sanitized);
            changed
        }
        PlayerEvent::Ended => {
            let changed = session.status != PlayerStatus::Ended;
            session.status = PlayerStatus::Ended;
            if session.duration_ms > 0 {
                session.position_ms = session.duration_ms;
            }
            session.watched = true;
            changed
        }
        PlayerEvent::Buffering(active) => {
            let next = if active {
                PlayerStatus::Buffering
            } else if session.status == PlayerStatus::Buffering {
                PlayerStatus::Ready
            } else {
                session.status
            };
            if session.status == next {
                false
            } else {
                session.status = next;
                true
            }
        }
    }
}

fn apply_backend_snapshot(session: &mut ActiveSession, snapshot: PlayerSnapshot) -> bool {
    let old_status = session.status;
    let old_position = session.position_ms;
    let old_duration = session.duration_ms;
    let old_watched = session.watched;
    let old_tracks = session.tracks.clone();
    let old_error = session.error.clone();
    session.status = if snapshot.status == PlayerStatus::Idle {
        PlayerStatus::Loading
    } else {
        snapshot.status
    };
    if snapshot.duration_ms > 0 {
        session.duration_ms = snapshot.duration_ms;
    }
    session.position_ms = clamp_position(snapshot.position_ms, session.duration_ms);
    session.watched |= is_watched(session.position_ms, session.duration_ms)
        || snapshot.status == PlayerStatus::Ended;
    if snapshot.status == PlayerStatus::Ended && session.duration_ms > 0 {
        session.position_ms = session.duration_ms;
    }
    session.tracks = sanitize_tracks(snapshot.tracks);
    session.error = snapshot.error.as_ref().map(sanitize_error_info);
    old_status != session.status
        || old_position != session.position_ms
        || old_duration != session.duration_ms
        || old_watched != session.watched
        || old_tracks != session.tracks
        || old_error != session.error
}

async fn persist_session(
    store: &Arc<dyn Store>,
    session: &mut ActiveSession,
    now: u64,
) -> Result<(), CoreError> {
    let position = clamp_position(session.position_ms, session.duration_ms);
    let watched = session.watched || is_watched(position, session.duration_ms);
    let pristine = !session.persisted.had_stored_position
        && position == 0
        && session.duration_ms == 0
        && !watched;
    if pristine {
        return Ok(());
    }
    if session.persisted.had_stored_position
        && position == session.persisted.position_ms
        && session.duration_ms == session.persisted.duration_ms
        && watched == session.persisted.watched
    {
        return Ok(());
    }
    store
        .set_playback_position(PlaybackPosition {
            info_hash: session.info_hash,
            file_index: session.file_index,
            position_ms: position,
            duration_ms: session.duration_ms,
            watched,
            updated_at_ms: now,
        })
        .await
        .map_err(CoreError::Store)?;
    session.persisted = PersistedBaseline {
        had_stored_position: true,
        position_ms: position,
        duration_ms: session.duration_ms,
        watched,
    };
    Ok(())
}

fn persist_due(session: &ActiveSession, now: u64) -> bool {
    let watched = session.watched || is_watched(session.position_ms, session.duration_ms);
    let changed = !session.persisted.had_stored_position
        || session.position_ms != session.persisted.position_ms
        || session.duration_ms != session.persisted.duration_ms
        || watched != session.persisted.watched;
    if !changed {
        return false;
    }
    let structural = session.duration_ms != session.persisted.duration_ms
        || watched != session.persisted.watched;
    let delta = session.position_ms.abs_diff(session.persisted.position_ms);
    let due_interval = session
        .last_persist_ms
        .is_none_or(|last| now < last || now.saturating_sub(last) >= PLAYBACK_PERSIST_INTERVAL_MS);
    due_interval || delta >= PLAYBACK_PERSIST_POSITION_DELTA_MS || structural
}

fn compute_availability(
    file_offset: u64,
    file_bytes: u64,
    position_ms: u64,
    duration_ms: u64,
    piece_map: Option<&PieceMap>,
) -> PlaybackAvailability {
    let position_byte = if duration_ms > 0 && file_bytes > 0 {
        let raw = u128::from(position_ms).saturating_mul(u128::from(file_bytes))
            / u128::from(duration_ms);
        let clamped = raw.min(u128::from(file_bytes.saturating_sub(1)));
        u64::try_from(clamped).unwrap_or_else(|_| file_bytes.saturating_sub(1))
    } else {
        0
    };
    let empty = PlaybackAvailability {
        file_bytes,
        present_bytes: 0,
        complete: false,
        piece_length_bytes: 0,
        position_byte,
        position_present: false,
    };
    let Some(map) = piece_map else {
        return empty;
    };
    let piece_length = u64::from(map.piece_length);
    let total_pieces = usize::try_from(map.total_pieces).unwrap_or(usize::MAX);
    let range_ok = file_bytes == 0
        || u128::from(file_offset).saturating_add(u128::from(file_bytes))
            <= u128::from(map.total_pieces).saturating_mul(u128::from(map.piece_length));
    if piece_length == 0 || map.pieces.len() != total_pieces || !range_ok {
        return empty;
    }
    if file_bytes == 0 {
        return PlaybackAvailability {
            piece_length_bytes: piece_length,
            ..empty
        };
    }
    let file_end = file_offset.saturating_add(file_bytes);
    let first_piece = file_offset / piece_length;
    let last_piece = file_end.saturating_sub(1) / piece_length;
    let mut present_bytes = 0_u64;
    let mut piece_index = first_piece;
    while piece_index <= last_piece {
        let Some(flag) = map
            .pieces
            .get(usize::try_from(piece_index).unwrap_or(usize::MAX))
        else {
            return PlaybackAvailability {
                piece_length_bytes: piece_length,
                ..empty
            };
        };
        if *flag != 0 {
            let piece_start = piece_index.saturating_mul(piece_length);
            let piece_end = piece_start.saturating_add(piece_length);
            let overlap_start = piece_start.max(file_offset);
            let overlap_end = piece_end.min(file_end);
            if overlap_end > overlap_start {
                present_bytes = present_bytes.saturating_add(overlap_end - overlap_start);
            }
        }
        let Some(next) = piece_index.checked_add(1) else {
            break;
        };
        piece_index = next;
    }
    let complete = present_bytes >= file_bytes;
    let absolute_position = file_offset.saturating_add(position_byte);
    let position_present = position_byte < file_bytes
        && usize::try_from(absolute_position / piece_length)
            .ok()
            .and_then(|index| map.pieces.get(index))
            .is_some_and(|flag| *flag != 0);
    PlaybackAvailability {
        file_bytes,
        present_bytes,
        complete,
        piece_length_bytes: piece_length,
        position_byte,
        position_present,
    }
}

async fn read_torrent_file(
    engine: &Arc<dyn TorrentEngine>,
    info_hash: InfoHash,
    file_index: FileIndex,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    let limit = u64::try_from(max_bytes)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let future = async {
        let stream = engine
            .open_stream(info_hash, file_index)
            .await
            .map_err(|_| ())?;
        let mut reader = stream.take(limit);
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await.map_err(|_| ())?;
        Ok::<Vec<u8>, ()>(bytes)
    };
    match tokio::time::timeout(SIDECAR_READ_TIMEOUT, future).await {
        Ok(Ok(bytes)) if bytes.len() <= max_bytes => Some(bytes),
        _ => None,
    }
}

fn file_title(file: &TorrentFile) -> String {
    file.path
        .components()
        .last()
        .cloned()
        .unwrap_or_else(|| file.path.as_str().to_owned())
}

fn file_offset(files: &[TorrentFile], file_index: FileIndex) -> u64 {
    let mut offset = 0_u64;
    for file in files {
        if file.index == file_index {
            break;
        }
        offset = offset.saturating_add(file.length.get());
    }
    offset
}

fn clamp_position(position_ms: u64, duration_ms: u64) -> u64 {
    if duration_ms > 0 {
        position_ms.min(duration_ms)
    } else {
        position_ms
    }
}

fn sanitize_tracks(tracks: Vec<PlayerTrack>) -> Vec<PlayerTrack> {
    let mut sanitized = Vec::new();
    for track in tracks {
        if sanitized.len() >= MAX_PLAYER_TRACKS {
            break;
        }
        if track.id.is_empty()
            || track.id.len() > MAX_TRACK_ID_BYTES
            || track.id.chars().any(char::is_control)
        {
            continue;
        }
        sanitized.push(PlayerTrack {
            id: track.id,
            kind: track.kind,
            label: sanitize_text(&track.label, MAX_TRACK_LABEL_CHARS),
            language: track
                .language
                .map(|language| sanitize_text(&language, MAX_TRACK_LANGUAGE_CHARS))
                .filter(|language| !language.is_empty()),
            codec: track
                .codec
                .map(|codec| sanitize_text(&codec, MAX_TRACK_CODEC_CHARS))
                .filter(|codec| !codec.is_empty()),
            selected: track.selected,
            supported: track.supported,
        });
    }
    sanitized
}

fn sanitize_error_info(error: &PlayerErrorInfo) -> PlayerErrorInfo {
    PlayerErrorInfo {
        code: sanitize_code(&error.code),
        unsupported: error.unsupported,
    }
}

fn sanitize_code(code: &str) -> String {
    let filtered: String = code
        .chars()
        .map(|character| character.to_ascii_lowercase())
        .filter(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '_' | '-')
        })
        .take(64)
        .collect();
    if filtered.is_empty() {
        "unknown".to_owned()
    } else {
        filtered
    }
}

fn sanitize_text(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect()
}

fn validate_track_id(track_id: &str) -> Result<(), CoreError> {
    if track_id.is_empty() {
        return Err(CoreError::InvalidInput {
            field: "track_id",
            rule: "empty",
        });
    }
    if track_id.len() > MAX_TRACK_ID_BYTES {
        return Err(CoreError::InvalidInput {
            field: "track_id",
            rule: "too_long",
        });
    }
    if track_id.chars().any(char::is_control) {
        return Err(CoreError::InvalidInput {
            field: "track_id",
            rule: "invalid_character",
        });
    }
    Ok(())
}

fn player_error(error: &PlayerError) -> CoreError {
    CoreError::Player {
        code: sanitize_code(&error.code),
    }
}

fn external_error(error: &ExternalLaunchError) -> CoreError {
    CoreError::External { rule: error.rule() }
}

fn stream_rule(error: &StreamError) -> &'static str {
    match error {
        StreamError::Io(_) => "io",
        StreamError::SessionLimit => "session_limit",
        StreamError::Source => "source",
        StreamError::Unavailable => "unavailable",
        StreamError::InvalidContentType => "invalid_content_type",
        StreamError::Random => "random",
    }
}

fn stream_error(operation: &'static str, error: &StreamError) -> CoreError {
    CoreError::Stream {
        operation,
        rule: stream_rule(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece_map(piece_length: u32, pieces: Vec<u8>) -> PieceMap {
        let total_pieces = u32::try_from(pieces.len()).unwrap_or(u32::MAX);
        PieceMap {
            piece_length,
            total_pieces,
            availability: vec![0; pieces.len()],
            pieces,
        }
    }

    #[test]
    fn availability_handles_overlap_partial_and_missing_maps() {
        let map = piece_map(1_000, vec![1, 0, 1]);
        // File spans bytes 500..2600: fully in piece 0 (500..1000) and piece 1
        // (1000..2000), and 600 bytes in piece 2 (2000..2600).
        let availability = compute_availability(500, 2_100, 0, 0, Some(&map));
        assert_eq!(availability.present_bytes, 500 + 600);
        assert!(!availability.complete);
        assert_eq!(availability.piece_length_bytes, 1_000);
        // Position 0 maps to the start of the file, which lies in present piece 0.
        assert_eq!(availability.position_byte, 0);
        assert!(availability.position_present);
        // Halfway through a 2_100-byte file maps into missing piece 1.
        let midway = compute_availability(500, 2_100, 1_050, 2_100, Some(&map));
        assert_eq!(midway.position_byte, 1_050);
        assert!(!midway.position_present);

        let full = piece_map(1_000, vec![1, 1]);
        let availability = compute_availability(500, 1_500, 1_000, 2_000, Some(&full));
        assert_eq!(availability.present_bytes, 1_500);
        assert!(availability.complete);
        assert_eq!(availability.position_byte, 750);
        assert!(availability.position_present);

        let missing = compute_availability(0, 100, 0, 0, None);
        assert_eq!(missing.present_bytes, 0);
        assert!(!missing.complete);
        assert!(!missing.position_present);
        assert_eq!(missing.piece_length_bytes, 0);
    }

    #[test]
    fn availability_rejects_inconsistent_piece_maps() {
        let short = piece_map(1_000, vec![1]);
        let availability = compute_availability(0, 2_000, 0, 0, Some(&short));
        assert!(!availability.complete);
        assert_eq!(availability.present_bytes, 0);
        assert_eq!(availability.piece_length_bytes, 0);
        let zero_length = piece_map(0, vec![1]);
        let zero = compute_availability(0, 1_000, 0, 0, Some(&zero_length));
        assert!(!zero.complete);
        assert_eq!(zero.piece_length_bytes, 0);
    }

    #[test]
    fn track_sanitization_caps_and_drops_hostile_ids() {
        let mut tracks = Vec::new();
        for index in 0..(MAX_PLAYER_TRACKS + 10) {
            tracks.push(PlayerTrack {
                id: format!("track-{index}"),
                kind: PlayerTrackKind::Audio,
                label: format!("Track {index}\n{}", "x".repeat(500)),
                language: Some("en".to_owned()),
                codec: Some("aac".to_owned()),
                selected: index == 0,
                supported: true,
            });
        }
        tracks.push(PlayerTrack {
            id: String::new(),
            kind: PlayerTrackKind::Video,
            label: String::from("bad"),
            language: None,
            codec: None,
            selected: false,
            supported: true,
        });
        let sanitized = sanitize_tracks(tracks);
        assert_eq!(sanitized.len(), MAX_PLAYER_TRACKS);
        let first = sanitized.first().expect("first track");
        assert_eq!(first.label.chars().count(), MAX_TRACK_LABEL_CHARS);
        assert!(!first.label.contains('\n'));
        assert!(sanitized.iter().all(|track| !track.id.is_empty()));
    }

    #[test]
    fn code_and_text_sanitizers_are_bounded() {
        assert_eq!(sanitize_code("Bad Code!\n"), "badcode");
        assert_eq!(sanitize_code("!!!"), "unknown");
        assert_eq!(sanitize_code(&"a".repeat(200)).len(), 64);
        let text = sanitize_text("line\u{0007}one\r\n", 64);
        assert_eq!(text, "lineone");
    }
}
