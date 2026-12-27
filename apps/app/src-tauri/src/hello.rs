//! Throwaway T0.3 "hello torrent" spike.
//!
//! This module proves the Android platform decisions recorded in ADR-0003:
//! app-specific external storage, a `dataSync` foreground service with
//! notification actions, persistence across process death, the Wi-Fi-only
//! toggle and cleartext HTTP to a LAN host. It uses librqbit directly and is
//! replaced by `crates/swarm-engine` in Phases 1–2; no production crate may
//! import it.

use std::collections::VecDeque;
use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use librqbit::limits::LimitsConfig;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ListenerMode, ListenerOptions,
    ManagedTorrent, Session, SessionOptions, SessionPersistenceConfig, TorrentStats,
    TorrentStatsState,
};
use serde::{Deserialize, Serialize};
use swarm_ipc::AppError;
use tauri::State;
use tauri_plugin_platform_android::{
    DeviceInfo, ForegroundRequest, LaunchConfig, NetworkStatus, NetworkTransport, PermissionState,
    PermissionStates, Platform, PlatformError, ServiceState, StorageInfo,
};
use tokio::sync::Mutex;

const STATE_VERSION: u32 = 1;
const EVENT_LOG_CAPACITY: usize = 32;
const MAX_URL_LEN: usize = 2048;
const HELLO_DIR: &str = "swarm";
const STATE_FILE_NAME: &str = "hello-state.json";
const STATUS_FILE_NAME: &str = "hello-status.json";
const ACTIVE_POLL_INTERVAL: Duration = Duration::from_millis(300);
const IDLE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const STATUS_FILE_INTERVAL: Duration = Duration::from_secs(2);
const NOTIFICATION_INTERVAL: Duration = Duration::from_secs(1);
const TRACKER_REFRESH_INTERVAL: Duration = Duration::from_secs(1);

type TorrentHandle = Arc<ManagedTorrent>;

/// Builds a hello spike error envelope; its message key is `error.hello.<code>`.
///
/// The hello module is the throwaway T0.3 spike; keeping the mapping in one
/// helper makes every code's message key predictable for the UI catalog.
fn hello_error(code: &'static str) -> AppError {
    AppError::new(code, format!("error.hello.{code}"))
}

/// Builds a validation error carrying the field and rule tokens.
fn hello_invalid(code: &'static str, field: &'static str, rule: &'static str) -> AppError {
    hello_error(code)
        .with_detail("field", field)
        .with_detail("rule", rule)
}

/// Whether a string is a short machine token safe to expose in `details`.
fn is_detail_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
        })
}

/// Maps a platform plugin failure to a stable error code and token-only details.
///
/// Raw Kotlin or bridge messages stay out of the IPC envelope; the `context`
/// token identifies the call that failed.
fn platform_error(context: &'static str, error: &PlatformError) -> AppError {
    match error {
        PlatformError::UnsupportedPlatform { .. } => {
            hello_error("unsupported").with_detail("context", context)
        }
        PlatformError::Rejected { command, code, .. } => {
            let mut envelope = hello_error("platform")
                .with_detail("context", context)
                .with_detail("command", *command);
            if is_detail_token(code) {
                envelope = envelope.with_detail("platform_code", code.clone());
            }
            envelope
        }
        PlatformError::Invoke { command, .. } => hello_error("platform")
            .with_detail("context", context)
            .with_detail("command", *command),
        PlatformError::AppDirectory(_) => hello_error("platform").with_detail("context", context),
    }
}

/// Coarse lifecycle phase shown by the hello UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum HelloPhase {
    Idle,
    Starting,
    Downloading,
    Paused,
    Seeding,
    Stopped,
    Error,
}

/// Persisted hello state, stored atomically as `hello-state.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PersistedState {
    version: u32,
    torrent_url: Option<String>,
    active: bool,
    user_paused: bool,
    wifi_only: bool,
    rate_limit_bps: Option<u32>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            torrent_url: None,
            active: false,
            user_paused: false,
            wifi_only: false,
            rate_limit_bps: None,
        }
    }
}

/// Status snapshot returned by every hello command and mirrored to disk.
// The flags mirror independent lifecycle facts and are serialized flat into
// the status mirror read with adb during the spike.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HelloStatus {
    pub phase: HelloPhase,
    pub torrent_url: Option<String>,
    pub torrent_name: Option<String>,
    pub info_hash: Option<String>,
    /// Progress in bytes; far below 2^53 for real torrents.
    #[specta(type = specta_typescript::Number)]
    pub progress_bytes: u64,
    /// Torrent size in bytes; far below 2^53 for real torrents.
    #[specta(type = specta_typescript::Number)]
    pub total_bytes: u64,
    /// Uploaded bytes; far below 2^53 for real torrents.
    #[specta(type = specta_typescript::Number)]
    pub uploaded_bytes: u64,
    /// Current download rate in bytes per second; far below 2^53.
    #[specta(type = specta_typescript::Number)]
    pub download_bps: u64,
    pub finished: bool,
    pub torrent_state: String,
    pub user_paused: bool,
    pub wifi_only: bool,
    pub wifi_paused: bool,
    pub active: bool,
    pub rate_limit_bps: Option<u32>,
    pub service: ServiceState,
    pub network: Option<NetworkStatus>,
    pub device: Option<DeviceInfo>,
    pub permissions: Option<PermissionStates>,
    pub storage: Option<StorageInfo>,
    pub root_dir: Option<String>,
    pub download_dir: Option<String>,
    pub session_dir: Option<String>,
    pub restored_from_persistence: bool,
    pub last_error: Option<AppError>,
    pub recent_events: Vec<String>,
    /// Process uptime in milliseconds; exact in JavaScript for 285 million years.
    #[specta(type = specta_typescript::Number)]
    pub uptime_ms: u64,
}

#[derive(Debug, Clone)]
struct HelloPaths {
    root: PathBuf,
    downloads: PathBuf,
    session: PathBuf,
}

