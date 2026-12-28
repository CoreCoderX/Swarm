use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use swarm_domain::{Bytes, FileIndex, InfoHash, Rate, Ratio, TorrentState};
use swarm_engine::{
    AddOptions, EngineError, EngineEvent, EngineOperation, FileSelection, MAX_RATE_BPS, RateLimits,
    TorrentEngine, TorrentFile, TorrentSource, TorrentStats, TorrentStream, TorrentSummary,
};
use swarm_store::{
    DatabaseErrorKind, LabelSummary, NewTorrent, PlaybackPosition, SearchHistoryEntry, SqliteStore,
    Store, StoreError, TorrentMeta,
};
use tokio::sync::broadcast;

use super::{AddTorrentRequest, Core, CoreOptions, StartupReport};
use crate::actions::{CompletionActions, ProgramAction};
use crate::clock::{Clock, LocalTime, ManualClock, Weekday};
use crate::error::CoreError;
use crate::events::{CoreEvent, RemovalReason};
use crate::goals::{SeedGoal, SeedGoalAction};
use crate::queue::QueueLimits;
use crate::scheduler::{DaySet, SpeedSchedule};
use crate::settings::{
    AppSettings, SETTING_COMPLETION_KEY, SETTING_QUEUE_KEY, SETTING_SEEDING_KEY, SETTING_SPEED_KEY,
    SettingsService, SpeedLimits, SpeedSettings,
};

const NOW_MS: u64 = 1_700_000_000_000;

fn hash(index: u8) -> InfoHash {
    InfoHash::from_bytes([index.wrapping_add(1); 20])
}

fn source(info_hash: InfoHash, name: &str) -> TorrentSource {
    let mut bytes = info_hash.as_bytes().to_vec();
    bytes.extend_from_slice(name.as_bytes());
    TorrentSource::TorrentFile(bytes)
}

fn stats(
    state: TorrentState,
    total: u64,
    progress: u64,
    uploaded: u64,
    finished: bool,
) -> TorrentStats {
    TorrentStats {
        state,
        total_bytes: Bytes::new(total),
        progress_bytes: Bytes::new(progress),
        uploaded_bytes: Bytes::new(uploaded),
        download_speed_bps: Rate::ZERO,
        upload_speed_bps: Rate::ZERO,
        finished,
    }
}

fn downloading(progress: u64) -> TorrentStats {
    stats(TorrentState::Downloading, 4_096, progress, 0, false)
}

fn complete(uploaded: u64) -> TorrentStats {
    stats(TorrentState::Seeding, 4_096, 4_096, uploaded, true)
}

fn engine_call(method: &str, info_hash: InfoHash) -> String {
    format!("engine.{method}:{}", info_hash.to_hex())
}

#[derive(Debug, Clone, Default)]
struct CallLog {
    entries: Arc<Mutex<Vec<String>>>,
}

impl CallLog {
    fn new() -> Self {
        Self::default()
    }

    fn push(&self, entry: impl Into<String>) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(entry.into());
    }

    fn entries(&self) -> Vec<String> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

struct FakeTorrent {
    info_hash: InfoHash,
    name: String,
    output_folder: PathBuf,
    files: Vec<TorrentFile>,
    stats: TorrentStats,
}

impl FakeTorrent {
    fn summary(&self) -> TorrentSummary {
        TorrentSummary {
            info_hash: self.info_hash,
            name: self.name.clone(),
            output_folder: self.output_folder.clone(),
            files: self.files.clone(),
            stats: self.stats.clone(),
        }
    }
}

struct FakeEngineInner {
    root: PathBuf,
    torrents: BTreeMap<InfoHash, FakeTorrent>,
    added_options: Vec<AddOptions>,
    rate_limits: Vec<RateLimits>,
    failures: Vec<(&'static str, EngineError)>,
    events: broadcast::Sender<EngineEvent>,
    shutdown: bool,
}

struct FakeEngine {
    log: CallLog,
    inner: Arc<Mutex<FakeEngineInner>>,
}

impl FakeEngine {
    fn new(log: CallLog) -> Self {
        let (events, _receiver) = broadcast::channel(16);
        Self {
            log,
            inner: Arc::new(Mutex::new(FakeEngineInner {
                root: std::env::temp_dir().join("swarm-core-fake-engine"),
                torrents: BTreeMap::new(),
                added_options: Vec::new(),
                rate_limits: Vec::new(),
                failures: Vec::new(),
                events,
                shutdown: false,
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeEngineInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn queue_failure(&self, method: &'static str, error: EngineError) {
        self.lock().failures.push((method, error));
    }

    fn take_failure(inner: &mut FakeEngineInner, method: &'static str) -> Option<EngineError> {
        let index = inner
            .failures
            .iter()
            .position(|(candidate, _)| *candidate == method)?;
        Some(inner.failures.remove(index).1)
    }

    fn inject(&self, info_hash: InfoHash, name: &str, torrent_stats: TorrentStats) {
        let mut inner = self.lock();
        let output_folder = inner.root.join(name);
        inner.torrents.insert(
            info_hash,
            FakeTorrent {
                info_hash,
                name: name.to_owned(),
                output_folder,
                files: Vec::new(),
                stats: torrent_stats,
            },
        );
    }

    fn set_stats(&self, info_hash: InfoHash, torrent_stats: TorrentStats) -> bool {
        let mut inner = self.lock();
        let Some(torrent) = inner.torrents.get_mut(&info_hash) else {
            return false;
        };
        torrent.stats = torrent_stats;
        true
    }

    fn stats_of(&self, info_hash: InfoHash) -> Option<TorrentStats> {
        self.lock()
            .torrents
            .get(&info_hash)
            .map(|torrent| torrent.stats.clone())
    }

    fn torrent_count(&self) -> usize {
        self.lock().torrents.len()
    }

    fn added_options(&self) -> Vec<AddOptions> {
        self.lock().added_options.clone()
    }

    fn rate_limits(&self) -> Vec<RateLimits> {
        self.lock().rate_limits.clone()
    }

    fn is_shutdown(&self) -> bool {
        self.lock().shutdown
    }

    fn clear_shutdown_for_restart(&self) {
        self.lock().shutdown = false;
    }
}

fn parse_source(bytes: &[u8]) -> Result<(InfoHash, String), EngineError> {
    let Some(head) = bytes.get(..20) else {
        return Err(EngineError::InvalidTorrent { rule: "short" });
    };
    let Some(tail) = bytes.get(20..) else {
        return Err(EngineError::InvalidTorrent { rule: "short" });
    };
    let raw_hash =
        <[u8; 20]>::try_from(head).map_err(|_| EngineError::InvalidTorrent { rule: "short" })?;
    let name =
        std::str::from_utf8(tail).map_err(|_| EngineError::InvalidTorrent { rule: "encoding" })?;
    let name = if name.is_empty() { "torrent" } else { name };
    Ok((InfoHash::from_bytes(raw_hash), name.to_owned()))
}

#[async_trait]
impl TorrentEngine for FakeEngine {
    fn listen_addr(&self) -> Option<SocketAddr> {
        None
    }

    fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.lock().events.subscribe()
    }

    async fn add(
        &self,
        source: TorrentSource,
        options: AddOptions,
    ) -> Result<TorrentSummary, EngineError> {
        tokio::task::yield_now().await;
        self.log.push("engine.add");
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "add") {
            return Err(error);
        }
        let TorrentSource::TorrentFile(bytes) = source else {
            return Err(EngineError::InvalidTorrent {
                rule: "unsupported_source",
            });
        };
        let (info_hash, name) = parse_source(&bytes)?;
        if inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentExists { info_hash });
        }
        let output_folder = options
            .output_folder
            .clone()
            .unwrap_or_else(|| inner.root.join(&name));
        inner.added_options.push(options);
        let torrent = FakeTorrent {
            info_hash,
            name,
            output_folder,
            files: Vec::new(),
            stats: stats(TorrentState::Paused, 4_096, 0, 0, false),
        };
        let summary = torrent.summary();
        inner.torrents.insert(info_hash, torrent);
        Ok(summary)
    }

    async fn pause(&self, info_hash: InfoHash) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log
            .push(format!("engine.pause:{}", info_hash.to_hex()));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "pause") {
            return Err(error);
        }
        let Some(torrent) = inner.torrents.get_mut(&info_hash) else {
            return Err(EngineError::TorrentNotFound { info_hash });
        };
        torrent.stats.state = TorrentState::Paused;
        Ok(())
    }

