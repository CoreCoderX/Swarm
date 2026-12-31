//! Application update controller actor and backend seam.
//!
//! The controller owns all mutable update state: the active operation, the
//! latest status, subscribers, progress coalescing, and cancellation. Tauri,
//! `tauri-plugin-updater`, and `reqwest` types stay behind [`UpdateBackend`]
//! and [`UpdateEventSink`], so the actor is deterministic and testable with a
//! fake backend. Release metadata and errors are sanitized before they cross
//! the wire; raw backend errors never reach the UI.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swarm_core::{NetworkSettings, UpdateChannel, UpdateSettings};
use swarm_domain::AppError;
use swarm_ipc::EventEnvelope;
use swarm_ipc::update::{
    RULE_UPDATE_INVALID_RESPONSE, RULE_UPDATE_UNSUPPORTED, UpdatePhaseDto, UpdateStatusDto,
    UpdateStreamEvent, sanitize_update_release_date, sanitize_update_release_notes,
    sanitize_update_version, update_busy, update_check_failed, update_disabled, update_not_ready,
    update_unconfigured, update_unsupported,
};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

/// Maximum queued control commands before callers wait for the actor.
const COMMAND_CAPACITY: usize = 64;
/// Maximum queued backend completion events.
const COMPLETION_CAPACITY: usize = 8;
/// Maximum queued progress updates; newer updates are dropped when full
/// because the actor only publishes the latest cumulative byte count.
const PROGRESS_CAPACITY: usize = 8;
/// Progress updates are coalesced to at most one publish per interval.
const PROGRESS_PUBLISH_INTERVAL: Duration = Duration::from_millis(250);

/// Boxed future returned by [`UpdateBackend`] operations.
pub type UpdateFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send + 'a>>;

/// Availability of the update backend for this build and platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSupport {
    /// A signing key and the selected channel endpoint are configured.
    Ready,
    /// The build has no valid signing key or update endpoint.
    Unconfigured,
    /// Updates are not supported on this platform.
    Unsupported,
}

/// Release information announced by the update check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    /// Newer version announced by the release manifest.
    pub version: String,
    /// Release notes as plain text.
    pub release_notes: Option<String>,
    /// Publish date supplied by the release manifest.
    pub release_date: Option<String>,
}

/// Final byte counts of a completed update download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadSummary {
    /// Total bytes downloaded.
    pub downloaded_bytes: u64,
    /// Total artifact size when announced by the server.
    pub total_bytes: Option<u64>,
}

/// Callback the backend invokes as an update download progresses.
#[derive(Clone)]
pub struct DownloadProgress {
    report: Arc<dyn Fn(u64, Option<u64>) + Send + Sync>,
}

impl DownloadProgress {
    /// Creates a progress callback from a plain closure.
    pub fn new(report: impl Fn(u64, Option<u64>) + Send + Sync + 'static) -> Self {
        Self {
            report: Arc::new(report),
        }
    }

    /// Reports cumulative downloaded bytes and the optional total size.
    pub fn report(&self, downloaded_bytes: u64, total_bytes: Option<u64>) {
        (self.report)(downloaded_bytes, total_bytes);
    }
}

impl fmt::Debug for DownloadProgress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DownloadProgress")
            .finish_non_exhaustive()
    }
}

/// Seam between the update controller and the platform implementation.
///
/// `cancel` resolves when the operation should stop; dropping the returned
/// future also cancels a network request. `NetworkSettings` are captured at
/// check time and applied to the download as well.
pub trait UpdateBackend: Send + Sync {
    /// Reports whether this backend is provisioned and supported.
    fn support(&self) -> UpdateSupport;

    /// Returns the version of the running application.
    fn current_version(&self) -> String;

    /// Fetches the release manifest for `channel`, returning `None` when the
    /// running version is current.
    fn check<'a>(
        &'a self,
        channel: UpdateChannel,
        network: &'a NetworkSettings,
        cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'a, Option<AvailableUpdate>>;

    /// Downloads and verifies the announced update artifact.
    fn download(
        &self,
        progress: DownloadProgress,
        cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'_, DownloadSummary>;

    /// Installs the downloaded update.
    fn install(&self) -> UpdateFuture<'_, ()>;

    /// Discards any pending downloaded update metadata or bytes.
    fn clear(&self);
}

/// Backend used on platforms without in-app updates and in tests that do not
/// exercise the desktop adapter.
#[derive(Debug, Clone)]
pub struct UnsupportedBackend {
    current_version: String,
}

impl UnsupportedBackend {
    /// Creates a backend reporting the given running version.
    #[must_use]
    pub fn with_version(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
        }
    }
}

impl Default for UnsupportedBackend {
    fn default() -> Self {
        Self::with_version(env!("CARGO_PKG_VERSION"))
    }
}

impl UpdateBackend for UnsupportedBackend {
    fn support(&self) -> UpdateSupport {
        UpdateSupport::Unsupported
    }

    fn current_version(&self) -> String {
        self.current_version.clone()
    }

    fn check<'a>(
        &'a self,
        _channel: UpdateChannel,
        _network: &'a NetworkSettings,
        _cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'a, Option<AvailableUpdate>> {
        Box::pin(async { Err(update_unsupported(RULE_UPDATE_UNSUPPORTED)) })
    }

    fn download(
        &self,
        _progress: DownloadProgress,
        _cancel: watch::Receiver<bool>,
    ) -> UpdateFuture<'_, DownloadSummary> {
        Box::pin(async { Err(update_unsupported(RULE_UPDATE_UNSUPPORTED)) })
    }

    fn install(&self) -> UpdateFuture<'_, ()> {
        Box::pin(async { Err(update_unsupported(RULE_UPDATE_UNSUPPORTED)) })
    }

    fn clear(&self) {}
}

/// Sink that delivers one update stream envelope to a UI subscriber.
pub trait UpdateEventSink: Send + Sync {
    /// Sends an envelope and returns `false` when the subscriber is gone.
    fn send(&self, envelope: EventEnvelope<UpdateStreamEvent>) -> bool;
}

/// Event sink backed by a Tauri IPC channel.
pub struct ChannelEventSink {
    channel: tauri::ipc::Channel<EventEnvelope<UpdateStreamEvent>>,
}

impl ChannelEventSink {
    /// Wraps a Tauri IPC channel as an update event sink.
    #[must_use]
    pub fn new(channel: tauri::ipc::Channel<EventEnvelope<UpdateStreamEvent>>) -> Self {
        Self { channel }
    }
}

impl UpdateEventSink for ChannelEventSink {
    fn send(&self, envelope: EventEnvelope<UpdateStreamEvent>) -> bool {
        self.channel.send(envelope).is_ok()
    }
}

