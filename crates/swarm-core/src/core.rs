//! Core actor, public handle, and orchestration between engine and store.
//!
//! `Core` is a lightweight handle to a single actor task that owns all
//! mutable core state (queue, runtimes, settings, coalescing buffers). Every
//! public method sends one bounded command and awaits its reply, so commands
//! are serialized without locks held across `.await`. The actor and optional
//! sampling task are owned, observe a [`CancellationToken`], and are joined in
//! [`Core::shutdown`]. Teardown persists the queue order first and only then
//! shuts the engine down gracefully.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use swarm_domain::{InfoHash, TorrentState};
use swarm_engine::{
    AddOptions, EngineError, FileSelection, TorrentEngine, TorrentSource, TorrentStats,
};
use swarm_store::{NewTorrent, Store, TorrentMeta};

use crate::actions::CompletionActions;
use crate::clock::Clock;
use crate::error::CoreError;
use crate::events::{CoreEvent, RemovalReason, TorrentSnapshot, TorrentStatsSnapshot};
use crate::goals::{SeedGoal, SeedGoalAction, SeedTimer};
use crate::queue::{QueueFacts, QueueIntent, QueueLimits, QueueManager, SlotClass};
use crate::settings::{AppSettings, SettingsService, SpeedLimits, SpeedSettings};

/// Minimum interval between coalesced `StatsUpdated` events (4 Hz).
pub const STATS_MIN_INTERVAL_MS: u64 = 250;

/// Default interval between automatic background samples.
pub const DEFAULT_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);

/// Capacity of the bounded command channel (backpressure: callers await send).
const COMMAND_CHANNEL_CAPACITY: usize = 64;

/// Capacity of the bounded event broadcast channel (slow subscribers lag and
/// recover from a fresh snapshot).
const EVENT_CHANNEL_CAPACITY: usize = 64;

/// Options controlling a [`Core`] instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreOptions {
    /// Interval between automatic background samples, or `None` to disable
    /// background sampling so a caller (or test) drives [`Core::sample`].
    ///
    /// A zero interval is rejected.
    pub sample_interval: Option<Duration>,
}

impl Default for CoreOptions {
    fn default() -> Self {
        Self {
            sample_interval: Some(DEFAULT_SAMPLE_INTERVAL),
        }
    }
}

/// Request to add one torrent through the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddTorrentRequest {
    /// Torrent source: `.torrent` bytes, magnet link, or HTTP(S) URL.
    pub source: TorrentSource,
    /// Initial file selection.
    pub file_selection: FileSelection,
    /// Explicit output folder; when `None` the engine chooses the default.
    pub output_folder: Option<PathBuf>,
    /// Additional validated tracker URLs.
    pub trackers: Vec<String>,
    /// When `true`, the torrent bypasses active-slot limits.
    pub force_start: bool,
}

impl AddTorrentRequest {
    /// Creates a request that downloads all files with queue-managed start.
    #[must_use]
    pub fn new(source: TorrentSource) -> Self {
        Self {
            source,
            file_selection: FileSelection::All,
            output_folder: None,
            trackers: Vec::new(),
            force_start: false,
        }
    }
}

/// Outcome of startup reconciliation between the store and the engine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartupReport {
    /// Managed torrents in restored queue order after startup.
    pub restored: Vec<InfoHash>,
    /// Engine torrents that were missing from the store and were adopted into it.
    pub adopted: Vec<InfoHash>,
    /// Stale store rows with no matching engine torrent that were pruned.
    pub pruned: Vec<InfoHash>,
}

/// Handle to the running core actor.
///
/// The handle is cheap to share behind an `Arc`; all methods take `&self`.
/// Call [`Core::shutdown`] to cancel background work and join the actor;
/// dropping the handle cancels the actor token but does not wait for teardown.
pub struct Core {
    commands: mpsc::Sender<Command>,
    events: broadcast::Sender<CoreEvent>,
    cancel: CancellationToken,
    handles: std::sync::Mutex<ShutdownHandles>,
    shutdown_gate: tokio::sync::Mutex<()>,
}

struct ShutdownHandles {
    supervisor: Option<JoinHandle<()>>,
    actor: Option<JoinHandle<Result<(), CoreError>>>,
}