    async fn resume(&self, info_hash: InfoHash) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log
            .push(format!("engine.resume:{}", info_hash.to_hex()));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "resume") {
            return Err(error);
        }
        let Some(torrent) = inner.torrents.get_mut(&info_hash) else {
            return Err(EngineError::TorrentNotFound { info_hash });
        };
        torrent.stats.state = if torrent.stats.finished
            && torrent.stats.progress_bytes == torrent.stats.total_bytes
        {
            TorrentState::Seeding
        } else {
            TorrentState::Downloading
        };
        Ok(())
    }

    async fn remove(&self, info_hash: InfoHash, delete_files: bool) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log.push(format!(
            "engine.remove:{}:{delete_files}",
            info_hash.to_hex()
        ));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "remove") {
            return Err(error);
        }
        if inner.torrents.remove(&info_hash).is_none() {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        Ok(())
    }

    async fn set_file_selection(
        &self,
        _info_hash: InfoHash,
        _selection: FileSelection,
    ) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        Err(EngineError::Backend {
            operation: EngineOperation::SetFileSelection,
        })
    }

    async fn force_recheck(&self, _info_hash: InfoHash) -> Result<TorrentSummary, EngineError> {
        tokio::task::yield_now().await;
        Err(EngineError::Backend {
            operation: EngineOperation::ForceRecheck,
        })
    }

    async fn open_stream(
        &self,
        _info_hash: InfoHash,
        _file: FileIndex,
    ) -> Result<TorrentStream, EngineError> {
        tokio::task::yield_now().await;
        Err(EngineError::Backend {
            operation: EngineOperation::OpenStream,
        })
    }

    async fn shutdown(&self) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log.push("engine.shutdown");
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "shutdown") {
            return Err(error);
        }
        inner.shutdown = true;
        Ok(())
    }

    fn list(&self) -> Result<Vec<TorrentSummary>, EngineError> {
        self.log.push("engine.list");
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "list") {
            return Err(error);
        }
        Ok(inner.torrents.values().map(FakeTorrent::summary).collect())
    }

    fn summary(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError> {
        self.log
            .push(format!("engine.summary:{}", info_hash.to_hex()));
        let inner = self.lock();
        inner
            .torrents
            .get(&info_hash)
            .map(FakeTorrent::summary)
            .ok_or(EngineError::TorrentNotFound { info_hash })
    }

    fn stats(&self, info_hash: InfoHash) -> Result<TorrentStats, EngineError> {
        self.log
            .push(format!("engine.stats:{}", info_hash.to_hex()));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "stats") {
            return Err(error);
        }
        inner
            .torrents
            .get(&info_hash)
            .map(|torrent| torrent.stats.clone())
            .ok_or(EngineError::TorrentNotFound { info_hash })
    }

    fn peers(&self, _info_hash: InfoHash) -> Result<Vec<swarm_engine::PeerSnapshot>, EngineError> {
        Ok(Vec::new())
    }

    fn trackers(&self, _info_hash: InfoHash) -> Result<Vec<String>, EngineError> {
        Ok(Vec::new())
    }

    fn set_rate_limits(&self, limits: RateLimits) -> Result<(), EngineError> {
        self.log.push(format!(
            "engine.set_rate_limits:{}/{}",
            limits.download_bps.get(),
            limits.upload_bps.get()
        ));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "set_rate_limits") {
            return Err(error);
        }
        inner.rate_limits.push(limits);
        Ok(())
    }
}