/// Handle to the running update controller actor.
pub struct UpdateController {
    commands: mpsc::Sender<UpdateCommand>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl UpdateController {
    /// Starts the controller actor with the given backend and initial
    /// settings.
    #[must_use]
    pub fn start(
        backend: Arc<dyn UpdateBackend>,
        settings: UpdateSettings,
        network: NetworkSettings,
    ) -> Arc<Self> {
        let (command_tx, command_rx) = mpsc::channel(COMMAND_CAPACITY);
        let (completion_tx, completion_rx) = mpsc::channel(COMPLETION_CAPACITY);
        let (progress_tx, progress_rx) = mpsc::channel(PROGRESS_CAPACITY);
        let current_version = backend.current_version();
        let actor = UpdateActor {
            backend,
            settings,
            network,
            current_version,
            state: RuntimeState::idle(),
            active: None,
            next_op_id: 1,
            subscriber: None,
            commands: command_rx,
            completions: completion_rx,
            progress: progress_rx,
            completion_tx,
            progress_tx,
            last_publish: None,
            progress_deadline: None,
        };
        let handle = spawn_task(actor.run());
        Arc::new(Self {
            commands: command_tx,
            handle: Mutex::new(Some(handle)),
        })
    }

    /// Returns the current update status.
    pub async fn status(&self) -> Result<UpdateStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.request(UpdateCommand::Status { reply }, response)
            .await
    }

    /// Subscribes the UI to update status envelopes and returns the snapshot.
    pub async fn subscribe(
        &self,
        sink: Arc<dyn UpdateEventSink>,
    ) -> Result<UpdateStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.request(UpdateCommand::Subscribe { sink, reply }, response)
            .await
    }

    /// Starts checking the selected release channel.
    pub async fn check(&self) -> Result<UpdateStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.request(UpdateCommand::Check { reply }, response).await
    }

    /// Downloads and installs the available update.
    pub async fn download_and_install(&self) -> Result<UpdateStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.request(UpdateCommand::DownloadAndInstall { reply }, response)
            .await
    }

    /// Cancels an active check or download.
    pub async fn cancel(&self) -> Result<UpdateStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.request(UpdateCommand::Cancel { reply }, response)
            .await
    }

    /// Applies persisted update settings, cancelling active work on change.
    pub async fn set_settings(
        &self,
        settings: UpdateSettings,
    ) -> Result<UpdateStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.request(UpdateCommand::SetSettings { settings, reply }, response)
            .await
    }

    /// Applies persisted network settings, cancelling active work on change.
    pub async fn set_network(&self, network: NetworkSettings) -> Result<UpdateStatusDto, AppError> {
        let (reply, response) = oneshot::channel();
        self.request(UpdateCommand::SetNetwork { network, reply }, response)
            .await
    }

    async fn request(
        &self,
        command: UpdateCommand,
        response: oneshot::Receiver<Result<UpdateStatusDto, AppError>>,
    ) -> Result<UpdateStatusDto, AppError> {
        self.commands
            .send(command)
            .await
            .map_err(|_| AppError::internal("update_controller"))?;
        response
            .await
            .map_err(|_| AppError::internal("update_controller"))?
    }

    /// Stops the actor, cancelling any active operation and joining the task.
    pub async fn shutdown(&self) {
        let (reply, response) = oneshot::channel();
        if self
            .commands
            .send(UpdateCommand::Shutdown { reply })
            .await
            .is_ok()
            && response.await.is_err()
        {
            debug!(
                rule = "shutdown_closed",
                "update controller closed before shutdown ack"
            );
        }
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(handle) = handle {
            match handle.await {
                Ok(()) => {}
                Err(error) if error.is_cancelled() => {}
                Err(_) => warn!(rule = "actor_failed", "update controller task failed"),
            }
        }
    }
}

impl fmt::Debug for UpdateController {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UpdateController")
            .finish_non_exhaustive()
    }
}

