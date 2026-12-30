//! Swarm native player bridge for the Tauri shell (ADR-0004, ADR-0019).
//!
//! On Android this crate registers the native `dev.swarm.player.Media3Plugin`
//! (Media3 ExoPlayer) and exposes a typed Rust handle. [`Player::backend`]
//! wraps that handle in a [`PlayerBackend`] that polls native playback state
//! and publishes coalesced snapshots/events to `swarm-core`. External handoff
//! uses the plugin's intent path (`open_external_url` / `open_external_path`)
//! instead of spawning a process.
//!
//! On desktop the plugin still registers and manages a [`Player`] value, but
//! every native command reports [`UNSUPPORTED_PLATFORM`]; desktop playback uses
//! the Tier 1 `<video>` element plus the shell's external launcher and does not
//! inject a player backend into the core. No plugin commands are exposed to
//! JavaScript: the shell calls these methods from Rust only.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(not(target_os = "android"))]
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use swarm_stream::{
    PlayerBackend, PlayerBackendKind, PlayerError, PlayerErrorInfo, PlayerEvent, PlayerLoadRequest,
    PlayerSnapshot, PlayerStatus, PlayerTrack, PlayerTrackKind,
};
#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime};

/// Stable error code reported when the native player is unavailable on this
/// platform.
pub const UNSUPPORTED_PLATFORM: &str = "unsupported_platform";

#[cfg(target_os = "android")]
const ANDROID_PLUGIN_IDENTIFIER: &str = "dev.swarm.player";
#[cfg(target_os = "android")]
const ANDROID_PLUGIN_CLASS: &str = "Media3Plugin";

/// Maximum sidecar subtitles forwarded to Media3 in one load request.
const MAX_NATIVE_SUBTITLES: usize = 32;
/// Maximum tracks accepted from the native snapshot.
const MAX_NATIVE_TRACKS: usize = 256;
/// Maximum characters kept from a track id.
const MAX_TRACK_ID_CHARS: usize = 128;
/// Maximum characters kept from a track label.
const MAX_TRACK_LABEL_CHARS: usize = 256;
/// Maximum characters kept from a track language code.
const MAX_LANGUAGE_CHARS: usize = 32;
/// Maximum characters kept from a codec description.
const MAX_CODEC_CHARS: usize = 64;
/// Maximum events buffered before the newest are dropped (the snapshot still
/// carries the complete authoritative state).
const MAX_PENDING_EVENTS: usize = 128;
/// Native state poll cadence.
const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// Maximum time to wait for the poll task to stop.
const POLL_STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Typed handle to the native Media3 bridge.
///
/// One instance is managed by [`Player::init`] on the Tauri application;
/// obtain it from a plugin or command with `app.state::<Arc<Player<R>>>()`.
pub struct Player<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: PhantomData<fn() -> R>,
}

impl<R: Runtime> Clone for Player<R> {
    fn clone(&self) -> Self {
        Self {
            #[cfg(target_os = "android")]
            handle: self.handle.clone(),
            #[cfg(not(target_os = "android"))]
            _runtime: PhantomData,
        }
    }
}

impl<R: Runtime> Player<R> {
    /// Registers the native player plugin and manages an `Arc<Player<R>>`.
    pub fn init() -> TauriPlugin<R> {
        Builder::new("player")
            .setup(|app, api| {
                #[cfg(target_os = "android")]
                let handle =
                    api.register_android_plugin(ANDROID_PLUGIN_IDENTIFIER, ANDROID_PLUGIN_CLASS)?;
                #[cfg(not(target_os = "android"))]
                let _ = &api;
                let player = Player::<R> {
                    #[cfg(target_os = "android")]
                    handle,
                    #[cfg(not(target_os = "android"))]
                    _runtime: PhantomData,
                };
                app.manage(Arc::new(player));
                Ok(())
            })
            .build()
    }

    /// Wraps this handle in a [`PlayerBackend`] for injection into the core.
    ///
    /// The shell only injects this backend on Android; desktop playback uses
    /// the Tier 1 UI player over the loopback stream server.
    #[must_use]
    pub fn backend(self: &Arc<Self>) -> Arc<dyn PlayerBackend> {
        Arc::new(Media3Backend {
            shared: Arc::new(BackendShared::new(Arc::clone(self))),
        })
    }