type StoreFailure = (&'static str, StoreError);

#[derive(Clone)]
struct RecordingStore {
    inner: SqliteStore,
    log: CallLog,
    failures: Arc<Mutex<Vec<StoreFailure>>>,
}

impl RecordingStore {
    fn new(inner: SqliteStore, log: CallLog) -> Self {
        Self {
            inner,
            log,
            failures: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn fail_next(&self, method: &'static str) {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((
                method,
                StoreError::Database {
                    operation: "test_failure",
                    kind: DatabaseErrorKind::Other,
                },
            ));
    }

    fn start(&self, method: &'static str) -> Result<(), StoreError> {
        self.log.push(format!("store.{method}"));
        let mut guard = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(index) = guard.iter().position(|(name, _)| *name == method) else {
            return Ok(());
        };
        Err(guard.remove(index).1)
    }
}

#[async_trait]
impl Store for RecordingStore {
    async fn add_torrent(&self, torrent: NewTorrent) -> Result<TorrentMeta, StoreError> {
        self.start("add_torrent")?;
        self.inner.add_torrent(torrent).await
    }

    async fn get_torrent(&self, info_hash: InfoHash) -> Result<Option<TorrentMeta>, StoreError> {
        self.start("get_torrent")?;
        self.inner.get_torrent(info_hash).await
    }

    async fn list_torrents(&self) -> Result<Vec<TorrentMeta>, StoreError> {
        self.start("list_torrents")?;
        self.inner.list_torrents().await
    }

    async fn remove_torrent(&self, info_hash: InfoHash) -> Result<bool, StoreError> {
        self.start("remove_torrent")?;
        self.inner.remove_torrent(info_hash).await
    }

    async fn set_queue_order(&self, order: &[InfoHash]) -> Result<(), StoreError> {
        self.start("set_queue_order")?;
        self.inner.set_queue_order(order).await
    }

    async fn set_torrent_labels(
        &self,
        info_hash: InfoHash,
        labels: &[String],
    ) -> Result<Vec<String>, StoreError> {
        self.start("set_torrent_labels")?;
        self.inner.set_torrent_labels(info_hash, labels).await
    }

    async fn list_labels(&self) -> Result<Vec<LabelSummary>, StoreError> {
        self.start("list_labels")?;
        self.inner.list_labels().await
    }

    async fn delete_label(&self, name: &str) -> Result<bool, StoreError> {
        self.start("delete_label")?;
        self.inner.delete_label(name).await
    }

    async fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.start("get_setting")?;
        self.inner.get_setting(key).await
    }

    async fn set_setting(
        &self,
        key: &str,
        value_json: &str,
        updated_at_ms: u64,
    ) -> Result<(), StoreError> {
        self.start("set_setting")?;
        self.inner.set_setting(key, value_json, updated_at_ms).await
    }

    async fn remove_setting(&self, key: &str) -> Result<bool, StoreError> {
        self.start("remove_setting")?;
        self.inner.remove_setting(key).await
    }

    async fn list_settings(&self) -> Result<BTreeMap<String, String>, StoreError> {
        self.start("list_settings")?;
        self.inner.list_settings().await
    }

    async fn record_search(
        &self,
        query: &str,
        searched_at_ms: u64,
    ) -> Result<SearchHistoryEntry, StoreError> {
        self.start("record_search")?;
        self.inner.record_search(query, searched_at_ms).await
    }

    async fn list_search_history(
        &self,
        limit: usize,
    ) -> Result<Vec<SearchHistoryEntry>, StoreError> {
        self.start("list_search_history")?;
        self.inner.list_search_history(limit).await
    }

    async fn delete_search_entry(&self, id: i64) -> Result<bool, StoreError> {
        self.start("delete_search_entry")?;
        self.inner.delete_search_entry(id).await
    }

    async fn clear_search_history(&self) -> Result<u64, StoreError> {
        self.start("clear_search_history")?;
        self.inner.clear_search_history().await
    }

    async fn set_playback_position(&self, position: PlaybackPosition) -> Result<(), StoreError> {
        self.start("set_playback_position")?;
        self.inner.set_playback_position(position).await
    }

    async fn get_playback_position(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
    ) -> Result<Option<PlaybackPosition>, StoreError> {
        self.start("get_playback_position")?;
        self.inner
            .get_playback_position(info_hash, file_index)
            .await
    }

    async fn list_playback_positions(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<PlaybackPosition>, StoreError> {
        self.start("list_playback_positions")?;
        self.inner.list_playback_positions(info_hash).await
    }

    async fn remove_playback_position(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
    ) -> Result<bool, StoreError> {
        self.start("remove_playback_position")?;
        self.inner
            .remove_playback_position(info_hash, file_index)
            .await
    }
}

#[allow(clippy::expect_used)]
fn local_time(hour: u8, minute: u8) -> LocalTime {
    LocalTime::new(Weekday::Monday, hour, minute).expect("valid local time")
}

#[allow(clippy::expect_used)]
async fn harness(
    hour: u8,
    minute: u8,
) -> (
    Arc<FakeEngine>,
    Arc<RecordingStore>,
    Arc<ManualClock>,
    CallLog,
) {
    let log = CallLog::new();
    let engine = Arc::new(FakeEngine::new(log.clone()));
    let sqlite = SqliteStore::open_in_memory()
        .await
        .expect("in-memory store");
    let store = Arc::new(RecordingStore::new(sqlite, log.clone()));
    let clock = Arc::new(ManualClock::new(NOW_MS, local_time(hour, minute)));
    (engine, store, clock, log)
}

#[allow(clippy::expect_used)]
async fn start_core_with(
    engine: &Arc<FakeEngine>,
    store: &Arc<RecordingStore>,
    clock: &Arc<ManualClock>,
    options: CoreOptions,
) -> (Core, StartupReport) {
    let engine_dyn: Arc<dyn TorrentEngine> = engine.clone();
    let store_dyn: Arc<dyn Store> = store.clone();
    let clock_dyn: Arc<dyn Clock> = clock.clone();
    Core::start(engine_dyn, store_dyn, clock_dyn, options)
        .await
        .expect("core starts")
}

#[allow(clippy::expect_used)]
async fn start_core(
    engine: &Arc<FakeEngine>,
    store: &Arc<RecordingStore>,
    clock: &Arc<ManualClock>,
) -> (Core, StartupReport) {
    start_core_with(
        engine,
        store,
        clock,
        CoreOptions {
            sample_interval: None,
        },
    )
    .await
}

#[allow(clippy::expect_used)]
async fn add_torrent(
    core: &Core,
    index: u8,
    name: &str,
    force_start: bool,
) -> (InfoHash, super::TorrentSnapshot) {
    let info_hash = hash(index);
    let mut request = AddTorrentRequest::new(source(info_hash, name));
    request.force_start = force_start;
    let snapshot = core.add(request).await.expect("torrent adds");
    (info_hash, snapshot)
}

fn drain_events(receiver: &mut broadcast::Receiver<CoreEvent>) -> Vec<CoreEvent> {
    let mut events = Vec::new();
    loop {
        match receiver.try_recv() {
            Ok(event) => events.push(event),
            Err(broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(broadcast::error::TryRecvError::Empty | broadcast::error::TryRecvError::Closed) => {
                break;
            }
        }
    }
    events
}

#[allow(clippy::expect_used)]
fn ratio(hundredths: u32) -> Ratio {
    Ratio::from_hundredths(hundredths).expect("valid ratio")
}

#[allow(clippy::expect_used)]
fn rate(bytes: u64) -> Rate {
    Rate::new(bytes)
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn add_pause_resume_force_start_and_limits_are_queued() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, report) = start_core(&engine, &store, &clock).await;
    assert_eq!(report, StartupReport::default());
    let mut events_rx = core.subscribe();
    core.set_queue_limits(QueueLimits::new(1, 1))
        .await
        .expect("limits save");
    log.clear();

    let (h0, snap0) = add_torrent(&core, 0, "alpha", false).await;
    assert_eq!(snap0.state, TorrentState::Downloading);
    assert_eq!(snap0.queue_position, 0);
    assert!(!snap0.force_start);
    assert_eq!(snap0.stats.state, TorrentState::Downloading);
    assert_eq!(
        log.entries()
            .iter()
            .filter(|e| **e == engine_call("resume", h0))
            .count(),
        1
    );

    let (h1, snap1) = add_torrent(&core, 1, "beta", false).await;
    assert_eq!(snap1.state, TorrentState::Queued);
    assert_eq!(snap1.queue_position, 1);
    assert_eq!(
        engine.stats_of(h1).map(|s| s.state),
        Some(TorrentState::Paused)
    );

    let (h2, snap2) = add_torrent(&core, 2, "gamma", false).await;
    assert_eq!(snap2.state, TorrentState::Queued);
    assert_eq!(snap2.queue_position, 2);
    assert!(engine.added_options().iter().all(|options| options.paused));
    assert_eq!(
        log.entries()
            .iter()
            .filter(|e| **e == engine_call("resume", h1))
            .count(),
        0
    );

    let forced = core.force_start(h2).await.expect("force start");
    assert_eq!(forced.state, TorrentState::Downloading);
    assert!(forced.force_start);
    assert_eq!(
        engine.stats_of(h2).map(|s| s.state),
        Some(TorrentState::Downloading)
    );

    let paused0 = core.pause(h0).await.expect("pause h0");
    assert_eq!(paused0.state, TorrentState::Paused);
    let snapshots = core.list().await.expect("list");
    let states: Vec<(InfoHash, TorrentState)> = snapshots
        .iter()
        .map(|snapshot| (snapshot.info_hash, snapshot.state))
        .collect();
    assert_eq!(
        states,
        vec![
            (h0, TorrentState::Paused),
            (h1, TorrentState::Downloading),
            (h2, TorrentState::Downloading),
        ]
    );
    assert_eq!(
        engine.stats_of(h1).map(|s| s.state),
        Some(TorrentState::Downloading)
    );

    let resumed0 = core.resume(h0).await.expect("resume h0");
    assert_eq!(resumed0.state, TorrentState::Queued);
    assert!(!resumed0.force_start);
    assert_eq!(
        log.entries()
            .iter()
            .filter(|e| **e == engine_call("resume", h0))
            .count(),
        1,
        "a queued resume does not call the engine"
    );

    let paused1 = core.pause(h1).await.expect("pause h1");
    assert_eq!(paused1.state, TorrentState::Paused);
    let listed = core.list().await.expect("list");
    let states: Vec<(InfoHash, TorrentState)> = listed
        .iter()
        .map(|snapshot| (snapshot.info_hash, snapshot.state))
        .collect();
    assert_eq!(
        states,
        vec![
            (h0, TorrentState::Downloading),
            (h1, TorrentState::Paused),
            (h2, TorrentState::Downloading),
        ]
    );
    assert_eq!(
        log.entries()
            .iter()
            .filter(|e| **e == engine_call("resume", h0))
            .count(),
        2
    );

    let events = drain_events(&mut events_rx);
    let added_hashes: Vec<InfoHash> = events
        .iter()
        .filter_map(|event| match event {
            CoreEvent::TorrentAdded { info_hash, .. } => Some(*info_hash),
            _ => None,
        })
        .collect();
    assert_eq!(added_hashes, vec![h0, h1, h2]);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::TorrentStateChanged {
            info_hash,
            state: TorrentState::Downloading,
            ..
        } if *info_hash == h1
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::TorrentStateChanged {
            info_hash,
            state: TorrentState::Paused,
            ..
        } if *info_hash == h0
    )));
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn queue_order_validates_persists_and_survives_restart() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let (h1, _) = add_torrent(&core, 1, "beta", false).await;
    let (h2, _) = add_torrent(&core, 2, "gamma", false).await;
    let before = store.list_torrents().await.expect("stored before");

    let error = core
        .set_queue_order(&[h0, h0, h1])
        .await
        .expect_err("duplicate order is rejected");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "queue_order",
            rule: "mismatch"
        }
    );
    let error = core
        .set_queue_order(&[h0, h1])
        .await
        .expect_err("incomplete order is rejected");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "queue_order",
            rule: "mismatch"
        }
    );
    assert_eq!(store.list_torrents().await.expect("unchanged"), before);

    core.set_queue_order(&[h2, h0, h1])
        .await
        .expect("valid reorder");
    let listed = core.list().await.expect("list");
    let order_and_position: Vec<(InfoHash, u64)> = listed
        .iter()
        .map(|snapshot| (snapshot.info_hash, snapshot.queue_position))
        .collect();
    assert_eq!(order_and_position, vec![(h2, 0), (h0, 1), (h1, 2)]);
    let stored = store.list_torrents().await.expect("stored order");
    let stored_hashes: Vec<InfoHash> = stored.iter().map(|meta| meta.info_hash).collect();
    assert_eq!(stored_hashes, vec![h2, h0, h1]);

    core.shutdown().await.expect("shutdown");
    engine.clear_shutdown_for_restart();
    let (restarted, report) = start_core(&engine, &store, &clock).await;
    assert_eq!(report.restored, vec![h2, h0, h1]);
    assert_eq!(report.adopted.len(), 0);
    assert_eq!(report.pruned.len(), 0);
    let listed = restarted.list().await.expect("list after restart");
    let restored_order: Vec<InfoHash> = listed.iter().map(|snapshot| snapshot.info_hash).collect();
    assert_eq!(restored_order, vec![h2, h0, h1]);
    restarted.shutdown().await.expect("shutdown restarted");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn completion_event_fires_once_and_ratio_goal_pauses_seeding() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let actions = CompletionActions {
        notify: true,
        open_folder: true,
        run_program: Some(ProgramAction {
            program: "swarm-hook".to_owned(),
            args: vec!["--done".to_owned(), "literal value".to_owned()],
        }),
    };
    core.set_completion_actions(actions.clone())
        .await
        .expect("completion settings");
    core.set_seeding_default(SeedGoal::pause_at_ratio(ratio(150)))
        .await
        .expect("seeding default");
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let mut events_rx = core.subscribe();
    let _ = drain_events(&mut events_rx);
    log.clear();

    clock.advance_ms(1_000);
    assert!(engine.set_stats(h0, complete(500)));
    let snapshots = core.sample().await.expect("sample completion");
    assert_eq!(snapshots.len(), 1);
    let snapshot = snapshots.first().expect("one snapshot");
    assert_eq!(snapshot.state, TorrentState::Seeding);
    assert!(!snapshot.seed_goal_reached);
    assert_eq!(snapshot.seed_goal.action, SeedGoalAction::Pause);
    let events = drain_events(&mut events_rx);
    assert_eq!(events.len(), 3, "completion, state change, and stats batch");
    let completed_event = events.first().expect("completion event first");
    match completed_event {
        CoreEvent::TorrentCompleted {
            info_hash,
            actions: emitted,
            at_ms,
        } => {
            assert_eq!(*info_hash, h0);
            assert_eq!(emitted, &actions);
            assert_eq!(*at_ms, NOW_MS + 1_000);
        }
        other => panic!("expected completion event first, got {other:?}"),
    }
    assert!(matches!(
        events.get(1),
        Some(CoreEvent::TorrentStateChanged {
            info_hash,
            state: TorrentState::Seeding,
            at_ms,
        }) if *info_hash == h0 && *at_ms == NOW_MS + 1_000
    ));
    assert!(matches!(
        events.get(2),
        Some(CoreEvent::StatsUpdated { at_ms, stats })
            if *at_ms == NOW_MS + 1_000
                && stats.len() == 1
                && stats.first().is_some_and(|row| row.state == TorrentState::Seeding)
    ));

    clock.advance_ms(300);
    let snapshots = core.sample().await.expect("sample unchanged");
    assert_eq!(
        snapshots.first().map(|snapshot| snapshot.state),
        Some(TorrentState::Seeding)
    );
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events.len(),
        0,
        "no duplicate completion or unchanged stats"
    );

    clock.advance_ms(200);
    assert!(engine.set_stats(h0, complete(6_144)));
    let snapshots = core.sample().await.expect("sample ratio goal");
    let snapshot = snapshots.first().expect("one snapshot");
    assert_eq!(snapshot.state, TorrentState::Paused);
    assert!(snapshot.seed_goal_reached);
    assert_eq!(snapshot.stats.state, TorrentState::Paused);
    assert_eq!(
        engine.stats_of(h0).map(|s| s.state),
        Some(TorrentState::Paused)
    );
    assert_eq!(
        log.entries()
            .iter()
            .filter(|e| **e == engine_call("pause", h0))
            .count(),
        1
    );
    let events = drain_events(&mut events_rx);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::TorrentStateChanged {
            info_hash,
            state: TorrentState::Paused,
            at_ms,
        } if *info_hash == h0 && *at_ms == NOW_MS + 1_500
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::StatsUpdated { at_ms, .. } if *at_ms == NOW_MS + 1_500
    )));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, CoreEvent::TorrentCompleted { .. })),
        "completion is never emitted twice"
    );
    assert_eq!(core.list().await.expect("list").len(), 1);
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn seed_time_goal_uses_injected_clock_and_skips_paused_time() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    core.set_seeding_default(SeedGoal::pause_after_minutes(10))
        .await
        .expect("time goal");
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;

    clock.advance_ms(1_000);
    assert!(engine.set_stats(h0, complete(0)));
    let snapshot = core
        .sample()
        .await
        .expect("sample")
        .into_iter()
        .next()
        .expect("snapshot");
    assert_eq!(snapshot.state, TorrentState::Seeding);
    assert!(!snapshot.seed_goal_reached);

    clock.advance_ms(5 * 60_000);
    let snapshot = core
        .sample()
        .await
        .expect("sample")
        .into_iter()
        .next()
        .expect("snapshot");
    assert_eq!(snapshot.state, TorrentState::Seeding);

    let paused = core.pause(h0).await.expect("user pause");
    assert_eq!(paused.state, TorrentState::Paused);
    clock.advance_ms(20 * 60_000);
    let snapshot = core
        .sample()
        .await
        .expect("sample paused")
        .into_iter()
        .next()
        .expect("snapshot");
    assert_eq!(snapshot.state, TorrentState::Paused);
    assert!(!snapshot.seed_goal_reached);

    let resumed = core.resume(h0).await.expect("user resume");
    assert_eq!(resumed.state, TorrentState::Seeding);
    clock.advance_ms(4 * 60_000 + 59_000);
    let snapshot = core
        .sample()
        .await
        .expect("sample at 9m59s")
        .into_iter()
        .next()
        .expect("snapshot");
    assert_eq!(snapshot.state, TorrentState::Seeding);
    assert!(!snapshot.seed_goal_reached);

    clock.advance_ms(1_000);
    let snapshot = core
        .sample()
        .await
        .expect("sample at 10m")
        .into_iter()
        .next()
        .expect("snapshot");
    assert_eq!(snapshot.state, TorrentState::Paused);
    assert!(snapshot.seed_goal_reached);
    assert_eq!(snapshot.stats.state, TorrentState::Paused);
    assert_eq!(
        engine.stats_of(h0).map(|s| s.state),
        Some(TorrentState::Paused)
    );
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn seed_goal_remove_keeps_files_and_orders_completion_before_removal() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let goal = SeedGoal {
        ratio: Some(Ratio::ONE),
        time_minutes: None,
        action: SeedGoalAction::Remove,
    };
    core.set_seeding_default(goal).await.expect("remove goal");
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let mut events_rx = core.subscribe();
    let _ = drain_events(&mut events_rx);
    log.clear();

    clock.advance_ms(500);
    assert!(engine.set_stats(h0, complete(4_096)));
    let snapshots = core.sample().await.expect("sample removal");
    assert_eq!(snapshots.len(), 0);
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events.len(),
        2,
        "completion notification precedes the removal event"
    );
    assert!(matches!(
        events.first(),
        Some(CoreEvent::TorrentCompleted {
            info_hash,
            at_ms,
            ..
        }) if *info_hash == h0 && *at_ms == NOW_MS + 500
    ));
    assert!(matches!(
        events.get(1),
        Some(CoreEvent::TorrentRemoved {
            info_hash,
            reason: RemovalReason::SeedGoal,
            at_ms,
        }) if *info_hash == h0 && *at_ms == NOW_MS + 500
    ));
    assert_eq!(core.list().await.expect("list").len(), 0);
    assert_eq!(engine.torrent_count(), 0);
    assert_eq!(store.get_torrent(h0).await.expect("get stored"), None);
    assert_eq!(
        log.entries()
            .iter()
            .filter(|entry| **entry == format!("engine.remove:{}:false", h0.to_hex()))
            .count(),
        1,
        "removal keeps downloaded files"
    );
    assert!(!log.entries().iter().any(|entry| entry.ends_with(":true")));
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn stats_are_coalesced_to_four_hertz_while_state_changes_are_immediate() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let mut events_rx = core.subscribe();
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let initial = drain_events(&mut events_rx);
    assert!(
        initial.iter().any(
            |event| matches!(event, CoreEvent::StatsUpdated { at_ms, .. } if *at_ms == NOW_MS)
        )
    );

    clock.advance_ms(100);
    assert!(engine.set_stats(h0, stats(TorrentState::Checking, 4_096, 100, 0, false)));
    core.sample().await.expect("sample");
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events,
        vec![CoreEvent::TorrentStateChanged {
            info_hash: h0,
            state: TorrentState::Checking,
            at_ms: NOW_MS + 100,
        }],
        "state transition is immediate and stats are suppressed before 250ms"
    );

    clock.advance_ms(100);
    assert!(engine.set_stats(h0, downloading(200)));
    core.sample().await.expect("sample");
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events,
        vec![CoreEvent::TorrentStateChanged {
            info_hash: h0,
            state: TorrentState::Downloading,
            at_ms: NOW_MS + 200,
        }],
        "second state transition is immediate; stats are still suppressed"
    );

    clock.advance_ms(100);
    assert!(engine.set_stats(h0, downloading(300)));
    core.sample().await.expect("sample");
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events.len(),
        1,
        "stats batch is due 300ms after the last one"
    );
    match events.first().expect("stats event") {
        CoreEvent::StatsUpdated { at_ms, stats } => {
            assert_eq!(*at_ms, NOW_MS + 300);
            let row = stats.first().expect("one stats row");
            assert_eq!(row.info_hash, h0);
            assert_eq!(row.state, TorrentState::Downloading);
            assert_eq!(row.stats.progress_bytes.get(), 300);
        }
        other => panic!("expected stats event, got {other:?}"),
    }

    core.sample().await.expect("sample unchanged");
    let events = drain_events(&mut events_rx);
    assert_eq!(events.len(), 0, "unchanged snapshots are not re-emitted");

    clock.advance_ms(100);
    assert!(engine.set_stats(h0, downloading(450)));
    core.sample().await.expect("sample");
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events.len(),
        0,
        "only 100ms has passed since the last stats batch"
    );

    clock.advance_ms(150);
    assert!(engine.set_stats(h0, downloading(500)));
    core.sample().await.expect("sample");
    let events = drain_events(&mut events_rx);
    assert_eq!(events.len(), 1, "stats batch is due at 250ms");
    match events.first().expect("due stats event") {
        CoreEvent::StatsUpdated { at_ms, stats } => {
            assert_eq!(*at_ms, NOW_MS + 550);
            let row = stats.first().expect("one stats row");
            assert_eq!(
                row.stats.progress_bytes.get(),
                500,
                "the batch carries the latest snapshot, not an earlier intermediate value"
            );
        }
        other => panic!("expected stats event, got {other:?}"),
    }
    core.shutdown().await.expect("shutdown");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_sampling_observes_progress_and_shutdown_is_ordered_and_idempotent() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let options = CoreOptions {
        sample_interval: Some(Duration::from_millis(20)),
    };
    let (core, _report) = start_core_with(&engine, &store, &clock, options).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    assert!(engine.set_stats(h0, downloading(777)));

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let observed = loop {
        let listed = core.list().await.expect("list during background sampling");
        if let Some(snapshot) = listed
            .iter()
            .find(|snapshot| snapshot.stats.progress_bytes.get() == 777)
        {
            break snapshot.clone();
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "background sampler did not observe progress within 3s; observed={listed:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(observed.state, TorrentState::Downloading);

    core.shutdown().await.expect("shutdown");
    let entries = log.entries();
    let tail: Vec<String> = entries
        .iter()
        .skip(entries.len().saturating_sub(2))
        .cloned()
        .collect();
    assert_eq!(
        tail,
        vec![
            "store.set_queue_order".to_owned(),
            "engine.shutdown".to_owned()
        ],
        "queue order is persisted before the engine shuts down"
    );
    assert!(engine.is_shutdown());

    core.shutdown().await.expect("second shutdown succeeds");
    assert_eq!(log.entries(), entries, "no work happens after shutdown");
    assert_eq!(core.list().await, Err(CoreError::Unavailable));
    assert_eq!(core.sample().await, Err(CoreError::Unavailable));
    assert_eq!(core.settings().await, Err(CoreError::Unavailable));
}

#[tokio::test]
async fn start_rejects_zero_interval_and_engine_list_failures() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let engine_dyn: Arc<dyn TorrentEngine> = engine.clone();
    let store_dyn: Arc<dyn Store> = store.clone();
    let clock_dyn: Arc<dyn Clock> = clock.clone();
    let result = Core::start(
        engine_dyn,
        store_dyn.clone(),
        clock_dyn.clone(),
        CoreOptions {
            sample_interval: Some(Duration::ZERO),
        },
    )
    .await;
    assert!(matches!(
        result,
        Err(CoreError::InvalidInput {
            field: "sample_interval",
            rule: "zero"
        })
    ));

    engine.queue_failure(
        "list",
        EngineError::Backend {
            operation: EngineOperation::List,
        },
    );
    let engine_dyn: Arc<dyn TorrentEngine> = engine.clone();
    let result = Core::start(
        engine_dyn,
        store_dyn.clone(),
        clock_dyn.clone(),
        CoreOptions {
            sample_interval: None,
        },
    )
    .await;
    assert!(matches!(
        result,
        Err(CoreError::Engine(EngineError::Backend {
            operation: EngineOperation::List
        }))
    ));

    let (engine2, store2, clock2, _log2) = harness(8, 0).await;
    store2.fail_next("get_setting");
    let engine_dyn: Arc<dyn TorrentEngine> = engine2.clone();
    let store_dyn: Arc<dyn Store> = store2.clone();
    let clock_dyn: Arc<dyn Clock> = clock2.clone();
    let result = Core::start(
        engine_dyn,
        store_dyn,
        clock_dyn,
        CoreOptions {
            sample_interval: None,
        },
    )
    .await;
    assert!(matches!(result, Err(CoreError::Store(_))));
}