impl Core {
    /// Loads persisted settings, reconciles the store with the engine,
    /// restores the queue in persisted order, and starts the actor.
    ///
    /// Restored torrents are treated as desired-active and the queue grants
    /// slots in persisted order up to the configured limits; every engine
    /// torrent that reports an active state first is paused so the queue is
    /// the only authority over what runs. Store rows with no engine torrent
    /// are pruned (their files are untouched and listed in
    /// [`StartupReport::pruned`]); engine torrents missing from the store are
    /// adopted into it.
    pub async fn start(
        engine: Arc<dyn TorrentEngine>,
        store: Arc<dyn Store>,
        clock: Arc<dyn Clock>,
        options: CoreOptions,
    ) -> Result<(Self, StartupReport), CoreError> {
        if options.sample_interval == Some(Duration::ZERO) {
            return Err(CoreError::InvalidInput {
                field: "sample_interval",
                rule: "zero",
            });
        }
        let settings_service = SettingsService::new();
        let settings = settings_service.load(store.as_ref()).await?;
        let now = clock.now_ms();
        let (entries, mut report) = collect_startup_entries(&engine, &store, now).await?;
        let (queue, runtimes) = build_restored_state(&entries, &settings)?;

        let (events, _initial_receiver) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let mut state = ActorState {
            engine,
            store,
            clock,
            events: events.clone(),
            settings_service,
            settings,
            queue,
            runtimes,
            applied_speed: None,
            last_stats_emit_ms: None,
            last_emitted_stats: None,
            pending_completion_events: Vec::new(),
        };
        state.pause_active_restored().await?;
        state.apply_speed(now)?;
        state.finalize(now, false).await?;
        report.restored = state.queue.order();

        let (commands, command_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let cancel = CancellationToken::new();
        let actor_cancel = cancel.clone();
        let actor = tokio::spawn(run_actor(state, command_rx, actor_cancel));
        let supervisor = options.sample_interval.map(|interval| {
            let commands = commands.clone();
            let supervisor_cancel = cancel.clone();
            tokio::spawn(run_supervisor(commands, supervisor_cancel, interval))
        });

        Ok((
            Self {
                commands,
                events,
                cancel,
                handles: std::sync::Mutex::new(ShutdownHandles {
                    supervisor,
                    actor: Some(actor),
                }),
                shutdown_gate: tokio::sync::Mutex::new(()),
            },
            report,
        ))
    }

    /// Subscribes to the coalesced event bus.
    ///
    /// The channel is bounded (64 events); slow subscribers may observe
    /// `RecvError::Lagged` and recover from [`Core::list`].
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.events.subscribe()
    }

    async fn request<T>(&self, build: impl FnOnce(Reply<T>) -> Command) -> Result<T, CoreError> {
        if self.cancel.is_cancelled() {
            return Err(CoreError::Unavailable);
        }
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(build(sender))
            .await
            .map_err(|_| CoreError::Unavailable)?;
        receiver.await.map_err(|_| CoreError::Unavailable)?
    }

    /// Returns snapshots of every managed torrent in queue order.
    pub async fn list(&self) -> Result<Vec<TorrentSnapshot>, CoreError> {
        self.request(|reply| Command::List { reply }).await
    }