    /// Opens a validated loopback stream URL in an external player via an
    /// Android `ACTION_VIEW` intent.
    #[cfg_attr(not(target_os = "android"), allow(clippy::unused_async))]
    pub async fn open_external_url(&self, url: &str) -> Result<(), PlayerError> {
        if !url.starts_with("http://127.0.0.1:") {
            return Err(PlayerError::new("invalid_argument"));
        }
        let payload = ExternalArgs {
            target: url.to_owned(),
        };
        self.call_empty("openExternalUrl", &payload).await
    }

    /// Opens a validated local media file through the unexported FileProvider
    /// with a per-URI read grant.
    #[cfg_attr(not(target_os = "android"), allow(clippy::unused_async))]
    pub async fn open_external_path(&self, path: &str) -> Result<(), PlayerError> {
        if path.is_empty() || path.chars().any(char::is_control) {
            return Err(PlayerError::new("invalid_argument"));
        }
        let payload = ExternalArgs {
            target: path.to_owned(),
        };
        self.call_empty("openExternalPath", &payload).await
    }

    #[cfg(target_os = "android")]
    async fn call_state(
        &self,
        command: &'static str,
        payload: &impl Serialize,
    ) -> Result<NativeState, PlayerError> {
        self.handle
            .run_mobile_plugin_async::<NativeState>(command, payload)
            .await
            .map_err(map_invoke_error)
    }

    #[cfg(not(target_os = "android"))]
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
    async fn call_state(
        &self,
        _command: &'static str,
        _payload: &impl Serialize,
    ) -> Result<NativeState, PlayerError> {
        Err(PlayerError::new(UNSUPPORTED_PLATFORM))
    }

    #[cfg(target_os = "android")]
    async fn call_empty(
        &self,
        command: &'static str,
        payload: &impl Serialize,
    ) -> Result<(), PlayerError> {
        self.handle
            .run_mobile_plugin_async::<EmptyResponse>(command, payload)
            .await
            .map_err(map_invoke_error)
            .map(|_| ())
    }

    #[cfg(not(target_os = "android"))]
    #[allow(clippy::unused_async, clippy::unused_async_trait_impl)]
    async fn call_empty(
        &self,
        _command: &'static str,
        _payload: &impl Serialize,
    ) -> Result<(), PlayerError> {
        Err(PlayerError::new(UNSUPPORTED_PLATFORM))
    }

    async fn load_native(&self, args: &LoadArgs) -> Result<NativeState, PlayerError> {
        self.call_state("load", args).await
    }

    async fn play_native(&self) -> Result<NativeState, PlayerError> {
        self.call_state("play", &EmptyPayload {}).await
    }

    async fn pause_native(&self) -> Result<NativeState, PlayerError> {
        self.call_state("pause", &EmptyPayload {}).await
    }

    async fn seek_native(&self, position_ms: u64) -> Result<NativeState, PlayerError> {
        self.call_state("seek", &SeekArgs { position_ms }).await
    }

    async fn select_audio_native(&self, track_id: &str) -> Result<NativeState, PlayerError> {
        self.call_state(
            "selectAudio",
            &TrackArgs {
                track_id: track_id.to_owned(),
            },
        )
        .await
    }

    async fn select_subtitle_native(
        &self,
        track_id: Option<&str>,
    ) -> Result<NativeState, PlayerError> {
        self.call_state(
            "selectSubtitle",
            &SubtitleArgs {
                track_id: track_id.map(str::to_owned),
            },
        )
        .await
    }

    async fn stop_native(&self) -> Result<(), PlayerError> {
        self.call_empty("stop", &EmptyPayload {}).await
    }

    async fn get_state(&self) -> Result<NativeState, PlayerError> {
        self.call_state("getState", &EmptyPayload {}).await
    }
}

#[cfg(target_os = "android")]
fn map_invoke_error(error: tauri::plugin::mobile::PluginInvokeError) -> PlayerError {
    match error {
        tauri::plugin::mobile::PluginInvokeError::InvokeRejected(rejection) => {
            player_error(rejection.code.as_deref().unwrap_or_default())
        }
        _ => PlayerError::new("bridge_failed"),
    }
}