#[tokio::test]
async fn startup_restores_prunes_adopts_and_applies_limits() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let h0 = hash(0);
    let h1 = hash(1);
    let h2 = hash(2);
    let h3 = hash(3);
    let root = std::env::temp_dir().join("swarm-core-startup-test");
    for (info_hash, name) in [(h0, "zero"), (h1, "one"), (h2, "two")] {
        store
            .add_torrent(NewTorrent {
                info_hash,
                name: name.to_owned(),
                output_folder: root.join(name),
                added_at_ms: 100,
            })
            .await
            .expect("seed stored torrent");
    }
    store
        .set_setting(
            SETTING_QUEUE_KEY,
            r#"{"maxActiveDownloads":1,"maxActiveSeeds":1}"#,
            50,
        )
        .await
        .expect("seed queue limits");
    engine.inject(h0, "zero", downloading(10));
    engine.inject(h1, "one", stats(TorrentState::Paused, 4_096, 0, 0, false));
    engine.inject(h3, "three", complete(0));
    log.clear();

    let (core, report) = start_core(&engine, &store, &clock).await;
    assert_eq!(report.pruned, vec![h2]);
    assert_eq!(report.adopted, vec![h3]);
    assert_eq!(report.restored, vec![h0, h1, h3]);
    let listed = core.list().await.expect("list restored");
    let summary: Vec<(InfoHash, u64, TorrentState)> = listed
        .iter()
        .map(|snapshot| (snapshot.info_hash, snapshot.queue_position, snapshot.state))
        .collect();
    assert_eq!(
        summary,
        vec![
            (h0, 0, TorrentState::Downloading),
            (h1, 1, TorrentState::Queued),
            (h3, 2, TorrentState::Seeding),
        ]
    );
    let stored = store.list_torrents().await.expect("list stored");
    let stored_hashes: Vec<InfoHash> = stored.iter().map(|meta| meta.info_hash).collect();
    assert_eq!(stored_hashes, vec![h0, h1, h3]);
    assert_eq!(store.get_torrent(h2).await.expect("get h2"), None);
    let adopted = store
        .get_torrent(h3)
        .await
        .expect("get h3")
        .expect("adopted row");
    assert_eq!(adopted.added_at_ms, NOW_MS);
    assert_eq!(adopted.queue_position, 2);
    assert_eq!(
        engine.stats_of(h1).map(|s| s.state),
        Some(TorrentState::Paused),
        "queued restored torrent stays paused in the engine"
    );
    let entries = log.entries();
    let position = |needle: String| entries.iter().position(|entry| *entry == needle);
    assert!(
        position(engine_call("pause", h0)) < position(engine_call("resume", h0)),
        "active restored torrents are paused before the queue resumes them"
    );
    assert!(position(engine_call("pause", h3)) < position(engine_call("resume", h3)));
    assert_eq!(position(engine_call("resume", h1)), None);
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn speed_schedule_transitions_apply_atomically_with_injected_local_time() {
    let (engine, store, clock, _log) = harness(8, 59).await;
    let normal = SpeedLimits::new(rate(1_000), rate(500));
    let alternate = SpeedLimits::new(rate(100), rate(50));
    let schedule = SpeedSchedule {
        enabled: true,
        days: DaySet::WEEKDAYS,
        start_minute: 9 * 60,
        end_minute: 17 * 60,
    };
    let speed = SpeedSettings {
        normal,
        alternate,
        schedule,
    };
    SettingsService::new()
        .save_speed(store.as_ref(), &speed, 10)
        .await
        .expect("seed speed settings");
    let (core, _report) = start_core(&engine, &store, &clock).await;
    assert_eq!(core.settings().await.expect("settings").speed, speed);
    assert_eq!(engine.rate_limits(), vec![normal.to_engine()]);

    let mut events_rx = core.subscribe();
    clock.set_local_time(local_time(9, 0));
    core.sample().await.expect("sample boundary");
    assert_eq!(
        engine.rate_limits(),
        vec![normal.to_engine(), alternate.to_engine()]
    );
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events,
        vec![CoreEvent::SpeedLimitsChanged {
            at_ms: NOW_MS,
            limits: alternate,
            alternate: true,
        }]
    );

    core.sample().await.expect("sample unchanged");
    assert_eq!(engine.rate_limits().len(), 2);
    assert_eq!(drain_events(&mut events_rx).len(), 0);

    clock.set_local_time(local_time(17, 0));
    core.sample().await.expect("sample end boundary");
    assert_eq!(
        engine.rate_limits(),
        vec![
            normal.to_engine(),
            alternate.to_engine(),
            normal.to_engine()
        ]
    );
    let events = drain_events(&mut events_rx);
    assert_eq!(
        events,
        vec![CoreEvent::SpeedLimitsChanged {
            at_ms: NOW_MS,
            limits: normal,
            alternate: false,
        }]
    );

    let updated = SpeedSettings {
        normal: SpeedLimits::new(rate(2_000), rate(400)),
        alternate,
        schedule,
    };
    let saved = core
        .set_speed_settings(updated.clone())
        .await
        .expect("save speed settings");
    assert_eq!(saved.speed, updated);
    assert_eq!(engine.rate_limits().len(), 4);
    assert_eq!(
        engine.rate_limits().last().copied(),
        Some(updated.normal.to_engine())
    );
    let _ = drain_events(&mut events_rx);

    let invalid = SpeedSettings {
        normal: SpeedLimits::new(rate(MAX_RATE_BPS + 1), rate(0)),
        alternate,
        schedule,
    };
    let error = core
        .set_speed_settings(invalid)
        .await
        .expect_err("out-of-range rate");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "download_bps",
            rule: "out_of_range"
        }
    );
    assert_eq!(core.settings().await.expect("settings").speed, updated);
    assert_eq!(engine.rate_limits().len(), 4);

    core.shutdown().await.expect("shutdown");
    engine.clear_shutdown_for_restart();
    clock.set_local_time(local_time(12, 0));
    let (restarted, report) = start_core(&engine, &store, &clock).await;
    assert_eq!(report, StartupReport::default());
    assert_eq!(restarted.settings().await.expect("settings").speed, updated);
    assert_eq!(
        engine.rate_limits().last().copied(),
        Some(alternate.to_engine()),
        "startup applies the persisted schedule at the current local time"
    );
    restarted.shutdown().await.expect("shutdown restarted");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn settings_commands_persist_and_roll_back_on_store_failure() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;

    let queue = QueueLimits::new(2, 4);
    let seeding = SeedGoal {
        ratio: Some(ratio(250)),
        time_minutes: Some(90),
        action: SeedGoalAction::Remove,
    };
    let completion = CompletionActions {
        notify: false,
        open_folder: true,
        run_program: Some(ProgramAction {
            program: "swarm-hook".to_owned(),
            args: vec!["--done".to_owned()],
        }),
    };
    let speed = SpeedSettings {
        normal: SpeedLimits::new(rate(800), rate(200)),
        alternate: SpeedLimits::new(rate(120), rate(60)),
        schedule: SpeedSchedule::default(),
    };

    assert_eq!(
        core.set_queue_limits(queue).await.expect("queue").queue,
        queue
    );
    assert_eq!(
        core.set_seeding_default(seeding)
            .await
            .expect("seeding")
            .seeding,
        seeding
    );
    assert_eq!(
        core.set_completion_actions(completion.clone())
            .await
            .expect("completion")
            .completion,
        completion
    );
    assert_eq!(
        core.set_speed_settings(speed.clone())
            .await
            .expect("speed")
            .speed,
        speed
    );
    let expected = AppSettings {
        queue,
        speed: speed.clone(),
        seeding,
        completion: completion.clone(),
    };
    assert_eq!(core.settings().await.expect("settings"), expected);
    for key in [
        SETTING_QUEUE_KEY,
        SETTING_SPEED_KEY,
        SETTING_SEEDING_KEY,
        SETTING_COMPLETION_KEY,
    ] {
        assert!(
            store
                .get_setting(key)
                .await
                .expect("stored setting")
                .is_some(),
            "key {key} is persisted"
        );
    }
    let queue_json = store
        .get_setting(SETTING_QUEUE_KEY)
        .await
        .expect("queue setting")
        .expect("queue value");

    store.fail_next("set_setting");
    let error = core
        .set_queue_limits(QueueLimits::new(9, 9))
        .await
        .expect_err("store rejects update");
    assert!(matches!(error, CoreError::Store(_)));
    assert_eq!(
        core.settings().await.expect("settings after failure"),
        expected
    );
    assert_eq!(
        store
            .get_setting(SETTING_QUEUE_KEY)
            .await
            .expect("queue setting"),
        Some(queue_json)
    );

    let invalid_goal = SeedGoal {
        time_minutes: Some(0),
        ..SeedGoal::none()
    };
    assert!(matches!(
        core.set_seeding_default(invalid_goal).await,
        Err(CoreError::InvalidInput {
            field: "time_minutes",
            rule: "zero"
        })
    ));
    let invalid_completion = CompletionActions {
        run_program: Some(ProgramAction {
            program: String::new(),
            args: Vec::new(),
        }),
        ..CompletionActions::default()
    };
    assert!(matches!(
        core.set_completion_actions(invalid_completion).await,
        Err(CoreError::InvalidInput {
            field: "program",
            rule: "empty"
        })
    ));
    assert_eq!(core.settings().await.expect("settings final"), expected);

    core.shutdown().await.expect("shutdown");
    engine.clear_shutdown_for_restart();
    let (restarted, _report) = start_core(&engine, &store, &clock).await;
    assert_eq!(restarted.settings().await.expect("reloaded"), expected);
    restarted.shutdown().await.expect("shutdown restarted");
}

