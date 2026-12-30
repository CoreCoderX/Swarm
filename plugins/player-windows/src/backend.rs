//! Windows libmpv backend: one fresh `mpv_handle`, popup surface, event thread,
//! poller thread, and reaper thread per playback session (ADR-0020).
//!
//! Threading model:
//!
//! - control methods take the session handle read lock only around
//!   non-blocking asynchronous libmpv calls, then optimistically update the
//!   shared view so core ticks never flicker;
//! - the poller thread takes the read lock around blocking property reads and
//!   updates the shared view plus coalesced [`Cache`];
//! - the event thread takes the read lock around `mpv_wait_event(0.05)` and
//!   folds lifecycle events into the shared view;
//! - the reaper thread takes the write lock, terminates and destroys the mpv
//!   handle, and finally destroys the popup window on the UI thread.
//!
//! `stop()` hides the surface and detaches the session immediately, so closing
//! the player never waits for a stalled HTTP open to unwind in the background.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread;

use async_trait::async_trait;
use swarm_stream::{
    PlayerBackend, PlayerBackendKind, PlayerError, PlayerEvent, PlayerLoadRequest, PlayerSnapshot,
};

use crate::MainThreadDispatch;
use crate::mpv::{self, MpvEvent, MpvHandle, MpvLib};
use crate::state::{
    Cache, MAX_NATIVE_SUBTITLES, Phase, Probe, RawTrackKind, SurfaceRect, allowed_sidecar_url,
    build_snapshot, find_sidecar_track, mpv_error_info, parse_backend_track_id, seek_args,
    settle_eof, start_option,
};
use crate::window::{self, SurfaceWindow};

/// Poller cadence for property probes.
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(120);
/// libmpv HTTP inactivity timeout in seconds. Longer than the engine's 30 s
/// stream-open timeout so the engine reports its own failure first, while still
/// bounding waits on a loopback reader blocked on missing pieces.
const NETWORK_TIMEOUT_SECS: u32 = 45;
/// `reply_userdata` correlating the asynchronous `loadfile` reply.
const REPLY_LOADFILE: u64 = 1;
/// Timeout passed to `mpv_wait_event` so the event thread observes shutdown
/// and stop requests promptly.
const EVENT_WAIT_SECS: f64 = 0.05;

/// One sidecar subtitle forwarded from the core for this session.
#[derive(Debug, Clone)]
struct Sidecar {
    /// Core-facing subtitle id (`sidecar-<file index>`).
    id: String,
    /// Loopback WebVTT URL recognized by libmpv as an external subtitle file.
    url: String,
}

/// Shared per-session state guarded by a plain mutex; never held across
/// libmpv calls or while waiting on the handle lock.
struct ViewState {
    phase: Phase,
    probe: Probe,
    pending_seek_ms: Option<u64>,
    pending_sidecar_url: Option<String>,
    cache: Cache,
}

/// One libmpv playback session with its own popup surface and threads.
struct Session {
    main_hwnd: isize,
    dispatch: MainThreadDispatch,
    window: SurfaceWindow,
    handle: RwLock<Option<MpvHandle>>,
    closing: AtomicBool,
    view: Mutex<ViewState>,
    sidecars: Vec<Sidecar>,
}

impl Session {
    fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    fn lock_view(&self) -> std::sync::MutexGuard<'_, ViewState> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Shows, moves, or hides the popup surface on the UI thread.
    fn show(&self, rect: Option<SurfaceRect>) {
        let main_hwnd = self.main_hwnd;
        let window_hwnd = self.window.hwnd;
        let _ = (self.dispatch)(Box::new(move || {
            window::apply_surface(main_hwnd, window_hwnd, rect);
        }));
    }

    fn hide(&self) {
        let window_hwnd = self.window.hwnd;
        let _ = (self.dispatch)(Box::new(move || window::hide_surface(window_hwnd)));
    }

    fn with_handle<T>(
        &self,
        call: impl FnOnce(&MpvHandle) -> Result<T, std::ffi::c_int>,
    ) -> Result<T, PlayerError> {
        if self.is_closing() {
            return Err(PlayerError::new("playback_failed"));
        }
        let slot = self.handle.read().unwrap_or_else(PoisonError::into_inner);
        let handle = slot
            .as_ref()
            .ok_or_else(|| PlayerError::new("playback_failed"))?;
        call(handle).map_err(mpv_player_error)
    }