struct HelloEngine {
    session: Arc<Session>,
    handle: TorrentHandle,
    source_url: Option<String>,
}

// Independent lifecycle gates kept flat for the throwaway spike state machine.
#[allow(clippy::struct_excessive_bools)]
struct HelloInner {
    platform: Arc<Platform<tauri::Wry>>,
    started_at: Instant,
    bootstrapped: bool,
    storage: Option<StorageInfo>,
    device: Option<DeviceInfo>,
    permissions: Option<PermissionStates>,
    launch: LaunchConfig,
    paths: Option<HelloPaths>,
    persisted: PersistedState,
    engine: Option<HelloEngine>,
    lifecycle_error: Option<AppError>,
    restored_from_persistence: bool,
    network: Option<NetworkStatus>,
    service: ServiceState,
    fgs_start_pending: bool,
    fgs_suppressed: bool,
    last_action_seq: u64,
    last_timeout_count: u32,
    last_service_error: Option<String>,
    last_network_error: Option<String>,
    last_notification: Option<ForegroundRequest>,
    last_notification_at: Option<Instant>,
    last_notification_error: Option<String>,
    last_status_write: Option<Instant>,
    last_bps: u64,
    bps_updated_at: Option<Instant>,
    bps_last_progress: u64,
    events: VecDeque<String>,
}

/// Shared state of the hello spike, managed by the Tauri application.
pub struct HelloState {
    inner: Mutex<HelloInner>,
    tasks: StdMutex<Vec<tauri::async_runtime::JoinHandle<()>>>,
}

impl HelloState {
    /// Creates the state around the platform plugin registered by [`crate::run`].
    pub fn new(platform: Arc<Platform<tauri::Wry>>) -> Self {
        Self {
            inner: Mutex::new(HelloInner {
                platform,
                started_at: Instant::now(),
                bootstrapped: false,
                storage: None,
                device: None,
                permissions: None,
                launch: LaunchConfig::default(),
                paths: None,
                persisted: PersistedState::default(),
                engine: None,
                lifecycle_error: None,
                restored_from_persistence: false,
                network: None,
                service: ServiceState::default(),
                fgs_start_pending: false,
                fgs_suppressed: false,
                last_action_seq: 0,
                last_timeout_count: 0,
                last_service_error: None,
                last_network_error: None,
                last_notification: None,
                last_notification_at: None,
                last_notification_error: None,
                last_status_write: None,
                last_bps: 0,
                bps_updated_at: None,
                bps_last_progress: 0,
                events: VecDeque::new(),
            }),
            tasks: StdMutex::new(Vec::new()),
        }
    }

    /// Keeps the spawned bootstrap and poller tasks so shutdown can abort them.
    pub fn register_tasks(&self, handles: Vec<tauri::async_runtime::JoinHandle<()>>) {
        if let Ok(mut tasks) = self.tasks.lock() {
            tasks.extend(handles);
        }
    }

    /// Aborts the background tasks; called when the application exits.
    pub fn shutdown(&self) {
        if let Ok(mut tasks) = self.tasks.lock() {
            for task in tasks.drain(..) {
                task.abort();
            }
        }
    }

    /// Resolves storage, reads persisted state and resumes an active torrent.
    pub async fn bootstrap(&self) {
        let mut inner = self.inner.lock().await;
        if let Err(error) = inner.bootstrap().await {
            inner.record_event(format!("bootstrap failed: {error}"));
            inner.lifecycle_error = Some(error);
        }
        inner.bootstrapped = true;
    }

    /// Reconciliation loop: foreground service actions, Wi-Fi-only state,
    /// notification text and the on-disk status mirror.
    pub async fn poll_loop(self: Arc<Self>) {
        loop {
            let active = {
                let mut inner = self.inner.lock().await;
                inner.tick().await
            };
            let interval = if active {
                ACTIVE_POLL_INTERVAL
            } else {
                IDLE_POLL_INTERVAL
            };
            tokio::time::sleep(interval).await;
        }
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

fn clear_directory(path: &Path) -> std::io::Result<usize> {
    let mut removed = 0;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
        removed += 1;
    }
    Ok(removed)
}

/// `ACCESS_LOCAL_NETWORK` only exists on Android 17 (API 37) and newer. On older
/// releases Tauri reports the unknown permission as `prompt`; present it as
/// not applicable instead, matching the platform behaviour (local network access
/// is available through `INTERNET` below API 37).
fn normalize_permissions(states: &mut PermissionStates, device: Option<&DeviceInfo>) {
    if device.is_some_and(|device| device.api_level > 0 && device.api_level < 37) {
        states.local_network = PermissionState::Unknown;
    }
}

fn select_paths(storage: &StorageInfo) -> Result<HelloPaths, AppError> {
    let base = if storage.platform == "android" {
        let external = storage
            .app_specific_external_dir
            .as_deref()
            .filter(|dir| !dir.is_empty())
            .ok_or_else(|| {
                let state = if is_detail_token(&storage.external_storage_state) {
                    storage.external_storage_state.clone()
                } else {
                    "unknown".to_owned()
                };
                hello_error("storage_unavailable")
                    .with_detail("rule", "external_storage_unavailable")
                    .with_detail("state", state)
            })?;
        PathBuf::from(external)
    } else {
        PathBuf::from(&storage.internal_files_dir)
    };
    let root = base.join(HELLO_DIR);
    let downloads = root.join("downloads");
    let session = root.join("session");
    for dir in [&root, &downloads, &session] {
        std::fs::create_dir_all(dir).map_err(|_| {
            hello_error("storage_unavailable").with_detail("rule", "create_directory")
        })?;
    }
    Ok(HelloPaths {
        root,
        downloads,
        session,
    })
}

fn validate_torrent_url(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(hello_invalid("invalid_url", "url", "empty"));
    }
    if trimmed.len() > MAX_URL_LEN {
        return Err(hello_invalid("invalid_url", "url", "too_long")
            .with_detail("limit", MAX_URL_LEN.to_string()));
    }
    if trimmed
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(hello_invalid("invalid_url", "url", "whitespace_or_control"));
    }
    let parsed =
        url::Url::parse(trimmed).map_err(|_| hello_invalid("invalid_url", "url", "unparseable"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            let scheme = if is_detail_token(other) {
                other.to_owned()
            } else {
                "unknown".to_owned()
            };
            return Err(
                hello_invalid("unsupported_scheme", "url", "scheme").with_detail("scheme", scheme)
            );
        }
    }
    if parsed.host_str().is_none() {
        return Err(hello_invalid("invalid_url", "url", "missing_host"));
    }
    Ok(trimmed.to_owned())
}

