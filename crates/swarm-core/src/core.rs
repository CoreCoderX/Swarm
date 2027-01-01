//! Core actor, public handle, and orchestration between engine and store.
//!
//! `Core` is a lightweight handle to a single actor task that owns all
//! mutable core state (queue, runtimes, settings, coalescing buffers). Every
//! public method sends one bounded command and awaits its reply, so commands
//! are serialized without locks held across `.await`. The actor and optional
//! sampling task are owned, observe a [`CancellationToken`], and are joined in
//! [`Core::shutdown`]. Teardown persists the queue order first and only then
//! shuts the engine down gracefully.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, SystemTime};

use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use swarm_domain::{Bytes, FileIndex, InfoHash, Rate, TorrentState};
use swarm_engine::{
    AddOptions, CreateTorrentRequest, CreatedTorrent, EngineError, FilePriority, FileSelection,
    PeerSnapshot, PieceMap, PreviewOptions, RateLimits as EngineRateLimits, TorrentEngine,
    TorrentPreview, TorrentSource, TorrentStats, TrackerStatusSnapshot, WebSeedSnapshot,
};
use swarm_store::{LabelSummary, NewTorrent, SecretStore, Store, TorrentMeta};
use swarm_stream::PlayerBackend;

use crate::actions::CompletionActions;
use crate::clock::Clock;
use crate::error::CoreError;
use crate::events::{
    CoreEvent, GlobalStats, RemovalReason, SpeedSample, TorrentSnapshot, TorrentStatsSnapshot,
};
use crate::goals::{SeedGoal, SeedGoalAction, SeedTimer};
use crate::mobile::{
    MobileConditions, MobileSettings, TransferBlocker, TransferWork, transfer_blockers,
};
use crate::playback::{
    ExternalHandoff, ExternalPlaybackSource, PlaybackControl, PlaybackManager,
    PlaybackPlaylistEntry, PlaybackReport, PlaybackSnapshot,
};
use crate::queue::{QueueFacts, QueueIntent, QueueLimits, QueueManager, SlotClass};
use crate::settings::{
    AdvancedSettings, AppSettings, DesktopSettings, NetworkSettings, PathsSettings, SearchSettings,
    SettingsService, SpeedLimits, SpeedSettings, UiSettings, UpdateSettings, WatchSettings,
};

mod search;
use search::ProviderFactory;
pub(crate) use search::SearchHub;
pub use search::{
    PROWLARR_API_KEY_SECRET, SEARCH_PROVIDER_LIMIT, SEARCH_RESULT_CAP, SearchDegradedIndexer,
    SearchProviderInfo, SearchProviderState, SearchProviderStatus, SearchRequest, SearchResponse,
    SearchResult, TORZNAB_API_KEY_SECRET,
};

/// Minimum interval between coalesced `StatsUpdated` events (4 Hz).
pub const STATS_MIN_INTERVAL_MS: u64 = 250;

/// Default interval between automatic background samples.
pub const DEFAULT_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);

/// Maximum number of speed-history samples retained per series.
pub const HISTORY_CAPACITY: usize = 120;

/// Minimum interval between recorded speed-history samples (1 Hz).
pub const HISTORY_MIN_INTERVAL_MS: u64 = 1_000;

/// Minimum interval between watch-folder scans (2 seconds).
pub const WATCH_SCAN_INTERVAL_MS: u64 = 2_000;

/// Maximum number of watch-folder files added in one scan.
pub const MAX_WATCH_FILES_PER_SCAN: usize = 16;