    /// Returns the snapshot for one torrent.
    pub async fn snapshot(&self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::Get { info_hash, reply })
            .await
    }

    /// Adds a torrent and persists its app-level metadata.
    ///
    /// The engine add is rolled back if persisting metadata fails.
    pub async fn add(&self, request: AddTorrentRequest) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::Add { request, reply }).await
    }

    /// Pauses a torrent (user intent) and clears force-start.
    pub async fn pause(&self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::Pause { info_hash, reply })
            .await
    }

    /// Marks a torrent desired-active without force-start.
    pub async fn resume(&self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::Resume { info_hash, reply })
            .await
    }

    /// Marks a torrent desired-active and force-started, bypassing limits.
    pub async fn force_start(&self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::ForceStart { info_hash, reply })
            .await
    }

    /// Removes a torrent from management, optionally deleting its files.
    pub async fn remove(&self, info_hash: InfoHash, delete_files: bool) -> Result<(), CoreError> {
        self.request(|reply| Command::Remove {
            info_hash,
            delete_files,
            reply,
        })
        .await
    }

    /// Rewrites the queue order; `order` must contain every managed torrent
    /// exactly once.
    pub async fn set_queue_order(&self, order: &[InfoHash]) -> Result<(), CoreError> {
        self.request(|reply| Command::SetQueueOrder {
            order: order.to_vec(),
            reply,
        })
        .await
    }

    /// Persists and applies new queue limits, returning the updated settings.
    pub async fn set_queue_limits(&self, limits: QueueLimits) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetQueueLimits { limits, reply })
            .await
    }

    /// Persists and applies new speed settings, returning the updated settings.
    pub async fn set_speed_settings(&self, speed: SpeedSettings) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetSpeedSettings { speed, reply })
            .await
    }

    /// Persists a new default seeding goal, returning the updated settings.
    pub async fn set_seeding_default(&self, goal: SeedGoal) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetSeedingDefault { goal, reply })
            .await
    }

    /// Sets or clears a runtime seeding-goal override for one torrent.
    ///
    /// `None` restores the default from settings. Overrides are not persisted
    /// until the settings UI task (T3.3) adds persistence.
    pub async fn set_seed_goal(
        &self,
        info_hash: InfoHash,
        goal: Option<SeedGoal>,
    ) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::SetSeedGoal {
            info_hash,
            goal,
            reply,
        })
        .await
    }

    /// Persists new completion actions, returning the updated settings.
    pub async fn set_completion_actions(
        &self,
        actions: CompletionActions,
    ) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetCompletionActions { actions, reply })
            .await
    }

    /// Returns the current settings.
    pub async fn settings(&self) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::Settings { reply }).await
    }

    /// Polls the engine once, applies queue and goal rules, and returns
    /// snapshots in queue order.
    pub async fn sample(&self) -> Result<Vec<TorrentSnapshot>, CoreError> {
        self.request(|reply| Command::Sample { reply: Some(reply) })
            .await
    }

    /// Stops background sampling, persists queue order, and shuts the engine
    /// down gracefully. Repeated calls succeed without repeating teardown.
    pub async fn shutdown(&self) -> Result<(), CoreError> {
        let _gate = self.shutdown_gate.lock().await;
        self.cancel.cancel();
        let (supervisor, actor) = {
            let mut handles = self.handles.lock().unwrap_or_else(PoisonError::into_inner);
            (handles.supervisor.take(), handles.actor.take())
        };
        let mut first_error: Option<CoreError> = None;
        if let Some(supervisor) = supervisor
            && supervisor.await.is_err()
        {
            record_error(
                &mut first_error,
                CoreError::Task {
                    operation: "supervisor",
                },
            );
        }
        if let Some(actor) = actor {
            match actor.await {
                Ok(result) => {
                    if let Err(error) = result {
                        record_error(&mut first_error, error);
                    }
                }
                Err(_) => record_error(&mut first_error, CoreError::Task { operation: "actor" }),
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

async fn collect_startup_entries(
    engine: &Arc<dyn TorrentEngine>,
    store: &Arc<dyn Store>,
    now: u64,
) -> Result<
    (
        Vec<(TorrentMeta, swarm_engine::TorrentSummary)>,
        StartupReport,
    ),
    CoreError,
> {
    let engine_summaries = engine.list().map_err(CoreError::Engine)?;
    let mut engine_by_hash: BTreeMap<InfoHash, swarm_engine::TorrentSummary> = engine_summaries
        .into_iter()
        .map(|summary| (summary.info_hash, summary))
        .collect();
    let stored = store.list_torrents().await?;
    let mut report = StartupReport::default();
    let mut ordered_metas: Vec<TorrentMeta> = Vec::new();
    let mut stored_hashes: BTreeSet<InfoHash> = BTreeSet::new();
    for meta in stored {
        if engine_by_hash.contains_key(&meta.info_hash) {
            stored_hashes.insert(meta.info_hash);
            ordered_metas.push(meta);
        } else {
            store.remove_torrent(meta.info_hash).await?;
            report.pruned.push(meta.info_hash);
        }
    }
    for summary in engine_by_hash.values() {
        if stored_hashes.contains(&summary.info_hash) {
            continue;
        }
        let meta = store
            .add_torrent(NewTorrent {
                info_hash: summary.info_hash,
                name: summary.name.clone(),
                output_folder: summary.output_folder.clone(),
                added_at_ms: now,
            })
            .await?;
        report.adopted.push(meta.info_hash);
        ordered_metas.push(meta);
    }
    let mut entries = Vec::with_capacity(ordered_metas.len());
    for meta in ordered_metas {
        let summary = engine_by_hash
            .remove(&meta.info_hash)
            .ok_or(CoreError::TorrentNotFound {
                info_hash: meta.info_hash,
            })?;
        entries.push((meta, summary));
    }
    Ok((entries, report))
}

fn build_restored_state(
    entries: &[(TorrentMeta, swarm_engine::TorrentSummary)],
    settings: &AppSettings,
) -> Result<(QueueManager, BTreeMap<InfoHash, TorrentRuntime>), CoreError> {
    let mut queue = QueueManager::new(settings.queue)?;
    let mut runtimes: BTreeMap<InfoHash, TorrentRuntime> = BTreeMap::new();
    for (meta, summary) in entries {
        queue.insert(meta.info_hash, QueueIntent::Active)?;
        runtimes.insert(
            meta.info_hash,
            TorrentRuntime {
                name: meta.name.clone(),
                output_folder: meta.output_folder.clone(),
                engine_state: summary.stats.state,
                stats: summary.stats.clone(),
                state: TorrentState::Queued,
                complete: is_complete(&summary.stats),
                operation_failed: summary.stats.state == TorrentState::Failed,
                seed_timer: SeedTimer::new(),
                seed_goal: settings.seeding,
                seed_goal_override: None,
                seed_goal_reached: false,
            },
        );
    }
    Ok((queue, runtimes))
}

type Reply<T> = oneshot::Sender<Result<T, CoreError>>;

enum Command {
    List {
        reply: Reply<Vec<TorrentSnapshot>>,
    },
    Get {
        info_hash: InfoHash,
        reply: Reply<TorrentSnapshot>,
    },
    Add {
        request: AddTorrentRequest,
        reply: Reply<TorrentSnapshot>,
    },
    Pause {
        info_hash: InfoHash,
        reply: Reply<TorrentSnapshot>,
    },
    Resume {
        info_hash: InfoHash,
        reply: Reply<TorrentSnapshot>,
    },
    ForceStart {
        info_hash: InfoHash,
        reply: Reply<TorrentSnapshot>,
    },
    Remove {
        info_hash: InfoHash,
        delete_files: bool,
        reply: Reply<()>,
    },
    SetQueueOrder {
        order: Vec<InfoHash>,
        reply: Reply<()>,
    },
    SetQueueLimits {
        limits: QueueLimits,
        reply: Reply<AppSettings>,
    },
    SetSpeedSettings {
        speed: SpeedSettings,
        reply: Reply<AppSettings>,
    },
    SetSeedingDefault {
        goal: SeedGoal,
        reply: Reply<AppSettings>,
    },
    SetSeedGoal {
        info_hash: InfoHash,
        goal: Option<SeedGoal>,
        reply: Reply<TorrentSnapshot>,
    },
    SetCompletionActions {
        actions: CompletionActions,
        reply: Reply<AppSettings>,
    },
    Settings {
        reply: Reply<AppSettings>,
    },
    Sample {
        reply: Option<Reply<Vec<TorrentSnapshot>>>,
    },
}

struct TorrentRuntime {
    name: String,
    output_folder: PathBuf,
    stats: TorrentStats,
    engine_state: TorrentState,
    state: TorrentState,
    complete: bool,
    operation_failed: bool,
    seed_timer: SeedTimer,
    seed_goal: SeedGoal,
    seed_goal_override: Option<SeedGoal>,
    seed_goal_reached: bool,
}

struct ActorState {
    engine: Arc<dyn TorrentEngine>,
    store: Arc<dyn Store>,
    clock: Arc<dyn Clock>,
    events: broadcast::Sender<CoreEvent>,
    settings_service: SettingsService,
    settings: AppSettings,
    queue: QueueManager,
    runtimes: BTreeMap<InfoHash, TorrentRuntime>,
    applied_speed: Option<(SpeedLimits, bool)>,
    last_stats_emit_ms: Option<u64>,
    last_emitted_stats: Option<Vec<TorrentStatsSnapshot>>,
    pending_completion_events: Vec<CoreEvent>,
}

async fn run_actor(
    mut state: ActorState,
    mut commands: mpsc::Receiver<Command>,
    cancel: CancellationToken,
) -> Result<(), CoreError> {
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            command = commands.recv() => {
                let Some(command) = command else { break; };
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => break,
                    () = state.handle_command(command) => {}
                }
            }
        }
    }
    state.teardown().await
}