fn load_persisted_state(
    path: &Path,
    events: &mut VecDeque<String>,
    started_at: Instant,
) -> PersistedState {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return PersistedState::default();
        }
        Err(error) => {
            push_event(
                events,
                started_at,
                &format!("cannot read hello state: {error}"),
            );
            return PersistedState::default();
        }
    };
    match serde_json::from_slice::<PersistedState>(&bytes) {
        Ok(state) if state.version == STATE_VERSION => state,
        Ok(state) => {
            push_event(
                events,
                started_at,
                &format!("ignoring hello state version {}", state.version),
            );
            PersistedState::default()
        }
        Err(error) => {
            push_event(
                events,
                started_at,
                &format!("ignoring unreadable hello state: {error}"),
            );
            PersistedState::default()
        }
    }
}

fn push_event(events: &mut VecDeque<String>, started_at: Instant, message: &str) {
    let elapsed_ms = u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX);
    while events.len() >= EVENT_LOG_CAPACITY {
        events.pop_front();
    }
    events.push_back(format!("{elapsed_ms}ms {message}"));
}

fn format_size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    if bytes >= GIB {
        let whole = bytes / GIB;
        let hundredths = (bytes % GIB).saturating_mul(100) / GIB;
        format!("{whole}.{hundredths:02} GiB")
    } else if bytes >= MIB {
        let whole = bytes / MIB;
        let tenths = (bytes % MIB).saturating_mul(10) / MIB;
        format!("{whole}.{tenths} MiB")
    } else if bytes >= KIB {
        format!("{} KiB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn torrent_state_name(state: TorrentStatsState) -> &'static str {
    match state {
        TorrentStatsState::Initializing { paused: false } => "initializing",
        TorrentStatsState::Initializing { paused: true } => "initializing_paused",
        TorrentStatsState::Live => "live",
        TorrentStatsState::Paused => "paused",
        TorrentStatsState::Error => "error",
    }
}

fn path_to_string(path: &Path) -> Option<String> {
    path.to_str().map(ToOwned::to_owned)
}

impl HelloInner {
    fn record_event(&mut self, message: impl Into<String>) {
        let message = message.into();
        push_event(&mut self.events, self.started_at, &message);
    }

    fn persist_state(&mut self) {
        let Some(paths) = &self.paths else {
            return;
        };
        let path = paths.root.join(STATE_FILE_NAME);
        let result = serde_json::to_vec_pretty(&self.persisted)
            .map_err(|error| error.to_string())
            .and_then(|bytes| write_atomic(&path, &bytes).map_err(|error| error.to_string()));
        if let Err(message) = result {
            self.record_event(format!("state persist failed: {message}"));
        }
    }

    async fn bootstrap(&mut self) -> Result<(), AppError> {
        let storage = self
            .platform
            .storage_info()
            .await
            .map_err(|error| platform_error("storage_info", &error))?;
        let device = match self.platform.device_info().await {
            Ok(device) => Some(device),
            Err(error) => {
                self.record_event(format!("device info unavailable: {error}"));
                None
            }
        };
        let permissions = match self.platform.permission_states().await {
            Ok(mut states) => {
                normalize_permissions(&mut states, device.as_ref());
                Some(states)
            }
            Err(error) => {
                self.record_event(format!("permission states unavailable: {error}"));
                None
            }
        };
        let launch = self
            .platform
            .launch_config()
            .await
            .map_err(|error| platform_error("launch_config", &error))?;
        let paths = select_paths(&storage)?;
        let mut persisted = load_persisted_state(
            &paths.root.join(STATE_FILE_NAME),
            &mut self.events,
            self.started_at,
        );
        if launch.wifi_only {
            persisted.wifi_only = true;
        }
        let launch_url = if launch.url.trim().is_empty() {
            None
        } else {
            Some(launch.url.clone())
        };
        let launch_rate = if launch.rate_limit_bps > 0 {
            u32::try_from(launch.rate_limit_bps)
                .ok()
                .filter(|value| *value > 0)
        } else {
            None
        };
        self.record_event(format!(
            "bootstrap: platform={} external={} launch_action={} auto_start={}",
            storage.platform,
            storage
                .app_specific_external_dir
                .as_deref()
                .unwrap_or("none"),
            launch.action,
            launch.auto_start
        ));
        let should_resume = persisted.active || (launch.auto_start && launch_url.is_some());
        let resume_url = launch_url.clone().or_else(|| persisted.torrent_url.clone());
        let resume_rate = launch_rate.or(persisted.rate_limit_bps);
        self.storage = Some(storage);
        self.device = device;
        self.permissions = permissions;
        self.launch = launch;
        self.paths = Some(paths);
        self.persisted = persisted;
        self.persist_state();
        if should_resume {
            let reason = if self.persisted.active {
                "persisted active state"
            } else {
                "auto-start extra"
            };
            self.record_event(format!("bootstrap: resuming torrent ({reason})"));
            if let Err(error) = self.start_inner(resume_url, resume_rate, false).await {
                self.record_event(format!("auto start failed: {error}"));
                self.lifecycle_error = Some(error);
            }
        } else if self.persisted.torrent_url.is_some() {
            self.record_event("bootstrap: stopped torrent ready to start");
        }
        Ok(())
    }

    fn desired_paused(&self) -> bool {
        if self.persisted.user_paused {
            return true;
        }
        self.wifi_paused()
    }

    fn wifi_paused(&self) -> bool {
        if !self.persisted.wifi_only || !self.platform.is_android() {
            return false;
        }
        match &self.network {
            Some(status) => status.transport != NetworkTransport::Wifi,
            None => false,
        }
    }

    async fn refresh_network(&mut self) {
        if !self.platform.is_android() {
            return;
        }
        match self.platform.network_status().await {
            Ok(status) => {
                self.last_network_error = None;
                self.network = Some(status);
            }
            Err(error) => {
                let message = error.to_string();
                if self.last_network_error.as_deref() != Some(message.as_str()) {
                    self.record_event(format!("network status failed: {message}"));
                    self.last_network_error = Some(message);
                }
            }
        }
    }

    async fn reconcile_engine(&mut self) {
        let should_pause = self.desired_paused();
        let Some(engine) = &self.engine else {
            return;
        };
        let stats = engine.handle.stats();
        let outcome = match stats.state {
            TorrentStatsState::Paused if !should_pause => {
                Some(("resume", engine.session.clone(), engine.handle.clone()))
            }
            TorrentStatsState::Live | TorrentStatsState::Initializing { .. } if should_pause => {
                Some(("pause", engine.session.clone(), engine.handle.clone()))
            }
            _ => None,
        };
        let Some((action, session, handle)) = outcome else {
            return;
        };
        let result = if action == "pause" {
            session.pause(&handle).await
        } else {
            session.unpause(&handle).await
        };
        if let Err(error) = result {
            self.record_event(format!("engine {action} failed: {error:#}"));
        } else {
            self.record_event(format!("engine {action} applied"));
        }
    }

    fn notification_request(&self) -> ForegroundRequest {
        let paused = self.desired_paused();
        let Some(engine) = &self.engine else {
            return ForegroundRequest {
                title: "Swarm".into(),
                text: "Preparing download".into(),
                paused,
            };
        };
        let stats = engine.handle.stats();
        let name = engine.handle.name().unwrap_or_else(|| "torrent".into());
        let total = stats.total_bytes;
        let progress = stats.progress_bytes;
        let percent = progress.saturating_mul(100).checked_div(total).unwrap_or(0);
        let amounts = format!("{} / {}", format_size(progress), format_size(total));
        let (title, text) = if paused {
            let heading = if self.wifi_paused() {
                "waiting for Wi-Fi"
            } else if stats.finished {
                "complete · paused"
            } else {
                "paused"
            };
            let detail = if stats.finished {
                format!("{name} · {heading} · {amounts}")
            } else {
                format!("{name} · {heading} · {percent}% · {amounts}")
            };
            ("Swarm · paused", detail)
        } else if stats.finished {
            (
                "Swarm · seeding",
                format!("{name} · complete {amounts} · seeding"),
            )
        } else {
            (
                "Swarm · downloading",
                format!(
                    "{name} · {percent}% · {amounts} · {}/s",
                    format_size(self.last_bps)
                ),
            )
        };
        ForegroundRequest {
            title: title.to_owned(),
            text,
            paused,
        }
    }

    async fn ensure_foreground(&mut self) {
        if !self.platform.is_android() || self.engine.is_none() || self.fgs_suppressed {
            return;
        }
        if self.service.running || self.fgs_start_pending {
            return;
        }
        let request = self.notification_request();
        match self.platform.start_foreground(&request).await {
            Ok(state) => {
                self.fgs_start_pending = true;
                self.last_notification = Some(request);
                self.last_notification_at = Some(Instant::now());
                self.last_notification_error = None;
                self.service = state;
                self.record_event("foreground service start requested");
            }
            Err(error) => {
                let message = error.to_string();
                self.fgs_suppressed = true;
                self.record_event(format!("start foreground failed: {message}"));
                self.service.last_start_error = message;
            }
        }
    }

    async fn refresh_notification(&mut self, force: bool) {
        if !self.platform.is_android() || self.engine.is_none() || !self.service.running {
            return;
        }
        let request = self.notification_request();
        let paused_changed = self
            .last_notification
            .as_ref()
            .is_some_and(|previous| previous.paused != request.paused);
        let interval_elapsed = self
            .last_notification_at
            .is_none_or(|at| at.elapsed() >= NOTIFICATION_INTERVAL);
        if !force && !paused_changed && !interval_elapsed {
            return;
        }
        match self.platform.update_foreground(&request).await {
            Ok(state) => {
                self.service = state;
                self.last_notification = Some(request);
                self.last_notification_at = Some(Instant::now());
                self.last_notification_error = None;
            }
            Err(error) => {
                let message = error.to_string();
                if self.last_notification_error.as_deref() != Some(message.as_str()) {
                    self.record_event(format!("notification update failed: {message}"));
                    self.last_notification_error = Some(message);
                }
            }
        }
    }

    async fn apply_service_state(&mut self, state: ServiceState) {
        let previous_action_seq = self.last_action_seq;
        let previous_timeouts = self.last_timeout_count;
        let previous_start_error = self.service.last_start_error.clone();
        let action_seq = state.action_seq;
        let last_action = state.last_action.clone();
        let timeout_count = state.timeout_count;
        let running = state.running;
        let start_error = state.last_start_error.clone();
        self.service = state;
        if running || action_seq != previous_action_seq || !start_error.is_empty() {
            self.fgs_start_pending = false;
        }
        if running {
            self.fgs_suppressed = false;
        }
        if !start_error.is_empty() {
            self.fgs_suppressed = true;
            if start_error != previous_start_error {
                self.record_event(format!(
                    "foreground service could not enter the foreground: {start_error}"
                ));
            }
        }
        if action_seq != previous_action_seq {
            self.last_action_seq = action_seq;
            match last_action.as_str() {
                "pause" => self.notification_pause().await,
                "resume" => self.notification_resume().await,
                "stop" => self.notification_stop().await,
                _ => {}
            }
        }
        if timeout_count != previous_timeouts {
            self.last_timeout_count = timeout_count;
            self.persisted.active = false;
            self.persisted.user_paused = true;
            self.record_event(
                "foreground service timed out (dataSync budget exhausted); torrent paused",
            );
            self.reconcile_engine().await;
            self.persist_state();
        }
    }

    async fn notification_pause(&mut self) {
        if self.persisted.user_paused {
            return;
        }
        self.persisted.user_paused = true;
        self.record_event("notification action: pause");
        self.reconcile_engine().await;
        self.persist_state();
    }

    async fn notification_resume(&mut self) {
        if !self.persisted.user_paused {
            return;
        }
        self.persisted.user_paused = false;
        self.persisted.active = self.engine.is_some();
        self.fgs_suppressed = false;
        self.record_event("notification action: resume");
        self.refresh_network().await;
        self.reconcile_engine().await;
        self.persist_state();
        self.ensure_foreground().await;
    }

    async fn notification_stop(&mut self) {
        self.persisted.active = false;
        self.persisted.user_paused = false;
        self.record_event("notification action: stop");
        if let Some(engine) = self.engine.take() {
            engine.session.stop().await;
        }
        self.restored_from_persistence = false;
        self.persist_state();
    }

    async fn tick(&mut self) -> bool {
        if !self.bootstrapped {
            return true;
        }
        if self.platform.is_android() {
            match self.platform.service_state().await {
                Ok(state) => {
                    self.last_service_error = None;
                    self.apply_service_state(state).await;
                }
                Err(error) => {
                    let message = error.to_string();
                    if self.last_service_error.as_deref() != Some(message.as_str()) {
                        self.record_event(format!("service state failed: {message}"));
                        self.last_service_error = Some(message);
                    }
                }
            }
            if self.engine.is_some() || self.persisted.wifi_only {
                self.refresh_network().await;
            }
            self.reconcile_engine().await;
            self.refresh_notification(false).await;
        }
        self.update_speed();
        self.write_status_file();
        self.engine.is_some() || self.service.running || self.fgs_start_pending
    }

    fn update_speed(&mut self) {
        let now = Instant::now();
        let Some(engine) = &self.engine else {
            self.last_bps = 0;
            self.bps_updated_at = None;
            return;
        };
        let progress = engine.handle.stats().progress_bytes;
        let Some(updated_at) = self.bps_updated_at else {
            self.bps_updated_at = Some(now);
            self.bps_last_progress = progress;
            return;
        };
        let elapsed_ms =
            u64::try_from(now.duration_since(updated_at).as_millis()).unwrap_or(u64::MAX);
        if elapsed_ms < 200 {
            return;
        }
        let delta = progress.saturating_sub(self.bps_last_progress);
        let bytes_per_second = u128::from(delta)
            .saturating_mul(1000)
            .checked_div(u128::from(elapsed_ms))
            .unwrap_or(0);
        self.last_bps =
            u64::try_from(bytes_per_second.min(u128::from(u64::MAX))).unwrap_or(u64::MAX);
        self.bps_last_progress = progress;
        self.bps_updated_at = Some(now);
    }

    fn write_status_file(&mut self) {
        let now = Instant::now();
        if let Some(at) = self.last_status_write
            && now.duration_since(at) < STATUS_FILE_INTERVAL
        {
            return;
        }
        let Some(paths) = &self.paths else {
            return;
        };
        let path = paths.root.join(STATUS_FILE_NAME);
        let result = serde_json::to_vec_pretty(&self.status())
            .map_err(|error| error.to_string())
            .and_then(|bytes| write_atomic(&path, &bytes).map_err(|error| error.to_string()));
        if let Err(message) = result {
            self.record_event(format!("status mirror write failed: {message}"));
        }
        self.last_status_write = Some(now);
    }

    fn status(&self) -> HelloStatus {
        let engine_stats: Option<(TorrentStats, Option<String>, String)> =
            self.engine.as_ref().map(|engine| {
                (
                    engine.handle.stats(),
                    engine.handle.name(),
                    engine.handle.info_hash().as_string(),
                )
            });
        let desired_paused = self.desired_paused();
        let phase = if !self.bootstrapped {
            HelloPhase::Starting
        } else if let Some((stats, _, _)) = &engine_stats {
            match stats.state {
                TorrentStatsState::Initializing { .. } => HelloPhase::Starting,
                TorrentStatsState::Live if stats.finished => HelloPhase::Seeding,
                TorrentStatsState::Live if desired_paused => HelloPhase::Paused,
                TorrentStatsState::Live => HelloPhase::Downloading,
                TorrentStatsState::Paused => HelloPhase::Paused,
                TorrentStatsState::Error => HelloPhase::Error,
            }
        } else if self.lifecycle_error.is_some() {
            HelloPhase::Error
        } else if self.persisted.torrent_url.is_some() {
            HelloPhase::Stopped
        } else {
            HelloPhase::Idle
        };
        let (progress_bytes, total_bytes, uploaded_bytes, finished, torrent_state) =
            match &engine_stats {
                Some((stats, _, _)) => (
                    stats.progress_bytes,
                    stats.total_bytes,
                    stats.uploaded_bytes,
                    stats.finished,
                    torrent_state_name(stats.state).to_owned(),
                ),
                None => (0, 0, 0, false, "none".to_owned()),
            };
        HelloStatus {
            phase,
            torrent_url: self
                .engine
                .as_ref()
                .and_then(|engine| engine.source_url.clone()),
            torrent_name: engine_stats.as_ref().and_then(|(_, name, _)| name.clone()),
            info_hash: engine_stats
                .as_ref()
                .map(|(_, _, info_hash)| info_hash.clone()),
            progress_bytes,
            total_bytes,
            uploaded_bytes,
            download_bps: self.last_bps,
            finished,
            torrent_state,
            user_paused: self.persisted.user_paused,
            wifi_only: self.persisted.wifi_only,
            wifi_paused: self.wifi_paused(),
            active: self.persisted.active,
            rate_limit_bps: self.persisted.rate_limit_bps,
            service: self.service.clone(),
            network: self.network.clone(),
            device: self.device.clone(),
            permissions: self.permissions.clone(),
            storage: self.storage.clone(),
            root_dir: self
                .paths
                .as_ref()
                .and_then(|paths| path_to_string(&paths.root)),
            download_dir: self
                .paths
                .as_ref()
                .and_then(|paths| path_to_string(&paths.downloads)),
            session_dir: self
                .paths
                .as_ref()
                .and_then(|paths| path_to_string(&paths.session)),
            restored_from_persistence: self.restored_from_persistence,
            last_error: self.lifecycle_error.clone(),
            recent_events: self.events.iter().cloned().collect(),
            uptime_ms: u64::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    async fn start_inner(
        &mut self,
        url: Option<String>,
        rate_limit_bps: Option<u32>,
        clear_pause: bool,
    ) -> Result<(), AppError> {
        let normalized_rate = rate_limit_bps
            .filter(|value| *value > 0)
            .or(self.persisted.rate_limit_bps);
        self.persisted.rate_limit_bps = normalized_rate;
        self.fgs_suppressed = false;
        if self.engine.is_some() {
            if clear_pause {
                self.persisted.user_paused = false;
            }
            self.persisted.active = true;
            self.record_event("start requested for an existing engine");
            self.refresh_network().await;
            self.reconcile_engine().await;
            self.persist_state();
            self.ensure_foreground().await;
            self.refresh_notification(true).await;
            return Ok(());
        }
        let Some(paths) = self.paths.clone() else {
            return Err(hello_error("not_ready"));
        };
        let requested_url = match url {
            Some(raw) => Some(validate_torrent_url(&raw)?),
            None => self
                .persisted
                .torrent_url
                .clone()
                .or_else(|| {
                    let launch = self.launch.url.trim();
                    (!launch.is_empty()).then(|| launch.to_owned())
                })
                .map(|raw| validate_torrent_url(&raw))
                .transpose()?,
        };
        if requested_url.as_deref() != self.persisted.torrent_url.as_deref() {
            let removed = match clear_directory(&paths.session) {
                Ok(removed) => removed,
                Err(error) => {
                    self.record_event(format!("session cleanup failed: {error}"));
                    return Err(hello_error("session_cleanup_failed"));
                }
            };
            if removed > 0 {
                self.record_event(format!(
                    "cleared {removed} persisted session entries for a new torrent URL"
                ));
            }
        }
        let downloads_dir =
            path_to_string(&paths.downloads).ok_or_else(|| hello_error("invalid_path"))?;
        let session_result = self.create_session(&paths, normalized_rate).await;
        let session = match session_result {
            Ok(session) => session,
            Err(detail) => {
                self.record_event(format!("session creation failed: {detail}"));
                return Err(hello_error("session_failed"));
            }
        };
        let result = self
            .attach_torrent(session, downloads_dir, requested_url, clear_pause)
            .await;
        if let Err(error) = result {
            self.record_event(format!("start failed: {error}"));
            self.lifecycle_error = Some(error.clone());
            return Err(error);
        }
        self.lifecycle_error = None;
        self.record_event(format!("rate_limit_bps={normalized_rate:?}"));
        if self.platform.is_android() {
            self.refresh_network().await;
        }
        self.reconcile_engine().await;
        self.persist_state();
        self.ensure_foreground().await;
        self.refresh_notification(true).await;
        Ok(())
    }

    async fn create_session(
        &self,
        paths: &HelloPaths,
        rate_limit_bps: Option<u32>,
    ) -> Result<Arc<Session>, String> {
        let options = SessionOptions {
            dht: None,
            disable_local_service_discovery: true,
            fastresume: true,
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(paths.session.clone()),
            }),
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
                enable_upnp_port_forwarding: false,
                ..Default::default()
            }),
            ratelimits: LimitsConfig {
                download_bps: rate_limit_bps.and_then(NonZeroU32::new),
                upload_bps: None,
            },
            ..Default::default()
        };
        Session::new_with_opts(paths.downloads.clone(), options)
            .await
            .map_err(|error| format!("{error:#}"))
    }

    async fn attach_torrent(
        &mut self,
        session: Arc<Session>,
        downloads_dir: String,
        requested_url: Option<String>,
        clear_pause: bool,
    ) -> Result<(), AppError> {
        let mut restored: Vec<TorrentHandle> =
            session.with_torrents(|iter| iter.map(|(_, handle)| handle.clone()).collect());
        let (handle, restored_from_persistence, source_url) = if let Some(handle) = restored.pop() {
            if !restored.is_empty() {
                session.stop().await;
                return Err(hello_error("multiple_torrents"));
            }
            self.record_event("restored torrent from session persistence");
            let source_url = requested_url.or_else(|| self.persisted.torrent_url.clone());
            (handle, true, source_url)
        } else {
            let Some(url) = requested_url else {
                session.stop().await;
                return Err(hello_error("no_url"));
            };
            let add_options = AddTorrentOptions {
                output_folder: Some(downloads_dir),
                overwrite: true,
                force_tracker_interval: Some(TRACKER_REFRESH_INTERVAL),
                ..Default::default()
            };
            let response = match session
                .add_torrent(AddTorrent::from_url(url.clone()), Some(add_options))
                .await
            {
                Ok(response) => response,
                Err(error) => {
                    session.stop().await;
                    self.record_event(format!("adding the torrent failed: {error:#}"));
                    return Err(hello_error("add_failed").with_detail("rule", "add_torrent"));
                }
            };
            let handle = match response {
                AddTorrentResponse::Added(_, handle)
                | AddTorrentResponse::AlreadyManaged(_, handle) => handle,
                AddTorrentResponse::ListOnly(_) => {
                    session.stop().await;
                    self.record_event("adding the torrent returned a list-only response");
                    return Err(hello_error("add_failed").with_detail("rule", "list_only"));
                }
            };
            self.record_event(format!("added torrent from {url}"));
            (handle, false, Some(url))
        };
        self.persisted.torrent_url.clone_from(&source_url);
        self.persisted.active = true;
        if !restored_from_persistence || clear_pause {
            self.persisted.user_paused = false;
        }
        self.restored_from_persistence = restored_from_persistence;
        self.engine = Some(HelloEngine {
            session,
            handle,
            source_url,
        });
        self.bps_updated_at = None;
        self.last_bps = 0;
        self.record_event(if restored_from_persistence {
            "engine started (restored from persistence)"
        } else {
            "engine started (fresh add)"
        });
        Ok(())
    }

    async fn pause_inner(&mut self) -> Result<(), AppError> {
        if self.engine.is_none() {
            return Err(hello_error("not_running"));
        }
        self.persisted.user_paused = true;
        self.record_event("pause requested");
        self.reconcile_engine().await;
        self.persist_state();
        self.refresh_notification(true).await;
        Ok(())
    }

    async fn resume_inner(&mut self) -> Result<(), AppError> {
        if self.engine.is_none() {
            return self.start_inner(None, None, true).await;
        }
        self.persisted.user_paused = false;
        self.persisted.active = true;
        self.fgs_suppressed = false;
        self.record_event("resume requested");
        self.refresh_network().await;
        self.reconcile_engine().await;
        self.persist_state();
        self.ensure_foreground().await;
        self.refresh_notification(true).await;
        Ok(())
    }

    async fn stop_inner(&mut self) -> Result<(), AppError> {
        self.persisted.active = false;
        self.persisted.user_paused = false;
        self.record_event("stop requested");
        if let Some(engine) = self.engine.take() {
            engine.session.stop().await;
            self.record_event("engine session stopped");
        }
        self.restored_from_persistence = false;
        self.last_bps = 0;
        self.bps_updated_at = None;
        self.persist_state();
        if self.platform.is_android() {
            match self.platform.stop_foreground().await {
                Ok(state) => {
                    self.last_action_seq = state.action_seq;
                    self.service = state;
                }
                Err(error) => {
                    self.record_event(format!("stop foreground failed: {error}"));
                }
            }
        }
        self.fgs_start_pending = false;
        self.last_notification = None;
        Ok(())
    }

    async fn set_wifi_only_inner(&mut self, enabled: bool) -> Result<(), AppError> {
        if !self.platform.is_android() {
            return Err(hello_error("unsupported"));
        }
        self.persisted.wifi_only = enabled;
        self.record_event(format!("wifi-only set to {enabled}"));
        self.refresh_network().await;
        self.reconcile_engine().await;
        self.persist_state();
        self.refresh_notification(true).await;
        Ok(())
    }

    async fn refresh(&mut self) {
        if self.platform.is_android() {
            match self.platform.permission_states().await {
                Ok(mut states) => {
                    normalize_permissions(&mut states, self.device.as_ref());
                    self.permissions = Some(states);
                }
                Err(error) => self.record_event(format!("permission states unavailable: {error}")),
            }
        }
        self.refresh_network().await;
        self.reconcile_engine().await;
        self.refresh_notification(true).await;
    }
}