enum UpdateCommand {
    Status {
        reply: oneshot::Sender<Result<UpdateStatusDto, AppError>>,
    },
    Subscribe {
        sink: Arc<dyn UpdateEventSink>,
        reply: oneshot::Sender<Result<UpdateStatusDto, AppError>>,
    },
    Check {
        reply: oneshot::Sender<Result<UpdateStatusDto, AppError>>,
    },
    DownloadAndInstall {
        reply: oneshot::Sender<Result<UpdateStatusDto, AppError>>,
    },
    Cancel {
        reply: oneshot::Sender<Result<UpdateStatusDto, AppError>>,
    },
    SetSettings {
        settings: UpdateSettings,
        reply: oneshot::Sender<Result<UpdateStatusDto, AppError>>,
    },
    SetNetwork {
        network: NetworkSettings,
        reply: oneshot::Sender<Result<UpdateStatusDto, AppError>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

struct ProgressUpdate {
    op_id: u64,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
}

enum CompletionResult {
    Check(Result<Option<AvailableUpdate>, AppError>),
    Download(Result<DownloadSummary, AppError>),
    Install(Result<(), AppError>),
}

struct Completion {
    op_id: u64,
    result: CompletionResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveKind {
    Check,
    Download,
    Install,
}

struct ActiveOp {
    id: u64,
    kind: ActiveKind,
    cancel: Option<watch::Sender<bool>>,
    task: JoinHandle<()>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AvailableMetadata {
    version: String,
    release_notes: Option<String>,
    release_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RuntimePhase {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Ready,
    Installing,
    Error { error: AppError },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RuntimeState {
    phase: RuntimePhase,
    metadata: Option<AvailableMetadata>,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
}

impl RuntimeState {
    const fn idle() -> Self {
        Self {
            phase: RuntimePhase::Idle,
            metadata: None,
            downloaded_bytes: 0,
            total_bytes: None,
        }
    }

    fn reset_phase(&mut self, phase: RuntimePhase) {
        self.phase = phase;
        self.downloaded_bytes = 0;
        self.total_bytes = None;
    }
}

struct Subscriber {
    sink: Arc<dyn UpdateEventSink>,
    next_seq: u64,
}

struct UpdateActor {
    backend: Arc<dyn UpdateBackend>,
    settings: UpdateSettings,
    network: NetworkSettings,
    current_version: String,
    state: RuntimeState,
    active: Option<ActiveOp>,
    next_op_id: u64,
    subscriber: Option<Subscriber>,
    commands: mpsc::Receiver<UpdateCommand>,
    completions: mpsc::Receiver<Completion>,
    progress: mpsc::Receiver<ProgressUpdate>,
    completion_tx: mpsc::Sender<Completion>,
    progress_tx: mpsc::Sender<ProgressUpdate>,
    last_publish: Option<tokio::time::Instant>,
    progress_deadline: Option<tokio::time::Instant>,
}

impl UpdateActor {
    async fn run(mut self) {
        loop {
            let deadline = self.progress_deadline;
            tokio::select! {
                biased;
                command = self.commands.recv() => {
                    if let Some(command) = command {
                        if self.handle_command(command).await {
                            break;
                        }
                    } else {
                        self.stop_active().await;
                        break;
                    }
                }
                Some(completion) = self.completions.recv() => {
                    self.handle_completion(completion);
                }
                () = tokio::time::sleep_until(
                    deadline.unwrap_or_else(tokio::time::Instant::now)
                ), if deadline.is_some() => {
                    self.flush_progress();
                }
                Some(update) = self.progress.recv() => {
                    self.handle_progress(&update);
                }
            }
        }
    }

    async fn handle_command(&mut self, command: UpdateCommand) -> bool {
        match command {
            UpdateCommand::Status { reply } => {
                let _ = reply.send(Ok(self.status()));
            }
            UpdateCommand::Subscribe { sink, reply } => {
                let result = self.subscribe(sink);
                let _ = reply.send(result);
            }
            UpdateCommand::Check { reply } => {
                let result = self.start_check();
                let _ = reply.send(result);
            }
            UpdateCommand::DownloadAndInstall { reply } => {
                let result = self.start_download();
                let _ = reply.send(result);
            }
            UpdateCommand::Cancel { reply } => {
                let result = self.cancel_active().await;
                let _ = reply.send(result);
            }
            UpdateCommand::SetSettings { settings, reply } => {
                let result = self.set_settings(settings).await;
                let _ = reply.send(result);
            }
            UpdateCommand::SetNetwork { network, reply } => {
                let result = self.set_network(network).await;
                let _ = reply.send(result);
            }
            UpdateCommand::Shutdown { reply } => {
                self.stop_active().await;
                if reply.send(()).is_err() {
                    debug!(rule = "shutdown_ack_closed", "shutdown ack dropped");
                }
                return true;
            }
        }
        false
    }

    fn support_error(&self) -> Result<(), AppError> {
        match self.backend.support() {
            UpdateSupport::Ready => Ok(()),
            UpdateSupport::Unconfigured => Err(update_unconfigured()),
            UpdateSupport::Unsupported => Err(update_unsupported(RULE_UPDATE_UNSUPPORTED)),
        }
    }

    fn ensure_available_for_operation(&self) -> Result<(), AppError> {
        if !self.settings.enabled {
            return Err(update_disabled());
        }
        self.support_error()?;
        if self.active.is_some() {
            return Err(update_busy());
        }
        Ok(())
    }

    fn subscribe(&mut self, sink: Arc<dyn UpdateEventSink>) -> Result<UpdateStatusDto, AppError> {
        let status = self.status();
        let envelope = EventEnvelope::new(
            1,
            current_time_ms(),
            UpdateStreamEvent::Snapshot {
                status: status.clone(),
            },
        );
        if !sink.send(envelope) {
            return Err(AppError::internal("channel_send"));
        }
        self.subscriber = Some(Subscriber { sink, next_seq: 2 });
        self.last_publish = Some(tokio::time::Instant::now());
        self.progress_deadline = None;
        Ok(status)
    }

    fn start_check(&mut self) -> Result<UpdateStatusDto, AppError> {
        self.ensure_available_for_operation()?;
        if !matches!(
            self.state.phase,
            RuntimePhase::Idle
                | RuntimePhase::UpToDate
                | RuntimePhase::Available
                | RuntimePhase::Ready
                | RuntimePhase::Error { .. }
        ) {
            return Err(update_not_ready());
        }
        self.backend.clear();
        self.state = RuntimeState::idle();
        self.state.phase = RuntimePhase::Checking;
        self.reset_throttle();
        let op_id = self.allocate_op_id();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let backend = Arc::clone(&self.backend);
        let network = self.network.clone();
        let channel = self.settings.channel;
        let completion_tx = self.completion_tx.clone();
        let task = spawn_task(async move {
            let outcome = backend.check(channel, &network, cancel_rx).await;
            if completion_tx
                .send(Completion {
                    op_id,
                    result: CompletionResult::Check(outcome),
                })
                .await
                .is_err()
            {
                debug!(
                    rule = "completion_closed",
                    "update completion receiver closed"
                );
            }
        });
        self.active = Some(ActiveOp {
            id: op_id,
            kind: ActiveKind::Check,
            cancel: Some(cancel_tx),
            task,
        });
        self.publish_transition();
        Ok(self.status())
    }

    fn start_download(&mut self) -> Result<UpdateStatusDto, AppError> {
        self.ensure_available_for_operation()?;
        if !matches!(self.state.phase, RuntimePhase::Available) || self.state.metadata.is_none() {
            return Err(update_not_ready());
        }
        self.state.phase = RuntimePhase::Downloading;
        self.state.downloaded_bytes = 0;
        self.state.total_bytes = None;
        self.reset_throttle();
        let op_id = self.allocate_op_id();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let backend = Arc::clone(&self.backend);
        let completion_tx = self.completion_tx.clone();
        let progress_tx = self.progress_tx.clone();
        let progress = DownloadProgress::new(move |downloaded_bytes, total_bytes| {
            let update = ProgressUpdate {
                op_id,
                downloaded_bytes,
                total_bytes,
            };
            match progress_tx.try_send(update) {
                Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => {}
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    debug!(rule = "progress_closed", "update progress receiver closed");
                }
            }
        });
        let task = spawn_task(async move {
            let outcome = backend.download(progress, cancel_rx).await;
            if completion_tx
                .send(Completion {
                    op_id,
                    result: CompletionResult::Download(outcome),
                })
                .await
                .is_err()
            {
                debug!(
                    rule = "completion_closed",
                    "update completion receiver closed"
                );
            }
        });
        self.active = Some(ActiveOp {
            id: op_id,
            kind: ActiveKind::Download,
            cancel: Some(cancel_tx),
            task,
        });
        self.publish_transition();
        Ok(self.status())
    }

    fn start_install(&mut self) {
        let op_id = self.allocate_op_id();
        let backend = Arc::clone(&self.backend);
        let completion_tx = self.completion_tx.clone();
        let task = spawn_task(async move {
            let outcome = backend.install().await;
            if completion_tx
                .send(Completion {
                    op_id,
                    result: CompletionResult::Install(outcome),
                })
                .await
                .is_err()
            {
                debug!(
                    rule = "completion_closed",
                    "update completion receiver closed"
                );
            }
        });
        self.active = Some(ActiveOp {
            id: op_id,
            kind: ActiveKind::Install,
            cancel: None,
            task,
        });
        self.state.phase = RuntimePhase::Installing;
        self.reset_throttle();
        self.publish_transition();
    }

    async fn cancel_active(&mut self) -> Result<UpdateStatusDto, AppError> {
        if !self.settings.enabled {
            return Err(update_disabled());
        }
        self.support_error()?;
        let Some(active) = self.active.as_ref() else {
            return Err(update_not_ready());
        };
        let kind = active.kind;
        if kind == ActiveKind::Install {
            return Err(update_not_ready());
        }
        if !matches!(
            (kind, &self.state.phase),
            (ActiveKind::Check, RuntimePhase::Checking)
                | (ActiveKind::Download, RuntimePhase::Downloading)
        ) {
            return Err(update_not_ready());
        }
        self.stop_active().await;
        // Cancelling a download keeps the announced release metadata so the
        // user can retry; cancelling a check discards the pending release.
        let phase = if kind == ActiveKind::Check {
            self.backend.clear();
            self.state.metadata = None;
            RuntimePhase::Idle
        } else {
            RuntimePhase::Available
        };
        self.state.downloaded_bytes = 0;
        self.state.total_bytes = None;
        self.state.phase = phase;
        self.reset_throttle();
        self.publish_transition();
        Ok(self.status())
    }

    async fn set_settings(
        &mut self,
        settings: UpdateSettings,
    ) -> Result<UpdateStatusDto, AppError> {
        if self.settings != settings {
            self.stop_active().await;
            self.backend.clear();
            self.settings = settings;
            self.state = RuntimeState::idle();
            self.reset_throttle();
            self.publish_transition();
        }
        Ok(self.status())
    }

    async fn set_network(&mut self, network: NetworkSettings) -> Result<UpdateStatusDto, AppError> {
        if self.network != network {
            self.stop_active().await;
            self.backend.clear();
            self.network = network;
            self.state = RuntimeState::idle();
            self.reset_throttle();
            self.publish_transition();
        }
        Ok(self.status())
    }

    fn handle_completion(&mut self, completion: Completion) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.id != completion.op_id {
            return;
        }
        let expected_kind = active.kind;
        let result_kind = match &completion.result {
            CompletionResult::Check(_) => ActiveKind::Check,
            CompletionResult::Download(_) => ActiveKind::Download,
            CompletionResult::Install(_) => ActiveKind::Install,
        };
        if expected_kind != result_kind {
            return;
        }
        // The task has completed; clear the active slot before continuing so
        // follow-up operations (install, retry) are not rejected as busy.
        self.clear_active();
        match completion.result {
            CompletionResult::Check(outcome) => self.finish_check(outcome),
            CompletionResult::Download(outcome) => self.finish_download(outcome),
            CompletionResult::Install(outcome) => self.finish_install(outcome),
        }
    }

    fn finish_check(&mut self, outcome: Result<Option<AvailableUpdate>, AppError>) {
        match outcome {
            Ok(None) => {
                self.state.metadata = None;
                self.state.reset_phase(RuntimePhase::UpToDate);
                self.reset_throttle();
                self.publish_transition();
            }
            Ok(Some(update)) => {
                let Some(version) = sanitize_update_version(&update.version) else {
                    self.fail_check(update_check_failed(RULE_UPDATE_INVALID_RESPONSE));
                    return;
                };
                let metadata = AvailableMetadata {
                    version,
                    release_notes: update
                        .release_notes
                        .as_deref()
                        .and_then(sanitize_update_release_notes),
                    release_date: update
                        .release_date
                        .as_deref()
                        .and_then(sanitize_update_release_date),
                };
                self.state.metadata = Some(metadata);
                self.state.reset_phase(RuntimePhase::Available);
                self.reset_throttle();
                self.publish_transition();
            }
            Err(error) => self.fail_check(error),
        }
    }

    fn fail_check(&mut self, error: AppError) {
        self.backend.clear();
        self.state.metadata = None;
        self.state.reset_phase(RuntimePhase::Error { error });
        self.reset_throttle();
        self.publish_transition();
    }

    fn finish_download(&mut self, outcome: Result<DownloadSummary, AppError>) {
        match outcome {
            Ok(summary) => {
                self.state.downloaded_bytes = summary.downloaded_bytes;
                if summary.total_bytes.is_some() {
                    self.state.total_bytes = summary.total_bytes;
                }
                self.state.phase = RuntimePhase::Ready;
                self.reset_throttle();
                self.publish_transition();
                self.start_install();
            }
            Err(error) => {
                self.backend.clear();
                self.state.metadata = None;
                self.state.reset_phase(RuntimePhase::Error { error });
                self.reset_throttle();
                self.publish_transition();
            }
        }
    }

    fn finish_install(&mut self, outcome: Result<(), AppError>) {
        match outcome {
            Ok(()) => {
                // Installation is in progress until the process restarts or
                // exits; no further command is accepted from this phase.
            }
            Err(error) => {
                self.backend.clear();
                self.state.metadata = None;
                self.state.reset_phase(RuntimePhase::Error { error });
                self.reset_throttle();
                self.publish_transition();
            }
        }
    }

    fn clear_active(&mut self) {
        if let Some(active) = self.active.take() {
            active.task.abort();
        }
    }

    async fn stop_active(&mut self) {
        let Some(active) = self.active.take() else {
            return;
        };
        if let Some(cancel) = active.cancel
            && cancel.send(true).is_err()
        {
            debug!(rule = "cancel_closed", "update task already finished");
        }
        active.task.abort();
        match active.task.await {
            Ok(()) => {}
            Err(error) if error.is_cancelled() => {}
            Err(_) => warn!(rule = "task_failed", "update operation task failed"),
        }
    }

    fn allocate_op_id(&mut self) -> u64 {
        let id = self.next_op_id;
        self.next_op_id = self.next_op_id.wrapping_add(1).max(1);
        id
    }

    fn handle_progress(&mut self, update: &ProgressUpdate) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.id != update.op_id || active.kind != ActiveKind::Download {
            return;
        }
        self.state.downloaded_bytes = update.downloaded_bytes;
        if update.total_bytes.is_some() {
            self.state.total_bytes = update.total_bytes;
        }
        if self.subscriber.is_none() {
            return;
        }
        let now = tokio::time::Instant::now();
        if let Some(last) = self.last_publish {
            let due = last + PROGRESS_PUBLISH_INTERVAL;
            if now < due {
                self.progress_deadline = Some(match self.progress_deadline {
                    Some(existing) => existing.min(due),
                    None => due,
                });
                return;
            }
        }
        self.publish_status();
        self.last_publish = Some(now);
        self.progress_deadline = None;
    }

    fn flush_progress(&mut self) {
        self.progress_deadline = None;
        if self.subscriber.is_some() {
            self.publish_status();
            self.last_publish = Some(tokio::time::Instant::now());
        }
    }

    fn reset_throttle(&mut self) {
        self.last_publish = None;
        self.progress_deadline = None;
    }

    fn publish_transition(&mut self) {
        self.reset_throttle();
        self.publish_status();
        self.last_publish = Some(tokio::time::Instant::now());
    }

    fn publish_status(&mut self) {
        let status = self.status();
        let Some(subscriber) = self.subscriber.as_mut() else {
            return;
        };
        let envelope = EventEnvelope::new(
            subscriber.next_seq,
            current_time_ms(),
            UpdateStreamEvent::Status { status },
        );
        if subscriber.sink.send(envelope) {
            subscriber.next_seq = subscriber.next_seq.saturating_add(1);
        } else {
            warn!(
                rule = "channel_closed",
                "update status channel closed; waiting for resubscribe"
            );
            self.subscriber = None;
        }
    }

    fn status(&self) -> UpdateStatusDto {
        let support = self.backend.support();
        let (phase, error, runtime_visible) = if self.settings.enabled {
            match support {
                UpdateSupport::Unsupported => (UpdatePhaseDto::Unsupported, None, false),
                UpdateSupport::Unconfigured => (UpdatePhaseDto::Unconfigured, None, false),
                UpdateSupport::Ready => match &self.state.phase {
                    RuntimePhase::Idle => (UpdatePhaseDto::Idle, None, true),
                    RuntimePhase::Checking => (UpdatePhaseDto::Checking, None, true),
                    RuntimePhase::UpToDate => (UpdatePhaseDto::UpToDate, None, true),
                    RuntimePhase::Available => (UpdatePhaseDto::Available, None, true),
                    RuntimePhase::Downloading => (UpdatePhaseDto::Downloading, None, true),
                    RuntimePhase::Ready => (UpdatePhaseDto::Ready, None, true),
                    RuntimePhase::Installing => (UpdatePhaseDto::Installing, None, true),
                    RuntimePhase::Error { error } => {
                        (UpdatePhaseDto::Error, Some(error.clone()), true)
                    }
                },
            }
        } else {
            (UpdatePhaseDto::Disabled, None, false)
        };
        let metadata = runtime_visible
            .then_some(self.state.metadata.as_ref())
            .flatten();
        let (downloaded_bytes, total_bytes) = if runtime_visible {
            (self.state.downloaded_bytes, self.state.total_bytes)
        } else {
            (0, None)
        };
        UpdateStatusDto {
            phase,
            current_version: self.current_version.clone(),
            available_version: metadata.map(|value| value.version.clone()),
            release_notes: metadata.and_then(|value| value.release_notes.clone()),
            release_date: metadata.and_then(|value| value.release_date.clone()),
            downloaded_bytes,
            total_bytes,
            error,
        }
    }
}

/// Spawns a task on the current Tokio runtime, or on Tauri's global runtime
/// when called from a synchronous context.
fn spawn_task<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(future)
    } else {
        tauri::async_runtime::handle().inner().spawn(future)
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
    use std::collections::VecDeque;
    use std::sync::MutexGuard;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use swarm_ipc::update::{
        CODE_UPDATE_BUSY, CODE_UPDATE_DISABLED, CODE_UPDATE_NOT_READY, CODE_UPDATE_UNCONFIGURED,
        CODE_UPDATE_UNSUPPORTED, RULE_UPDATE_INVALID_RESPONSE, UpdatePhaseDto,
    };
    use tokio::sync::Notify;

    use super::*;

    #[derive(Clone)]
    struct FakeBackend {
        inner: Arc<FakeInner>,
    }

    struct FakeInner {
        support: UpdateSupport,
        version: String,
        check_pending: AtomicBool,
        check_results: Mutex<VecDeque<Result<Option<AvailableUpdate>, AppError>>>,
        check_calls: Mutex<Vec<(UpdateChannel, NetworkSettings)>>,
        clear_calls: AtomicUsize,
        download_slot: Mutex<Option<DownloadProgress>>,
        download_started: Notify,
        download_release: Notify,
        download_result: Mutex<Result<DownloadSummary, AppError>>,
        install_calls: AtomicUsize,
        install_result: Mutex<Result<(), AppError>>,
    }

    impl FakeBackend {
        fn new(support: UpdateSupport) -> Self {
            Self {
                inner: Arc::new(FakeInner {
                    support,
                    version: "1.0.0".to_owned(),
                    check_pending: AtomicBool::new(false),
                    check_results: Mutex::new(VecDeque::new()),
                    check_calls: Mutex::new(Vec::new()),
                    clear_calls: AtomicUsize::new(0),
                    download_slot: Mutex::new(None),
                    download_started: Notify::new(),
                    download_release: Notify::new(),
                    download_result: Mutex::new(Ok(DownloadSummary {
                        downloaded_bytes: 100,
                        total_bytes: Some(100),
                    })),
                    install_calls: AtomicUsize::new(0),
                    install_result: Mutex::new(Ok(())),
                }),
            }
        }

        fn check_results(
            &self,
        ) -> MutexGuard<'_, VecDeque<Result<Option<AvailableUpdate>, AppError>>> {
            self.inner
                .check_results
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        }

        fn push_check(&self, result: Result<Option<AvailableUpdate>, AppError>) {
            self.check_results().push_back(result);
        }

        fn set_check_pending(&self, pending: bool) {
            self.inner.check_pending.store(pending, Ordering::SeqCst);
        }

        fn check_calls(&self) -> Vec<(UpdateChannel, NetworkSettings)> {
            self.inner
                .check_calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn clear_calls(&self) -> usize {
            self.inner.clear_calls.load(Ordering::SeqCst)
        }

        fn install_calls(&self) -> usize {
            self.inner.install_calls.load(Ordering::SeqCst)
        }

        fn set_download_result(&self, result: Result<DownloadSummary, AppError>) {
            *self
                .inner
                .download_result
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = result;
        }

        fn take_progress(&self) -> DownloadProgress {
            self.inner
                .download_slot
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .expect("download progress slot")
        }

        fn release_download(&self) {
            self.inner.download_release.notify_one();
        }
    }

    impl UpdateBackend for FakeBackend {
        fn support(&self) -> UpdateSupport {
            self.inner.support
        }

        fn current_version(&self) -> String {
            self.inner.version.clone()
        }

        fn check<'a>(
            &'a self,
            channel: UpdateChannel,
            network: &'a NetworkSettings,
            _cancel: watch::Receiver<bool>,
        ) -> UpdateFuture<'a, Option<AvailableUpdate>> {
            self.inner
                .check_calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((channel, network.clone()));
            let pending = self.inner.check_pending.load(Ordering::SeqCst);
            let result = self
                .inner
                .check_results
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pop_front()
                .unwrap_or(Ok(None));
            Box::pin(async move {
                if pending {
                    let () = std::future::pending().await;
                }
                result
            })
        }

        fn download(
            &self,
            progress: DownloadProgress,
            _cancel: watch::Receiver<bool>,
        ) -> UpdateFuture<'_, DownloadSummary> {
            let slot = &self.inner.download_slot;
            let started = &self.inner.download_started;
            let release = &self.inner.download_release;
            let result_slot = &self.inner.download_result;
            Box::pin(async move {
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
                started.notify_one();
                release.notified().await;
                result_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone()
            })
        }