    fn set_flag(&self, name: &str, value: bool) -> Result<(), PlayerError> {
        self.with_handle(|handle| handle.set_property_async_flag(0, name, value))
    }

    fn set_int(&self, name: &str, value: i64) -> Result<(), PlayerError> {
        self.with_handle(|handle| handle.set_property_async_int64(0, name, value))
    }

    fn set_string(&self, name: &str, value: &str) -> Result<(), PlayerError> {
        self.with_handle(|handle| handle.set_property_async_string(0, name, value))
    }

    /// Rebuilds the snapshot in `view` and enqueues diff events.
    fn refresh_view(&self) {
        let mut view = self.lock_view();
        refresh_locked(&mut view);
    }

    fn play(&self) -> Result<(), PlayerError> {
        let ended = {
            let view = self.lock_view();
            match view.phase {
                Phase::Error(_) | Phase::Idle => {
                    return Err(PlayerError::new("playback_failed"));
                }
                Phase::Ended => true,
                Phase::Loading | Phase::Loaded { .. } => false,
            }
        };
        self.set_flag("pause", false)?;
        if ended {
            let args = ["seek", "0.000", "absolute"];
            self.with_handle(|handle| handle.command_async(0, &args))?;
        }
        let mut view = self.lock_view();
        view.probe.pause = false;
        if ended {
            view.phase = Phase::Loaded { restarted: true };
            view.probe.eof_reached = false;
            view.pending_seek_ms = Some(0);
        }
        refresh_locked(&mut view);
        Ok(())
    }

    fn pause(&self) -> Result<(), PlayerError> {
        self.set_flag("pause", true)?;
        let mut view = self.lock_view();
        view.probe.pause = true;
        refresh_locked(&mut view);
        Ok(())
    }

    fn seek(&self, position_ms: u64) -> Result<(), PlayerError> {
        let ended = {
            let view = self.lock_view();
            match view.phase {
                Phase::Error(_) | Phase::Idle => {
                    return Err(PlayerError::new("playback_failed"));
                }
                Phase::Ended => true,
                Phase::Loading | Phase::Loaded { .. } => false,
            }
        };
        let args = seek_args(position_ms);
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.with_handle(|handle| handle.command_async(0, &arg_refs))?;
        if ended {
            self.set_flag("pause", false)?;
        }
        let mut view = self.lock_view();
        view.pending_seek_ms = Some(position_ms);
        view.probe.eof_reached = false;
        if ended {
            view.phase = Phase::Loaded { restarted: true };
            view.probe.pause = false;
        }
        refresh_locked(&mut view);
        Ok(())
    }

    fn select_audio(&self, track_id: &str) -> Result<(), PlayerError> {
        let id = parse_backend_track_id(track_id, RawTrackKind::Audio)
            .ok_or_else(|| PlayerError::new("invalid_argument"))?;
        self.set_int("aid", id)?;
        let mut view = self.lock_view();
        for track in &mut view.probe.tracks {
            if track.kind == RawTrackKind::Audio {
                track.selected = track.id == id;
            }
        }
        refresh_locked(&mut view);
        Ok(())
    }

    fn select_subtitle(&self, track_id: Option<&str>) -> Result<(), PlayerError> {
        let Some(track_id) = track_id else {
            self.set_string("sid", "no")?;
            let mut view = self.lock_view();
            view.pending_sidecar_url = None;
            for track in &mut view.probe.tracks {
                if track.kind == RawTrackKind::Subtitle {
                    track.selected = false;
                }
            }
            refresh_locked(&mut view);
            return Ok(());
        };
        if let Some(sidecar) = self.sidecars.iter().find(|sidecar| sidecar.id == track_id) {
            let url = sidecar.url.clone();
            let found = {
                let view = self.lock_view();
                find_sidecar_track(&view.probe.tracks, &url)
            };
            if let Some(id) = found {
                self.set_int("sid", id)?;
                let mut view = self.lock_view();
                view.pending_sidecar_url = None;
                for track in &mut view.probe.tracks {
                    if track.kind == RawTrackKind::Subtitle {
                        track.selected = track.external && track.id == id;
                    }
                }
                refresh_locked(&mut view);
            } else {
                // The sidecar track is not in the probe yet (file still
                // loading, or the poller has not run since mpv added it). The
                // requested URL is applied by the poller as soon as the
                // external track appears.
                let mut view = self.lock_view();
                view.pending_sidecar_url = Some(url);
                for track in &mut view.probe.tracks {
                    if track.kind == RawTrackKind::Subtitle {
                        track.selected = false;
                    }
                }
                refresh_locked(&mut view);
            }
            return Ok(());
        }
        let id = parse_backend_track_id(track_id, RawTrackKind::Subtitle)
            .ok_or_else(|| PlayerError::new("invalid_argument"))?;
        self.set_int("sid", id)?;
        let mut view = self.lock_view();
        view.pending_sidecar_url = None;
        for track in &mut view.probe.tracks {
            if track.kind == RawTrackKind::Subtitle {
                track.selected = !track.external && track.id == id;
            }
        }
        refresh_locked(&mut view);
        Ok(())
    }