type SharedState<'a> = State<'a, Arc<HelloState>>;

async fn lock<'a>(state: &'a SharedState<'_>) -> tokio::sync::MutexGuard<'a, HelloInner> {
    state.inner.lock().await
}

#[tauri::command]
pub async fn hello_get_status(state: SharedState<'_>) -> Result<HelloStatus, AppError> {
    Ok(lock(&state).await.status())
}

#[tauri::command]
pub async fn hello_start(
    state: SharedState<'_>,
    url: Option<String>,
    rate_limit_bps: Option<u32>,
) -> Result<HelloStatus, AppError> {
    let mut inner = lock(&state).await;
    inner.start_inner(url, rate_limit_bps, true).await?;
    Ok(inner.status())
}

#[tauri::command]
pub async fn hello_pause(state: SharedState<'_>) -> Result<HelloStatus, AppError> {
    let mut inner = lock(&state).await;
    inner.pause_inner().await?;
    Ok(inner.status())
}

#[tauri::command]
pub async fn hello_resume(state: SharedState<'_>) -> Result<HelloStatus, AppError> {
    let mut inner = lock(&state).await;
    inner.resume_inner().await?;
    Ok(inner.status())
}

#[tauri::command]
pub async fn hello_stop(state: SharedState<'_>) -> Result<HelloStatus, AppError> {
    let mut inner = lock(&state).await;
    inner.stop_inner().await?;
    Ok(inner.status())
}