        fn install(&self) -> UpdateFuture<'_, ()> {
            self.inner.install_calls.fetch_add(1, Ordering::SeqCst);
            let result = self
                .inner
                .install_result
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            Box::pin(async move { result })
        }

        fn clear(&self) {
            self.inner.clear_calls.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct RecordingSink {
        events: Mutex<Vec<EventEnvelope<UpdateStreamEvent>>>,
        fail: AtomicBool,
    }

    impl RecordingSink {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                events: Mutex::new(Vec::new()),
                fail: AtomicBool::new(false),
            })
        }

        fn set_fail(&self, fail: bool) {
            self.fail.store(fail, Ordering::SeqCst);
        }

        fn events(&self) -> Vec<EventEnvelope<UpdateStreamEvent>> {
            self.events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }

        fn len(&self) -> usize {
            self.events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
        }

        fn last_status(&self) -> Option<UpdateStatusDto> {
            self.events()
                .last()
                .map(|envelope| match &envelope.payload {
                    UpdateStreamEvent::Snapshot { status }
                    | UpdateStreamEvent::Status { status } => status.clone(),
                })
        }
    }

    impl UpdateEventSink for RecordingSink {
        fn send(&self, envelope: EventEnvelope<UpdateStreamEvent>) -> bool {
            if self.fail.load(Ordering::SeqCst) {
                return false;
            }
            self.events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(envelope);
            true
        }
    }

    fn enabled_settings(channel: UpdateChannel) -> UpdateSettings {
        UpdateSettings {
            enabled: true,
            channel,
        }
    }

    fn available(version: &str, notes: Option<&str>, date: Option<&str>) -> AvailableUpdate {
        AvailableUpdate {
            version: version.to_owned(),
            release_notes: notes.map(str::to_owned),
            release_date: date.map(str::to_owned),
        }
    }

    async fn settle() {
        for _ in 0..32 {
            tokio::task::yield_now().await;
        }
    }

    async fn wait_for_phase(
        controller: &UpdateController,
        sink: &RecordingSink,
        expected: UpdatePhaseDto,
    ) -> UpdateStatusDto {
        for _ in 0..512 {
            if let Some(status) = sink.last_status()
                && status.phase == expected
            {
                return status;
            }
            if let Ok(status) = controller.status().await
                && status.phase == expected
            {
                return status;
            }
            tokio::task::yield_now().await;
        }
        panic!(
            "phase {expected:?} not reached; last status: {:?}",
            sink.last_status()
        );
    }

    async fn wait_for_controller_phase(
        controller: &UpdateController,
        expected: UpdatePhaseDto,
    ) -> UpdateStatusDto {
        for _ in 0..512 {
            if let Ok(status) = controller.status().await
                && status.phase == expected
            {
                return status;
            }
            tokio::task::yield_now().await;
        }
        panic!("controller phase {expected:?} not reached");
    }

    async fn wait_for_progress(sink: &RecordingSink, downloaded: u64) -> UpdateStatusDto {
        for _ in 0..512 {
            if let Some(status) = sink.last_status()
                && status.downloaded_bytes == downloaded
                && status.phase == UpdatePhaseDto::Downloading
            {
                return status;
            }
            tokio::task::yield_now().await;
        }
        panic!(
            "progress {downloaded} not published; last status: {:?}",
            sink.last_status()
        );
    }

    fn rule(error: &AppError) -> Option<&str> {
        error.details.get("rule").map(String::as_str)
    }

    #[test]
    fn unsupported_backend_fails_closed_for_every_operation() {
        let backend = UnsupportedBackend::with_version("9.9.9");
        assert_eq!(backend.support(), UpdateSupport::Unsupported);
        assert_eq!(backend.current_version(), "9.9.9");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        rt.block_on(async {
            let (_cancel_tx, cancel_rx) = watch::channel(false);
            let error = backend
                .check(
                    UpdateChannel::Stable,
                    &NetworkSettings::default(),
                    cancel_rx,
                )
                .await
                .expect_err("check unsupported");
            assert_eq!(error.code, CODE_UPDATE_UNSUPPORTED);
            assert_eq!(rule(&error), Some(RULE_UPDATE_UNSUPPORTED));
            let (_cancel_tx, cancel_rx) = watch::channel(false);
            let error = backend
                .download(DownloadProgress::new(|_, _| {}), cancel_rx)
                .await
                .expect_err("download unsupported");
            assert_eq!(error.code, CODE_UPDATE_UNSUPPORTED);
            let error = backend.install().await.expect_err("install unsupported");
            assert_eq!(error.code, CODE_UPDATE_UNSUPPORTED);
        });
    }

    #[tokio::test(start_paused = true)]
    async fn phase_precedence_orders_disabled_unsupported_unconfigured_ready() {
        let unsupported = FakeBackend::new(UpdateSupport::Unsupported);
        let controller = UpdateController::start(
            Arc::new(unsupported),
            UpdateSettings::default(),
            NetworkSettings::default(),
        );
        let status = controller.status().await.expect("status");
        assert_eq!(status.phase, UpdatePhaseDto::Disabled);
        assert_eq!(status.current_version, "1.0.0");
        let error = controller.check().await.expect_err("disabled check");
        assert_eq!(error.code, CODE_UPDATE_DISABLED);
        controller
            .set_settings(enabled_settings(UpdateChannel::Stable))
            .await
            .expect("enable");
        let status = controller.status().await.expect("status");
        assert_eq!(status.phase, UpdatePhaseDto::Unsupported);
        let error = controller.check().await.expect_err("unsupported check");
        assert_eq!(error.code, CODE_UPDATE_UNSUPPORTED);
        controller.shutdown().await;

        let unconfigured = FakeBackend::new(UpdateSupport::Unconfigured);
        let controller = UpdateController::start(
            Arc::new(unconfigured),
            UpdateSettings::default(),
            NetworkSettings::default(),
        );
        let status = controller.status().await.expect("status");
        assert_eq!(status.phase, UpdatePhaseDto::Disabled);
        controller
            .set_settings(enabled_settings(UpdateChannel::Stable))
            .await
            .expect("enable");
        let status = controller.status().await.expect("status");
        assert_eq!(status.phase, UpdatePhaseDto::Unconfigured);
        let error = controller.check().await.expect_err("unconfigured check");
        assert_eq!(error.code, CODE_UPDATE_UNCONFIGURED);
        controller.shutdown().await;

        let ready = FakeBackend::new(UpdateSupport::Ready);
        let controller = UpdateController::start(
            Arc::new(ready),
            UpdateSettings::default(),
            NetworkSettings::default(),
        );
        let status = controller.status().await.expect("status");
        assert_eq!(status.phase, UpdatePhaseDto::Disabled);
        controller
            .set_settings(enabled_settings(UpdateChannel::Beta))
            .await
            .expect("enable");
        let status = controller.status().await.expect("status");
        assert_eq!(status.phase, UpdatePhaseDto::Idle);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn check_reports_up_to_date_and_sanitized_available_release() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.push_check(Ok(None));
        backend.push_check(Ok(Some(available(
            " \u{202e}2.0.0\n",
            Some("Line 1\r\n\u{202e}Line 2\tTabbed\u{0007}"),
            Some(" 2026-12-31T12:00:00Z\n"),
        ))));
        backend.push_check(Ok(Some(available("\u{202e}", None, None))));
        let controller = UpdateController::start(
            Arc::new(backend.clone()),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );

        let status = controller.check().await.expect("start check");
        assert_eq!(status.phase, UpdatePhaseDto::Checking);
        let status = wait_for_controller_phase(&controller, UpdatePhaseDto::UpToDate).await;
        assert_eq!(status.phase, UpdatePhaseDto::UpToDate);
        assert_eq!(status.available_version, None);

        controller.check().await.expect("start check");
        let mut last = controller.status().await.expect("status");
        for _ in 0..512 {
            last = controller.status().await.expect("status");
            if last.phase == UpdatePhaseDto::Available {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(last.phase, UpdatePhaseDto::Available);
        assert_eq!(last.available_version.as_deref(), Some("2.0.0"));
        assert_eq!(last.release_notes.as_deref(), Some("Line 1\nLine 2 Tabbed"));
        assert_eq!(last.release_date.as_deref(), Some("2026-12-31T12:00:00Z"));

        controller.check().await.expect("start check");
        let mut last = controller.status().await.expect("status");
        for _ in 0..512 {
            last = controller.status().await.expect("status");
            if last.phase == UpdatePhaseDto::Error {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(last.phase, UpdatePhaseDto::Error);
        assert_eq!(last.available_version, None);
        let error = last.error.expect("error");
        assert_eq!(error.code, "update_check_failed");
        assert_eq!(rule(&error), Some(RULE_UPDATE_INVALID_RESPONSE));
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn download_progress_is_coalesced_and_install_runs_once() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.push_check(Ok(Some(available("2.0.0", Some("notes"), None))));
        let controller = UpdateController::start(
            Arc::new(backend.clone()),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );
        let sink = RecordingSink::new();
        let snapshot = controller.subscribe(sink.clone()).await.expect("subscribe");
        assert_eq!(snapshot.phase, UpdatePhaseDto::Idle);
        controller.check().await.expect("check");
        wait_for_phase(&controller, &sink, UpdatePhaseDto::Available).await;

        let status = controller
            .download_and_install()
            .await
            .expect("start download");
        assert_eq!(status.phase, UpdatePhaseDto::Downloading);
        let before_progress = sink.len();
        backend.inner.download_started.notified().await;
        let progress = backend.take_progress();
        progress.report(10, Some(100));
        progress.report(20, Some(100));
        progress.report(30, Some(100));
        settle().await;
        assert_eq!(
            sink.len(),
            before_progress,
            "progress suppressed before 250ms"
        );

        tokio::time::advance(Duration::from_millis(250)).await;
        let status = wait_for_progress(&sink, 30).await;
        assert_eq!(status.total_bytes, Some(100));
        let after_first = sink.len();

        progress.report(40, Some(100));
        settle().await;
        progress.report(50, Some(100));
        settle().await;
        assert_eq!(sink.len(), after_first, "progress suppressed within window");
        tokio::time::advance(Duration::from_millis(250)).await;
        let status = wait_for_progress(&sink, 50).await;
        assert_eq!(status.total_bytes, Some(100));

        backend.release_download();
        let status = wait_for_phase(&controller, &sink, UpdatePhaseDto::Installing).await;
        assert_eq!(status.available_version.as_deref(), Some("2.0.0"));
        assert_eq!(backend.install_calls(), 1);
        let ready_seen = sink.events().iter().any(|envelope| {
            matches!(
                &envelope.payload,
                UpdateStreamEvent::Status { status }
                    if status.phase == UpdatePhaseDto::Ready
                        && status.downloaded_bytes == 100
                        && status.total_bytes == Some(100)
            )
        });
        assert!(ready_seen, "Ready transition published before install");
        let error = controller
            .cancel()
            .await
            .expect_err("installing is not cancellable");
        assert_eq!(error.code, CODE_UPDATE_NOT_READY);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_check_clears_pending_and_cancel_download_keeps_retryable_metadata() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.set_check_pending(true);
        let controller = UpdateController::start(
            Arc::new(backend.clone()),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );
        let check = controller.check().await.expect("start check");
        assert_eq!(check.phase, UpdatePhaseDto::Checking);
        let clears_before = backend.clear_calls();
        let cancelled = controller.cancel().await.expect("cancel check");
        assert_eq!(cancelled.phase, UpdatePhaseDto::Idle);
        assert_eq!(backend.clear_calls(), clears_before + 1);

        backend.set_check_pending(false);
        backend.push_check(Ok(Some(available("2.0.0", None, None))));
        controller.check().await.expect("check");
        let mut status = controller.status().await.expect("status");
        for _ in 0..512 {
            status = controller.status().await.expect("status");
            if status.phase == UpdatePhaseDto::Available {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(status.phase, UpdatePhaseDto::Available);

        controller
            .download_and_install()
            .await
            .expect("start download");
        backend.inner.download_started.notified().await;
        let clears_before = backend.clear_calls();
        let cancelled = controller.cancel().await.expect("cancel download");
        assert_eq!(cancelled.phase, UpdatePhaseDto::Available);
        assert_eq!(cancelled.available_version.as_deref(), Some("2.0.0"));
        assert_eq!(cancelled.downloaded_bytes, 0);
        assert_eq!(cancelled.total_bytes, None);
        assert_eq!(
            backend.clear_calls(),
            clears_before,
            "metadata retained for retry"
        );

        controller
            .download_and_install()
            .await
            .expect("retry download");
        backend.inner.download_started.notified().await;
        let _progress = backend.take_progress();
        backend.release_download();
        let status = wait_for_controller_phase(&controller, UpdatePhaseDto::Installing).await;
        assert_eq!(status.available_version.as_deref(), Some("2.0.0"));
        assert_eq!(backend.install_calls(), 1);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn busy_and_wrong_phase_errors_are_stable() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.set_check_pending(true);
        let controller = UpdateController::start(
            Arc::new(backend.clone()),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );
        let error = controller
            .download_and_install()
            .await
            .expect_err("not available");
        assert_eq!(error.code, CODE_UPDATE_NOT_READY);
        controller.check().await.expect("start check");
        let error = controller.check().await.expect_err("busy");
        assert_eq!(error.code, CODE_UPDATE_BUSY);
        let error = controller.download_and_install().await.expect_err("busy");
        assert_eq!(error.code, CODE_UPDATE_BUSY);
        controller.cancel().await.expect("cancel");
        assert_eq!(
            controller.status().await.expect("status").phase,
            UpdatePhaseDto::Idle
        );
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn settings_and_network_changes_reset_and_capture_policy() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.push_check(Ok(Some(available("2.0.0", None, None))));
        backend.push_check(Ok(None));
        let controller = UpdateController::start(
            Arc::new(backend.clone()),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );
        controller.check().await.expect("check stable");
        let mut status = controller.status().await.expect("status");
        for _ in 0..512 {
            status = controller.status().await.expect("status");
            if status.phase == UpdatePhaseDto::Available {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(status.phase, UpdatePhaseDto::Available);

        let reset = controller
            .set_settings(enabled_settings(UpdateChannel::Beta))
            .await
            .expect("change channel");
        assert_eq!(reset.phase, UpdatePhaseDto::Idle);
        assert_eq!(reset.available_version, None);
        controller.check().await.expect("check beta");
        let mut status = controller.status().await.expect("status");
        for _ in 0..512 {
            status = controller.status().await.expect("status");
            if status.phase == UpdatePhaseDto::UpToDate {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(status.phase, UpdatePhaseDto::UpToDate);
        let calls = backend.check_calls();
        assert_eq!(
            calls
                .iter()
                .map(|(channel, _)| *channel)
                .collect::<Vec<_>>(),
            vec![UpdateChannel::Stable, UpdateChannel::Beta]
        );

        let network = NetworkSettings {
            proxy_url: Some("socks5://127.0.0.1:1080".into()),
            ..NetworkSettings::default()
        };
        let reset = controller
            .set_network(network.clone())
            .await
            .expect("change network");
        assert_eq!(reset.phase, UpdatePhaseDto::Idle);
        backend.push_check(Ok(None));
        controller.check().await.expect("check networked");
        settle().await;
        let calls = backend.check_calls();
        assert_eq!(
            calls.last().map(|(_, captured)| captured.clone()),
            Some(network)
        );

        let disabled = controller
            .set_settings(UpdateSettings::default())
            .await
            .expect("disable");
        assert_eq!(disabled.phase, UpdatePhaseDto::Disabled);
        assert_eq!(disabled.available_version, None);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn subscribe_snapshot_sequences_and_resets_after_failed_send() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.push_check(Ok(Some(available("2.0.0", Some("notes"), None))));
        let controller = UpdateController::start(
            Arc::new(backend),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );
        let sink = RecordingSink::new();
        let snapshot = controller.subscribe(sink.clone()).await.expect("subscribe");
        assert_eq!(snapshot.phase, UpdatePhaseDto::Idle);
        let events = sink.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events.first().expect("snapshot").seq, 1);
        assert!(matches!(
            events.first().expect("snapshot").payload,
            UpdateStreamEvent::Snapshot { .. }
        ));

        controller.check().await.expect("check");
        wait_for_phase(&controller, &sink, UpdatePhaseDto::Available).await;
        let seqs: Vec<u64> = sink.events().iter().map(|event| event.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3]);
        assert!(matches!(
            sink.events().get(1).expect("checking").payload,
            UpdateStreamEvent::Status { .. }
        ));

        sink.set_fail(true);
        let status = controller
            .set_settings(enabled_settings(UpdateChannel::Beta))
            .await
            .expect("change channel");
        assert_eq!(status.phase, UpdatePhaseDto::Idle);
        let count = sink.len();
        sink.set_fail(false);
        controller
            .set_settings(enabled_settings(UpdateChannel::Stable))
            .await
            .expect("change back");
        assert_eq!(sink.len(), count, "subscriber cleared after failed send");

        let snapshot = controller
            .subscribe(sink.clone())
            .await
            .expect("resubscribe");
        assert_eq!(snapshot.phase, UpdatePhaseDto::Idle);
        let events = sink.events();
        let latest = events.last().expect("fresh snapshot");
        assert_eq!(latest.seq, 1);
        assert!(matches!(latest.payload, UpdateStreamEvent::Snapshot { .. }));
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn download_error_and_install_error_clear_and_report_error_phase() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.push_check(Ok(Some(available("2.0.0", None, None))));
        let controller = UpdateController::start(
            Arc::new(backend.clone()),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );
        controller.check().await.expect("check");
        let mut status = controller.status().await.expect("status");
        for _ in 0..512 {
            status = controller.status().await.expect("status");
            if status.phase == UpdatePhaseDto::Available {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(status.phase, UpdatePhaseDto::Available);

        backend.set_download_result(Err(swarm_ipc::update::update_download_failed("network")));
        controller
            .download_and_install()
            .await
            .expect("start download");
        backend.inner.download_started.notified().await;
        let _progress = backend.take_progress();
        backend.release_download();
        let status = wait_for_controller_phase(&controller, UpdatePhaseDto::Error).await;
        assert_eq!(
            status.error.as_ref().map(|error| error.code.as_str()),
            Some("update_download_failed")
        );
        assert_eq!(status.available_version, None);
        assert_eq!(backend.install_calls(), 0);

        backend.set_download_result(Ok(DownloadSummary {
            downloaded_bytes: 100,
            total_bytes: Some(100),
        }));
        backend.push_check(Ok(Some(available("2.0.0", None, None))));
        controller.check().await.expect("recheck");
        let mut status = controller.status().await.expect("status");
        for _ in 0..512 {
            status = controller.status().await.expect("status");
            if status.phase == UpdatePhaseDto::Available {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(status.phase, UpdatePhaseDto::Available);
        *backend
            .inner
            .install_result
            .lock()
            .unwrap_or_else(PoisonError::into_inner) =
            Err(swarm_ipc::update::update_install_failed("install"));
        controller
            .download_and_install()
            .await
            .expect("start download");
        backend.inner.download_started.notified().await;
        let _progress = backend.take_progress();
        backend.release_download();
        let status = wait_for_controller_phase(&controller, UpdatePhaseDto::Error).await;
        assert_eq!(
            status.error.as_ref().map(|error| error.code.as_str()),
            Some("update_install_failed")
        );
        assert_eq!(backend.install_calls(), 1);
        controller.shutdown().await;
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_cancels_active_operation_and_closes_controller() {
        let backend = FakeBackend::new(UpdateSupport::Ready);
        backend.set_check_pending(true);
        let controller = UpdateController::start(
            Arc::new(backend),
            enabled_settings(UpdateChannel::Stable),
            NetworkSettings::default(),
        );
        controller.check().await.expect("start check");
        controller.shutdown().await;
        let error = controller
            .status()
            .await
            .expect_err("closed after shutdown");
        assert_eq!(error.code, "internal");
        controller.shutdown().await;
    }
}