    /// Tears the session down: waits for in-flight libmpv calls, terminates the
    /// handle, and destroys the popup window on the UI thread.
    fn reap(&self) {
        self.closing.store(true, Ordering::Release);
        let handle = {
            let mut slot = self.handle.write().unwrap_or_else(PoisonError::into_inner);
            slot.take()
        };
        if let Some(handle) = handle {
            handle.terminate_destroy();
        }
        let window_hwnd = self.window.hwnd;
        let _ = (self.dispatch)(Box::new(move || window::destroy_surface(window_hwnd)));
    }
}

/// Player handle injected into the shell state on Windows.
pub struct WindowsPlayer {
    main_hwnd: isize,
    dispatch: MainThreadDispatch,
    lib: Arc<MpvLib>,
    active: Mutex<Option<Arc<Session>>>,
    surface: Mutex<Option<SurfaceRect>>,
}

impl WindowsPlayer {
    /// Loads `libmpv-2.dll` from the documented search path and creates a
    /// player bound to the main window `HWND`, or returns `None` when the
    /// runtime is missing, unloadable, or exposes an incompatible API version.
    ///
    /// Returning `None` makes the shell fall back to the Tier 1 HTML player.
    #[must_use]
    pub fn try_available(main_hwnd: isize, dispatch: MainThreadDispatch) -> Option<Arc<Self>> {
        if main_hwnd <= 0 {
            tracing::warn!(
                operation = "player.windows",
                rule = "invalid_window_handle",
                "libmpv backend unavailable: main window handle missing"
            );
            return None;
        }
        match MpvLib::load() {
            Ok(lib) => Some(Arc::new(Self {
                main_hwnd,
                dispatch,
                lib,
                active: Mutex::new(None),
                surface: Mutex::new(None),
            })),
            Err(error) => {
                tracing::warn!(
                    operation = "player.windows",
                    rule = "libmpv_unavailable",
                    error = %error,
                    "libmpv backend unavailable; falling back to Tier 1 playback"
                );
                None
            }
        }
    }

    /// Wraps this player in a [`PlayerBackend`] for injection into the core.
    #[must_use]
    pub fn backend(self: &Arc<Self>) -> Arc<dyn PlayerBackend> {
        Arc::new(WindowsBackend {
            player: Arc::clone(self),
        })
    }

    /// Applies the UI-reported placeholder rectangle (CSS pixels relative to
    /// the WebView viewport). `None` hides the native surface and clears the
    /// remembered rectangle.
    pub fn set_surface(&self, rect: Option<SurfaceRect>) {
        let sanitized = rect.and_then(SurfaceRect::sanitized);
        *self.surface.lock().unwrap_or_else(PoisonError::into_inner) = sanitized;
        let active = self
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(session) = active {
            session.show(sanitized);
        }
    }