#[tauri::command]
pub async fn hello_set_wifi_only(
    state: SharedState<'_>,
    enabled: bool,
) -> Result<HelloStatus, AppError> {
    let mut inner = lock(&state).await;
    inner.set_wifi_only_inner(enabled).await?;
    Ok(inner.status())
}

#[tauri::command]
pub async fn hello_refresh(state: SharedState<'_>) -> Result<HelloStatus, AppError> {
    let mut inner = lock(&state).await;
    inner.refresh().await;
    Ok(inner.status())
}

#[tauri::command]
pub async fn hello_get_launch_config(state: SharedState<'_>) -> Result<LaunchConfig, AppError> {
    Ok(lock(&state).await.launch.clone())
}

#[tauri::command]
pub async fn hello_storage_info(state: SharedState<'_>) -> Result<StorageInfo, AppError> {
    let inner = lock(&state).await;
    inner
        .storage
        .clone()
        .ok_or_else(|| hello_error("not_ready"))
}

#[tauri::command]
pub async fn hello_network_status(state: SharedState<'_>) -> Result<NetworkStatus, AppError> {
    let mut inner = lock(&state).await;
    if !inner.platform.is_android() {
        return Err(hello_error("unsupported"));
    }
    inner.refresh_network().await;
    inner
        .network
        .clone()
        .ok_or_else(|| hello_error("network_unavailable"))
}