#[tokio::test]
async fn add_rolls_back_engine_when_store_rejects_metadata() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let h0 = hash(0);
    log.clear();
    store.fail_next("add_torrent");
    let error = core
        .add(AddTorrentRequest::new(source(h0, "alpha")))
        .await
        .expect_err("store rejection");
    assert!(matches!(error, CoreError::Store(_)));
    let entries = log.entries();
    assert_eq!(engine.torrent_count(), 0);
    assert_eq!(engine.stats_of(h0), None);
    assert_eq!(store.get_torrent(h0).await.expect("get h0"), None);
    assert_eq!(
        entries,
        vec![
            "engine.add".to_owned(),
            "store.add_torrent".to_owned(),
            format!("engine.remove:{}:false", h0.to_hex()),
        ]
    );
    assert_eq!(core.list().await.expect("list").len(), 0);

    let h1 = hash(1);
    engine.queue_failure(
        "add",
        EngineError::Backend {
            operation: EngineOperation::AddTorrent,
        },
    );
    log.clear();
    let error = core
        .add(AddTorrentRequest::new(source(h1, "beta")))
        .await
        .expect_err("engine rejection");
    assert_eq!(
        error,
        CoreError::Engine(EngineError::Backend {
            operation: EngineOperation::AddTorrent
        })
    );
    assert_eq!(log.entries(), vec!["engine.add".to_owned()]);
    assert_eq!(store.get_torrent(h1).await.expect("get h1"), None);
    assert_eq!(engine.torrent_count(), 0);

    let (_h2, snapshot) = add_torrent(&core, 2, "gamma", false).await;
    assert_eq!(snapshot.state, TorrentState::Downloading);
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn stats_failure_marks_failed_and_explicit_resume_recovers() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    log.clear();
    engine.queue_failure(
        "stats",
        EngineError::Backend {
            operation: EngineOperation::Stats,
        },
    );
    clock.advance_ms(1_000);
    let error = core.sample().await.expect_err("stats failure surfaces");
    assert_eq!(
        error,
        CoreError::Engine(EngineError::Backend {
            operation: EngineOperation::Stats
        })
    );
    let snapshot = core.snapshot(h0).await.expect("failed snapshot");
    assert_eq!(snapshot.state, TorrentState::Failed);
    assert_eq!(snapshot.stats.state, TorrentState::Failed);
    assert_eq!(
        log.entries()
            .iter()
            .filter(|e| **e == engine_call("pause", h0))
            .count(),
        1,
        "failed torrent releases its active slot"
    );

    clock.advance_ms(1_000);
    let recovered = core.resume(h0).await.expect("resume failed torrent");
    assert_eq!(recovered.state, TorrentState::Downloading);
    assert_eq!(
        engine.stats_of(h0).map(|s| s.state),
        Some(TorrentState::Downloading)
    );

    let reported_failure = stats(TorrentState::Failed, 4_096, 1_000, 0, false);
    assert!(engine.set_stats(h0, reported_failure));
    clock.advance_ms(1_000);
    let snapshots = core.sample().await.expect("engine-reported failure sample");
    assert_eq!(
        snapshots.first().map(|snapshot| snapshot.state),
        Some(TorrentState::Failed)
    );
    let again = core.resume(h0).await.expect("resume engine failure");
    assert_eq!(again.state, TorrentState::Downloading);
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn removing_torrent_frees_slot_and_forwards_delete_flag() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    core.set_queue_limits(QueueLimits::new(1, 1))
        .await
        .expect("limits");
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let (h1, snap1) = add_torrent(&core, 1, "beta", false).await;
    assert_eq!(snap1.state, TorrentState::Queued);
    let mut events_rx = core.subscribe();
    let _ = drain_events(&mut events_rx);
    log.clear();

    core.remove(h0, true).await.expect("remove active torrent");
    let listed = core.list().await.expect("list after remove");
    assert_eq!(listed.len(), 1);
    let remaining = listed.first().expect("remaining snapshot");
    assert_eq!(remaining.info_hash, h1);
    assert_eq!(remaining.state, TorrentState::Downloading);
    assert_eq!(remaining.queue_position, 0);
    assert_eq!(store.get_torrent(h0).await.expect("get removed"), None);
    assert_eq!(engine.stats_of(h0), None);
    assert!(
        log.entries()
            .iter()
            .any(|entry| *entry == format!("engine.remove:{}:true", h0.to_hex()))
    );
    let events = drain_events(&mut events_rx);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::TorrentRemoved {
            info_hash,
            reason: RemovalReason::User,
            ..
        } if *info_hash == h0
    )));

    let error = core.remove(h0, false).await.expect_err("already removed");
    assert_eq!(error, CoreError::TorrentNotFound { info_hash: h0 });
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn shutdown_failure_still_orders_teardown_and_second_call_is_noop() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (_h0, _) = add_torrent(&core, 0, "alpha", false).await;
    log.clear();
    store.fail_next("set_queue_order");
    let error = core.shutdown().await.expect_err("queue persist fails");
    assert_eq!(
        error,
        CoreError::Store(StoreError::Database {
            operation: "test_failure",
            kind: DatabaseErrorKind::Other
        })
    );
    let entries = vec![
        "store.set_queue_order".to_owned(),
        "engine.shutdown".to_owned(),
    ];
    assert_eq!(log.entries(), entries);
    assert!(engine.is_shutdown());
    core.shutdown().await.expect("second shutdown is a no-op");
    assert_eq!(log.entries(), entries);
    assert_eq!(core.list().await, Err(CoreError::Unavailable));
}