/// Largest `.torrent` file accepted from the watch folder.
const MAX_WATCH_FILE_BYTES: u64 = 16 * 1024 * 1024;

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
    /// Optional per-file priority tiers (one per file, in metadata order).
    /// Conflicts with an explicit [`FileSelection::Selected`] list.
    pub file_priorities: Option<Vec<FilePriority>>,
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
            file_priorities: None,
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
    search: Arc<SearchHub>,
    secrets: Option<Arc<dyn SecretStore>>,
    factory: Arc<dyn search::ProviderFactory>,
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
        Self::start_with_secrets(engine, store, clock, options, None).await
    }

    /// Like [`Core::start`] but injects a secret store for search provider API
    /// keys.
    ///
    /// Existing callers and tests keep using [`Core::start`] without a secret
    /// store: keyless providers still work, while keyed provider setup and
    /// searches report `not_configured` (`secret_unavailable`).
    pub async fn start_with_secrets(
        engine: Arc<dyn TorrentEngine>,
        store: Arc<dyn Store>,
        clock: Arc<dyn Clock>,
        options: CoreOptions,
        secrets: Option<Arc<dyn SecretStore>>,
    ) -> Result<(Self, StartupReport), CoreError> {
        Self::start_with_services(engine, store, clock, options, secrets, None).await
    }

    /// Like [`Core::start_with_secrets`] but also injects the platform's
    /// native [`PlayerBackend`], if any.
    ///
    /// When `player` is `None`, playback uses the Tier 1 UI player over the
    /// loopback stream server. When it is `Some(backend)`, the backend owns
    /// media loading, track selection, and position reporting for the active
    /// session (for example Android Media3).
    pub async fn start_with_services(
        engine: Arc<dyn TorrentEngine>,
        store: Arc<dyn Store>,
        clock: Arc<dyn Clock>,
        options: CoreOptions,
        secrets: Option<Arc<dyn SecretStore>>,
        player: Option<Arc<dyn PlayerBackend>>,
    ) -> Result<(Self, StartupReport), CoreError> {
        let factory: Arc<dyn ProviderFactory> = Arc::new(search::ProductionProviderFactory);
        Self::start_with_parts(engine, store, clock, options, secrets, factory, player).await
    }

    #[cfg(test)]
    pub(crate) async fn start_with_factory(
        engine: Arc<dyn TorrentEngine>,
        store: Arc<dyn Store>,
        clock: Arc<dyn Clock>,
        options: CoreOptions,
        secrets: Option<Arc<dyn SecretStore>>,
        factory: Arc<dyn ProviderFactory>,
    ) -> Result<(Self, StartupReport), CoreError> {
        Self::start_with_parts(engine, store, clock, options, secrets, factory, None).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn start_with_parts(
        engine: Arc<dyn TorrentEngine>,
        store: Arc<dyn Store>,
        clock: Arc<dyn Clock>,
        options: CoreOptions,
        secrets: Option<Arc<dyn SecretStore>>,
        factory: Arc<dyn ProviderFactory>,
        player: Option<Arc<dyn PlayerBackend>>,
    ) -> Result<(Self, StartupReport), CoreError> {
        if options.sample_interval == Some(Duration::ZERO) {
            return Err(CoreError::InvalidInput {
                field: "sample_interval",
                rule: "zero",
            });
        }
        let settings_service = SettingsService::new();
        let settings = settings_service.load(store.as_ref()).await?;
        let seed_goal_overrides = settings_service
            .load_seed_goal_overrides(store.as_ref())
            .await?;
        let torrent_limits = settings_service.load_torrent_limits(store.as_ref()).await?;
        let now = clock.now_ms();
        let (entries, mut report) = collect_startup_entries(&engine, &store, now).await?;
        let (queue, mut runtimes) = build_restored_state(&entries, &settings)?;
        for (info_hash, runtime) in &mut runtimes {
            if let Some(goal) = seed_goal_overrides.get(info_hash) {
                runtime.seed_goal_override = Some(*goal);
                runtime.seed_goal = *goal;
            }
            if let Some(limits) = torrent_limits.get(info_hash) {
                runtime.rate_limits_override = Some(*limits);
            }
        }
        // Per-torrent limits are only accepted by the backend at add time, so
        // restored overrides are applied by re-adding before the queue starts.
        for (info_hash, limits) in &torrent_limits {
            if runtimes.contains_key(info_hash) {
                engine
                    .set_torrent_rate_limits(*info_hash, limits.to_engine())
                    .await?;
            }
        }

        let (events, _initial_receiver) = broadcast::channel(EVENT_CHANNEL_CAPACITY);
        let playback = PlaybackManager::new(
            Arc::clone(&engine),
            Arc::clone(&store),
            player,
            events.clone(),
        );
        let mut state = ActorState {
            engine,
            store,
            clock,
            events: events.clone(),
            playback,
            settings_service,
            settings,
            queue,
            runtimes,
            applied_speed: None,
            last_stats_emit_ms: None,
            last_emitted_stats: None,
            pending_completion_events: Vec::new(),
            seed_goal_overrides,
            torrent_limits,
            global_history: VecDeque::new(),
            last_global_history_ms: None,
            watch_seen: BTreeSet::new(),
            last_watch_scan_ms: None,
            kill_switch_engaged: false,
            mobile_conditions: MobileConditions::default(),
            mobile_gate_engaged: false,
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
                search: Arc::new(SearchHub::new()),
                secrets,
                factory,
            },
            report,
        ))
    }

    /// Loads persisted settings from a store without starting a core.
    ///
    /// Applications call this before building the engine configuration so
    /// engine-level settings (paths, network, proxy, interface, advanced)
    /// apply at the next start.
    pub async fn load_settings(store: Arc<dyn Store>) -> Result<AppSettings, CoreError> {
        SettingsService::new().load(store.as_ref()).await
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

    /// Pauses every managed torrent (used by mobile notification actions).
    pub async fn pause_all(&self) -> Result<Vec<TorrentSnapshot>, CoreError> {
        self.request(|reply| Command::PauseAll { reply }).await
    }

    /// Marks every managed torrent desired-active, clearing failure flags.
    pub async fn resume_all(&self) -> Result<Vec<TorrentSnapshot>, CoreError> {
        self.request(|reply| Command::ResumeAll { reply }).await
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
    /// `None` restores the default from settings. Overrides are persisted and
    /// restored across restarts.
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

    /// Previews a torrent source (file, magnet, or URL) without adding it.
    pub async fn preview(
        &self,
        source: TorrentSource,
        output_folder: Option<PathBuf>,
        trackers: Vec<String>,
    ) -> Result<TorrentPreview, CoreError> {
        self.request(|reply| Command::Preview {
            source,
            output_folder,
            trackers,
            reply,
        })
        .await
    }

    /// Creates a `.torrent` file from a local file or directory.
    pub async fn create_torrent(
        &self,
        request: CreateTorrentRequest,
    ) -> Result<CreatedTorrent, CoreError> {
        self.request(|reply| Command::CreateTorrent { request, reply })
            .await
    }

    /// Replaces the selected file set of a managed torrent.
    pub async fn set_file_selection(
        &self,
        info_hash: InfoHash,
        selection: FileSelection,
    ) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::SetFileSelection {
            info_hash,
            selection,
            reply,
        })
        .await
    }

    /// Replaces the per-file priority tiers of a managed torrent.
    ///
    /// `priorities` must contain one tier per file in metadata order.
    pub async fn set_file_priorities(
        &self,
        info_hash: InfoHash,
        priorities: Vec<FilePriority>,
    ) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::SetFilePriorities {
            info_hash,
            priorities,
            reply,
        })
        .await
    }

    /// Re-verifies a managed torrent's files on disk.
    pub async fn force_recheck(&self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::ForceRecheck { info_hash, reply })
            .await
    }

    /// Returns the torrent's tracker URLs, sorted and deduplicated.
    pub async fn trackers(&self, info_hash: InfoHash) -> Result<Vec<String>, CoreError> {
        self.request(|reply| Command::Trackers { info_hash, reply })
            .await
    }

    /// Returns each configured tracker's last known announce status.
    pub async fn tracker_statuses(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<TrackerStatusSnapshot>, CoreError> {
        self.request(|reply| Command::TrackerStatuses { info_hash, reply })
            .await
    }

    /// Returns the torrent's files with their current selection flags and
    /// priority tiers.
    pub async fn files(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<swarm_engine::TorrentFile>, CoreError> {
        self.request(|reply| Command::Files { info_hash, reply })
            .await
    }

    /// Replaces the torrent's tracker list, keeping files and progress.
    pub async fn set_trackers(
        &self,
        info_hash: InfoHash,
        trackers: Vec<String>,
    ) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::SetTrackers {
            info_hash,
            trackers,
            reply,
        })
        .await
    }

    /// Returns a snapshot of live peers for a managed torrent.
    pub async fn peers(&self, info_hash: InfoHash) -> Result<Vec<PeerSnapshot>, CoreError> {
        self.request(|reply| Command::Peers { info_hash, reply })
            .await
    }

    /// Returns the BEP 19 web seeds of a managed torrent.
    pub async fn web_seeds(&self, info_hash: InfoHash) -> Result<Vec<WebSeedSnapshot>, CoreError> {
        self.request(|reply| Command::WebSeeds { info_hash, reply })
            .await
    }

    /// Returns the piece have-map for a managed torrent.
    pub async fn piece_map(&self, info_hash: InfoHash) -> Result<PieceMap, CoreError> {
        self.request(|reply| Command::PieceMap { info_hash, reply })
            .await
    }

    /// Sets or clears the per-torrent transfer limit override.
    ///
    /// `None` (or zero limits) restores unlimited transfer and removes the
    /// persisted override.
    pub async fn set_torrent_rate_limits(
        &self,
        info_hash: InfoHash,
        limits: Option<SpeedLimits>,
    ) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::SetTorrentRateLimits {
            info_hash,
            limits,
            reply,
        })
        .await
    }

    /// Replaces the complete label set of a torrent.
    pub async fn set_labels(
        &self,
        info_hash: InfoHash,
        labels: Vec<String>,
    ) -> Result<TorrentSnapshot, CoreError> {
        self.request(|reply| Command::SetLabels {
            info_hash,
            labels,
            reply,
        })
        .await
    }

    /// Lists labels currently attached to at least one torrent.
    pub async fn list_labels(&self) -> Result<Vec<LabelSummary>, CoreError> {
        self.request(|reply| Command::ListLabels { reply }).await
    }

    /// Deletes a label from every torrent, returning whether it existed.
    pub async fn delete_label(&self, name: String) -> Result<bool, CoreError> {
        self.request(|reply| Command::DeleteLabel { name, reply })
            .await
    }

    /// Returns recent speed-history samples for one torrent, oldest first.
    pub async fn speed_history(&self, info_hash: InfoHash) -> Result<Vec<SpeedSample>, CoreError> {
        self.request(|reply| Command::SpeedHistory { info_hash, reply })
            .await
    }

    /// Returns aggregate session statistics and global speed history.
    pub async fn global_stats(&self) -> Result<GlobalStats, CoreError> {
        self.request(|reply| Command::GlobalStats { reply }).await
    }

    /// Persists new network settings (applied at the next engine start).
    pub async fn set_network_settings(
        &self,
        network: NetworkSettings,
    ) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetNetworkSettings { network, reply })
            .await
    }

    /// Persists new path settings (applied at the next engine start).
    pub async fn set_paths_settings(&self, paths: PathsSettings) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetPathsSettings { paths, reply })
            .await
    }

    /// Persists new advanced settings (applied at the next engine start).
    pub async fn set_advanced_settings(
        &self,
        advanced: AdvancedSettings,
    ) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetAdvancedSettings { advanced, reply })
            .await
    }

    /// Persists UI appearance preferences.
    pub async fn set_ui_settings(&self, ui: UiSettings) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetUiSettings { ui, reply })
            .await
    }

    /// Persists watch-folder settings.
    pub async fn set_watch_settings(&self, watch: WatchSettings) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetWatchSettings { watch, reply })
            .await
    }

    /// Persists desktop shell integration preferences.
    pub async fn set_desktop_settings(
        &self,
        desktop: DesktopSettings,
    ) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetDesktopSettings { desktop, reply })
            .await
    }

    /// Persists mobile transfer restrictions and applies the gate immediately.
    pub async fn set_mobile_settings(
        &self,
        mobile: MobileSettings,
    ) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetMobileSettings { mobile, reply })
            .await
    }

    /// Updates platform facts for the mobile transfer gate and applies it.
    ///
    /// Conditions are runtime facts and are never persisted.
    pub async fn set_transfer_conditions(
        &self,
        conditions: MobileConditions,
    ) -> Result<Vec<TransferBlocker>, CoreError> {
        self.request(|reply| Command::SetTransferConditions { conditions, reply })
            .await
    }

    /// Returns the blockers that currently apply to active transfers.
    pub async fn transfer_blockers(&self) -> Result<Vec<TransferBlocker>, CoreError> {
        self.request(|reply| Command::TransferBlockers { reply })
            .await
    }

    /// Returns aggregate transfer work for the mobile foreground service.
    pub async fn transfer_work(&self) -> Result<TransferWork, CoreError> {
        self.request(|reply| Command::TransferWork { reply }).await
    }

    /// Persists application update preferences.
    pub async fn set_update_settings(
        &self,
        update: UpdateSettings,
    ) -> Result<AppSettings, CoreError> {
        self.request(|reply| Command::SetUpdateSettings { update, reply })
            .await
    }

    /// Returns the natural-sorted playable playlist for a managed torrent,
    /// annotated with stored positions and watched flags.
    pub async fn playback_playlist(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<PlaybackPlaylistEntry>, CoreError> {
        self.request(|reply| Command::PlaybackPlaylist { info_hash, reply })
            .await
    }

    /// Opens a playback session for one playable file of a managed torrent.
    ///
    /// Any previous session is closed and its position persisted first. A
    /// backend load failure keeps the session active in the error state so the
    /// UI can show details and offer external playback.
    pub async fn playback_open(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
        autoplay: bool,
    ) -> Result<PlaybackSnapshot, CoreError> {
        self.request(|reply| Command::PlaybackOpen {
            info_hash,
            file_index,
            autoplay,
            reply,
        })
        .await
    }

    /// Closes the active playback session, persisting its position.
    pub async fn playback_close(&self) -> Result<(), CoreError> {
        self.request(|reply| Command::PlaybackClose { reply }).await
    }

    /// Dispatches a playback control intent to the active session/backend.
    pub async fn playback_control(
        &self,
        control: PlaybackControl,
    ) -> Result<PlaybackSnapshot, CoreError> {
        self.request(|reply| Command::PlaybackControl { control, reply })
            .await
    }

    /// Applies a Tier 1 UI telemetry report for the active playback session.
    ///
    /// Stale, inactive, or invalid reports are ignored and return `None`.
    pub async fn playback_report(
        &self,
        report: PlaybackReport,
    ) -> Result<Option<PlaybackSnapshot>, CoreError> {
        self.request(|reply| Command::PlaybackReport { report, reply })
            .await
    }

    /// Returns the active playback snapshot, if any.
    pub async fn playback_state(&self) -> Result<Option<PlaybackSnapshot>, CoreError> {
        self.request(|reply| Command::PlaybackState { reply }).await
    }

    /// Validates an external-player handoff target for a managed torrent file.
    pub async fn playback_external(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
        source: ExternalPlaybackSource,
    ) -> Result<ExternalHandoff, CoreError> {
        self.request(|reply| Command::PlaybackExternal {
            info_hash,
            file_index,
            source,
            reply,
        })
        .await
    }

    /// Stops background sampling, persists queue order, and shuts the engine
    /// down gracefully. Repeated calls succeed without repeating teardown.
    pub async fn shutdown(&self) -> Result<(), CoreError> {
        let _gate = self.shutdown_gate.lock().await;
        self.search.cancel();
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
        self.search.cancel();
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
        let mut stats = summary.stats.clone();
        stats.uploaded_bytes = Bytes::new(
            summary
                .stats
                .uploaded_bytes
                .get()
                .saturating_add(meta.uploaded_bytes),
        );
        stats.downloaded_bytes = Bytes::new(
            summary
                .stats
                .downloaded_bytes
                .get()
                .saturating_add(meta.downloaded_bytes),
        );
        runtimes.insert(
            meta.info_hash,
            TorrentRuntime {
                name: meta.name.clone(),
                output_folder: meta.output_folder.clone(),
                engine_state: summary.stats.state,
                stats,
                uploaded_base: meta.uploaded_bytes,
                downloaded_base: meta.downloaded_bytes,
                persisted_uploaded_bytes: meta.uploaded_bytes,
                persisted_downloaded_bytes: meta.downloaded_bytes,
                state: TorrentState::Queued,
                complete: is_complete(&summary.stats),
                operation_failed: summary.stats.state == TorrentState::Failed,
                seed_timer: SeedTimer::new(),
                seed_goal: settings.seeding,
                seed_goal_override: None,
                seed_goal_reached: false,
                labels: meta.labels.clone(),
                added_at_ms: meta.added_at_ms,
                rate_limits_override: None,
                history: VecDeque::new(),
                last_history_ms: None,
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
    PauseAll {
        reply: Reply<Vec<TorrentSnapshot>>,
    },
    ResumeAll {
        reply: Reply<Vec<TorrentSnapshot>>,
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
    Preview {
        source: TorrentSource,
        output_folder: Option<PathBuf>,
        trackers: Vec<String>,
        reply: Reply<TorrentPreview>,
    },
    CreateTorrent {
        request: CreateTorrentRequest,
        reply: Reply<CreatedTorrent>,
    },
    SetFileSelection {
        info_hash: InfoHash,
        selection: FileSelection,
        reply: Reply<TorrentSnapshot>,
    },
    SetFilePriorities {
        info_hash: InfoHash,
        priorities: Vec<FilePriority>,
        reply: Reply<TorrentSnapshot>,
    },
    ForceRecheck {
        info_hash: InfoHash,
        reply: Reply<TorrentSnapshot>,
    },
    Trackers {
        info_hash: InfoHash,
        reply: Reply<Vec<String>>,
    },
    TrackerStatuses {
        info_hash: InfoHash,
        reply: Reply<Vec<TrackerStatusSnapshot>>,
    },
    Files {
        info_hash: InfoHash,
        reply: Reply<Vec<swarm_engine::TorrentFile>>,
    },
    SetTrackers {
        info_hash: InfoHash,
        trackers: Vec<String>,
        reply: Reply<TorrentSnapshot>,
    },
    Peers {
        info_hash: InfoHash,
        reply: Reply<Vec<PeerSnapshot>>,
    },
    WebSeeds {
        info_hash: InfoHash,
        reply: Reply<Vec<WebSeedSnapshot>>,
    },
    PieceMap {
        info_hash: InfoHash,
        reply: Reply<PieceMap>,
    },
    SetTorrentRateLimits {
        info_hash: InfoHash,
        limits: Option<SpeedLimits>,
        reply: Reply<TorrentSnapshot>,
    },
    SetLabels {
        info_hash: InfoHash,
        labels: Vec<String>,
        reply: Reply<TorrentSnapshot>,
    },
    ListLabels {
        reply: Reply<Vec<LabelSummary>>,
    },
    DeleteLabel {
        name: String,
        reply: Reply<bool>,
    },
    SpeedHistory {
        info_hash: InfoHash,
        reply: Reply<Vec<SpeedSample>>,
    },
    GlobalStats {
        reply: Reply<GlobalStats>,
    },
    SetNetworkSettings {
        network: NetworkSettings,
        reply: Reply<AppSettings>,
    },
    SetPathsSettings {
        paths: PathsSettings,
        reply: Reply<AppSettings>,
    },
    SetAdvancedSettings {
        advanced: AdvancedSettings,
        reply: Reply<AppSettings>,
    },
    SetUiSettings {
        ui: UiSettings,
        reply: Reply<AppSettings>,
    },
    SetWatchSettings {
        watch: WatchSettings,
        reply: Reply<AppSettings>,
    },
    SetSearchSettings {
        search: SearchSettings,
        reply: Reply<AppSettings>,
    },
    SetDesktopSettings {
        desktop: DesktopSettings,
        reply: Reply<AppSettings>,
    },
    SetMobileSettings {
        mobile: MobileSettings,
        reply: Reply<AppSettings>,
    },
    SetTransferConditions {
        conditions: MobileConditions,
        reply: Reply<Vec<TransferBlocker>>,
    },
    TransferBlockers {
        reply: Reply<Vec<TransferBlocker>>,
    },
    TransferWork {
        reply: Reply<TransferWork>,
    },
    SetUpdateSettings {
        update: UpdateSettings,
        reply: Reply<AppSettings>,
    },
    PlaybackPlaylist {
        info_hash: InfoHash,
        reply: Reply<Vec<PlaybackPlaylistEntry>>,
    },
    PlaybackOpen {
        info_hash: InfoHash,
        file_index: FileIndex,
        autoplay: bool,
        reply: Reply<PlaybackSnapshot>,
    },
    PlaybackClose {
        reply: Reply<()>,
    },
    PlaybackControl {
        control: PlaybackControl,
        reply: Reply<PlaybackSnapshot>,
    },
    PlaybackReport {
        report: PlaybackReport,
        reply: Reply<Option<PlaybackSnapshot>>,
    },
    PlaybackState {
        reply: Reply<Option<PlaybackSnapshot>>,
    },
    PlaybackExternal {
        info_hash: InfoHash,
        file_index: FileIndex,
        source: ExternalPlaybackSource,
        reply: Reply<ExternalHandoff>,
    },
    Sample {
        reply: Option<Reply<Vec<TorrentSnapshot>>>,
    },
}

struct TorrentRuntime {
    name: String,
    output_folder: PathBuf,
    stats: TorrentStats,
    uploaded_base: u64,
    downloaded_base: u64,
    persisted_uploaded_bytes: u64,
    persisted_downloaded_bytes: u64,
    engine_state: TorrentState,
    state: TorrentState,
    complete: bool,
    operation_failed: bool,
    seed_timer: SeedTimer,
    seed_goal: SeedGoal,
    seed_goal_override: Option<SeedGoal>,
    seed_goal_reached: bool,
    labels: Vec<String>,
    added_at_ms: u64,
    rate_limits_override: Option<SpeedLimits>,
    history: VecDeque<SpeedSample>,
    last_history_ms: Option<u64>,
}

struct ActorState {
    engine: Arc<dyn TorrentEngine>,
    store: Arc<dyn Store>,
    clock: Arc<dyn Clock>,
    events: broadcast::Sender<CoreEvent>,
    playback: PlaybackManager,
    settings_service: SettingsService,
    settings: AppSettings,
    queue: QueueManager,
    runtimes: BTreeMap<InfoHash, TorrentRuntime>,
    applied_speed: Option<(SpeedLimits, bool)>,
    last_stats_emit_ms: Option<u64>,
    last_emitted_stats: Option<Arc<[TorrentStatsSnapshot]>>,
    pending_completion_events: Vec<CoreEvent>,
    seed_goal_overrides: BTreeMap<InfoHash, SeedGoal>,
    torrent_limits: BTreeMap<InfoHash, SpeedLimits>,
    global_history: VecDeque<SpeedSample>,
    last_global_history_ms: Option<u64>,
    watch_seen: BTreeSet<String>,
    last_watch_scan_ms: Option<u64>,
    kill_switch_engaged: bool,
    mobile_conditions: MobileConditions,
    mobile_gate_engaged: bool,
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

    // Flat dispatch keeps every command's reply mapping visible in one place.
    #[allow(clippy::too_many_lines)]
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
            Command::PauseAll { reply } => {
                send_reply(reply, self.handle_pause_all().await);
            }
            Command::ResumeAll { reply } => {
                send_reply(reply, self.handle_resume_all().await);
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
            Command::Preview {
                source,
                output_folder,
                trackers,
                reply,
            } => {
                let result = self
                    .engine
                    .preview(
                        source,
                        PreviewOptions {
                            output_folder,
                            trackers,
                        },
                    )
                    .await
                    .map_err(CoreError::Engine);
                send_reply(reply, result);
            }
            Command::CreateTorrent { request, reply } => {
                let result = self
                    .engine
                    .create_torrent(request)
                    .await
                    .map_err(CoreError::Engine);
                send_reply(reply, result);
            }
            Command::SetFileSelection {
                info_hash,
                selection,
                reply,
            } => {
                send_reply(
                    reply,
                    self.handle_set_file_selection(info_hash, selection).await,
                );
            }
            Command::SetFilePriorities {
                info_hash,
                priorities,
                reply,
            } => {
                send_reply(
                    reply,
                    self.handle_set_file_priorities(info_hash, priorities).await,
                );
            }
            Command::ForceRecheck { info_hash, reply } => {
                send_reply(reply, self.handle_force_recheck(info_hash).await);
            }
            Command::Trackers { info_hash, reply } => {
                send_reply(reply, self.handle_trackers(info_hash));
            }
            Command::TrackerStatuses { info_hash, reply } => {
                send_reply(reply, self.handle_tracker_statuses(info_hash));
            }
            Command::Files { info_hash, reply } => {
                send_reply(reply, self.handle_files(info_hash));
            }
            Command::SetTrackers {
                info_hash,
                trackers,
                reply,
            } => {
                send_reply(reply, self.handle_set_trackers(info_hash, trackers).await);
            }
            Command::Peers { info_hash, reply } => {
                send_reply(reply, self.handle_peers(info_hash));
            }
            Command::WebSeeds { info_hash, reply } => {
                send_reply(reply, self.handle_web_seeds(info_hash));
            }
            Command::PieceMap { info_hash, reply } => {
                send_reply(reply, self.handle_piece_map(info_hash));
            }
            Command::SetTorrentRateLimits {
                info_hash,
                limits,
                reply,
            } => {
                send_reply(
                    reply,
                    self.handle_set_torrent_rate_limits(info_hash, limits).await,
                );
            }
            Command::SetLabels {
                info_hash,
                labels,
                reply,
            } => {
                send_reply(reply, self.handle_set_labels(info_hash, labels).await);
            }
            Command::ListLabels { reply } => {
                let result = self.store.list_labels().await.map_err(CoreError::Store);
                send_reply(reply, result);
            }
            Command::DeleteLabel { name, reply } => {
                send_reply(reply, self.handle_delete_label(&name).await);
            }
            Command::SpeedHistory { info_hash, reply } => {
                send_reply(reply, self.handle_speed_history(info_hash));
            }
            Command::GlobalStats { reply } => {
                send_reply(reply, Ok(self.global_stats()));
            }
            Command::SetNetworkSettings { network, reply } => {
                send_reply(reply, self.handle_set_network_settings(network).await);
            }
            Command::SetPathsSettings { paths, reply } => {
                send_reply(reply, self.handle_set_paths_settings(paths).await);
            }
            Command::SetAdvancedSettings { advanced, reply } => {
                send_reply(reply, self.handle_set_advanced_settings(advanced).await);
            }
            Command::SetUiSettings { ui, reply } => {
                send_reply(reply, self.handle_set_ui_settings(ui).await);
            }
            Command::SetWatchSettings { watch, reply } => {
                send_reply(reply, self.handle_set_watch_settings(watch).await);
            }
            Command::SetSearchSettings { search, reply } => {
                send_reply(reply, self.handle_set_search_settings(search).await);
            }
            Command::SetDesktopSettings { desktop, reply } => {
                send_reply(reply, self.handle_set_desktop_settings(desktop).await);
            }
            Command::SetMobileSettings { mobile, reply } => {
                send_reply(reply, self.handle_set_mobile_settings(mobile).await);
            }
            Command::SetTransferConditions { conditions, reply } => {
                send_reply(reply, self.handle_set_transfer_conditions(conditions).await);
            }
            Command::TransferBlockers { reply } => {
                send_reply(
                    reply,
                    Ok(transfer_blockers(
                        &self.settings.mobile,
                        &self.mobile_conditions,
                    )),
                );
            }
            Command::TransferWork { reply } => {
                send_reply(reply, Ok(self.transfer_work()));
            }
            Command::SetUpdateSettings { update, reply } => {
                send_reply(reply, self.handle_set_update_settings(update).await);
            }
            Command::PlaybackPlaylist { info_hash, reply } => {
                send_reply(reply, self.handle_playback_playlist(info_hash).await);
            }
            Command::PlaybackOpen {
                info_hash,
                file_index,
                autoplay,
                reply,
            } => {
                send_reply(
                    reply,
                    self.handle_playback_open(info_hash, file_index, autoplay)
                        .await,
                );
            }
            Command::PlaybackClose { reply } => {
                let now = self.clock.now_ms();
                send_reply(reply, self.playback.close(now, true).await);
            }
            Command::PlaybackControl { control, reply } => {
                let now = self.clock.now_ms();
                send_reply(reply, self.playback.control(control, now).await);
            }
            Command::PlaybackReport { report, reply } => {
                let now = self.clock.now_ms();
                send_reply(reply, self.playback.report(report, now).await);
            }
            Command::PlaybackState { reply } => {
                let now = self.clock.now_ms();
                self.playback.tick(now).await;
                send_reply(reply, Ok(self.playback.state()));
            }
            Command::PlaybackExternal {
                info_hash,
                file_index,
                source,
                reply,
            } => {
                send_reply(
                    reply,
                    self.handle_playback_external(info_hash, file_index, source)
                        .await,
                );
            }
            Command::Sample { reply } => {
                let now = self.clock.now_ms();
                match reply {
                    Some(reply) => {
                        let result = self.sample(now).await;
                        send_reply(reply, result);
                    }
                    None => {
                        if self.sample_cycle(now).await.is_err() {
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
            labels: runtime.labels.clone(),
            added_at_ms: runtime.added_at_ms,
            rate_limits: runtime.rate_limits_override,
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
        if self.kill_switch_engaged || self.mobile_gate_engaged {
            return Some(TorrentState::Paused);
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
        let uploaded = stats
            .uploaded_bytes
            .get()
            .saturating_add(runtime.uploaded_base);
        let downloaded = stats
            .downloaded_bytes
            .get()
            .saturating_add(runtime.downloaded_base);
        let mut stats = stats;
        stats.uploaded_bytes = Bytes::new(uploaded);
        stats.downloaded_bytes = Bytes::new(downloaded);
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
                runtime.stats.downloaded_bytes.get(),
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
                    self.emit(CoreEvent::TorrentsChanged { at_ms: now });
                }
                SeedGoalAction::Remove => removals.push(info_hash),
            }
        }
        let mut first_error: Option<CoreError> = None;
        for info_hash in removals {
            self.playback.clear_for_torrent(info_hash, now).await;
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
                    if let Err(error) = self.prune_torrent_overrides(info_hash, now).await {
                        record_error(&mut first_error, error);
                    }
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
        let was_blocked = self.kill_switch_engaged || self.mobile_gate_engaged;
        let kill_switch_blocked = self.enforce_kill_switch(now).await;
        let mobile_blocked = self.enforce_mobile_gate(now).await;
        let blocked = kill_switch_blocked || mobile_blocked;
        if let Err(error) = self.persist_totals().await {
            record_error(&mut first_error, error);
        }
        self.update_seed_timers(now);
        if !blocked {
            if let Err(error) = self.evaluate_goals(now).await {
                record_error(&mut first_error, error);
            }
            if let Err(error) = self.reconcile_queue(now).await {
                record_error(&mut first_error, error);
            }
            if was_blocked && let Err(error) = self.resume_after_block(now).await {
                record_error(&mut first_error, error);
            }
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

    /// Stops all traffic while the bound interface is down and the kill
    /// switch is enabled.
    ///
    /// Returns `true` when the kill switch is engaged, in which case the
    /// caller must not resume any torrent. Unknown interfaces count as down
    /// (fail closed). Pausing all managed torrents keeps the engine from
    /// opening peer or tracker connections until the interface returns.
    async fn enforce_kill_switch(&mut self, now: u64) -> bool {
        let network = &self.settings.network;
        let engaged = network.kill_switch
            && network
                .bind_device_name
                .as_deref()
                .is_none_or(|name| !self.engine.interface_operational(name));
        if !engaged {
            if self.kill_switch_engaged {
                self.kill_switch_engaged = false;
                tracing::info!(
                    operation = "kill_switch",
                    rule = "interface_up",
                    "bound interface is up again; resuming queue rules"
                );
            }
            return false;
        }
        if !self.kill_switch_engaged {
            tracing::warn!(
                operation = "kill_switch",
                rule = "interface_down",
                "bound interface is down; pausing all torrents"
            );
            self.kill_switch_engaged = true;
        }
        self.pause_active_torrents(now, "kill_switch").await;
        self.refresh_states(now);
        true
    }

    /// Stops all traffic while a mobile transfer restriction applies.
    ///
    /// Returns `true` when the gate is engaged, in which case the caller must
    /// not reconcile the queue or resume any torrent.
    async fn enforce_mobile_gate(&mut self, now: u64) -> bool {
        let blockers = transfer_blockers(&self.settings.mobile, &self.mobile_conditions);
        if blockers.is_empty() {
            if self.mobile_gate_engaged {
                self.mobile_gate_engaged = false;
                tracing::info!(
                    operation = "mobile_gate",
                    rule = "unblocked",
                    "mobile transfer restrictions cleared; resuming queue rules"
                );
            }
            return false;
        }
        if !self.mobile_gate_engaged {
            tracing::warn!(
                operation = "mobile_gate",
                rule = "blocked",
                blockers = ?blockers,
                "mobile transfer restrictions active; pausing all torrents"
            );
            self.mobile_gate_engaged = true;
        }
        self.pause_active_torrents(now, "mobile_gate").await;
        self.refresh_states(now);
        true
    }

    /// Pauses every torrent whose engine state is active, marking failures.
    async fn pause_active_torrents(&mut self, _now: u64, operation: &'static str) {
        let order = self.queue.order();
        for info_hash in order {
            let active = self
                .runtimes
                .get(&info_hash)
                .is_some_and(|runtime| runtime.engine_state.is_active());
            if !active {
                continue;
            }
            if self.engine.pause(info_hash).await.is_ok() {
                if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
                    runtime.engine_state = TorrentState::Paused;
                    runtime.stats.state = TorrentState::Paused;
                }
            } else {
                tracing::warn!(
                    operation,
                    rule = "pause_failed",
                    "could not pause a torrent while transfers are blocked"
                );
                self.mark_failed(info_hash);
            }
        }
    }

    /// Resumes torrents a transfer gate paused once the block clears and queue
    /// reconciliation has run.
    ///
    /// Torrents that were paused by the user while the gate was engaged have
    /// already lost their active slot during reconciliation and are left
    /// paused.
    async fn resume_after_block(&mut self, now: u64) -> Result<(), CoreError> {
        let mut first_error: Option<CoreError> = None;
        let order = self.queue.order();
        for info_hash in order {
            let should_resume = self.queue.active_class(info_hash).is_some()
                && self.runtimes.get(&info_hash).is_some_and(|runtime| {
                    runtime.engine_state == TorrentState::Paused
                        && !runtime.operation_failed
                        && !runtime.seed_goal_reached
                });
            if !should_resume {
                continue;
            }
            match self.engine.resume(info_hash).await {
                Ok(()) => match self.engine.stats(info_hash) {
                    Ok(stats) => self.observe_stats(info_hash, stats, now),
                    Err(error) => {
                        self.mark_failed(info_hash);
                        record_error(&mut first_error, CoreError::Engine(error));
                    }
                },
                Err(error) => {
                    self.mark_failed(info_hash);
                    record_error(&mut first_error, CoreError::Engine(error));
                }
            }
        }
        self.refresh_states(now);
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Persists cumulative transfer totals that changed since the last write.
    async fn persist_totals(&mut self) -> Result<(), CoreError> {
        let mut first_error: Option<CoreError> = None;
        let order = self.queue.order();
        for info_hash in order {
            let Some(runtime) = self.runtimes.get_mut(&info_hash) else {
                continue;
            };
            let uploaded = runtime.stats.uploaded_bytes.get();
            let downloaded = runtime.stats.downloaded_bytes.get();
            if uploaded == runtime.persisted_uploaded_bytes
                && downloaded == runtime.persisted_downloaded_bytes
            {
                continue;
            }
            match self
                .store
                .set_transfer_totals(info_hash, uploaded, downloaded)
                .await
            {
                Ok(()) => {
                    runtime.persisted_uploaded_bytes = uploaded;
                    runtime.persisted_downloaded_bytes = downloaded;
                }
                Err(error) => record_error(&mut first_error, CoreError::Store(error)),
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn stats_snapshots(&self) -> Arc<[TorrentStatsSnapshot]> {
        self.queue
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
            .collect::<Vec<_>>()
            .into()
    }

    fn maybe_emit_stats(&mut self, now: u64) {
        // Check the rate limit before building snapshots so suppressed samples
        // cost no allocation.
        let due = match self.last_stats_emit_ms {
            None => true,
            Some(last) => now < last || now.saturating_sub(last) >= STATS_MIN_INTERVAL_MS,
        };
        if !due || self.runtimes.is_empty() {
            return;
        }
        let snapshots = self.stats_snapshots();
        if snapshots.is_empty() {
            return;
        }
        if self.last_emitted_stats.as_deref() == Some(snapshots.as_ref()) {
            return;
        }
        self.last_stats_emit_ms = Some(now);
        self.last_emitted_stats = Some(Arc::clone(&snapshots));
        self.emit(CoreEvent::StatsUpdated {
            at_ms: now,
            stats: snapshots,
        });
    }

    async fn sample_cycle(&mut self, now: u64) -> Result<(), CoreError> {
        let mut first_error: Option<CoreError> = None;
        if let Err(error) = self.sample_torrents(now) {
            record_error(&mut first_error, error);
        }
        self.playback.tick(now).await;
        if let Err(error) = self.finalize(now, true).await {
            record_error(&mut first_error, error);
        }
        self.record_history(now);
        self.scan_watch_folder(now).await;
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    async fn sample(&mut self, now: u64) -> Result<Vec<TorrentSnapshot>, CoreError> {
        self.sample_cycle(now).await?;
        Ok(self.list_snapshots())
    }

    /// Appends speed-history samples for every torrent and the session at most
    /// once per [`HISTORY_MIN_INTERVAL_MS`].
    fn record_history(&mut self, now: u64) {
        for runtime in self.runtimes.values_mut() {
            let due = match runtime.last_history_ms {
                None => true,
                Some(last) => now < last || now.saturating_sub(last) >= HISTORY_MIN_INTERVAL_MS,
            };
            if !due {
                continue;
            }
            runtime.last_history_ms = Some(now);
            runtime.history.push_back(SpeedSample {
                at_ms: now,
                download_bps: runtime.stats.download_speed_bps,
                upload_bps: runtime.stats.upload_speed_bps,
            });
            while runtime.history.len() > HISTORY_CAPACITY {
                runtime.history.pop_front();
            }
        }
        let due = match self.last_global_history_ms {
            None => true,
            Some(last) => now < last || now.saturating_sub(last) >= HISTORY_MIN_INTERVAL_MS,
        };
        if !due {
            return;
        }
        self.last_global_history_ms = Some(now);
        let mut download_bps = 0u64;
        let mut upload_bps = 0u64;
        for info_hash in self.queue.order() {
            if let Some(runtime) = self.runtimes.get(&info_hash) {
                download_bps = download_bps.saturating_add(runtime.stats.download_speed_bps.get());
                upload_bps = upload_bps.saturating_add(runtime.stats.upload_speed_bps.get());
            }
        }
        self.global_history.push_back(SpeedSample {
            at_ms: now,
            download_bps: Rate::new(download_bps),
            upload_bps: Rate::new(upload_bps),
        });
        while self.global_history.len() > HISTORY_CAPACITY {
            self.global_history.pop_front();
        }
    }

    /// Polls the watched folder for new `.torrent` files and adds them.
    ///
    /// Runs at most once per [`WATCH_SCAN_INTERVAL_MS`]. Individual file
    /// failures are logged and never fail the sample; files are tracked by
    /// path, length, and modification time so a file is added once.
    async fn scan_watch_folder(&mut self, now: u64) {
        let watch = self.settings.watch.clone();
        if !watch.enabled {
            return;
        }
        let Some(folder) = watch.folder.clone() else {
            return;
        };
        let due = match self.last_watch_scan_ms {
            None => true,
            Some(last) => now < last || now.saturating_sub(last) >= WATCH_SCAN_INTERVAL_MS,
        };
        if !due {
            return;
        }
        self.last_watch_scan_ms = Some(now);
        let Ok(mut dir) = tokio::fs::read_dir(&folder).await else {
            tracing::warn!(
                operation = "watch_folder",
                rule = "read_dir_failed",
                "watch folder could not be read"
            );
            return;
        };
        let watch_output = watch.output_folder;
        for (key, path, _len) in self.collect_watch_candidates(&mut dir).await {
            self.watch_seen.insert(key);
            self.add_watched_file(&path, watch_output.clone()).await;
        }
    }

    /// Lists unprocessed `.torrent` files in `dir`, refreshing the seen set.
    async fn collect_watch_candidates(
        &mut self,
        dir: &mut tokio::fs::ReadDir,
    ) -> Vec<(String, PathBuf, u64)> {
        let mut candidates: Vec<(String, PathBuf, u64)> = Vec::new();
        let mut current_keys: BTreeSet<String> = BTreeSet::new();
        loop {
            let Ok(Some(entry)) = dir.next_entry().await else {
                break;
            };
            let path = entry.path();
            let is_torrent = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("torrent"));
            if !is_torrent {
                continue;
            }
            let Ok(metadata) = tokio::fs::metadata(&path).await else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let len = metadata.len();
            if len == 0 || len > MAX_WATCH_FILE_BYTES {
                continue;
            }
            let modified_ms = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |duration| {
                    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
                });
            let key = format!("{}|{len}|{modified_ms}", path.display());
            current_keys.insert(key.clone());
            if !self.watch_seen.contains(&key) {
                candidates.push((key, path, len));
            }
        }
        // Drop keys for files that no longer exist (or changed on disk) so the
        // tracking set stays bounded to the folder's current contents.
        self.watch_seen.retain(|key| current_keys.contains(key));
        candidates.sort_by(|left, right| left.1.cmp(&right.1));
        candidates.truncate(MAX_WATCH_FILES_PER_SCAN);
        candidates
    }

    /// Reads one watched `.torrent` file and adds it to the queue.
    async fn add_watched_file(&mut self, path: &Path, output_folder: Option<PathBuf>) {
        let Ok(bytes) = tokio::fs::read(path).await else {
            tracing::warn!(
                operation = "watch_folder",
                rule = "read_failed",
                "watched torrent file could not be read"
            );
            return;
        };
        let request = AddTorrentRequest {
            source: TorrentSource::TorrentFile(bytes),
            file_selection: FileSelection::All,
            file_priorities: None,
            output_folder,
            trackers: Vec::new(),
            force_start: false,
        };
        match self.handle_add(request).await {
            Ok(snapshot) => {
                tracing::info!(
                    operation = "watch_folder",
                    rule = "added",
                    info_hash = %snapshot.info_hash,
                    "watch folder added a torrent"
                );
            }
            Err(
                CoreError::Engine(EngineError::TorrentExists { .. })
                | CoreError::TorrentExists { .. },
            ) => {}
            Err(_) => {
                tracing::warn!(
                    operation = "watch_folder",
                    rule = "add_failed",
                    "watched torrent file could not be added"
                );
            }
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
            file_priorities,
            output_folder,
            trackers,
            force_start,
        } = request;
        let options = AddOptions {
            file_selection,
            file_priorities,
            output_folder,
            paused: true,
            trackers,
            rate_limits: EngineRateLimits::UNLIMITED,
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
                uploaded_base: 0,
                downloaded_base: 0,
                persisted_uploaded_bytes: 0,
                persisted_downloaded_bytes: 0,
                state: initial_state,
                complete,
                operation_failed: false,
                seed_timer: SeedTimer::new(),
                seed_goal: self.settings.seeding,
                seed_goal_override: None,
                seed_goal_reached: false,
                labels: Vec::new(),
                added_at_ms: meta.added_at_ms,
                rate_limits_override: None,
                history: VecDeque::new(),
                last_history_ms: None,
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
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_resume(&mut self, info_hash: InfoHash) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.queue.resume(info_hash)?;
        if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
            runtime.operation_failed = false;
        }
        self.resume_failed_engine(info_hash, now).await?;
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    /// Re-initializes an engine-reported failed torrent on explicit resume.
    ///
    /// The queue releases a failed torrent's slot, but the embedded backend
    /// keeps its error state until the engine resumes it. Explicit resume must
    /// therefore clear that backend error before queue reconciliation can
    /// grant a fresh slot; otherwise the torrent would stay failed forever.
    async fn resume_failed_engine(
        &mut self,
        info_hash: InfoHash,
        now: u64,
    ) -> Result<(), CoreError> {
        let engine_failed = self
            .runtimes
            .get(&info_hash)
            .is_some_and(|runtime| runtime.engine_state == TorrentState::Failed);
        if !engine_failed {
            return Ok(());
        }
        match self.engine.resume(info_hash).await {
            Ok(()) => match self.engine.stats(info_hash) {
                Ok(stats) => {
                    self.observe_stats(info_hash, stats, now);
                    Ok(())
                }
                Err(error) => {
                    self.mark_failed(info_hash);
                    Err(CoreError::Engine(error))
                }
            },
            Err(error) => {
                self.mark_failed(info_hash);
                Err(CoreError::Engine(error))
            }
        }
    }

    async fn handle_pause_all(&mut self) -> Result<Vec<TorrentSnapshot>, CoreError> {
        let now = self.clock.now_ms();
        let order = self.queue.order();
        for info_hash in order {
            self.queue.pause(info_hash)?;
        }
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.finalize(now, true).await?;
        Ok(self.list_snapshots())
    }

    async fn handle_resume_all(&mut self) -> Result<Vec<TorrentSnapshot>, CoreError> {
        let now = self.clock.now_ms();
        let order = self.queue.order();
        for info_hash in order.iter().copied() {
            self.queue.resume(info_hash)?;
            if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
                runtime.operation_failed = false;
            }
        }
        let mut first_error: Option<CoreError> = None;
        for info_hash in order {
            if let Err(error) = self.resume_failed_engine(info_hash, now).await {
                record_error(&mut first_error, error);
            }
        }
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        let finalized = self.finalize(now, true).await;
        if let Some(error) = first_error {
            return Err(error);
        }
        finalized?;
        Ok(self.list_snapshots())
    }

    async fn handle_set_mobile_settings(
        &mut self,
        mobile: MobileSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_mobile(self.store.as_ref(), &mobile, now)
            .await?;
        self.settings.mobile = mobile;
        self.finalize(now, true).await?;
        Ok(self.settings.clone())
    }

    async fn handle_set_transfer_conditions(
        &mut self,
        conditions: MobileConditions,
    ) -> Result<Vec<TransferBlocker>, CoreError> {
        let now = self.clock.now_ms();
        self.mobile_conditions = conditions;
        self.finalize(now, true).await?;
        Ok(transfer_blockers(
            &self.settings.mobile,
            &self.mobile_conditions,
        ))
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
        self.resume_failed_engine(info_hash, now).await?;
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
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
        self.playback.clear_for_torrent(info_hash, now).await;
        self.engine.remove(info_hash, delete_files).await?;
        self.store.remove_torrent(info_hash).await?;
        self.queue.remove(info_hash);
        self.runtimes.remove(&info_hash);
        if self.prune_torrent_overrides(info_hash, now).await.is_err() {
            tracing::warn!(
                operation = "remove",
                rule = "override_cleanup_failed",
                "could not persist removal of per-torrent overrides"
            );
        }
        self.emit(CoreEvent::TorrentRemoved {
            info_hash,
            reason: RemovalReason::User,
            at_ms: now,
        });
        self.finalize(now, true).await?;
        Ok(())
    }

    /// Removes persisted per-torrent overrides after a torrent is deleted.
    async fn prune_torrent_overrides(
        &mut self,
        info_hash: InfoHash,
        now: u64,
    ) -> Result<(), CoreError> {
        let goal_changed = self.seed_goal_overrides.remove(&info_hash).is_some();
        let limits_changed = self.torrent_limits.remove(&info_hash).is_some();
        if goal_changed {
            self.settings_service
                .save_seed_goal_overrides(self.store.as_ref(), &self.seed_goal_overrides, now)
                .await?;
        }
        if limits_changed {
            self.settings_service
                .save_torrent_limits(self.store.as_ref(), &self.torrent_limits, now)
                .await?;
        }
        Ok(())
    }

    fn require_managed(&self, info_hash: InfoHash) -> Result<(), CoreError> {
        if self.runtimes.contains_key(&info_hash) {
            Ok(())
        } else {
            Err(CoreError::TorrentNotFound { info_hash })
        }
    }

    fn observe_engine_summary(
        &mut self,
        info_hash: InfoHash,
        summary: &swarm_engine::TorrentSummary,
        now: u64,
    ) {
        if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
            runtime.name.clone_from(&summary.name);
            runtime.output_folder.clone_from(&summary.output_folder);
        }
        self.observe_stats(info_hash, summary.stats.clone(), now);
    }

    async fn handle_set_file_selection(
        &mut self,
        info_hash: InfoHash,
        selection: FileSelection,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.require_managed(info_hash)?;
        self.engine.set_file_selection(info_hash, selection).await?;
        self.refresh_engine_summary(info_hash, now);
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_set_file_priorities(
        &mut self,
        info_hash: InfoHash,
        priorities: Vec<FilePriority>,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.require_managed(info_hash)?;
        self.engine
            .set_file_priorities(info_hash, priorities)
            .await?;
        self.refresh_engine_summary(info_hash, now);
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    fn refresh_engine_summary(&mut self, info_hash: InfoHash, now: u64) {
        if let Ok(summary) = self.engine.summary(info_hash) {
            self.observe_engine_summary(info_hash, &summary, now);
        } else {
            self.mark_failed(info_hash);
            tracing::warn!(
                operation = "refresh_summary",
                rule = "engine_summary_failed",
                "engine summary refresh failed after mutation"
            );
        }
    }

    async fn handle_force_recheck(
        &mut self,
        info_hash: InfoHash,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.require_managed(info_hash)?;
        let summary = self.engine.force_recheck(info_hash).await?;
        self.observe_engine_summary(info_hash, &summary, now);
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    fn handle_trackers(&self, info_hash: InfoHash) -> Result<Vec<String>, CoreError> {
        self.require_managed(info_hash)?;
        self.engine.trackers(info_hash).map_err(CoreError::Engine)
    }

    fn handle_tracker_statuses(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<TrackerStatusSnapshot>, CoreError> {
        self.require_managed(info_hash)?;
        self.engine
            .tracker_statuses(info_hash)
            .map_err(CoreError::Engine)
    }

    fn handle_files(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<swarm_engine::TorrentFile>, CoreError> {
        self.require_managed(info_hash)?;
        self.engine
            .summary(info_hash)
            .map(|summary| summary.files)
            .map_err(CoreError::Engine)
    }

    async fn handle_set_trackers(
        &mut self,
        info_hash: InfoHash,
        trackers: Vec<String>,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.require_managed(info_hash)?;
        self.engine.set_trackers(info_hash, trackers).await?;
        self.refresh_engine_summary(info_hash, now);
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    fn handle_peers(&self, info_hash: InfoHash) -> Result<Vec<PeerSnapshot>, CoreError> {
        self.require_managed(info_hash)?;
        self.engine.peers(info_hash).map_err(CoreError::Engine)
    }

    fn handle_web_seeds(&self, info_hash: InfoHash) -> Result<Vec<WebSeedSnapshot>, CoreError> {
        self.require_managed(info_hash)?;
        self.engine.web_seeds(info_hash).map_err(CoreError::Engine)
    }

    fn handle_piece_map(&self, info_hash: InfoHash) -> Result<PieceMap, CoreError> {
        self.require_managed(info_hash)?;
        self.engine.piece_map(info_hash).map_err(CoreError::Engine)
    }

    async fn handle_set_torrent_rate_limits(
        &mut self,
        info_hash: InfoHash,
        limits: Option<SpeedLimits>,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.require_managed(info_hash)?;
        let normalized =
            limits.filter(|value| !(value.download_bps.get() == 0 && value.upload_bps.get() == 0));
        if let Some(value) = &normalized {
            value.validate()?;
        }
        let previous = self.torrent_limits.get(&info_hash).copied();
        let engine_limits = normalized.map_or(EngineRateLimits::UNLIMITED, SpeedLimits::to_engine);
        self.engine
            .set_torrent_rate_limits(info_hash, engine_limits)
            .await?;
        let mut next_limits = self.torrent_limits.clone();
        match normalized {
            Some(value) => {
                next_limits.insert(info_hash, value);
            }
            None => {
                next_limits.remove(&info_hash);
            }
        }
        if let Err(error) = self
            .settings_service
            .save_torrent_limits(self.store.as_ref(), &next_limits, now)
            .await
        {
            let rollback = previous.map_or(EngineRateLimits::UNLIMITED, SpeedLimits::to_engine);
            if self
                .engine
                .set_torrent_rate_limits(info_hash, rollback)
                .await
                .is_err()
            {
                tracing::warn!(
                    operation = "set_torrent_rate_limits",
                    rule = "rollback_failed",
                    "per-torrent limit rollback failed after store error"
                );
            }
            return Err(error);
        }
        self.torrent_limits = next_limits;
        if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
            runtime.rate_limits_override = normalized;
        }
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.finalize(now, true).await?;
        self.snapshot(info_hash)
    }

    async fn handle_set_labels(
        &mut self,
        info_hash: InfoHash,
        labels: Vec<String>,
    ) -> Result<TorrentSnapshot, CoreError> {
        let now = self.clock.now_ms();
        self.require_managed(info_hash)?;
        let canonical = self.store.set_torrent_labels(info_hash, &labels).await?;
        if let Some(runtime) = self.runtimes.get_mut(&info_hash) {
            runtime.labels = canonical;
        }
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        self.snapshot(info_hash)
    }

    async fn handle_delete_label(&mut self, name: &str) -> Result<bool, CoreError> {
        let now = self.clock.now_ms();
        let removed = self.store.delete_label(name).await?;
        if removed {
            let needle = name.trim().to_lowercase();
            for runtime in self.runtimes.values_mut() {
                runtime
                    .labels
                    .retain(|label| label.to_lowercase() != needle);
            }
            self.emit(CoreEvent::TorrentsChanged { at_ms: now });
        }
        Ok(removed)
    }

    fn handle_speed_history(&self, info_hash: InfoHash) -> Result<Vec<SpeedSample>, CoreError> {
        self.require_managed(info_hash)?;
        let runtime = self
            .runtimes
            .get(&info_hash)
            .ok_or(CoreError::TorrentNotFound { info_hash })?;
        Ok(runtime.history.iter().copied().collect())
    }

    fn transfer_work(&self) -> TransferWork {
        let mut work = TransferWork::default();
        for info_hash in self.queue.order() {
            let Some(runtime) = self.runtimes.get(&info_hash) else {
                continue;
            };
            let Some(entry) = self.queue.get(info_hash) else {
                continue;
            };
            let failed = runtime.operation_failed || runtime.engine_state == TorrentState::Failed;
            if entry.intent() == QueueIntent::Active && !failed && !runtime.seed_goal_reached {
                work.desired_active = work.desired_active.saturating_add(1);
            }
            match runtime.state {
                TorrentState::Downloading => {
                    work.downloading = work.downloading.saturating_add(1);
                }
                TorrentState::Seeding => work.seeding = work.seeding.saturating_add(1),
                TorrentState::Paused => work.paused = work.paused.saturating_add(1),
                TorrentState::Queued => work.queued = work.queued.saturating_add(1),
                _ => {}
            }
            work.download_bps = Rate::new(
                work.download_bps
                    .get()
                    .saturating_add(runtime.stats.download_speed_bps.get()),
            );
            work.upload_bps = Rate::new(
                work.upload_bps
                    .get()
                    .saturating_add(runtime.stats.upload_speed_bps.get()),
            );
        }
        work
    }

    fn global_stats(&self) -> GlobalStats {
        let mut download_bps = 0u64;
        let mut upload_bps = 0u64;
        let mut downloaded_bytes = 0u64;
        let mut uploaded_bytes = 0u64;
        let mut downloading = 0u64;
        let mut seeding = 0u64;
        let mut paused = 0u64;
        let mut queued = 0u64;
        let mut torrent_count = 0u64;
        for info_hash in self.queue.order() {
            let Some(runtime) = self.runtimes.get(&info_hash) else {
                continue;
            };
            torrent_count = torrent_count.saturating_add(1);
            download_bps = download_bps.saturating_add(runtime.stats.download_speed_bps.get());
            upload_bps = upload_bps.saturating_add(runtime.stats.upload_speed_bps.get());
            downloaded_bytes =
                downloaded_bytes.saturating_add(runtime.stats.downloaded_bytes.get());
            uploaded_bytes = uploaded_bytes.saturating_add(runtime.stats.uploaded_bytes.get());
            match runtime.state {
                TorrentState::Downloading => downloading = downloading.saturating_add(1),
                TorrentState::Seeding => seeding = seeding.saturating_add(1),
                TorrentState::Paused => paused = paused.saturating_add(1),
                TorrentState::Queued => queued = queued.saturating_add(1),
                _ => {}
            }
        }
        GlobalStats {
            download_bps: Rate::new(download_bps),
            upload_bps: Rate::new(upload_bps),
            downloaded_bytes: Bytes::new(downloaded_bytes),
            uploaded_bytes: Bytes::new(uploaded_bytes),
            torrent_count,
            downloading,
            seeding,
            paused,
            queued,
            history: self.global_history.iter().copied().collect(),
        }
    }

    async fn handle_set_network_settings(
        &mut self,
        network: NetworkSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_network(self.store.as_ref(), &network, now)
            .await?;
        self.settings.network = network;
        self.finalize(now, true).await?;
        Ok(self.settings.clone())
    }

    async fn handle_set_paths_settings(
        &mut self,
        paths: PathsSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_paths(self.store.as_ref(), &paths, now)
            .await?;
        self.settings.paths = paths;
        Ok(self.settings.clone())
    }

    async fn handle_set_advanced_settings(
        &mut self,
        advanced: AdvancedSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_advanced(self.store.as_ref(), &advanced, now)
            .await?;
        self.settings.advanced = advanced;
        Ok(self.settings.clone())
    }

    async fn handle_set_ui_settings(&mut self, ui: UiSettings) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_ui(self.store.as_ref(), &ui, now)
            .await?;
        self.settings.ui = ui;
        Ok(self.settings.clone())
    }

    async fn handle_set_watch_settings(
        &mut self,
        watch: WatchSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_watch(self.store.as_ref(), &watch, now)
            .await?;
        let folder_changed = self.settings.watch.folder != watch.folder;
        self.settings.watch = watch;
        if folder_changed {
            self.watch_seen.clear();
            self.last_watch_scan_ms = None;
        }
        Ok(self.settings.clone())
    }

    async fn handle_set_search_settings(
        &mut self,
        search: SearchSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_search(self.store.as_ref(), &search, now)
            .await?;
        self.settings.search = search;
        Ok(self.settings.clone())
    }

    async fn handle_set_desktop_settings(
        &mut self,
        desktop: DesktopSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_desktop(self.store.as_ref(), &desktop, now)
            .await?;
        self.settings.desktop = desktop;
        Ok(self.settings.clone())
    }

    async fn handle_set_update_settings(
        &mut self,
        update: UpdateSettings,
    ) -> Result<AppSettings, CoreError> {
        let now = self.clock.now_ms();
        self.settings_service
            .save_update(self.store.as_ref(), &update, now)
            .await?;
        self.settings.update = update;
        Ok(self.settings.clone())
    }

    async fn handle_set_queue_order(&mut self, order: &[InfoHash]) -> Result<(), CoreError> {
        let now = self.clock.now_ms();
        self.queue.validate_order(order)?;
        self.store.set_queue_order(order).await?;
        self.queue.reorder(order)?;
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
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
        let mut changed = false;
        for runtime in self.runtimes.values_mut() {
            if runtime.seed_goal_override.is_none() {
                changed |= runtime.seed_goal != goal || runtime.seed_goal_reached;
                runtime.seed_goal = goal;
                runtime.seed_goal_reached = false;
            }
        }
        if changed {
            self.emit(CoreEvent::TorrentsChanged { at_ms: now });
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
        self.require_managed(info_hash)?;
        let mut next_overrides = self.seed_goal_overrides.clone();
        match goal {
            Some(goal) => {
                next_overrides.insert(info_hash, goal);
            }
            None => {
                next_overrides.remove(&info_hash);
            }
        }
        self.settings_service
            .save_seed_goal_overrides(self.store.as_ref(), &next_overrides, now)
            .await?;
        self.seed_goal_overrides = next_overrides;
        let default_goal = self.settings.seeding;
        let Some(runtime) = self.runtimes.get_mut(&info_hash) else {
            return Err(CoreError::TorrentNotFound { info_hash });
        };
        runtime.seed_goal_override = goal;
        runtime.seed_goal = goal.unwrap_or(default_goal);
        runtime.seed_goal_reached = false;
        self.emit(CoreEvent::TorrentsChanged { at_ms: now });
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

    async fn handle_playback_playlist(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<PlaybackPlaylistEntry>, CoreError> {
        self.require_managed(info_hash)?;
        let summary = self.engine.summary(info_hash).map_err(CoreError::Engine)?;
        self.playback.playlist(info_hash, &summary.files).await
    }

    async fn handle_playback_open(
        &mut self,
        info_hash: InfoHash,
        file_index: FileIndex,
        autoplay: bool,
    ) -> Result<PlaybackSnapshot, CoreError> {
        self.require_managed(info_hash)?;
        let now = self.clock.now_ms();
        self.playback
            .open(info_hash, file_index, autoplay, now)
            .await
    }

    async fn handle_playback_external(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
        source: ExternalPlaybackSource,
    ) -> Result<ExternalHandoff, CoreError> {
        self.require_managed(info_hash)?;
        self.playback.external(info_hash, file_index, source).await
    }

    async fn teardown(&mut self) -> Result<(), CoreError> {
        let now = self.clock.now_ms();
        let mut first_error: Option<CoreError> = None;
        if let Err(error) = self.sample_torrents(now) {
            record_error(&mut first_error, error);
        }
        let totals_result = self.persist_totals().await;
        let order = self.queue.order();
        let store_result = self
            .store
            .set_queue_order(&order)
            .await
            .map_err(CoreError::Store);
        let store_result = store_result.and(totals_result);
        self.playback.shutdown(now).await;
        let engine_result = self.engine.shutdown().await.map_err(CoreError::Engine);
        let teardown_result = match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        };
        teardown_result.and(store_result).and(engine_result)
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