#[tauri::command]
pub async fn hello_permission_states(state: SharedState<'_>) -> Result<PermissionStates, AppError> {
    let mut inner = lock(&state).await;
    if !inner.platform.is_android() {
        return Err(hello_error("unsupported"));
    }
    let mut states = inner
        .platform
        .permission_states()
        .await
        .map_err(|error| platform_error("permission_states", &error))?;
    normalize_permissions(&mut states, inner.device.as_ref());
    inner.permissions = Some(states.clone());
    Ok(states)
}

#[tauri::command]
pub async fn hello_request_notifications(
    state: SharedState<'_>,
) -> Result<PermissionStates, AppError> {
    let mut inner = lock(&state).await;
    if !inner.platform.is_android() {
        return Err(hello_error("unsupported"));
    }
    let mut states = inner
        .platform
        .request_permissions(&["postNotification"])
        .await
        .map_err(|error| platform_error("notification_permission", &error))?;
    normalize_permissions(&mut states, inner.device.as_ref());
    inner.permissions = Some(states.clone());
    inner.record_event(format!(
        "notification permission request finished: {:?}",
        states.post_notification
    ));
    Ok(states)
}

#[tauri::command]
pub async fn hello_request_local_network(
    state: SharedState<'_>,
) -> Result<PermissionStates, AppError> {
    let mut inner = lock(&state).await;
    if !inner.platform.is_android() {
        return Err(hello_error("unsupported"));
    }
    let api_level = inner.device.as_ref().map_or(0, |device| device.api_level);
    if api_level > 0 && api_level < 37 {
        return Err(hello_error("not_applicable").with_detail("api_level", api_level.to_string()));
    }
    let mut states = inner
        .platform
        .request_permissions(&["localNetwork"])
        .await
        .map_err(|error| platform_error("local_network_permission", &error))?;
    normalize_permissions(&mut states, inner.device.as_ref());
    inner.permissions = Some(states.clone());
    inner.record_event(format!(
        "local network permission request finished: {:?}",
        states.local_network
    ));
    Ok(states)
}