    fn active_session(&self) -> Result<Arc<Session>, PlayerError> {
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| PlayerError::new("playback_failed"))
    }

    /// Detaches the active session (if any), hides its window synchronously,
    /// and schedules teardown on a reaper thread. Never blocks.
    fn detach_active(&self) -> Option<Arc<Session>> {
        let session = self
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(session) = &session {
            session.closing.store(true, Ordering::Release);
            session.hide();
            let reap_session = Arc::clone(session);
            let spawned = thread::Builder::new()
                .name("swarm-mpv-reap".to_owned())
                .spawn(move || reap_session.reap());
            if let Err(error) = spawned {
                tracing::warn!(
                    operation = "player.windows",
                    rule = "reaper_spawn_failed",
                    error = %error,
                    "libmpv reaper thread could not be spawned; reaping inline"
                );
                session.reap();
            }
        }
        session
    }

    async fn load_session(&self, request: PlayerLoadRequest) -> Result<(), PlayerError> {
        if !request.url.starts_with("http://127.0.0.1:") {
            return Err(PlayerError::new("invalid_argument"));
        }
        // The core closes the previous session first; detach defensively so a
        // direct backend caller can never leak or share a popup surface.
        let _ = self.detach_active();
        let initial_rect = *self.surface.lock().unwrap_or_else(PoisonError::into_inner);
        let surface =
            window::create_surface_async(self.main_hwnd, Arc::clone(&self.dispatch), initial_rect)
                .await
                .ok_or_else(|| PlayerError::new("playback_failed"))?;
        let dispatch = Arc::clone(&self.dispatch);
        let Some(surface_hwnd) = u32::try_from(surface.hwnd).ok() else {
            destroy_surface_async(&dispatch, surface.hwnd);
            return Err(PlayerError::new("playback_failed"));
        };
        let Some(handle) = self.lib.create() else {
            destroy_surface_async(&dispatch, surface.hwnd);
            return Err(PlayerError::new("playback_failed"));
        };
        let sidecars = collect_sidecars(&request);
        let mut options = base_options(surface_hwnd);
        if let Some(start) = start_option(request.start_position_ms) {
            options.push(("start", start));
        }
        if !sidecars.is_empty() {
            let list = sidecars
                .iter()
                .map(|sidecar| sidecar.url.as_str())
                .collect::<Vec<_>>()
                .join(";");
            options.push(("sub-files", list));
        }
        let start_result = apply_options(&handle, &options)
            .and_then(|()| handle.initialize().map_err(mpv_player_error))
            .and_then(|()| {
                if request.autoplay {
                    Ok(())
                } else {
                    handle
                        .set_property_flag("pause", true)
                        .map_err(mpv_player_error)
                }
            });
        if let Err(error) = start_result {
            handle.terminate_destroy();
            destroy_surface_async(&dispatch, surface.hwnd);
            return Err(error);
        }
        let pending_seek_ms = (request.start_position_ms > 0).then_some(request.start_position_ms);
        let session = Arc::new(Session {
            main_hwnd: self.main_hwnd,
            dispatch: Arc::clone(&self.dispatch),
            window: surface,
            handle: RwLock::new(Some(handle)),
            closing: AtomicBool::new(false),
            view: Mutex::new(ViewState {
                phase: Phase::Loading,
                probe: Probe::default(),
                pending_seek_ms,
                pending_sidecar_url: None,
                cache: Cache::default(),
            }),
            sidecars,
        });
        if !spawn_session_threads(&session) {
            session.reap();
            return Err(PlayerError::new("playback_failed"));
        }
        if let Err(error) = session.with_handle(|handle| {
            handle.command_async(
                REPLY_LOADFILE,
                &["loadfile", request.url.as_str(), "replace"],
            )
        }) {
            session.reap();
            return Err(error);
        }
        session.refresh_view();
        *self.active.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
        Ok(())
    }
}

struct WindowsBackend {
    player: Arc<WindowsPlayer>,
}

#[async_trait]
impl PlayerBackend for WindowsBackend {
    fn kind(&self) -> PlayerBackendKind {
        PlayerBackendKind::WindowsLibmpv
    }

    async fn load(&self, request: PlayerLoadRequest) -> Result<(), PlayerError> {
        self.player.load_session(request).await
    }

    async fn play(&self) -> Result<(), PlayerError> {
        self.player.active_session()?.play()
    }

    async fn pause(&self) -> Result<(), PlayerError> {
        self.player.active_session()?.pause()
    }

    async fn seek(&self, position_ms: u64) -> Result<(), PlayerError> {
        self.player.active_session()?.seek(position_ms)
    }

    async fn select_audio(&self, track_id: &str) -> Result<(), PlayerError> {
        self.player.active_session()?.select_audio(track_id)
    }

