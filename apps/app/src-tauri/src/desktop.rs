//! Desktop shell integration for the Tauri app.
//!
//! The headless core emits completion requests and leaves OS integration to
//! the shell. This module owns that shell-side state without depending on
//! Tauri on Android: OS actions sit behind narrow seam traits
//! ([`AutostartController`], [`Notifier`], [`TrayController`], [`ActionRunner`])
//! that the desktop platform layer installs at startup and tests replace with
//! fakes. It also handles external sources opened through the OS (`magnet:`
//! links and `.torrent` file associations), which arrive as untrusted
//! arguments and are validated before reaching the UI.

use std::collections::VecDeque;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use swarm_core::{
    AppSettings, CompletionActions, Core, CoreEvent, DesktopSettings, ProgramAction,
    TorrentSnapshot,
};
use swarm_domain::{AppError, InfoHash};
use swarm_ipc::desktop::{
    CODE_DESKTOP_AUTOSTART_FAILED, ExternalSourceDto, ExternalSourceEvent,
    MAX_NOTIFICATION_RENDERED_CHARS, MESSAGE_DESKTOP_AUTOSTART_FAILED, ShellLabelsDto,
    render_notification, validate_shell_labels,
};
use swarm_ipc::torrent::core_error;
use swarm_ipc::{EventEnvelope, MAX_TORRENT_FILE_DTO_BYTES};
use tauri::Url;
use tauri::ipc::Channel;
use tauri_plugin_platform_android::ExternalIntent;
use tokio::sync::{Mutex as AsyncMutex, mpsc, watch};
use tracing::{debug, info, warn};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) mod platform;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub(crate) mod updater;

/// Maximum completion notifications held while the UI has not supplied shell
/// labels yet; newer notifications are dropped when the queue is full.
const NOTIFICATION_QUEUE_CAPACITY: usize = 16;
/// Maximum external sources queued before the UI subscribes or while its
/// channel is closed; newer sources are dropped when the queue is full.
const EXTERNAL_QUEUE_CAPACITY: usize = 32;
/// Bounded capacity of the external `.torrent` path handoff channel.
const EXTERNAL_CHANNEL_CAPACITY: usize = 8;

/// Shell-side failure carrying a short machine token (never prose or paths).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopError(&'static str);

impl DesktopError {
    /// Creates a failure with the given machine rule token.
    #[must_use]
    pub const fn new(rule: &'static str) -> Self {
        Self(rule)
    }

    /// Returns the machine rule token.
    #[must_use]
    pub const fn rule(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for DesktopError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "desktop integration failed: {}", self.0)
    }
}

impl std::error::Error for DesktopError {}

/// Manages the OS login-item registration for the application.
pub trait AutostartController: Send + Sync {
    /// Enables launch at login.
    fn enable(&self) -> Result<(), DesktopError>;
    /// Disables launch at login.
    fn disable(&self) -> Result<(), DesktopError>;
    /// Reports whether launch at login is currently enabled.
    fn is_enabled(&self) -> Result<bool, DesktopError>;
}

/// Shows OS notifications.
pub trait Notifier: Send + Sync {
    /// Shows one notification with the given title and body.
    fn notify(&self, title: &str, body: &str) -> Result<(), DesktopError>;
}

/// Applies localized labels to the tray icon and menu.
///
/// Implementations may run on a blocking worker thread; they must not assume
/// they are called on the main thread.
pub trait TrayController: Send + Sync {
    /// Creates or updates the tray surface with the given labels.
    fn apply_labels(&self, labels: &ShellLabelsDto) -> Result<(), DesktopError>;
}

/// Performs completion actions in the operating system.
pub trait ActionRunner: Send + Sync {
    /// Opens the folder containing a completed torrent.
    fn open_folder(&self, folder: &Path) -> Result<(), DesktopError>;
    /// Launches the configured program with its argument vector.
    fn run_program(&self, action: &ProgramAction) -> Result<(), DesktopError>;
}

/// OS integration seams installed by the platform layer or by tests.
#[derive(Clone, Default)]
pub struct DesktopSeams {
    /// Login-item controller; `None` when the platform has no desktop shell.
    pub autostart: Option<Arc<dyn AutostartController>>,
    /// OS notification controller.
    pub notifier: Option<Arc<dyn Notifier>>,
    /// Tray controller.
    pub tray: Option<Arc<dyn TrayController>>,
    /// Completion action runner.
    pub actions: Option<Arc<dyn ActionRunner>>,
}

struct NotificationState {
    labels: Option<ShellLabelsDto>,
    pending: VecDeque<String>,
}

impl NotificationState {
    const fn new() -> Self {
        Self {
            labels: None,
            pending: VecDeque::new(),
        }
    }

    fn store_labels(&mut self, labels: Option<ShellLabelsDto>) {
        self.labels = labels;
    }

    fn labels(&self) -> Option<ShellLabelsDto> {
        self.labels.clone()
    }

    fn queue(&mut self, name: String) {
        if self.pending.len() >= NOTIFICATION_QUEUE_CAPACITY {
            warn!(
                capacity = NOTIFICATION_QUEUE_CAPACITY,
                "completion notification queue full; dropping notification"
            );
            return;
        }
        self.pending.push_back(name);
    }
}

struct ExternalHub {
    pending: VecDeque<ExternalSourceDto>,
    subscriber: Option<Channel<EventEnvelope<ExternalSourceEvent>>>,
    next_seq: u64,
}

impl ExternalHub {
    fn new() -> Self {
        Self {
            pending: VecDeque::new(),
            subscriber: None,
            next_seq: 1,
        }
    }

    fn subscribe(
        &mut self,
        channel: Channel<EventEnvelope<ExternalSourceEvent>>,
    ) -> Result<(), AppError> {
        let pending: Vec<ExternalSourceDto> = self.pending.iter().cloned().collect();
        let envelope = EventEnvelope::new(
            1,
            current_time_ms(),
            ExternalSourceEvent::Snapshot { pending },
        );
        channel
            .send(envelope)
            .map_err(|_| AppError::internal("channel_send"))?;
        self.pending.clear();
        self.next_seq = 2;
        self.subscriber = Some(channel);
        Ok(())
    }

    fn publish(&mut self, source: ExternalSourceDto) {
        if let Some(channel) = self.subscriber.clone() {
            let seq = self.next_seq;
            let envelope = EventEnvelope::new(
                seq,
                current_time_ms(),
                ExternalSourceEvent::Source {
                    source: source.clone(),
                },
            );
            if channel.send(envelope).is_ok() {
                self.next_seq = seq.saturating_add(1);
                return;
            }
            warn!("external source channel closed; queueing source until the UI resubscribes");
            self.subscriber = None;
            self.next_seq = 1;
        }
        if self.pending.len() >= EXTERNAL_QUEUE_CAPACITY {
            warn!(
                capacity = EXTERNAL_QUEUE_CAPACITY,
                "external source queue full; dropping source"
            );
            return;
        }
        self.pending.push_back(source);
    }