#[cfg(target_os = "android")]
fn player_error(code: &str) -> PlayerError {
    let normalized = code.trim().to_ascii_lowercase();
    let code = if normalized.is_empty() {
        "playback_failed".to_owned()
    } else {
        normalized
    };
    let unsupported = matches!(
        code.as_str(),
        "unsupported_media" | "decoder_failed" | "unsupported_track"
    );
    PlayerError { code, unsupported }
}

#[derive(Serialize)]
struct EmptyPayload {}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoadArgs {
    url: String,
    title: String,
    start_position_ms: u64,
    autoplay: bool,
    subtitles_json: String,
}

#[derive(Serialize)]
struct LoadSubtitle {
    id: String,
    label: String,
    language: Option<String>,
    url: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SeekArgs {
    position_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrackArgs {
    track_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubtitleArgs {
    track_id: Option<String>,
}

#[derive(Serialize)]
struct ExternalArgs {
    target: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeState {
    status: String,
    #[serde(default)]
    position_ms: u64,
    #[serde(default)]
    duration_ms: u64,
    #[serde(default)]
    tracks: Vec<NativeTrack>,
    #[serde(default)]
    error: Option<NativeError>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeTrack {
    id: String,
    kind: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    codec: Option<String>,
    #[serde(default)]
    selected: bool,
    #[serde(default)]
    supported: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeError {
    code: String,
    #[serde(default)]
    unsupported: bool,
}

#[cfg(target_os = "android")]
#[derive(Debug, Deserialize)]
struct EmptyResponse {}

struct BackendShared<R: Runtime> {
    player: Arc<Player<R>>,
    cache: Mutex<Cache>,
    poll: Mutex<Option<PollTask>>,
}

struct Cache {
    snapshot: PlayerSnapshot,
    events: Vec<PlayerEvent>,
}

struct PollTask {
    cancel: tokio::sync::watch::Sender<bool>,
    handle: tokio::task::JoinHandle<()>,
}

struct Media3Backend<R: Runtime> {
    shared: Arc<BackendShared<R>>,
}

impl<R: Runtime> BackendShared<R> {
    fn new(player: Arc<Player<R>>) -> Self {
        Self {
            player,
            cache: Mutex::new(Cache {
                snapshot: PlayerSnapshot::default(),
                events: Vec::new(),
            }),
            poll: Mutex::new(None),
        }
    }

    fn update_cache(&self, next: PlayerSnapshot) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = cache.snapshot.clone();
        if previous == next {
            return;
        }
        push_diff_events(&previous, &next, &mut cache.events);
        cache.snapshot = next;
    }

    fn reset_cache(&self, snapshot: PlayerSnapshot) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.snapshot = snapshot;
        cache.events.clear();
    }

    fn fail_cache(&self, error: &PlayerError) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = cache.snapshot.clone();
        let next = PlayerSnapshot {
            status: PlayerStatus::Error,
            position_ms: previous.position_ms,
            duration_ms: previous.duration_ms,
            tracks: previous.tracks.clone(),
            error: Some(PlayerErrorInfo {
                code: sanitize_error_code(&error.code),
                unsupported: error.unsupported,
            }),
        };
        if previous == next {
            return;
        }
        push_diff_events(&previous, &next, &mut cache.events);
        cache.snapshot = next;
    }

    async fn stop_poller(&self) {
        let task = {
            let mut poll = self.poll.lock().unwrap_or_else(PoisonError::into_inner);
            poll.take()
        };
        if let Some(mut task) = task {
            // `send_replace` never fails; the poller checks the value on its
            // next select wakeup and exits.
            task.cancel.send_replace(true);
            if tokio::time::timeout(POLL_STOP_TIMEOUT, &mut task.handle)
                .await
                .is_err()
            {
                task.handle.abort();
            }
        }
    }

    fn start_poller(self: &Arc<Self>) {
        let mut poll = self.poll.lock().unwrap_or_else(PoisonError::into_inner);
        if poll.is_some() {
            return;
        }
        let (cancel, mut cancel_rx) = tokio::sync::watch::channel(false);
        let shared = Arc::clone(self);
        let handle = tokio::spawn(async move {
            let mut interval = tokio::time::interval(POLL_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    changed = cancel_rx.changed() => {
                        if changed.is_err() || *cancel_rx.borrow() {
                            break;
                        }
                    }
                    _ = interval.tick() => {
                        match shared.player.get_state().await {
                            Ok(native) => match native_state_to_snapshot(native) {
                                Ok(snapshot) => shared.update_cache(snapshot),
                                Err(error) => shared.fail_cache(&error),
                            },
                            Err(error) => shared.fail_cache(&error),
                        }
                    }
                }
            }
        });
        *poll = Some(PollTask { cancel, handle });
    }
}

#[async_trait]
impl<R: Runtime> PlayerBackend for Media3Backend<R> {
    fn kind(&self) -> PlayerBackendKind {
        PlayerBackendKind::AndroidMedia3
    }

    async fn load(&self, request: PlayerLoadRequest) -> Result<(), PlayerError> {
        if !request.url.starts_with("http://127.0.0.1:") {
            return Err(PlayerError::new("invalid_argument"));
        }
        self.shared.stop_poller().await;
        let subtitles: Vec<LoadSubtitle> = request
            .subtitles
            .iter()
            .filter(|subtitle| subtitle.url.starts_with("http://127.0.0.1:"))
            .take(MAX_NATIVE_SUBTITLES)
            .map(|subtitle| LoadSubtitle {
                id: truncate_chars(&subtitle.id, MAX_TRACK_ID_CHARS),
                label: truncate_chars(&subtitle.label, MAX_TRACK_LABEL_CHARS),
                language: subtitle
                    .language
                    .as_deref()
                    .map(|language| truncate_chars(language, MAX_LANGUAGE_CHARS)),
                url: subtitle.url.clone(),
            })
            .filter(|subtitle| !subtitle.id.is_empty())
            .collect();
        let subtitles_json =
            serde_json::to_string(&subtitles).map_err(|_| PlayerError::new("invalid_argument"))?;
        let args = LoadArgs {
            url: request.url,
            title: truncate_chars(&request.title, MAX_TRACK_LABEL_CHARS),
            start_position_ms: request.start_position_ms,
            autoplay: request.autoplay,
            subtitles_json,
        };
        let native = self.shared.player.load_native(&args).await?;
        let snapshot = native_state_to_snapshot(native)?;
        self.shared.reset_cache(snapshot);
        self.shared.start_poller();
        Ok(())
    }

    async fn play(&self) -> Result<(), PlayerError> {
        let native = self.shared.player.play_native().await?;
        self.shared.update_cache(native_state_to_snapshot(native)?);
        Ok(())
    }

    async fn pause(&self) -> Result<(), PlayerError> {
        let native = self.shared.player.pause_native().await?;
        self.shared.update_cache(native_state_to_snapshot(native)?);
        Ok(())
    }

    async fn seek(&self, position_ms: u64) -> Result<(), PlayerError> {
        let native = self.shared.player.seek_native(position_ms).await?;
        self.shared.update_cache(native_state_to_snapshot(native)?);
        Ok(())
    }

    async fn select_audio(&self, track_id: &str) -> Result<(), PlayerError> {
        if track_id.is_empty() {
            return Err(PlayerError::new("invalid_argument"));
        }
        let native = self.shared.player.select_audio_native(track_id).await?;
        self.shared.update_cache(native_state_to_snapshot(native)?);
        Ok(())
    }

    async fn select_subtitle(&self, track_id: Option<&str>) -> Result<(), PlayerError> {
        if track_id.is_some_and(str::is_empty) {
            return Err(PlayerError::new("invalid_argument"));
        }
        let native = self.shared.player.select_subtitle_native(track_id).await?;
        self.shared.update_cache(native_state_to_snapshot(native)?);
        Ok(())
    }

    async fn stop(&self) -> Result<(), PlayerError> {
        self.shared.stop_poller().await;
        let result = self.shared.player.stop_native().await;
        self.shared.reset_cache(PlayerSnapshot::default());
        result
    }

    fn snapshot(&self) -> PlayerSnapshot {
        self.cache_snapshot()
    }

    fn drain_events(&self) -> Vec<PlayerEvent> {
        let mut cache = self
            .shared
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut cache.events)
    }
}

impl<R: Runtime> Media3Backend<R> {
    fn cache_snapshot(&self) -> PlayerSnapshot {
        let cache = self
            .shared
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        cache.snapshot.clone()
    }
}

fn push_diff_events(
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

fn native_state_to_snapshot(state: NativeState) -> Result<PlayerSnapshot, PlayerError> {
    let status = match state.status.as_str() {
        "idle" => PlayerStatus::Idle,
        "loading" => PlayerStatus::Loading,
        "ready" => PlayerStatus::Ready,
        "playing" => PlayerStatus::Playing,
        "paused" => PlayerStatus::Paused,
        "buffering" => PlayerStatus::Buffering,
        "ended" => PlayerStatus::Ended,
        "error" => PlayerStatus::Error,
        _ => return Err(PlayerError::new("playback_failed")),
    };
    let mut tracks = Vec::new();
    for track in state.tracks.into_iter().take(MAX_NATIVE_TRACKS) {
        let Some(kind) = parse_track_kind(&track.kind) else {
            continue;
        };
        let id = truncate_chars(&track.id, MAX_TRACK_ID_CHARS);
        if id.is_empty() {
            continue;
        }
        let raw_label = truncate_chars(&track.label, MAX_TRACK_LABEL_CHARS);
        let label = if raw_label.trim().is_empty() {
            id.clone()
        } else {
            raw_label
        };
        let language = track
            .language
            .map(|value| truncate_chars(&value, MAX_LANGUAGE_CHARS))
            .filter(|value| !value.trim().is_empty());
        let codec = track
            .codec
            .map(|value| truncate_chars(&value, MAX_CODEC_CHARS))
            .filter(|value| !value.trim().is_empty());
        tracks.push(PlayerTrack {
            id,
            kind,
            label,
            language,
            codec,
            selected: track.selected,
            supported: track.supported,
        });
    }
    let error = state.error.map(|error| PlayerErrorInfo {
        code: sanitize_error_code(&error.code),
        unsupported: error.unsupported,
    });
    Ok(PlayerSnapshot {
        status,
        position_ms: state.position_ms,
        duration_ms: state.duration_ms,
        tracks,
        error,
    })
}

fn parse_track_kind(kind: &str) -> Option<PlayerTrackKind> {
    match kind {
        "video" => Some(PlayerTrackKind::Video),
        "audio" => Some(PlayerTrackKind::Audio),
        "subtitle" => Some(PlayerTrackKind::Subtitle),
        _ => None,
    }
}

fn sanitize_error_code(code: &str) -> String {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        "playback_failed".to_owned()
    } else {
        truncate_chars(&trimmed.to_ascii_lowercase(), 64)
    }
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in value.chars().take(max_chars) {
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_state_converts_to_snapshot_and_sanitizes_labels() {
        let json = serde_json::json!({
            "status": "playing",
            "positionMs": 1500,
            "durationMs": 9000,
            "tracks": [
                {
                    "id": "audio-0-0",
                    "kind": "audio",
                    "label": "   ",
                    "language": "en",
                    "codec": "aac",
                    "selected": true,
                    "supported": true
                },
                {
                    "id": "sidecar-2",
                    "kind": "subtitle",
                    "label": "English",
                    "language": null,
                    "codec": "text/vtt",
                    "selected": false,
                    "supported": true
                },
                {
                    "id": "drop-me",
                    "kind": "menu",
                    "label": "Ignored",
                    "language": null,
                    "codec": null,
                    "selected": false,
                    "supported": true
                }
            ],
            "error": null
        });
        let native: NativeState = serde_json::from_value(json).expect("decode native state");
        let snapshot = native_state_to_snapshot(native).expect("convert snapshot");
        assert_eq!(snapshot.status, PlayerStatus::Playing);
        assert_eq!(snapshot.position_ms, 1500);
        assert_eq!(snapshot.duration_ms, 9000);
        assert!(snapshot.error.is_none());
        assert_eq!(snapshot.tracks.len(), 2);
        let audio = snapshot.tracks.first().expect("audio track");
        assert_eq!(audio.id, "audio-0-0");
        assert_eq!(audio.kind, PlayerTrackKind::Audio);
        assert_eq!(audio.label, "audio-0-0");
        assert!(audio.selected);
        let subtitle = snapshot.tracks.get(1).expect("subtitle track");
        assert_eq!(subtitle.kind, PlayerTrackKind::Subtitle);
        assert_eq!(subtitle.language, None);
    }

    #[test]
    fn native_state_rejects_unknown_status_and_preserves_error_flags() {
        let json = serde_json::json!({
            "status": "error",
            "positionMs": 0,
            "durationMs": 0,
            "tracks": [],
            "error": { "code": "unsupported_media", "unsupported": true }
        });
        let native: NativeState = serde_json::from_value(json).expect("decode error state");
        let snapshot = native_state_to_snapshot(native).expect("convert error state");
        assert_eq!(snapshot.status, PlayerStatus::Error);
        assert_eq!(
            snapshot.error,
            Some(PlayerErrorInfo {
                code: "unsupported_media".to_owned(),
                unsupported: true,
            })
        );

        let bad = NativeState {
            status: "mystery".to_owned(),
            position_ms: 0,
            duration_ms: 0,
            tracks: Vec::new(),
            error: None,
        };
        assert_eq!(
            native_state_to_snapshot(bad)
                .map(|_| ())
                .map_err(|error| error.code),
            Err("playback_failed".to_owned())
        );
    }

    #[test]
    fn diff_events_cover_state_position_tracks_and_errors() {
        let previous = PlayerSnapshot::default();
        let next = PlayerSnapshot {
            status: PlayerStatus::Playing,
            position_ms: 100,
            duration_ms: 500,
            tracks: vec![PlayerTrack {
                id: "audio-0-0".to_owned(),
                kind: PlayerTrackKind::Audio,
                label: "English".to_owned(),
                language: Some("en".to_owned()),
                codec: None,
                selected: true,
                supported: true,
            }],
            error: Some(PlayerErrorInfo {
                code: "network_failed".to_owned(),
                unsupported: false,
            }),
        };
        let mut events = Vec::new();
        push_diff_events(&previous, &next, &mut events);
        assert_eq!(events.len(), 4);
        assert!(matches!(
            events.first(),
            Some(PlayerEvent::StateChanged(PlayerStatus::Playing))
        ));
        assert!(matches!(events.get(1), Some(PlayerEvent::Position { .. })));
        assert!(matches!(events.get(2), Some(PlayerEvent::TracksChanged(_))));
        assert!(matches!(events.get(3), Some(PlayerEvent::Error(_))));

        let mut repeated = Vec::new();
        push_diff_events(&next, &next, &mut repeated);
        assert_eq!(repeated, Vec::<PlayerEvent>::new());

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

    #[test]
    fn load_args_serialize_camel_case_subtitle_payload() {
        let args = LoadArgs {
            url: "http://127.0.0.1:4000/stream/token".to_owned(),
            title: "episode 1".to_owned(),
            start_position_ms: 2500,
            autoplay: true,
            subtitles_json: "[]".to_owned(),
        };
        let value = serde_json::to_value(&args).expect("serialize load args");
        assert_eq!(value.get("startPositionMs"), Some(&serde_json::json!(2500)));
        assert_eq!(value.get("subtitlesJson"), Some(&serde_json::json!("[]")));
        assert_eq!(value.get("autoplay"), Some(&serde_json::json!(true)));

        let subtitle = LoadSubtitle {
            id: "sidecar-1".to_owned(),
            label: "English".to_owned(),
            language: Some("en".to_owned()),
            url: "http://127.0.0.1:4000/subtitle/token".to_owned(),
        };
        let json = serde_json::to_string(&vec![subtitle]).expect("serialize subtitles");
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("parse subtitles");
        let first = parsed.as_array().and_then(|items| items.first());
        assert_eq!(
            first.and_then(|item| item.get("id")),
            Some(&serde_json::json!("sidecar-1"))
        );
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn desktop_bridge_reports_unsupported_platform_without_blocking() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let result = runtime.block_on(async {
            let player = Player::<tauri::Wry> {
                _runtime: PhantomData,
            };
            player
                .open_external_url("http://127.0.0.1:4000/stream/token")
                .await
        });
        assert_eq!(
            result.map_err(|error| error.code),
            Err(UNSUPPORTED_PLATFORM.to_owned())
        );
    }
}