    async fn select_subtitle(&self, track_id: Option<&str>) -> Result<(), PlayerError> {
        self.player.active_session()?.select_subtitle(track_id)
    }

    async fn stop(&self) -> Result<(), PlayerError> {
        let _ = self.player.detach_active();
        Ok(())
    }

    fn snapshot(&self) -> PlayerSnapshot {
        self.player
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or_else(PlayerSnapshot::default, |session| {
                session.lock_view().cache.snapshot.clone()
            })
    }

    fn drain_events(&self) -> Vec<PlayerEvent> {
        self.player
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or_else(Vec::new, |session| session.lock_view().cache.drain_events())
    }
}

/// Options applied before `mpv_initialize`. They disable every feature that
/// could steal input, write config, show mpv's own OSD/playlist UI, auto-load
/// sibling subtitles, or auto-select a subtitle track, while keeping the last
/// frame open at EOF and bounding network stalls.
fn base_options(surface_hwnd: u32) -> Vec<(&'static str, String)> {
    vec![
        ("wid", surface_hwnd.to_string()),
        ("config", "no".to_owned()),
        ("terminal", "no".to_owned()),
        ("input-default-bindings", "no".to_owned()),
        ("input-vo-keyboard", "no".to_owned()),
        ("osc", "no".to_owned()),
        ("osd-bar", "no".to_owned()),
        ("ytdl", "no".to_owned()),
        ("sub-auto", "no".to_owned()),
        ("audio-display", "no".to_owned()),
        ("keep-open", "yes".to_owned()),
        ("idle", "yes".to_owned()),
        ("force-window", "yes".to_owned()),
        ("vo", "gpu".to_owned()),
        ("hwdec", "auto-safe".to_owned()),
        ("hr-seek", "yes".to_owned()),
        // Enter buffering whenever the network cache runs dry, including when
        // playback restarts after a seek into pieces the swarm has not
        // delivered yet; this is what surfaces the waiting-for-pieces state.
        ("cache-pause-initial", "yes".to_owned()),
        ("network-timeout", NETWORK_TIMEOUT_SECS.to_string()),
        ("sid", "no".to_owned()),
    ]
}

fn apply_options(handle: &MpvHandle, options: &[(&str, String)]) -> Result<(), PlayerError> {
    for (name, value) in options {
        handle.set_option(name, value).map_err(mpv_player_error)?;
    }
    Ok(())
}

fn collect_sidecars(request: &PlayerLoadRequest) -> Vec<Sidecar> {
    request
        .subtitles
        .iter()
        .filter(|subtitle| allowed_sidecar_url(&subtitle.url))
        .take(MAX_NATIVE_SUBTITLES)
        .map(|subtitle| Sidecar {
            id: subtitle.id.clone(),
            url: subtitle.url.clone(),
        })
        .collect()
}

fn destroy_surface_async(dispatch: &MainThreadDispatch, window_hwnd: isize) {
    let _ = dispatch(Box::new(move || window::destroy_surface(window_hwnd)));
}

fn spawn_session_threads(session: &Arc<Session>) -> bool {
    let events = Arc::clone(session);
    let event_thread = thread::Builder::new()
        .name("swarm-mpv-events".to_owned())
        .spawn(move || event_loop(&events));
    if event_thread.is_err() {
        return false;
    }
    let poll = Arc::clone(session);
    let poll_thread = thread::Builder::new()
        .name("swarm-mpv-poll".to_owned())
        .spawn(move || poll_loop(&poll));
    poll_thread.is_ok()
}

fn mpv_player_error(code: i32) -> PlayerError {
    let info = mpv_error_info(code);
    PlayerError {
        code: info.code,
        unsupported: info.unsupported,
    }
}

/// Builds the snapshot from the current view fields and queues diff events.
fn refresh_locked(view: &mut ViewState) {
    let next = build_snapshot(&view.phase, &view.probe, view.pending_seek_ms);
    view.cache.update(next);
}

/// Poller thread: blocking property reads under the handle read lock, state
/// folding under the view mutex.
fn poll_loop(session: &Session) {
    loop {
        if session.is_closing() {
            break;
        }
        let probe = {
            let slot = session
                .handle
                .read()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(handle) = slot.as_ref() else {
                break;
            };
            mpv::read_probe(handle)
        };
        if session.is_closing() {
            break;
        }
        apply_probe(session, probe);
        thread::sleep(POLL_INTERVAL);
    }
}