    fn ingest_intents(&mut self, intents: &[ExternalIntent]) {
        for intent in intents {
            match external_intent_source(intent) {
                Ok(source) => self.publish(source),
                Err(rule) => warn!(
                    operation = "external_intent",
                    rule, "ignoring external intent"
                ),
            }
        }
    }
}

struct ShellShared {
    core: Arc<Core>,
    seams: RwLock<DesktopSeams>,
    notifications: Mutex<NotificationState>,
    hub: Mutex<ExternalHub>,
    external_tx: mpsc::Sender<PathBuf>,
    external_rx: Mutex<Option<mpsc::Receiver<PathBuf>>>,
    workers: Mutex<Vec<tauri::async_runtime::JoinHandle<()>>>,
    workers_started: AtomicBool,
}

impl ShellShared {
    fn new(core: Arc<Core>) -> Self {
        let (external_tx, external_rx) = mpsc::channel(EXTERNAL_CHANNEL_CAPACITY);
        Self {
            core,
            seams: RwLock::new(DesktopSeams::default()),
            notifications: Mutex::new(NotificationState::new()),
            hub: Mutex::new(ExternalHub::new()),
            external_tx,
            external_rx: Mutex::new(Some(external_rx)),
            workers: Mutex::new(Vec::new()),
            workers_started: AtomicBool::new(false),
        }
    }

    fn autostart(&self) -> Option<Arc<dyn AutostartController>> {
        self.seams
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .autostart
            .clone()
    }

    fn notifier(&self) -> Option<Arc<dyn Notifier>> {
        self.seams
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .notifier
            .clone()
    }

    fn tray(&self) -> Option<Arc<dyn TrayController>> {
        self.seams
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .tray
            .clone()
    }

    fn actions(&self) -> Option<Arc<dyn ActionRunner>> {
        self.seams
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .actions
            .clone()
    }

    fn publish_source(&self, source: ExternalSourceDto) {
        let mut hub = self.hub.lock().unwrap_or_else(PoisonError::into_inner);
        hub.publish(source);
    }

    fn submit_torrent_path(&self, path: PathBuf) {
        if let Err(error) = self.external_tx.try_send(path) {
            match error {
                mpsc::error::TrySendError::Full(_) => {
                    warn!("external source queue full; dropping opened file");
                }
                mpsc::error::TrySendError::Closed(_) => {
                    warn!("external source worker unavailable; dropping opened file");
                }
            }
        }
    }
}

/// Shell-side desktop integration state owned by [`crate::state::AppState`].
///
/// Owns the completion action worker, the external-source hub, the cached
/// desktop preferences, and the autostart reconciliation lock. Seams are
/// installed after construction so tests and non-desktop platforms can run
/// without any OS surface.
pub struct ShellDesktop {
    shared: Arc<ShellShared>,
    tray_ready: AtomicBool,
    quitting: AtomicBool,
    settings: RwLock<DesktopSettings>,
    settings_lock: AsyncMutex<()>,
    cancel_tx: watch::Sender<bool>,
}

impl ShellDesktop {
    /// Creates shell integration state around a running core.
    #[must_use]
    pub fn new(core: Arc<Core>, settings: DesktopSettings) -> Self {
        let (cancel_tx, _cancel_rx) = watch::channel(false);
        Self {
            shared: Arc::new(ShellShared::new(core)),
            tray_ready: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
            settings: RwLock::new(settings),
            settings_lock: AsyncMutex::new(()),
            cancel_tx,
        }
    }

    /// Installs OS seams. Must not touch tray/menu APIs on the main thread;
    /// the platform tray controller builds lazily from its blocking worker.
    pub fn install_seams(&self, seams: DesktopSeams) {
        *self
            .shared
            .seams
            .write()
            .unwrap_or_else(PoisonError::into_inner) = seams;
    }

    /// Starts the completion and external-source workers once.
    pub fn start_workers(&self) {
        if self.shared.workers_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let cancel = self.cancel_tx.subscribe();
        spawn_completion_worker(&self.shared, cancel.clone());
        spawn_external_worker(&self.shared, cancel);
    }