#[cfg(test)]
mod tests {
    use librqbit::TorrentStatsState;
    use tauri_plugin_platform_android::{DeviceInfo, PermissionState, PermissionStates};

    use super::{format_size, normalize_permissions, torrent_state_name, validate_torrent_url};

    #[test]
    fn formats_sizes_without_floating_point() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1 KiB");
        assert_eq!(format_size(1024 * 1024), "1.0 MiB");
        assert_eq!(format_size(2 * 1024 * 1024 + 512 * 1024), "2.5 MiB");
        assert_eq!(format_size(3 * 1024 * 1024 * 1024), "3.00 GiB");
    }

    #[test]
    fn validates_http_and_https_urls_only() {
        assert_eq!(
            validate_torrent_url(" http://10.0.2.2:8080/hello.torrent ")
                .as_deref()
                .map_err(|error| error.code.as_str()),
            Ok("http://10.0.2.2:8080/hello.torrent" as &str)
        );
        assert!(validate_torrent_url("https://example.invalid/hello.torrent").is_ok());
        assert_eq!(
            validate_torrent_url("magnet:?xt=urn:btih:abc")
                .as_deref()
                .map_err(|error| error.code.as_str()),
            Err("unsupported_scheme")
        );
        assert_eq!(
            validate_torrent_url("file:///etc/passwd")
                .as_deref()
                .map_err(|error| error.code.as_str()),
            Err("unsupported_scheme")
        );
        assert_eq!(
            validate_torrent_url("http://host/with space")
                .as_deref()
                .map_err(|error| error.code.as_str()),
            Err("invalid_url")
        );
        assert_eq!(
            validate_torrent_url("")
                .as_deref()
                .map_err(|error| error.code.as_str()),
            Err("invalid_url")
        );
    }

    #[test]
    fn validation_errors_carry_message_keys_and_token_details() {
        let error = validate_torrent_url("").expect_err("empty URL is rejected");
        assert_eq!(error.code, "invalid_url");
        assert_eq!(error.message_key, "error.hello.invalid_url");
        assert_eq!(error.details.get("field").map(String::as_str), Some("url"));
        assert_eq!(error.details.get("rule").map(String::as_str), Some("empty"));

        let error = validate_torrent_url("magnet:?xt=urn:btih:abc").expect_err("bad scheme");
        assert_eq!(error.code, "unsupported_scheme");
        assert_eq!(error.message_key, "error.hello.unsupported_scheme");
        assert_eq!(
            error.details.get("scheme").map(String::as_str),
            Some("magnet")
        );
    }

    #[test]
    fn names_every_torrent_state() {
        assert_eq!(torrent_state_name(TorrentStatsState::Live), "live");
        assert_eq!(torrent_state_name(TorrentStatsState::Paused), "paused");
        assert_eq!(
            torrent_state_name(TorrentStatsState::Initializing { paused: false }),
            "initializing"
        );
        assert_eq!(
            torrent_state_name(TorrentStatsState::Initializing { paused: true }),
            "initializing_paused"
        );
    }

    #[test]
    fn local_network_permission_is_not_applicable_before_api_37() {
        let mut states = PermissionStates {
            post_notification: PermissionState::Granted,
            local_network: PermissionState::Prompt,
        };
        let device_36 = DeviceInfo {
            api_level: 36,
            ..DeviceInfo::default()
        };
        normalize_permissions(&mut states, Some(&device_36));
        assert_eq!(states.post_notification, PermissionState::Granted);
        assert_eq!(states.local_network, PermissionState::Unknown);

        let mut states = PermissionStates {
            post_notification: PermissionState::Granted,
            local_network: PermissionState::Prompt,
        };
        let device_37 = DeviceInfo {
            api_level: 37,
            ..DeviceInfo::default()
        };
        normalize_permissions(&mut states, Some(&device_37));
        assert_eq!(states.local_network, PermissionState::Prompt);
    }
}