async fn run_supervisor(
    commands: mpsc::Sender<Command>,
    cancel: CancellationToken,
    interval: Duration,
) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first interval tick resolves immediately; consume it so the first
    // background sample happens one interval after startup.
    ticker.tick().await;
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            _ = ticker.tick() => {}
        }
        let (sender, receiver) = oneshot::channel();
        let command = Command::Sample {
            reply: Some(sender),
        };
        tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            sent = commands.send(command) => {
                if sent.is_err() {
                    break;
                }
            }
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => break,
            result = receiver => {
                if let Ok(Err(_)) = result {
                    tracing::warn!(
                        operation = "sample",
                        rule = "background_failure",
                        "background core sample failed"
                    );
                }
            }
        }
    }
}

impl ActorState {
    /// Pauses every restored torrent the engine reports active so the queue
    /// is the only authority over running state at startup.
    async fn pause_active_restored(&mut self) -> Result<(), CoreError> {
        let active_restored: Vec<InfoHash> = self
            .runtimes
            .iter()
            .filter(|(_, runtime)| runtime.engine_state.is_active())
            .map(|(info_hash, _)| *info_hash)
            .collect();
        for info_hash in active_restored {
            self.engine.pause(info_hash).await?;
            if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
                runtime.engine_state = TorrentState::Paused;
                runtime.stats.state = TorrentState::Paused;
            }
        }
        Ok(())
    }

    fn emit(&self, event: CoreEvent) {
        if self.events.receiver_count() == 0 {
            return;
        }
        if self.events.send(event).is_err() {
            tracing::trace!(
                operation = "emit_event",
                "event dropped after subscribers left"
            );
        }
    }

    async fn handle_command(&mut self, command: Command) {
        match command {
            Command::List { reply } => {
                send_reply(reply, Ok(self.list_snapshots()));
            }
            Command::Get { info_hash, reply } => {
                send_reply(reply, self.snapshot(info_hash));
            }
            Command::Add { request, reply } => {
                send_reply(reply, self.handle_add(request).await);
            }
            Command::Pause { info_hash, reply } => {
                send_reply(reply, self.handle_pause(info_hash).await);
            }
            Command::Resume { info_hash, reply } => {
                send_reply(reply, self.handle_resume(info_hash).await);
            }
            Command::ForceStart { info_hash, reply } => {
                send_reply(reply, self.handle_force_start(info_hash).await);
            }
            Command::Remove {
                info_hash,
                delete_files,
                reply,
            } => {
                send_reply(reply, self.handle_remove(info_hash, delete_files).await);
            }
            Command::SetQueueOrder { order, reply } => {
                send_reply(reply, self.handle_set_queue_order(&order).await);
            }
            Command::SetQueueLimits { limits, reply } => {
                send_reply(reply, self.handle_set_queue_limits(limits).await);
            }
            Command::SetSpeedSettings { speed, reply } => {
                send_reply(reply, self.handle_set_speed_settings(speed).await);
            }
            Command::SetSeedingDefault { goal, reply } => {
                send_reply(reply, self.handle_set_seeding_default(goal).await);
            }
            Command::SetSeedGoal {
                info_hash,
                goal,
                reply,
            } => {
                send_reply(reply, self.handle_set_seed_goal(info_hash, goal).await);
            }
            Command::SetCompletionActions { actions, reply } => {
                send_reply(reply, self.handle_set_completion_actions(actions).await);
            }
            Command::Settings { reply } => {
                send_reply(reply, Ok(self.settings.clone()));
            }
            Command::Sample { reply } => {
                let now = self.clock.now_ms();
                let result = self.sample(now).await;
                match reply {
                    Some(reply) => send_reply(reply, result),
                    None => {
                        if result.is_err() {
                            tracing::warn!(
                                operation = "sample",
                                rule = "background_failure",
                                "background core sample failed"
                            );
                        }
                    }
                }
            }
        }
    }

    fn snapshot(&self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        let order = self.queue.order();
        let index = order
            .iter()
            .position(|candidate| *candidate == info_hash)
            .ok_or(CoreError::TorrentNotFound { info_hash })?;
        self.snapshot_at(info_hash, index)
            .ok_or(CoreError::TorrentNotFound { info_hash })
    }

    fn snapshot_at(&self, info_hash: InfoHash, index: usize) -> Option<TorrentSnapshot> {
        let runtime = self.runtimes.get(&info_hash)?;
        let entry = self.queue.get(info_hash)?;
        let mut stats = runtime.stats.clone();
        stats.state = runtime.state;
        Some(TorrentSnapshot {
            info_hash,
            name: runtime.name.clone(),
            output_folder: runtime.output_folder.clone(),
            queue_position: u64::try_from(index).unwrap_or(u64::MAX),
            state: runtime.state,
            stats,
            force_start: entry.force_start(),
            seed_goal: runtime.seed_goal,
            seed_goal_reached: runtime.seed_goal_reached,
        })
    }

    fn list_snapshots(&self) -> Vec<TorrentSnapshot> {
        self.queue
            .order()
            .into_iter()
            .enumerate()
            .filter_map(|(index, info_hash)| self.snapshot_at(info_hash, index))
            .collect()
    }

    fn visible_state(&self, info_hash: InfoHash) -> Option<TorrentState> {
        let runtime = self.runtimes.get(&info_hash)?;
        let entry = self.queue.get(info_hash)?;
        if runtime.operation_failed || runtime.engine_state == TorrentState::Failed {
            return Some(TorrentState::Failed);
        }
        if self.queue.active_class(info_hash).is_some() {
            Some(match runtime.engine_state {
                TorrentState::Paused => TorrentState::Checking,
                other => other,
            })
        } else if runtime.seed_goal_reached || entry.intent() == QueueIntent::Paused {
            Some(TorrentState::Paused)
        } else {
            Some(TorrentState::Queued)
        }
    }

    fn refresh_states(&mut self, now: u64) {
        let order = self.queue.order();
        let mut changes: Vec<(InfoHash, TorrentState)> = Vec::new();
        for info_hash in order {
            let Some(visible) = self.visible_state(info_hash) else {
                continue;
            };
            if let Some(runtime) = self.runtimes.get_mut(&info_hash)
                && runtime.state != visible
            {
                runtime.state = visible;
                changes.push((info_hash, visible));
            }
        }
        for (info_hash, state) in changes {
            self.emit(CoreEvent::TorrentStateChanged {
                info_hash,
                state,
                at_ms: now,
            });
        }
    }

    fn flush_pending_completions(&mut self) {
        let pending = std::mem::take(&mut self.pending_completion_events);
        for event in pending {
            self.emit(event);
        }
    }

    fn observe_stats(&mut self, info_hash: InfoHash, stats: TorrentStats, now: u64) {
        let complete_now = is_complete(&stats);
        let actions = self.settings.completion.clone();
        let default_goal = self.settings.seeding;
        let Some(runtime) = self.runtimes.get_mut(&info_hash) else {
            return;
        };
        runtime.engine_state = stats.state;
        if stats.state == TorrentState::Failed {
            runtime.operation_failed = true;
        }
        runtime.stats = stats;
        if complete_now && !runtime.complete {
            runtime.complete = true;
            self.pending_completion_events
                .push(CoreEvent::TorrentCompleted {
                    info_hash,
                    actions,
                    at_ms: now,
                });
        } else if !complete_now && runtime.complete {
            runtime.complete = false;
            runtime.seed_goal_reached = false;
            if runtime.seed_goal_override.is_none() {
                runtime.seed_goal = default_goal;
            }
        }
    }

    fn mark_failed(&mut self, info_hash: InfoHash) {
        if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
            runtime.operation_failed = true;
        }
    }

    fn queue_facts(&self) -> BTreeMap<InfoHash, QueueFacts> {
        let mut facts = BTreeMap::new();
        for entry in self.queue.iter() {
            let Some(runtime) = self.runtimes.get(&entry.info_hash()) else {
                continue;
            };
            facts.insert(
                entry.info_hash(),
                QueueFacts {
                    complete: runtime.complete,
                    failed: runtime.operation_failed
                        || runtime.engine_state == TorrentState::Failed,
                    goal_reached: runtime.seed_goal_reached,
                },
            );
        }
        facts
    }

    fn update_seed_timers(&mut self, now: u64) {
        let order = self.queue.order();
        for info_hash in order {
            let active_seed = self.queue.active_class(info_hash) == Some(SlotClass::Seed);
            if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
                let should_run = active_seed
                    && runtime.complete
                    && !runtime.seed_goal_reached
                    && runtime.engine_state == TorrentState::Seeding;
                if should_run {
                    runtime.seed_timer.start(now);
                } else {
                    runtime.seed_timer.stop(now);
                }
            }
        }
    }

    fn apply_speed(&mut self, now: u64) -> Result<(), CoreError> {
        let local = self.clock.local_time();
        let (limits, alternate) = self.settings.speed.effective_at(local);
        if self.applied_speed == Some((limits, alternate)) {
            return Ok(());
        }
        self.engine.set_rate_limits(limits.to_engine())?;
        self.applied_speed = Some((limits, alternate));
        self.emit(CoreEvent::SpeedLimitsChanged {
            at_ms: now,
            limits,
            alternate,
        });
        Ok(())
    }

    async fn evaluate_goals(&mut self, now: u64) -> Result<(), CoreError> {
        let order = self.queue.order();
        let mut removals: Vec<InfoHash> = Vec::new();
        for info_hash in order {
            let Some(runtime) = self.runtimes.get(&info_hash) else {
                continue;
            };
            if runtime.seed_goal_reached || !runtime.complete || !runtime.seed_goal.is_configured()
            {
                continue;
            }
            let elapsed = runtime.seed_timer.elapsed_ms(now);
            let reached = runtime.seed_goal.is_reached(
                runtime.stats.uploaded_bytes.get(),
                runtime.stats.progress_bytes.get(),
                elapsed,
            );
            if !reached {
                continue;
            }
            match runtime.seed_goal.action {
                SeedGoalAction::Pause => {
                    if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
                        runtime.seed_goal_reached = true;
                    }
                }
                SeedGoalAction::Remove => removals.push(info_hash),
            }
        }
        let mut first_error: Option<CoreError> = None;
        for info_hash in removals {
            match self.engine.remove(info_hash, false).await {
                Ok(()) | Err(EngineError::TorrentNotFound { .. }) => {}
                Err(error) => {
                    record_error(&mut first_error, CoreError::Engine(error));
                    continue;
                }
            }
            match self.store.remove_torrent(info_hash).await {
                Ok(_) => {
                    self.queue.remove(info_hash);
                    self.runtimes.remove(&info_hash);
                    self.emit(CoreEvent::TorrentRemoved {
                        info_hash,
                        reason: RemovalReason::SeedGoal,
                        at_ms: now,
                    });
                }
                Err(error) => record_error(&mut first_error, CoreError::Store(error)),
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    async fn reconcile_queue(&mut self, now: u64) -> Result<(), CoreError> {
        let mut first_error: Option<CoreError> = None;
        for _ in 0..2 {
            let facts = self.queue_facts();
            let plan = self.queue.reconcile(&facts);
            if plan.is_empty() {
                break;
            }
            let mut failed_any = false;
            for info_hash in &plan.pauses {
                match self.engine.pause(*info_hash).await {
                    Ok(()) => {
                        if let Some(runtime) = self.runtimes.get_mut(info_hash) {
                            runtime.engine_state = TorrentState::Paused;
                            runtime.stats.state = TorrentState::Paused;
                        }
                    }
                    Err(error) => {
                        self.mark_failed(*info_hash);
                        failed_any = true;
                        record_error(&mut first_error, CoreError::Engine(error));
                    }
                }
            }
            for start in &plan.starts {
                if let Err(error) = self.engine.resume(start.info_hash).await {
                    self.mark_failed(start.info_hash);
                    failed_any = true;
                    record_error(&mut first_error, CoreError::Engine(error));
                }
            }
            let mut transitioned: Vec<InfoHash> = plan
                .pauses
                .iter()
                .chain(plan.starts.iter().map(|start| &start.info_hash))
                .copied()
                .collect();
            transitioned.sort_unstable();
            transitioned.dedup();
            for info_hash in transitioned {
                match self.engine.stats(info_hash) {
                    Ok(stats) => self.observe_stats(info_hash, stats, now),
                    Err(error) => {
                        self.mark_failed(info_hash);
                        failed_any = true;
                        record_error(&mut first_error, CoreError::Engine(error));
                    }
                }
            }
            self.refresh_states(now);
            if !failed_any {
                break;
            }
        }
        self.refresh_states(now);
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn sample_torrents(&mut self, now: u64) -> Result<(), CoreError> {
        let mut first_error: Option<CoreError> = None;
        let order = self.queue.order();
        for info_hash in order {
            match self.engine.stats(info_hash) {
                Ok(stats) => self.observe_stats(info_hash, stats, now),
                Err(error) => {
                    self.mark_failed(info_hash);
                    record_error(&mut first_error, CoreError::Engine(error));
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    async fn finalize(&mut self, now: u64, emit_stats: bool) -> Result<(), CoreError> {
        let mut first_error: Option<CoreError> = None;
        // Completion notifications are flushed before goal evaluation can
        // remove a torrent that reached its goal immediately on completion.
        self.flush_pending_completions();
        if let Err(error) = self.apply_speed(now) {
            record_error(&mut first_error, error);
        }
        self.update_seed_timers(now);
        if let Err(error) = self.evaluate_goals(now).await {
            record_error(&mut first_error, error);
        }
        if let Err(error) = self.reconcile_queue(now).await {
            record_error(&mut first_error, error);
        }
        self.update_seed_timers(now);
        self.refresh_states(now);
        if emit_stats {
            self.maybe_emit_stats(now);
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn maybe_emit_stats(&mut self, now: u64) {
        let snapshots: Vec<TorrentStatsSnapshot> = self
            .queue
            .order()
            .into_iter()
            .filter_map(|info_hash| {
                let runtime = self.runtimes.get(&info_hash)?;
                let mut stats = runtime.stats.clone();
                stats.state = runtime.state;
                Some(TorrentStatsSnapshot {
                    info_hash,
                    state: runtime.state,
                    stats,
                })
            })
            .collect();
        if snapshots.is_empty() {
            return;
        }
        let due = match self.last_stats_emit_ms {
            None => true,
            Some(last) => now < last || now.saturating_sub(last) >= STATS_MIN_INTERVAL_MS,
        };
        if !due {
            return;
        }
        if self.last_emitted_stats.as_ref() == Some(&snapshots) {
            return;
        }
        self.last_stats_emit_ms = Some(now);
        self.last_emitted_stats = Some(snapshots.clone());
        self.emit(CoreEvent::StatsUpdated {
            at_ms: now,
            stats: snapshots,
        });
    }

    async fn sample(&mut self, now: u64) -> Result<Vec<TorrentSnapshot>, CoreError> {
        let mut first_error: Option<CoreError> = None;
        if let Err(error) = self.sample_torrents(now) {
            record_error(&mut first_error, error);
        }
        if let Err(error) = self.finalize(now, true).await {
            record_error(&mut first_error, error);
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(self.list_snapshots()),
        }
    }

    async fn handle_add(
        &mut self,
        request: AddTorrentRequest,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        let AddTorrentRequest {
            source,
            file_selection,
            output_folder,
            trackers,
            force_start,
        } = request;
        let options = AddOptions {
            file_selection,
            output_folder,
            paused: true,
            trackers,
        };
        let summary = self.engine.add(source, options).await?;
        let info_hash = summary.info_hash;
        let meta = match self
            .store
            .add_torrent(NewTorrent {
                info_hash,
                name: summary.name.clone(),
                output_folder: summary.output_folder.clone(),
                added_at_ms: now,
            })
            .await
        {
            Ok(meta) => meta,
            Err(error) => {
                if self.engine.remove(info_hash, false).await.is_err() {
                    tracing::warn!(
                        operation = "add_rollback",
                        rule = "engine_remove_failed",
                        "engine rollback after store failure did not complete"
                    );
                }
                return Err(CoreError::Store(error));
            }
        };
        self.queue.insert(info_hash, QueueIntent::Active)?;
        if force_start {
            self.queue.force_start(info_hash)?;
        }
        let initial_state = if summary.stats.state == TorrentState::Failed {
            TorrentState::Failed
        } else {
            TorrentState::Queued
        };
        let complete = is_complete(&summary.stats);
        self.runtimes.insert(
            info_hash,
            TorrentRuntime {
                name: meta.name,
                output_folder: meta.output_folder,
                engine_state: summary.stats.state,
                stats: summary.stats.clone(),
                state: initial_state,
                complete,
                operation_failed: false,
                seed_timer: SeedTimer::new(),
                seed_goal: self.settings.seeding,
                seed_goal_override: None,
                seed_goal_reached: false,
            },
        );
        self.observe_stats(info_hash, summary.stats, now);
        self.emit(CoreEvent::TorrentAdded {
            info_hash,
            name: summary.name,
            at_ms: now,
        });
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_pause(&mut self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.queue.pause(info_hash)?;
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_resume(&mut self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.queue.resume(info_hash)?;
        if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
            runtime.operation_failed = false;
        }
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_force_start(
        &mut self,
        info_hash: InfoHash,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.queue.force_start(info_hash)?;
        if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
            runtime.operation_failed = false;
        }
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_remove(
        &mut self,
        info_hash: InfoHash,
        delete_files: bool,
    ) -> Result<(), CoreError> {
        let now = self.clock.now_ms();
        if !self.queue.contains(info_hash) {
            return Err(CoreError::TorrentNotFound { info_hash });
        }
        self.engine.remove(info_hash, delete_files).await?;
        self.store.remove_torrent(info_hash).await?;
        self.queue.remove(info_hash);
        self.runtimes.remove(&info_hash);
        self.emit(CoreEvent::TorrentRemoved {
            info_hash,
            reason: RemovalReason::User,
            at_ms: now,
        });
        self.finalize(now, true).await?;
        Ok(())
    }

    async fn handle_set_queue_order(&mut self, order: &[InfoHash]) -> Result<(), CoreError> {
        self.queue.validate_order(order)?;
        self.store.set_queue_order(order).await?;
        self.queue.reorder(order)?;
        Ok(())
    }

    async fn handle_set_queue_limits(
        &mut self,
        limits: QueueLimits,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_queue(self.store.as_ref(), &limits, now)
            .await?;
        self.settings.queue = limits;
        self.queue.set_limits(limits)?;
        self.finalize(now, true).await?;
        Ok(self.settings.clone())
    }

    async fn handle_set_speed_settings(
        &mut self,
        speed: SpeedSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_speed(self.store.as_ref(), &speed, now)
            .await?;
        self.settings.speed = speed;
        self.finalize(now, true).await?;
        Ok(self.settings.clone())
    }

    async fn handle_set_seeding_default(
        &mut self,
        goal: SeedGoal,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_seeding(self.store.as_ref(), &goal, now)
            .await?;
        self.settings.seeding = goal;
        for runtime in self.runtimes.values_mut() {
            if runtime.seed_goal_override.is_none() {
                runtime.seed_goal = goal;
                runtime.seed_goal_reached = false;
            }
        }
        self.finalize(now, true).await?;
        Ok(self.settings.clone())
    }

    async fn handle_set_seed_goal(
        &mut self,
        info_hash: InfoHash,
        goal: Option<SeedGoal>,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        if let Some(goal) = goal {
            goal.validate()?;
        }
        let default_goal = self.settings.seeding;
        let Some(runtime) = self.runtimes.get_mut(&info_hash) else {
            return Err(CoreError::TorrentNotFound { info_hash });
        };
        runtime.seed_goal_override = goal;
        runtime.seed_goal = goal.unwrap_or(default_goal);
        runtime.seed_goal_reached = false;
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_set_completion_actions(
        &mut self,
        actions: CompletionActions,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_completion(self.store.as_ref(), &actions, now)
            .await?;
        self.settings.completion = actions;
        Ok(self.settings.clone())
    }

    async fn teardown(&mut self) -> Result<(), CoreError> {
        let order = self.queue.order();
        let store_result = self
            .store
            .set_queue_order(&order)
            .await
            .map_err(CoreError::Store);
        let engine_result = self.engine.shutdown().await.map_err(CoreError::Engine);
        store_result.and(engine_result)
    }
}

fn send_reply<T>(reply: Reply<T>, result: Result<T, CoreError>) {
    if reply.send(result).is_err() {
        tracing::trace!(operation = "reply", "command caller dropped before reply");
    }
}

fn record_error(slot: &mut Option<CoreError>, error: CoreError) {
    if slot.is_none() {
        *slot = Some(error);
    }
}

fn is_complete(stats: &TorrentStats) -> bool {
    stats.finished && stats.progress_bytes == stats.total_bytes
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