    /// Signals and joins the background workers. Safe to call more than once.
    pub async fn shutdown(&self) {
        self.cancel_tx.send_replace(true);
        let handles = {
            let mut workers = self
                .shared
                .workers
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *workers)
        };
        for handle in handles {
            if handle.await.is_err() {
                warn!(rule = "join_failed", "desktop worker task failed to join");
            }
        }
    }

    /// Reconciles the OS login-item registration and persists desktop
    /// preferences.
    ///
    /// When `start_on_login` changes, the OS registration is updated first and
    /// reverted if persisting the settings fails.
    ///
    /// # Errors
    ///
    /// Returns `desktop_autostart_failed` with a `rule` detail when the OS
    /// registration cannot be updated, or the core persistence envelope.
    pub async fn set_settings(&self, settings: DesktopSettings) -> Result<AppSettings, AppError> {
        let _guard = self.settings_lock.lock().await;
        let prior = *self.settings.read().unwrap_or_else(PoisonError::into_inner);
        let mut previous_autostart: Option<bool> = None;
        if settings.start_on_login != prior.start_on_login {
            let Some(controller) = self.shared.autostart() else {
                return Err(autostart_error("unavailable"));
            };
            let desired = settings.start_on_login;
            let result = tauri::async_runtime::spawn_blocking(move || {
                apply_autostart(controller.as_ref(), desired)
            })
            .await
            .map_err(|_| autostart_error("blocking_failed"))?;
            previous_autostart = result.map_err(|error| autostart_error(error.rule()))?;
        }
        let persisted = match self.shared.core.set_desktop_settings(settings).await {
            Ok(persisted) => persisted,
            Err(error) => {
                if let Some(previous) = previous_autostart
                    && let Some(controller) = self.shared.autostart()
                {
                    let revert = tauri::async_runtime::spawn_blocking(move || {
                        apply_autostart(controller.as_ref(), previous)
                    })
                    .await;
                    match revert {
                        Ok(Ok(_)) => {}
                        Ok(Err(error)) => {
                            warn!(rule = error.rule(), "autostart rollback failed");
                        }
                        Err(_) => {
                            warn!(rule = "blocking_failed", "autostart rollback task failed");
                        }
                    }
                }
                return Err(core_error(&error));
            }
        };
        *self
            .settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = settings;
        Ok(persisted)
    }

    /// Applies the persisted `start_on_login` preference at startup without
    /// failing startup when the OS registration cannot be read or updated.
    pub async fn sync_autostart(&self) {
        let Some(controller) = self.shared.autostart() else {
            return;
        };
        let _guard = self.settings_lock.lock().await;
        let desired = self
            .settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .start_on_login;
        let result = tauri::async_runtime::spawn_blocking(move || {
            apply_autostart(controller.as_ref(), desired)
        })
        .await;
        match result {
            Ok(Ok(Some(previous))) => {
                info!(previous, desired, "reconciled start-on-login registration");
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => {
                warn!(rule = error.rule(), "start-on-login reconciliation failed");
            }
            Err(_) => {
                warn!(
                    rule = "blocking_failed",
                    "start-on-login reconciliation task failed"
                );
            }
        }
    }

    /// Validates and applies localized shell labels, then flushes completion
    /// notifications queued before labels were available.
    ///
    /// # Errors
    ///
    /// Returns the validation envelope when a label is empty, over-long, or
    /// contains control characters.
    pub async fn set_labels(&self, labels: ShellLabelsDto) -> Result<(), AppError> {
        validate_shell_labels(&labels)?;
        let tray = self.shared.tray();
        let applied = if let Some(tray) = tray {
            let labels_for_tray = labels.clone();
            let result =
                tauri::async_runtime::spawn_blocking(move || tray.apply_labels(&labels_for_tray))
                    .await;
            match result {
                Ok(Ok(())) => true,
                Ok(Err(error)) => {
                    warn!(rule = error.rule(), "tray label update failed");
                    false
                }
                Err(_) => {
                    warn!(rule = "blocking_failed", "tray label update task failed");
                    false
                }
            }
        } else {
            debug!("tray labels received without a desktop tray controller");
            false
        };
        self.tray_ready.store(applied, Ordering::Release);
        flush_notifications(&self.shared.notifications, self.shared.notifier(), &labels).await;
        Ok(())
    }

    /// Subscribes the UI to external sources: sends a snapshot of pending
    /// sources on the channel and forwards future ones.
    ///
    /// # Errors
    ///
    /// Returns an `internal` envelope with operation `channel_send` when the
    /// snapshot cannot be delivered; the pending queue is left untouched.
    pub fn subscribe_external(
        &self,
        channel: Channel<EventEnvelope<ExternalSourceEvent>>,
    ) -> Result<(), AppError> {
        let mut hub = self
            .shared
            .hub
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        hub.subscribe(channel)
    }

    /// Ingests external launch arguments, resolving relative paths against
    /// the process working directory.
    pub fn ingest_external_args(&self, args: &[String]) {
        let cwd = std::env::current_dir().ok();
        self.ingest_external_args_with_cwd(args, cwd.as_deref());
    }

    /// Ingests external launch arguments, resolving relative paths against
    /// `cwd` (the first instance's working directory when forwarded by
    /// another instance).
    pub fn ingest_external_args_with_cwd(&self, args: &[String], cwd: Option<&Path>) {
        for arg in args {
            match parse_external_arg(arg, cwd) {
                Ok(ExternalInput::Source(source)) => self.shared.publish_source(source),
                Ok(ExternalInput::TorrentPath(path)) => self.shared.submit_torrent_path(path),
                Err(rule) => warn!(rule, "ignoring external launch argument"),
            }
        }
    }

    /// Ingests URLs delivered by the OS deep-link handler.
    pub fn ingest_external_urls(&self, urls: &[Url]) {
        for url in urls {
            match parse_external_url(url) {
                Ok(ExternalInput::Source(source)) => self.shared.publish_source(source),
                Ok(ExternalInput::TorrentPath(path)) => self.shared.submit_torrent_path(path),
                Err(rule) => warn!(rule, "ignoring external URL"),
            }
        }
    }

    /// Ingests external sources delivered through Android intents.
    ///
    /// Android `magnet:` links, shared magnet text and shared `.torrent` files
    /// are validated here exactly like desktop deep links and file
    /// associations before they enter the external-source queue the UI
    /// subscribes to. Rejected intents are dropped and logged with a stable
    /// rule token; their text is never logged.
    pub fn ingest_external_intents(&self, intents: &[ExternalIntent]) {
        let mut hub = self
            .shared
            .hub
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        hub.ingest_intents(intents);
    }

    /// Marks the application as quitting so close requests exit instead of
    /// hiding to the tray.
    pub fn mark_quitting(&self) {
        self.quitting.store(true, Ordering::Release);
    }

    /// Returns whether a main-window close request should hide to the tray.
    #[must_use]
    pub fn should_hide_on_close(&self) -> bool {
        !self.quitting.load(Ordering::Acquire)
            && self.tray_ready.load(Ordering::Acquire)
            && self
                .settings
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .hide_to_tray_on_close
    }
}