fn apply_probe(session: &Session, probe: Probe) {
    let mut select_sidecar: Option<i64> = None;
    {
        let mut view = session.lock_view();
        view.probe = probe;
        if view.pending_seek_ms.is_some() {
            match &view.phase {
                Phase::Ended | Phase::Error(_) | Phase::Idle => {
                    view.pending_seek_ms = None;
                }
                Phase::Loaded { restarted: true } => {
                    if let Some(target) = view.pending_seek_ms
                        && view.probe.position_ms.abs_diff(target) <= 1_500
                    {
                        view.pending_seek_ms = None;
                    }
                }
                Phase::Loading | Phase::Loaded { restarted: false } => {}
            }
        }
        if let Some(url) = view.pending_sidecar_url.clone()
            && let Some(id) = find_sidecar_track(&view.probe.tracks, &url)
        {
            view.pending_sidecar_url = None;
            for track in &mut view.probe.tracks {
                if track.kind == RawTrackKind::Subtitle {
                    track.selected = track.external && track.id == id;
                }
            }
            select_sidecar = Some(id);
        }
        let eof_reached = view.probe.eof_reached;
        let pending_seek_ms = view.pending_seek_ms;
        if settle_eof(&mut view.phase, eof_reached, pending_seek_ms) {
            view.pending_sidecar_url = None;
        }
        refresh_locked(&mut view);
    }
    if let Some(id) = select_sidecar {
        let _ = session.set_int("sid", id);
    }
}

/// Event thread: waits for libmpv events and folds lifecycle transitions into
/// the view.
fn event_loop(session: &Session) {
    loop {
        if session.is_closing() {
            break;
        }
        let event = {
            let slot = session
                .handle
                .read()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(handle) = slot.as_ref() else {
                break;
            };
            handle.wait_event(EVENT_WAIT_SECS)
        };
        let Some(event) = event else {
            continue;
        };
        match event {
            MpvEvent::Shutdown => {
                session.closing.store(true, Ordering::Release);
                break;
            }
            MpvEvent::FileLoaded => {
                let mut view = session.lock_view();
                if !session.is_closing()
                    && matches!(view.phase, Phase::Loading | Phase::Loaded { .. })
                {
                    view.phase = Phase::Loaded { restarted: false };
                    refresh_locked(&mut view);
                }
            }
            MpvEvent::PlaybackRestart => {
                let mut view = session.lock_view();
                if !session.is_closing()
                    && matches!(
                        view.phase,
                        Phase::Loading | Phase::Loaded { .. } | Phase::Ended
                    )
                {
                    view.phase = Phase::Loaded { restarted: true };
                    view.pending_seek_ms = None;
                    refresh_locked(&mut view);
                }
            }
            MpvEvent::EndFile { reason, error } => {
                if session.is_closing() {
                    continue;
                }
                let mut view = session.lock_view();
                match reason {
                    mpv::END_FILE_REASON_EOF => {
                        if !matches!(view.phase, Phase::Error(_)) {
                            view.phase = Phase::Ended;
                            view.pending_seek_ms = None;
                            view.pending_sidecar_url = None;
                            refresh_locked(&mut view);
                        }
                    }
                    mpv::END_FILE_REASON_ERROR => {
                        view.phase = Phase::Error(mpv_error_info(error));
                        view.pending_seek_ms = None;
                        view.pending_sidecar_url = None;
                        refresh_locked(&mut view);
                    }
                    // STOP / QUIT / REDIRECT: stop outcomes are ignored while
                    // closing; redirects continue loading under the same entry.
                    _ => {}
                }
            }
            MpvEvent::CommandReply { userdata, error } => {
                if userdata == REPLY_LOADFILE && error < 0 {
                    let mut view = session.lock_view();
                    if matches!(view.phase, Phase::Loading) {
                        view.phase = Phase::Error(mpv_error_info(error));
                        view.pending_seek_ms = None;
                        view.pending_sidecar_url = None;
                        refresh_locked(&mut view);
                    }
                }
            }
            MpvEvent::Other => {}
        }
    }
}