fn spawn_completion_worker(shared: &Arc<ShellShared>, cancel: watch::Receiver<bool>) {
    let mut events = shared.core.subscribe();
    let worker_shared = Arc::clone(shared);
    let handle = tauri::async_runtime::spawn(async move {
        let mut cancel = cancel;
        loop {
            tokio::select! {
                changed = cancel.changed() => {
                    match changed {
                        Ok(()) => {
                            if *cancel.borrow() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                event = events.recv() => {
                    match event {
                        Ok(CoreEvent::TorrentCompleted { info_hash, actions, .. }) => {
                            handle_completed(&worker_shared, info_hash, actions).await;
                        }
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            warn!(skipped, "completion worker lagged behind core events");
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });
    shared
        .workers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(handle);
}

fn spawn_external_worker(shared: &Arc<ShellShared>, cancel: watch::Receiver<bool>) {
    let Some(mut receiver) = shared
        .external_rx
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    else {
        return;
    };
    let worker_shared = Arc::clone(shared);
    let handle = tauri::async_runtime::spawn(async move {
        let mut cancel = cancel;
        loop {
            tokio::select! {
                changed = cancel.changed() => {
                    match changed {
                        Ok(()) => {
                            if *cancel.borrow() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                path = receiver.recv() => {
                    let Some(path) = path else {
                        break;
                    };
                    let result = tauri::async_runtime::spawn_blocking(move || {
                        read_torrent_path(&path)
                    })
                    .await;
                    match result {
                        Ok(Ok(source)) => worker_shared.publish_source(source),
                        Ok(Err(rule)) => warn!(rule, "opened torrent file rejected"),
                        Err(_) => {
                            warn!(rule = "blocking_failed", "torrent file read task failed");
                        }
                    }
                }
            }
        }
    });
    shared
        .workers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(handle);
}

async fn handle_completed(shared: &ShellShared, info_hash: InfoHash, actions: CompletionActions) {
    if let Ok(snapshot) = shared.core.snapshot(info_hash).await {
        perform_completion_actions(shared, &snapshot, &actions).await;
    } else {
        warn!("completion snapshot unavailable; skipping completion actions");
    }
}

async fn perform_completion_actions(
    shared: &ShellShared,
    snapshot: &TorrentSnapshot,
    actions: &CompletionActions,
) {
    if actions.notify {
        dispatch_notification(
            &shared.notifications,
            shared.notifier(),
            snapshot.name.clone(),
        )
        .await;
    }
    if !actions.open_folder && actions.run_program.is_none() {
        return;
    }
    let Some(runner) = shared.actions() else {
        debug!("completion actions skipped: action runner unavailable");
        return;
    };
    let folder = snapshot.output_folder.clone();
    let open_folder = actions.open_folder;
    let program = actions.run_program.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        if open_folder && let Err(error) = runner.open_folder(&folder) {
            warn!(rule = error.rule(), "completion open-folder action failed");
        }
        if let Some(action) = program.as_ref()
            && let Err(error) = runner.run_program(action)
        {
            warn!(rule = error.rule(), "completion run-program action failed");
        }
    })
    .await;
    if result.is_err() {
        warn!(rule = "blocking_failed", "completion actions task failed");
    }
}

async fn dispatch_notification(
    state: &Mutex<NotificationState>,
    notifier: Option<Arc<dyn Notifier>>,
    name: String,
) {
    let Some(notifier) = notifier else {
        debug!("completion notification skipped: notifier unavailable");
        return;
    };
    let safe_name = sanitize_notification_name(&name);
    let labels = {
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(labels) = state.labels() {
            Some(labels)
        } else {
            state.queue(safe_name.clone());
            None
        }
    };
    let Some(labels) = labels else {
        return;
    };
    deliver_notifications(notifier, labels, vec![safe_name]).await;
}

async fn flush_notifications(
    state: &Mutex<NotificationState>,
    notifier: Option<Arc<dyn Notifier>>,
    labels: &ShellLabelsDto,
) {
    let pending: Vec<String> = {
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        state.store_labels(Some(labels.clone()));
        state.pending.drain(..).collect()
    };
    if pending.is_empty() {
        return;
    }
    let Some(notifier) = notifier else {
        debug!("pending notifications dropped: notifier unavailable");
        return;
    };
    deliver_notifications(notifier, labels.clone(), pending).await;
}

async fn deliver_notifications(
    notifier: Arc<dyn Notifier>,
    labels: ShellLabelsDto,
    names: Vec<String>,
) {
    let title_template = labels.notification_title;
    let body_template = labels.notification_body;
    let result = tauri::async_runtime::spawn_blocking(move || {
        for name in names {
            let title = render_notification(&title_template, &name);
            let body = render_notification(&body_template, &name);
            if let Err(error) = notifier.notify(&title, &body) {
                warn!(rule = error.rule(), "completion notification failed");
            }
        }
    })
    .await;
    if result.is_err() {
        warn!(
            rule = "blocking_failed",
            "completion notification task failed"
        );
    }
}

fn sanitize_notification_name(name: &str) -> String {
    name.chars()
        .filter(|character| !character.is_control())
        .take(MAX_NOTIFICATION_RENDERED_CHARS)
        .collect()
}

fn autostart_error(rule: &'static str) -> AppError {
    AppError::new(
        CODE_DESKTOP_AUTOSTART_FAILED,
        MESSAGE_DESKTOP_AUTOSTART_FAILED,
    )
    .with_detail("rule", rule)
}

fn apply_autostart(
    controller: &dyn AutostartController,
    desired: bool,
) -> Result<Option<bool>, DesktopError> {
    let current = controller.is_enabled()?;
    if current == desired {
        return Ok(None);
    }
    if desired {
        controller.enable()?;
    } else {
        controller.disable()?;
    }
    Ok(Some(current))
}

#[derive(Debug)]
enum ExternalInput {
    Source(ExternalSourceDto),
    TorrentPath(PathBuf),
}

/// Splits `scheme:rest` when the prefix is a valid URI scheme of at least two
/// characters, so Windows drive letters (`C:...`) remain file paths.
fn split_scheme(raw: &str) -> Option<(&str, &str)> {
    let (prefix, rest) = raw.split_once(':')?;
    if prefix.chars().count() < 2 {
        return None;
    }
    let mut chars = prefix.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.'))
    {
        return None;
    }
    Some((prefix, rest))
}

fn parse_external_arg(raw: &str, cwd: Option<&Path>) -> Result<ExternalInput, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty");
    }
    if trimmed.starts_with('-') {
        return Err("flag");
    }
    if let Some((scheme, rest)) = split_scheme(trimmed) {
        if scheme.eq_ignore_ascii_case("magnet") {
            let normalized = format!("magnet:{rest}");
            let source = ExternalSourceDto::magnet(&normalized).map_err(|_| "invalid_magnet")?;
            return Ok(ExternalInput::Source(source));
        }
        if scheme.eq_ignore_ascii_case("file") {
            // The URL parser resolves `file:relative.torrent` against the root
            // on Unix but rejects it on Windows; require an absolute path form
            // so both platforms classify relative file URLs the same way.
            if !rest.starts_with('/') {
                return Err("invalid_path");
            }
            let url = Url::parse(trimmed).map_err(|_| "invalid_path")?;
            let path = url.to_file_path().map_err(|()| "invalid_path")?;
            return Ok(ExternalInput::TorrentPath(path));
        }
        return Err("unsupported_scheme");
    }
    let path = PathBuf::from(raw);
    let resolved = if path.is_absolute() {
        path
    } else if let Some(cwd) = cwd {
        cwd.join(path)
    } else {
        path
    };
    Ok(ExternalInput::TorrentPath(resolved))
}

fn parse_external_url(url: &Url) -> Result<ExternalInput, &'static str> {
    let scheme = url.scheme();
    if scheme.eq_ignore_ascii_case("magnet") {
        let source = ExternalSourceDto::magnet(url.as_str()).map_err(|_| "invalid_magnet")?;
        Ok(ExternalInput::Source(source))
    } else if scheme.eq_ignore_ascii_case("file") {
        let path = url.to_file_path().map_err(|()| "invalid_path")?;
        Ok(ExternalInput::TorrentPath(path))
    } else {
        Err("unsupported_scheme")
    }
}

fn read_torrent_path(path: &Path) -> Result<ExternalSourceDto, &'static str> {
    let has_torrent_extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("torrent"));
    if !has_torrent_extension {
        return Err("extension");
    }
    let metadata = std::fs::metadata(path).map_err(|_| "metadata")?;
    if !metadata.is_file() {
        return Err("not_file");
    }
    let limit = u64::try_from(MAX_TORRENT_FILE_DTO_BYTES).map_err(|_| "too_large")?;
    if metadata.len() == 0 {
        return Err("empty");
    }
    if metadata.len() > limit {
        return Err("too_large");
    }
    let mut reader = File::open(path)
        .map_err(|_| "open")?
        .take(limit.saturating_add(1));
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).map_err(|_| "read")?;
    if bytes.is_empty() {
        return Err("empty");
    }
    let read_len = u64::try_from(bytes.len()).map_err(|_| "too_large")?;
    if read_len > limit {
        return Err("too_large");
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid_name")?;
    ExternalSourceDto::torrent_file(name, bytes).map_err(|error| map_source_error(&error))
}

/// Validates one Android external intent and converts it into a canonical
/// external-source DTO.
///
/// Returns a stable rule token on rejection; the intent's text is never
/// included in the error.
fn external_intent_source(intent: &ExternalIntent) -> Result<ExternalSourceDto, &'static str> {
    match intent.kind.as_str() {
        "magnet" => {
            if intent.file_name.is_some() || intent.file_base64.is_some() {
                return Err("unexpected_file");
            }
            ExternalSourceDto::magnet(&intent.text).map_err(|error| map_magnet_source_error(&error))
        }
        "file" => {
            if !intent.text.is_empty() {
                return Err("unexpected_text");
            }
            let Some(name) = intent.file_name.as_deref() else {
                return Err("name_missing");
            };
            let Some(bytes) = intent.decode_file_base64()? else {
                return Err("file_missing");
            };
            ExternalSourceDto::torrent_file(name, bytes).map_err(|error| map_source_error(&error))
        }
        _ => Err("unsupported_kind"),
    }
}

/// Maps a magnet validation error from [`ExternalSourceDto::magnet`] to a
/// stable rule token without retaining the rejected text.
fn map_magnet_source_error(error: &AppError) -> &'static str {
    let field = error.details.get("field").map(String::as_str);
    let rule = error.details.get("rule").map(String::as_str);
    match (field, rule) {
        (Some("source"), Some("empty")) => "magnet_empty",
        _ => "invalid_magnet",
    }
}

fn map_source_error(error: &AppError) -> &'static str {
    let field = error.details.get("field").map(String::as_str);
    let rule = error.details.get("rule").map(String::as_str);
    match (field, rule) {
        (Some("file_name"), Some("empty")) => "name_empty",
        (Some("file_name"), Some("too_long")) => "name_too_long",
        (Some("file_name"), Some("control_chars")) => "name_control_chars",
        (Some("file_name"), Some("separator")) => "name_separator",
        (Some("file_name"), Some("extension")) => "extension",
        (Some("file"), Some("empty")) => "empty",
        (Some("file"), Some("too_large")) => "too_large",
        _ => "invalid_file",
    }
}

fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    use serde_json::Value;
    use tauri::ipc::InvokeResponseBody;

    fn json_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
        path.iter()
            .try_fold(value, |current, key| current.get(*key))
    }

    struct FakeAutostart {
        enabled: Mutex<bool>,
        fail_is_enabled: Option<&'static str>,
        fail_enable: Option<&'static str>,
        fail_disable: Option<&'static str>,
        calls: Mutex<Vec<&'static str>>,
    }

    impl FakeAutostart {
        fn new(enabled: bool) -> Self {
            Self {
                enabled: Mutex::new(enabled),
                fail_is_enabled: None,
                fail_enable: None,
                fail_disable: None,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn record(&self, call: &'static str) {
            self.calls.lock().unwrap().push(call);
        }

        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }

        fn is_enabled(&self) -> bool {
            *self.enabled.lock().unwrap()
        }
    }

    impl AutostartController for FakeAutostart {
        fn enable(&self) -> Result<(), DesktopError> {
            self.record("enable");
            if let Some(rule) = self.fail_enable {
                return Err(DesktopError::new(rule));
            }
            *self.enabled.lock().unwrap() = true;
            Ok(())
        }

        fn disable(&self) -> Result<(), DesktopError> {
            self.record("disable");
            if let Some(rule) = self.fail_disable {
                return Err(DesktopError::new(rule));
            }
            *self.enabled.lock().unwrap() = false;
            Ok(())
        }

        fn is_enabled(&self) -> Result<bool, DesktopError> {
            self.record("is_enabled");
            if let Some(rule) = self.fail_is_enabled {
                return Err(DesktopError::new(rule));
            }
            Ok(*self.enabled.lock().unwrap())
        }
    }

    #[derive(Default)]
    struct RecordingNotifier {
        calls: Mutex<Vec<(String, String)>>,
        fail: bool,
    }

    impl Notifier for RecordingNotifier {
        fn notify(&self, title: &str, body: &str) -> Result<(), DesktopError> {
            self.calls
                .lock()
                .unwrap()
                .push((title.to_owned(), body.to_owned()));
            if self.fail {
                Err(DesktopError::new("os_error"))
            } else {
                Ok(())
            }
        }
    }

    fn valid_labels() -> ShellLabelsDto {
        ShellLabelsDto {
            tray_tooltip: "Swarm".to_owned(),
            tray_show: "Show Swarm".to_owned(),
            tray_quit: "Quit Swarm".to_owned(),
            notification_title: "Download complete".to_owned(),
            notification_body: "{name} finished downloading.".to_owned(),
        }
    }

    fn sample_magnet(index: u8) -> ExternalSourceDto {
        let hash = format!("{index:02x}").repeat(20);
        ExternalSourceDto::magnet(&format!("magnet:?xt=urn:btih:{hash}")).expect("valid magnet")
    }

    fn recording_channel() -> (
        Channel<EventEnvelope<ExternalSourceEvent>>,
        Arc<Mutex<Vec<Value>>>,
    ) {
        let captured: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&captured);
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Json(raw) = body {
                let value: Value = serde_json::from_str(&raw)?;
                sink.lock().unwrap().push(value);
            }
            Ok(())
        });
        (channel, captured)
    }

    #[test]
    fn split_scheme_keeps_windows_drive_paths_as_paths() {
        assert_eq!(
            split_scheme("magnet:?xt=urn:btih:abc"),
            Some(("magnet", "?xt=urn:btih:abc"))
        );
        assert_eq!(split_scheme("MAGNET:?xt=1"), Some(("MAGNET", "?xt=1")));
        assert_eq!(
            split_scheme("file:///tmp/a.torrent"),
            Some(("file", "///tmp/a.torrent"))
        );
        assert_eq!(split_scheme("C:\\downloads\\a.torrent"), None);
        assert_eq!(split_scheme("C:relative.torrent"), None);
        assert_eq!(split_scheme("1abc:x"), None);
        assert_eq!(split_scheme("a:x"), None);
        assert_eq!(split_scheme("bad_scheme:x"), None);
        assert_eq!(split_scheme("plain.torrent"), None);
    }

    #[test]
    fn parse_external_arg_accepts_magnets_paths_and_rejects_other_schemes() {
        let hash = "ab".repeat(20);
        let upper = parse_external_arg(&format!("MAGNET:?xt=urn:btih:{hash}"), None)
            .expect("uppercase magnet accepted");
        let ExternalInput::Source(source) = upper else {
            panic!("magnet should be a source");
        };
        assert_eq!(source.kind, "magnet");
        assert!(
            source.text.starts_with("magnet:?xt=urn%3Abtih%3A"),
            "unexpected canonical magnet: {}",
            source.text
        );
        assert_eq!(
            parse_external_arg("magnet:?xt=urn:btih:zz", None).expect_err("invalid magnet"),
            "invalid_magnet"
        );
        assert_eq!(
            parse_external_arg("https://example.test/a.torrent", None)
                .expect_err("http unsupported"),
            "unsupported_scheme"
        );
        assert_eq!(
            parse_external_arg("   ", None).expect_err("blank argument"),
            "empty"
        );
        assert_eq!(
            parse_external_arg("--hidden-flag", None).expect_err("flag argument"),
            "flag"
        );
        assert_eq!(
            parse_external_arg("file:relative.torrent", None).expect_err("relative file URL"),
            "invalid_path"
        );
        assert_eq!(
            parse_external_arg("file://[", None).expect_err("malformed file URL"),
            "invalid_path"
        );

        let drive = PathBuf::from("C:\\downloads\\a.torrent");
        let parsed = parse_external_arg("C:\\downloads\\a.torrent", None).expect("drive path");
        let ExternalInput::TorrentPath(path) = parsed else {
            panic!("drive path should be a file");
        };
        assert_eq!(path, drive);

        let relative =
            parse_external_arg("sub/a.torrent", Some(Path::new("base"))).expect("relative path");
        let ExternalInput::TorrentPath(path) = relative else {
            panic!("relative path should be a file");
        };
        assert_eq!(path, Path::new("base").join("sub/a.torrent"));

        let absolute = std::env::temp_dir().join("swarm-ext-absolute.torrent");
        let raw = absolute.to_str().expect("utf-8 temp path");
        let parsed = parse_external_arg(raw, Some(Path::new("other"))).expect("absolute path");
        let ExternalInput::TorrentPath(path) = parsed else {
            panic!("absolute path should be a file");
        };
        assert_eq!(path, absolute);
    }

    #[test]
    fn parse_external_arg_decodes_file_urls() {
        let path = std::env::temp_dir().join("swarm-ext-url.torrent");
        let url = Url::from_file_path(&path).expect("absolute path builds file URL");
        let parsed = parse_external_arg(url.as_str(), None).expect("file URL accepted");
        let ExternalInput::TorrentPath(decoded) = parsed else {
            panic!("file URL should be a file");
        };
        assert_eq!(decoded, path);
    }

    #[test]
    fn parse_external_url_accepts_magnets_and_file_urls_only() {
        let hash = "cd".repeat(20);
        let magnet = Url::parse(&format!("magnet:?xt=urn:btih:{hash}")).expect("magnet URL parses");
        let parsed = parse_external_url(&magnet).expect("magnet accepted");
        let ExternalInput::Source(source) = parsed else {
            panic!("magnet URL should be a source");
        };
        assert_eq!(source.kind, "magnet");

        let bad = Url::parse("magnet:?xt=urn:btih:zz").expect("syntactically a URL");
        assert_eq!(
            parse_external_url(&bad).expect_err("invalid magnet"),
            "invalid_magnet"
        );

        let path = std::env::temp_dir().join("swarm-ext-deep.torrent");
        let file_url = Url::from_file_path(&path).expect("file URL");
        let parsed = parse_external_url(&file_url).expect("file URL accepted");
        let ExternalInput::TorrentPath(decoded) = parsed else {
            panic!("file URL should be a file");
        };
        assert_eq!(decoded, path);

        let https = Url::parse("https://example.test/a.torrent").expect("https URL");
        assert_eq!(
            parse_external_url(&https).expect_err("https unsupported"),
            "unsupported_scheme"
        );
    }

    #[test]
    fn read_torrent_path_validates_extension_type_and_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let valid = dir.path().join("Ubuntu.TORRENT");
        std::fs::write(&valid, [1_u8, 2, 3]).expect("write valid torrent");
        let source = read_torrent_path(&valid).expect("valid torrent reads");
        assert_eq!(source.kind, "file");
        assert_eq!(source.file_name.as_deref(), Some("Ubuntu.TORRENT"));
        assert_eq!(source.file_bytes.as_deref(), Some(&[1_u8, 2, 3][..]));

        let wrong_ext = dir.path().join("notes.txt");
        std::fs::write(&wrong_ext, [1_u8]).expect("write wrong extension");
        assert_eq!(
            read_torrent_path(&wrong_ext).expect_err("wrong extension"),
            "extension"
        );
        assert_eq!(
            read_torrent_path(&dir.path().join("missing.torrent")).expect_err("missing file"),
            "metadata"
        );
        let directory = dir.path().join("folder.torrent");
        std::fs::create_dir(&directory).expect("create directory");
        assert_eq!(
            read_torrent_path(&directory).expect_err("directory"),
            "not_file"
        );
        let empty = dir.path().join("empty.torrent");
        std::fs::write(&empty, []).expect("write empty");
        assert_eq!(read_torrent_path(&empty).expect_err("empty file"), "empty");
        let large = dir.path().join("large.torrent");
        let limit = u64::try_from(MAX_TORRENT_FILE_DTO_BYTES).expect("limit fits u64");
        File::create(&large)
            .expect("create large file")
            .set_len(limit.saturating_add(1))
            .expect("extend large file");
        assert_eq!(
            read_torrent_path(&large).expect_err("oversized file"),
            "too_large"
        );
    }

    #[test]
    fn apply_autostart_reconciles_desired_state() {
        let controller = FakeAutostart::new(false);
        assert_eq!(apply_autostart(&controller, false), Ok(None));
        assert_eq!(controller.calls(), vec!["is_enabled"]);
        assert!(!controller.is_enabled());

        let controller = FakeAutostart::new(false);
        assert_eq!(apply_autostart(&controller, true), Ok(Some(false)));
        assert_eq!(controller.calls(), vec!["is_enabled", "enable"]);
        assert!(controller.is_enabled());

        let controller = FakeAutostart::new(true);
        assert_eq!(apply_autostart(&controller, false), Ok(Some(true)));
        assert_eq!(controller.calls(), vec!["is_enabled", "disable"]);
        assert!(!controller.is_enabled());

        let mut controller = FakeAutostart::new(false);
        controller.fail_is_enabled = Some("os_error");
        assert_eq!(
            apply_autostart(&controller, true),
            Err(DesktopError::new("os_error"))
        );

        let mut controller = FakeAutostart::new(false);
        controller.fail_enable = Some("denied");
        assert_eq!(
            apply_autostart(&controller, true),
            Err(DesktopError::new("denied"))
        );
        assert!(!controller.is_enabled());

        let mut controller = FakeAutostart::new(true);
        controller.fail_disable = Some("denied");
        assert_eq!(
            apply_autostart(&controller, false),
            Err(DesktopError::new("denied"))
        );
        assert!(controller.is_enabled());
    }

    #[test]
    fn desktop_error_exposes_rule_token() {
        let error = DesktopError::new("os_error");
        assert_eq!(error.rule(), "os_error");
        assert_eq!(error.to_string(), "desktop integration failed: os_error");
    }

    #[test]
    fn notification_state_strips_control_characters_and_bounds_queue() {
        assert_eq!(sanitize_notification_name("bad\nname\r\t"), "badname");
        let long = sanitize_notification_name(&"x".repeat(MAX_NOTIFICATION_RENDERED_CHARS + 10));
        assert_eq!(long.chars().count(), MAX_NOTIFICATION_RENDERED_CHARS);

        let mut state = NotificationState::new();
        for index in 0..(NOTIFICATION_QUEUE_CAPACITY + 2) {
            state.queue(format!("name-{index}"));
        }
        assert_eq!(state.pending.len(), NOTIFICATION_QUEUE_CAPACITY);
        assert_eq!(state.pending.front().map(String::as_str), Some("name-0"));
        let last = format!("name-{}", NOTIFICATION_QUEUE_CAPACITY - 1);
        assert_eq!(
            state.pending.back().map(String::as_str),
            Some(last.as_str())
        );
    }

    #[test]
    fn dispatch_without_notifier_or_labels_queues_until_flush() {
        let state = Mutex::new(NotificationState::new());
        tauri::async_runtime::block_on(dispatch_notification(&state, None, "Skipped".to_owned()));
        assert!(state.lock().unwrap().pending.is_empty());

        let notifier = Arc::new(RecordingNotifier::default());
        let notifier_trait: Arc<dyn Notifier> = notifier.clone();
        tauri::async_runtime::block_on(dispatch_notification(
            &state,
            Some(notifier_trait.clone()),
            "Bad\nName".to_owned(),
        ));
        assert_eq!(
            state.lock().unwrap().pending.front().map(String::as_str),
            Some("BadName")
        );
        assert!(notifier.calls.lock().unwrap().is_empty());

        let labels = valid_labels();
        tauri::async_runtime::block_on(flush_notifications(
            &state,
            Some(notifier_trait.clone()),
            &labels,
        ));
        assert!(state.lock().unwrap().pending.is_empty());
        assert_eq!(
            *notifier.calls.lock().unwrap(),
            vec![(
                "Download complete".to_owned(),
                "BadName finished downloading.".to_owned()
            )]
        );
    }

    #[test]
    fn dispatch_with_labels_delivers_immediately_and_survives_failures() {
        let state = Mutex::new(NotificationState::new());
        let labels = valid_labels();
        tauri::async_runtime::block_on(flush_notifications(&state, None, &labels));
        assert_eq!(state.lock().unwrap().labels(), Some(labels.clone()));

        let notifier = Arc::new(RecordingNotifier {
            calls: Mutex::new(Vec::new()),
            fail: true,
        });
        let notifier_trait: Arc<dyn Notifier> = notifier.clone();
        tauri::async_runtime::block_on(dispatch_notification(
            &state,
            Some(notifier_trait.clone()),
            "First".to_owned(),
        ));
        tauri::async_runtime::block_on(dispatch_notification(
            &state,
            Some(notifier_trait),
            "Second".to_owned(),
        ));
        let calls = notifier.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls.first().map(|call| call.1.as_str()),
            Some("First finished downloading.")
        );
        assert_eq!(
            calls.get(1).map(|call| call.1.as_str()),
            Some("Second finished downloading.")
        );
    }

    #[test]
    fn external_hub_snapshots_pending_sources_and_sequences_updates() {
        let mut hub = ExternalHub::new();
        let first = sample_magnet(1);
        hub.publish(first.clone());
        assert_eq!(hub.pending.len(), 1);

        let (channel, captured) = recording_channel();
        hub.subscribe(channel).expect("subscribe succeeds");
        assert!(hub.pending.is_empty());
        assert_eq!(hub.next_seq, 2);

        let second = sample_magnet(2);
        hub.publish(second.clone());
        assert_eq!(hub.next_seq, 3);

        let messages = captured.lock().unwrap().clone();
        assert_eq!(messages.len(), 2);
        let snapshot = messages.first().expect("snapshot message");
        assert_eq!(json_at(snapshot, &["seq"]).and_then(Value::as_u64), Some(1));
        assert_eq!(
            json_at(snapshot, &["payload", "type"]).and_then(Value::as_str),
            Some("snapshot")
        );
        let pending = json_at(snapshot, &["payload", "pending"])
            .and_then(Value::as_array)
            .expect("pending array");
        assert_eq!(pending.len(), 1);
        assert_eq!(
            pending
                .first()
                .and_then(|source| source.get("kind"))
                .and_then(Value::as_str),
            Some("magnet")
        );
        assert_eq!(
            json_at(snapshot, &["protocolVersion"]).and_then(Value::as_u64),
            Some(u64::from(swarm_ipc::IPC_PROTOCOL_VERSION))
        );
        let update = messages.get(1).expect("source message");
        assert_eq!(json_at(update, &["seq"]).and_then(Value::as_u64), Some(2));
        assert_eq!(
            json_at(update, &["payload", "type"]).and_then(Value::as_str),
            Some("source")
        );
        assert_eq!(
            json_at(update, &["payload", "source", "text"]).and_then(Value::as_str),
            Some(second.text.as_str())
        );
    }

    #[test]
    fn failed_subscribe_leaves_pending_queue_intact() {
        let mut hub = ExternalHub::new();
        let pending = sample_magnet(3);
        hub.publish(pending.clone());
        let failing = Channel::new(|_| Err(tauri::Error::FailedToReceiveMessage));
        let error = hub.subscribe(failing).expect_err("subscribe fails");
        assert_eq!(error.code, swarm_ipc::CODE_INTERNAL);
        assert_eq!(
            error.details.get("operation").map(String::as_str),
            Some("channel_send")
        );
        assert_eq!(hub.next_seq, 1);
        assert_eq!(hub.pending.len(), 1);

        let (channel, captured) = recording_channel();
        hub.subscribe(channel).expect("resubscribe succeeds");
        let messages = captured.lock().unwrap().clone();
        assert_eq!(messages.len(), 1);
        let snapshot = messages.first().expect("snapshot message");
        assert_eq!(json_at(snapshot, &["seq"]).and_then(Value::as_u64), Some(1));
        assert_eq!(
            json_at(snapshot, &["payload", "pending"])
                .and_then(Value::as_array)
                .and_then(|queue| queue.first())
                .and_then(|source| source.get("text"))
                .and_then(Value::as_str),
            Some(pending.text.as_str())
        );
    }

    #[test]
    fn failed_delivery_requeues_source_and_resets_sequence() {
        let mut hub = ExternalHub::new();
        let attempts = Arc::new(AtomicUsize::new(0));
        let attempt_counter = Arc::clone(&attempts);
        let channel = Channel::new(move |_| {
            if attempt_counter.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(())
            } else {
                Err(tauri::Error::FailedToReceiveMessage)
            }
        });
        hub.subscribe(channel).expect("initial snapshot delivered");
        let dropped = sample_magnet(4);
        hub.publish(dropped.clone());
        assert!(hub.subscriber.is_none());
        assert_eq!(hub.next_seq, 1);
        assert_eq!(hub.pending.len(), 1);

        let queued = sample_magnet(5);
        hub.publish(queued.clone());
        assert_eq!(hub.pending.len(), 2);

        let (channel, captured) = recording_channel();
        hub.subscribe(channel).expect("new snapshot delivered");
        let messages = captured.lock().unwrap().clone();
        assert_eq!(messages.len(), 1);
        let snapshot = messages.first().expect("snapshot message");
        assert_eq!(json_at(snapshot, &["seq"]).and_then(Value::as_u64), Some(1));
        let pending = json_at(snapshot, &["payload", "pending"])
            .and_then(Value::as_array)
            .expect("pending array");
        assert_eq!(pending.len(), 2);
        assert_eq!(
            pending
                .first()
                .and_then(|source| source.get("text"))
                .and_then(Value::as_str),
            Some(dropped.text.as_str())
        );
        assert_eq!(
            pending
                .get(1)
                .and_then(|source| source.get("text"))
                .and_then(Value::as_str),
            Some(queued.text.as_str())
        );
    }

    #[test]
    fn external_hub_bounds_pending_queue() {
        let mut hub = ExternalHub::new();
        for index in 0..=(EXTERNAL_QUEUE_CAPACITY + 2) {
            let index = u8::try_from(index % 256).expect("index fits u8");
            hub.publish(sample_magnet(index));
        }
        assert_eq!(hub.pending.len(), EXTERNAL_QUEUE_CAPACITY);
        assert_eq!(
            hub.pending.front().map(|source| source.text.clone()),
            Some(sample_magnet(0).text)
        );
        assert_eq!(
            hub.pending.back().map(|source| source.text.clone()),
            Some(sample_magnet(u8::try_from(EXTERNAL_QUEUE_CAPACITY - 1).expect("fits")).text)
        );
    }

    fn magnet_intent(text: String) -> ExternalIntent {
        ExternalIntent {
            kind: "magnet".into(),
            text,
            ..ExternalIntent::default()
        }
    }

    fn file_intent(name: &str, encoded: &str) -> ExternalIntent {
        ExternalIntent {
            kind: "file".into(),
            file_name: Some(name.into()),
            file_base64: Some(encoded.into()),
            ..ExternalIntent::default()
        }
    }

    #[test]
    fn external_intent_source_accepts_valid_magnets_and_files() {
        let hash = "ab".repeat(20);
        let magnet = magnet_intent(format!("  MAGNET:?xt=urn:btih:{hash}  "));
        let source = external_intent_source(&magnet).expect("valid magnet");
        assert_eq!(source.kind, "magnet");
        assert!(
            source.text.starts_with("magnet:?xt=urn%3Abtih%3A"),
            "unexpected canonical magnet: {}",
            source.text
        );
        assert_eq!(source.file_name, None);
        assert_eq!(source.file_bytes, None);

        let file = file_intent("Ubuntu.TORRENT", "AAEC+v8=");
        let source = external_intent_source(&file).expect("valid file");
        assert_eq!(source.kind, "file");
        assert_eq!(source.text, "");
        assert_eq!(source.file_name.as_deref(), Some("Ubuntu.TORRENT"));
        assert_eq!(source.file_bytes.as_deref(), Some(&[0, 1, 2, 250, 255][..]));
    }

    #[test]
    fn external_intent_source_rejects_malformed_payloads_with_stable_rules() {
        let hash = "cd".repeat(20);
        let valid_magnet = format!("magnet:?xt=urn:btih:{hash}");
        let reject =
            |intent: ExternalIntent| external_intent_source(&intent).expect_err("rejected");

        assert_eq!(
            reject(ExternalIntent {
                kind: "https".into(),
                ..ExternalIntent::default()
            }),
            "unsupported_kind"
        );
        assert_eq!(reject(magnet_intent(String::new())), "magnet_empty");
        assert_eq!(reject(magnet_intent("   ".into())), "magnet_empty");
        assert_eq!(
            reject(magnet_intent("magnet:?xt=urn:btih:zz".into())),
            "invalid_magnet"
        );
        assert_eq!(
            reject(magnet_intent("http://example.test/a.torrent".into())),
            "invalid_magnet"
        );
        assert_eq!(
            reject(ExternalIntent {
                file_name: Some("a.torrent".into()),
                ..magnet_intent(valid_magnet.clone())
            }),
            "unexpected_file"
        );
        assert_eq!(
            reject(ExternalIntent {
                file_base64: Some("AAEC+v8=".into()),
                ..magnet_intent(valid_magnet.clone())
            }),
            "unexpected_file"
        );
        assert_eq!(
            reject(ExternalIntent {
                text: "magnet:".into(),
                ..file_intent("a.torrent", "AAEC+v8=")
            }),
            "unexpected_text"
        );
        assert_eq!(
            reject(ExternalIntent {
                kind: "file".into(),
                file_base64: Some("AAEC+v8=".into()),
                ..ExternalIntent::default()
            }),
            "name_missing"
        );
        assert_eq!(
            reject(ExternalIntent {
                kind: "file".into(),
                file_name: Some("a.torrent".into()),
                ..ExternalIntent::default()
            }),
            "file_missing"
        );
        assert_eq!(
            reject(file_intent("a.torrent", "not base64!")),
            "invalid_base64"
        );
        assert_eq!(reject(file_intent("a.torrent", "")), "empty");
        assert_eq!(reject(file_intent("notes.txt", "AAEC+v8=")), "extension");
        assert_eq!(
            reject(file_intent("dir/a.torrent", "AAEC+v8=")),
            "name_separator"
        );
        assert_eq!(
            reject(file_intent("bad\nname.torrent", "AAEC+v8=")),
            "name_control_chars"
        );
        assert_eq!(reject(file_intent("   ", "AAEC+v8=")), "name_empty");
        let long_name = format!("{}.torrent", "a".repeat(250));
        assert_eq!(reject(file_intent(&long_name, "AAEC+v8=")), "name_too_long");
        let oversized = "A".repeat(
            swarm_ipc::MAX_TORRENT_FILE_DTO_BYTES
                .div_ceil(3)
                .saturating_mul(4)
                .saturating_add(1),
        );
        assert_eq!(reject(file_intent("huge.torrent", &oversized)), "too_large");
    }

    #[test]
    fn external_hub_ingests_valid_intents_and_drops_rejected_ones() {
        let mut hub = ExternalHub::new();
        let magnet_text = format!("magnet:?xt=urn:btih:{}", "ef".repeat(20));
        let intents = vec![
            magnet_intent(magnet_text.clone()),
            file_intent("bad.txt", "AAEC+v8="),
            file_intent("ok.torrent", "AAEC+v8="),
        ];
        hub.ingest_intents(&intents);
        assert_eq!(hub.pending.len(), 2);
        let first = hub.pending.front().expect("magnet queued");
        assert_eq!(first.kind, "magnet");
        assert!(first.text.starts_with("magnet:?xt=urn%3Abtih%3A"));
        let second = hub.pending.back().expect("file queued");
        assert_eq!(second.kind, "file");
        assert_eq!(second.file_name.as_deref(), Some("ok.torrent"));
        assert_eq!(second.file_bytes.as_deref(), Some(&[0, 1, 2, 250, 255][..]));
    }
}
