use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tempfile::TempDir;

use async_trait::async_trait;
use swarm_domain::{Bytes, FileIndex, InfoHash, Rate, Ratio, TorrentState};
use swarm_engine::{
    AddOptions, EngineError, EngineEvent, EngineOperation, FilePriority, FileSelection,
    MAX_RATE_BPS, RateLimits, TorrentEngine, TorrentFile, TorrentSource, TorrentStats,
    TorrentStream, TorrentSummary, TrackerAnnounceState, TrackerStatusSnapshot,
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
    AdvancedSettings, AppSettings, ListenModeSetting, NetworkSettings, PathsSettings,
    SETTING_COMPLETION_KEY, SETTING_NETWORK_KEY, SETTING_QUEUE_KEY, SETTING_SEED_GOALS_KEY,
    SETTING_SEEDING_KEY, SETTING_SPEED_KEY, SETTING_TORRENT_LIMITS_KEY, SettingsService,
    SpeedLimits, SpeedSettings, UiDensity, UiDirection, UiSettings, UiTheme, WatchSettings,
    engine_config_from_settings,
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
        downloaded_bytes: Bytes::new(progress),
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
    trackers: BTreeMap<InfoHash, Vec<String>>,
    torrent_limits: BTreeMap<InfoHash, RateLimits>,
    selections: BTreeMap<InfoHash, FileSelection>,
    priorities: BTreeMap<InfoHash, Vec<FilePriority>>,
    tracker_statuses: BTreeMap<InfoHash, Vec<TrackerStatusSnapshot>>,
    web_seeds: BTreeMap<InfoHash, Vec<swarm_engine::WebSeedSnapshot>>,
    interfaces: BTreeMap<String, bool>,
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
                trackers: BTreeMap::new(),
                torrent_limits: BTreeMap::new(),
                selections: BTreeMap::new(),
                priorities: BTreeMap::new(),
                tracker_statuses: BTreeMap::new(),
                web_seeds: BTreeMap::new(),
                interfaces: BTreeMap::new(),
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

    fn set_interface_up(&self, name: &str, up: bool) {
        self.lock().interfaces.insert(name.to_owned(), up);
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

    fn interface_operational(&self, name: &str) -> bool {
        let up = self.lock().interfaces.get(name).copied().unwrap_or(false);
        self.log
            .push(format!("engine.interface_operational:{name}:{up}"));
        up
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
        let (info_hash, name) = match source {
            TorrentSource::TorrentFile(bytes) => parse_source(&bytes)?,
            TorrentSource::Magnet(link) => {
                let info_hash = link.info_hash();
                let name = link
                    .display_name()
                    .map_or_else(|| format!("magnet-{}", info_hash.to_hex()), str::to_owned);
                (info_hash, name)
            }
            TorrentSource::Url(_) => {
                return Err(EngineError::InvalidTorrent {
                    rule: "unsupported_source",
                });
            }
        };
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
        info_hash: InfoHash,
        selection: FileSelection,
    ) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log
            .push(format!("engine.set_file_selection:{}", info_hash.to_hex()));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "set_file_selection") {
            return Err(error);
        }
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        inner.selections.insert(info_hash, selection);
        Ok(())
    }

    async fn set_file_priorities(
        &self,
        info_hash: InfoHash,
        priorities: Vec<FilePriority>,
    ) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log
            .push(format!("engine.set_file_priorities:{}", info_hash.to_hex()));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "set_file_priorities") {
            return Err(error);
        }
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        inner.priorities.insert(info_hash, priorities);
        Ok(())
    }

    async fn force_recheck(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError> {
        tokio::task::yield_now().await;
        self.log
            .push(format!("engine.force_recheck:{}", info_hash.to_hex()));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "force_recheck") {
            return Err(error);
        }
        inner
            .torrents
            .get(&info_hash)
            .map(FakeTorrent::summary)
            .ok_or(EngineError::TorrentNotFound { info_hash })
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

    fn web_seeds(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<swarm_engine::WebSeedSnapshot>, EngineError> {
        let inner = self.lock();
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        Ok(inner.web_seeds.get(&info_hash).cloned().unwrap_or_default())
    }

    fn trackers(&self, info_hash: InfoHash) -> Result<Vec<String>, EngineError> {
        let inner = self.lock();
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        Ok(inner.trackers.get(&info_hash).cloned().unwrap_or_default())
    }

    fn tracker_statuses(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<TrackerStatusSnapshot>, EngineError> {
        let inner = self.lock();
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        Ok(inner
            .tracker_statuses
            .get(&info_hash)
            .cloned()
            .unwrap_or_default())
    }

    async fn set_trackers(
        &self,
        info_hash: InfoHash,
        trackers: Vec<String>,
    ) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log
            .push(format!("engine.set_trackers:{}", info_hash.to_hex()));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "set_trackers") {
            return Err(error);
        }
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        inner.trackers.insert(info_hash, trackers);
        Ok(())
    }

    fn piece_map(&self, info_hash: InfoHash) -> Result<swarm_engine::PieceMap, EngineError> {
        let inner = self.lock();
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        Ok(swarm_engine::PieceMap {
            piece_length: 1_024,
            total_pieces: 2,
            pieces: vec![1, 0],
            availability: vec![2, 0],
        })
    }

    async fn set_torrent_rate_limits(
        &self,
        info_hash: InfoHash,
        limits: RateLimits,
    ) -> Result<(), EngineError> {
        tokio::task::yield_now().await;
        self.log.push(format!(
            "engine.set_torrent_rate_limits:{}:{}/{}",
            info_hash.to_hex(),
            limits.download_bps.get(),
            limits.upload_bps.get()
        ));
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "set_torrent_rate_limits") {
            return Err(error);
        }
        if !inner.torrents.contains_key(&info_hash) {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        inner.torrent_limits.insert(info_hash, limits);
        Ok(())
    }

    async fn preview(
        &self,
        source: TorrentSource,
        options: swarm_engine::PreviewOptions,
    ) -> Result<swarm_engine::TorrentPreview, EngineError> {
        tokio::task::yield_now().await;
        self.log.push("engine.preview");
        let TorrentSource::TorrentFile(bytes) = source else {
            return Err(EngineError::InvalidTorrent {
                rule: "unsupported_source",
            });
        };
        let (info_hash, name) = parse_source(&bytes)?;
        let output_folder = options
            .output_folder
            .unwrap_or_else(|| self.lock().root.join(&name));
        Ok(swarm_engine::TorrentPreview {
            info_hash,
            name,
            output_folder,
            files: Vec::new(),
            total_bytes: Bytes::new(4_096),
            trackers: options.trackers,
        })
    }

    async fn create_torrent(
        &self,
        request: swarm_engine::CreateTorrentRequest,
    ) -> Result<swarm_engine::CreatedTorrent, EngineError> {
        tokio::task::yield_now().await;
        self.log.push("engine.create_torrent");
        let mut inner = self.lock();
        if let Some(error) = Self::take_failure(&mut inner, "create_torrent") {
            return Err(error);
        }
        let created_hash = hash(98);
        let mut bytes = created_hash.as_bytes().to_vec();
        bytes.extend_from_slice(b"created");
        Ok(swarm_engine::CreatedTorrent {
            info_hash: created_hash,
            name: request.name.unwrap_or_else(|| "created".to_owned()),
            total_bytes: Bytes::new(128),
            file_count: 1,
            output_path: request.output_path,
            bytes,
            magnet: format!("magnet:?xt=urn:btih:{}", created_hash.to_hex()),
        })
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

    async fn set_transfer_totals(
        &self,
        info_hash: InfoHash,
        uploaded_bytes: u64,
        downloaded_bytes: u64,
    ) -> Result<(), StoreError> {
        self.start("set_transfer_totals")?;
        self.inner
            .set_transfer_totals(info_hash, uploaded_bytes, downloaded_bytes)
            .await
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
        ..AppSettings::default()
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
        format!("engine.stats:{}", hash(0).to_hex()),
        "store.set_queue_order".to_owned(),
        "engine.shutdown".to_owned(),
    ];
    assert_eq!(log.entries(), entries);
    assert!(engine.is_shutdown());
    core.shutdown().await.expect("second shutdown is a no-op");
    assert_eq!(log.entries(), entries);
    assert_eq!(core.list().await, Err(CoreError::Unavailable));
}

#[tokio::test]
async fn labels_attach_count_and_delete_across_torrents() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let (h1, _) = add_torrent(&core, 1, "beta", false).await;

    let labeled = core
        .set_labels(h0, vec!["Linux".into(), " linux ".into(), "iso".into()])
        .await
        .expect("labels attach");
    assert_eq!(labeled.labels, vec!["iso".to_owned(), "Linux".to_owned()]);
    let labeled = core
        .set_labels(h1, vec!["linux".into()])
        .await
        .expect("label attaches to second torrent");
    assert_eq!(labeled.labels, vec!["Linux".to_owned()]);

    let labels = core.list_labels().await.expect("labels list");
    let summary: Vec<(String, u64)> = labels
        .iter()
        .map(|label| (label.name.clone(), label.torrent_count))
        .collect();
    assert_eq!(
        summary,
        vec![("iso".to_owned(), 1), ("Linux".to_owned(), 2)]
    );

    let invalid = core.set_labels(h0, vec!["  ".into()]).await;
    assert_eq!(
        invalid,
        Err(CoreError::Store(StoreError::InvalidInput {
            field: "label",
            rule: "empty"
        }))
    );

    assert!(
        core.delete_label("linux".into())
            .await
            .expect("delete label")
    );
    assert!(
        !core
            .delete_label("linux".into())
            .await
            .expect("already deleted")
    );
    let remaining = core.list_labels().await.expect("labels after delete");
    let remaining: Vec<(String, u64)> = remaining
        .iter()
        .map(|label| (label.name.clone(), label.torrent_count))
        .collect();
    assert_eq!(remaining, vec![("iso".to_owned(), 1)]);
    let listed: BTreeMap<InfoHash, Vec<String>> = core
        .list()
        .await
        .expect("list")
        .into_iter()
        .map(|snapshot| (snapshot.info_hash, snapshot.labels))
        .collect();
    assert_eq!(listed.get(&h0), Some(&vec!["iso".to_owned()]));
    assert_eq!(listed.get(&h1), Some(&Vec::new()));

    let missing = core.set_labels(hash(99), vec!["x".into()]).await;
    assert_eq!(
        missing,
        Err(CoreError::TorrentNotFound {
            info_hash: hash(99)
        })
    );
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn seed_goal_override_and_rate_limits_persist_and_restore() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;

    let override_goal = SeedGoal {
        ratio: Some(ratio(150)),
        time_minutes: None,
        action: SeedGoalAction::Pause,
    };
    let snapshot = core
        .set_seed_goal(h0, Some(override_goal))
        .await
        .expect("override set");
    assert_eq!(snapshot.seed_goal, override_goal);
    assert!(
        store
            .get_setting(SETTING_SEED_GOALS_KEY)
            .await
            .expect("read")
            .is_some()
    );

    let limits = SpeedLimits::new(rate(64 * 1_024), rate(32 * 1_024));
    let snapshot = core
        .set_torrent_rate_limits(h0, Some(limits))
        .await
        .expect("limits set");
    assert_eq!(snapshot.rate_limits, Some(limits));
    assert!(
        store
            .get_setting(SETTING_TORRENT_LIMITS_KEY)
            .await
            .expect("read")
            .is_some()
    );

    // Zero/zero clears the override, and the engine receives unlimited.
    let cleared = core
        .set_torrent_rate_limits(h0, Some(SpeedLimits::new(rate(0), rate(0))))
        .await
        .expect("zero/zero clears");
    assert_eq!(cleared.rate_limits, None);
    core.set_torrent_rate_limits(h0, Some(limits))
        .await
        .expect("restore limits override");

    let too_fast = core
        .set_torrent_rate_limits(h0, Some(SpeedLimits::new(rate(MAX_RATE_BPS + 1), rate(0))))
        .await;
    assert_eq!(
        too_fast,
        Err(CoreError::InvalidInput {
            field: "download_bps",
            rule: "out_of_range"
        })
    );
    assert_eq!(
        core.snapshot(h0).await.expect("snapshot").rate_limits,
        Some(limits)
    );

    // Store failure rolls back the engine limit to the previous value.
    store.fail_next("set_setting");
    let error = core
        .set_torrent_rate_limits(h0, Some(SpeedLimits::new(rate(1_024), rate(0))))
        .await
        .expect_err("store failure surfaces");
    assert!(matches!(error, CoreError::Store(_)));
    assert_eq!(
        engine.lock().torrent_limits.get(&h0).copied(),
        Some(limits.to_engine())
    );

    // Reaching the override pauses a torrent whose default goal is none.
    engine.set_stats(h0, complete(4_096));
    clock.advance_ms(1_000);
    let first = core
        .sample()
        .await
        .expect("sample")
        .into_iter()
        .find(|snapshot| snapshot.info_hash == h0)
        .expect("torrent listed");
    assert_eq!(first.state, TorrentState::Seeding);
    assert!(!first.seed_goal_reached);
    clock.advance_ms(100);
    engine.set_stats(h0, complete(6_144));
    let goal_snapshot = core
        .sample()
        .await
        .expect("sample ratio")
        .into_iter()
        .find(|snapshot| snapshot.info_hash == h0)
        .expect("torrent listed");
    assert!(goal_snapshot.seed_goal_reached);
    assert_eq!(goal_snapshot.state, TorrentState::Paused);

    core.shutdown().await.expect("shutdown");
    engine.clear_shutdown_for_restart();
    engine.set_stats(h0, downloading(1_024));
    let (restarted, report) = start_core(&engine, &store, &clock).await;
    assert_eq!(report.restored, vec![h0]);
    let restored = restarted.snapshot(h0).await.expect("restored snapshot");
    assert_eq!(restored.seed_goal, override_goal);
    assert_eq!(restored.rate_limits, Some(limits));
    assert!(engine.lock().torrent_limits.contains_key(&h0));
    restarted.shutdown().await.expect("shutdown restarted");
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn trackers_pieces_files_speed_history_and_global_stats() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let (h1, _) = add_torrent(&core, 1, "beta", false).await;

    let trackers = vec!["http://tracker.example:8080/announce".to_owned()];
    core.set_trackers(h0, trackers.clone())
        .await
        .expect("set trackers");
    assert_eq!(core.trackers(h0).await.expect("trackers"), trackers);
    assert_eq!(core.files(h0).await.expect("files"), Vec::new());
    let map = core.piece_map(h0).await.expect("piece map");
    assert_eq!(map.piece_length, 1_024);
    assert_eq!(map.total_pieces, 2);
    assert_eq!(map.pieces, vec![1, 0]);
    assert_eq!(map.have_count(), 1);
    assert_eq!(core.peers(h0).await.expect("peers"), Vec::new());
    assert_eq!(core.web_seeds(h0).await.expect("web seeds"), Vec::new());
    let seed = swarm_engine::WebSeedSnapshot {
        url: "https://archive.org/download/".to_owned(),
        state: swarm_engine::WebSeedState::Downloading,
        downloaded_bytes: Bytes::new(512),
    };
    engine.lock().web_seeds.insert(h0, vec![seed.clone()]);
    assert_eq!(core.web_seeds(h0).await.expect("web seeds"), vec![seed]);

    let missing = hash(99);
    assert_eq!(
        core.trackers(missing).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        core.piece_map(missing).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        core.peers(missing).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        core.web_seeds(missing).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        core.speed_history(missing).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(core.speed_history(h0).await.expect("history").len(), 0);

    let mut fast = downloading(1_024);
    fast.download_speed_bps = rate(2_000);
    fast.upload_speed_bps = rate(500);
    engine.set_stats(h0, fast);
    clock.advance_ms(1_000);
    core.sample().await.expect("first sample");
    clock.advance_ms(500);
    core.sample().await.expect("too soon for history");
    clock.advance_ms(500);
    core.sample().await.expect("second sample");

    let history = core.speed_history(h0).await.expect("history");
    assert_eq!(history.len(), 2);
    assert_eq!(
        history.first().expect("first history point").download_bps,
        rate(2_000)
    );
    assert_eq!(
        history.get(1).expect("second history point").at_ms,
        NOW_MS + 2_000
    );

    let stats = core.global_stats().await.expect("global stats");
    assert_eq!(stats.torrent_count, 2);
    assert_eq!(stats.downloading, 2);
    assert_eq!(stats.download_bps, rate(2_000));
    assert_eq!(stats.upload_bps, rate(500));
    assert_eq!(stats.downloaded_bytes, Bytes::new(1_024));
    assert_eq!(stats.history.len(), 2);
    assert_eq!(
        stats
            .history
            .first()
            .expect("first global history point")
            .upload_bps,
        rate(500)
    );

    // Preview and creation pass through the engine with documented fields.
    let preview_out = std::env::temp_dir().join("swarm-preview-out");
    let preview = core
        .preview(
            source(h1, "beta"),
            Some(preview_out.clone()),
            vec!["udp://preview.example:6969/announce".to_owned()],
        )
        .await
        .expect("preview");
    assert_eq!(preview.info_hash, h1);
    assert_eq!(preview.name, "beta");
    assert_eq!(preview.output_folder, preview_out);
    assert_eq!(preview.total_bytes, Bytes::new(4_096));
    assert_eq!(
        preview.trackers,
        vec!["udp://preview.example:6969/announce".to_owned()]
    );

    let output_path = std::env::temp_dir().join("swarm-created.torrent");
    let created = core
        .create_torrent(swarm_engine::CreateTorrentRequest {
            path: std::env::temp_dir(),
            name: Some("bundle".to_owned()),
            trackers: Vec::new(),
            piece_length: None,
            output_path: output_path.clone(),
            private: false,
        })
        .await
        .expect("create torrent");
    assert_eq!(created.name, "bundle");
    assert_eq!(created.info_hash, hash(98));
    assert_eq!(created.output_path, output_path);
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn file_selection_and_recheck_forward_to_engine_with_management_checks() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    log.clear();

    let updated = core
        .set_file_selection(h0, FileSelection::Selected(vec![FileIndex::new(1)]))
        .await
        .expect("selection updates");
    assert_eq!(updated.info_hash, h0);
    assert_eq!(
        engine.lock().selections.get(&h0),
        Some(&FileSelection::Selected(vec![FileIndex::new(1)]))
    );

    let rechecked = core.force_recheck(h0).await.expect("recheck");
    assert_eq!(rechecked.info_hash, h0);
    let entries = log.entries();
    assert!(entries.contains(&engine_call("set_file_selection", h0)));
    assert!(entries.contains(&engine_call("force_recheck", h0)));

    let missing = hash(99);
    assert_eq!(
        core.set_file_selection(missing, FileSelection::All).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    assert_eq!(
        core.force_recheck(missing).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );

    engine.queue_failure(
        "set_file_selection",
        EngineError::InvalidSelection {
            rule: "out_of_range",
        },
    );
    assert_eq!(
        core.set_file_selection(h0, FileSelection::Selected(vec![FileIndex::new(9)]))
            .await,
        Err(CoreError::Engine(EngineError::InvalidSelection {
            rule: "out_of_range"
        }))
    );
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn watch_folder_adds_torrent_files_once_and_skips_invalid_entries() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let workspace = TempDir::new().expect("temp workspace");
    let watch_dir = workspace.path().join("watch");
    let output_dir = workspace.path().join("out");
    std::fs::create_dir_all(&watch_dir).expect("watch dir");
    std::fs::create_dir_all(&output_dir).expect("output dir");

    let watched_hash = hash(9);
    let mut valid = watched_hash.as_bytes().to_vec();
    valid.extend_from_slice(b"watched");
    std::fs::write(watch_dir.join("a-valid.torrent"), &valid).expect("write valid");
    std::fs::write(watch_dir.join("b-bad.torrent"), b"short").expect("write bad");
    std::fs::write(watch_dir.join("ignored.txt"), &valid).expect("write ignored");

    let error = core
        .set_watch_settings(WatchSettings {
            enabled: true,
            folder: None,
            output_folder: None,
        })
        .await
        .expect_err("enabled without folder");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "watch_folder",
            rule: "empty"
        }
    );
    let error = core
        .set_watch_settings(WatchSettings {
            enabled: true,
            folder: Some(PathBuf::from("relative")),
            output_folder: None,
        })
        .await
        .expect_err("relative folder");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "watch_folder",
            rule: "invalid_root"
        }
    );
    core.set_watch_settings(WatchSettings {
        enabled: true,
        folder: Some(watch_dir.clone()),
        output_folder: Some(output_dir.clone()),
    })
    .await
    .expect("watch settings save");

    let first = core.sample().await.expect("first scan");
    let added: Vec<&super::TorrentSnapshot> = first
        .iter()
        .filter(|snapshot| snapshot.info_hash == watched_hash)
        .collect();
    assert_eq!(added.len(), 1);
    let watched = added.first().expect("watched torrent");
    assert_eq!(watched.name, "watched");
    assert_eq!(watched.output_folder, output_dir);
    assert_eq!(first.len(), 1);

    clock.advance_ms(super::WATCH_SCAN_INTERVAL_MS + 1);
    let second = core.sample().await.expect("second scan");
    assert_eq!(second.len(), 1);

    // Rewriting the same file with different content is treated as a new
    // candidate; a file that vanishes is forgotten.
    let mut replacement = hash(10).as_bytes().to_vec();
    replacement.extend_from_slice(b"replacement");
    clock.advance_ms(10);
    std::fs::write(watch_dir.join("a-valid.torrent"), &replacement).expect("rewrite");
    clock.advance_ms(super::WATCH_SCAN_INTERVAL_MS + 1);
    let third = core.sample().await.expect("third scan");
    assert!(third.iter().any(|snapshot| snapshot.info_hash == hash(10)));
    core.shutdown().await.expect("shutdown");
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn extended_settings_validate_persist_and_build_engine_config() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let workspace = TempDir::new().expect("temp workspace");
    let download_root = workspace.path().join("downloads");
    std::fs::create_dir_all(&download_root).expect("download root");

    let default_network = core.settings().await.expect("settings").network;
    assert_eq!(default_network, NetworkSettings::default());

    let error = core
        .set_network_settings(NetworkSettings {
            listen_port: Some(0),
            ..NetworkSettings::default()
        })
        .await
        .expect_err("zero port");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "listen_port",
            rule: "zero"
        }
    );
    let error = core
        .set_network_settings(NetworkSettings {
            proxy_url: Some("http://127.0.0.1:8080".into()),
            ..NetworkSettings::default()
        })
        .await
        .expect_err("http proxy");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "proxy_url",
            rule: "scheme"
        }
    );
    let error = core
        .set_network_settings(NetworkSettings {
            proxy_url: Some("socks5://user:pass@127.0.0.1:1080".into()),
            ..NetworkSettings::default()
        })
        .await
        .expect_err("credentialed proxy");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "proxy_url",
            rule: "credentials"
        }
    );

    let network = NetworkSettings {
        listen_port: Some(6881),
        listen_mode: ListenModeSetting::TcpOnly,
        enable_dht: false,
        enable_trackers: true,
        enable_local_discovery: false,
        enable_upnp: true,
        proxy_url: Some("socks5://127.0.0.1:1080".into()),
        bind_device_name: None,
        kill_switch: false,
    };
    let saved = core
        .set_network_settings(network.clone())
        .await
        .expect("valid network settings");
    assert_eq!(saved.network, network);

    core.set_network_settings(NetworkSettings {
        bind_device_name: Some("eth0".into()),
        ..network.clone()
    })
    .await
    .expect("interface binding is accepted on every desktop platform");
    let error = core
        .set_network_settings(NetworkSettings {
            kill_switch: true,
            bind_device_name: None,
            ..network.clone()
        })
        .await
        .expect_err("kill switch requires an interface");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "kill_switch",
            rule: "interface_required"
        }
    );
    core.set_network_settings(NetworkSettings {
        kill_switch: true,
        bind_device_name: Some("eth0".into()),
        ..network.clone()
    })
    .await
    .expect("kill switch with interface binding");
    core.set_network_settings(network.clone())
        .await
        .expect("restore network without interface binding");

    let error = core
        .set_paths_settings(PathsSettings {
            download_root: Some(PathBuf::from("relative/path")),
        })
        .await
        .expect_err("relative download root");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "download_root",
            rule: "invalid_root"
        }
    );
    let paths = PathsSettings {
        download_root: Some(download_root.clone()),
    };
    assert_eq!(
        core.set_paths_settings(paths.clone())
            .await
            .expect("paths")
            .paths,
        paths
    );

    let error = core
        .set_advanced_settings(AdvancedSettings {
            max_pending_incoming_handshake_checks: 0,
        })
        .await
        .expect_err("zero handshake budget");
    assert_eq!(
        error,
        CoreError::InvalidInput {
            field: "max_pending_incoming_handshake_checks",
            rule: "out_of_range"
        }
    );
    let advanced = AdvancedSettings {
        max_pending_incoming_handshake_checks: 128,
    };
    assert_eq!(
        core.set_advanced_settings(advanced)
            .await
            .expect("advanced")
            .advanced,
        advanced
    );

    let ui = UiSettings {
        theme: UiTheme::Amoled,
        density: UiDensity::Compact,
        direction: UiDirection::Rtl,
    };
    assert_eq!(core.set_ui_settings(ui).await.expect("ui").ui, ui);

    let watch_folder = workspace.path().join("watch");
    std::fs::create_dir_all(&watch_folder).expect("watch folder");
    let watch = WatchSettings {
        enabled: true,
        folder: Some(watch_folder),
        output_folder: Some(download_root.clone()),
    };
    assert_eq!(
        core.set_watch_settings(watch.clone())
            .await
            .expect("watch")
            .watch,
        watch
    );

    // A store failure leaves the live settings untouched.
    store.fail_next("set_setting");
    let error = core
        .set_ui_settings(UiSettings::default())
        .await
        .expect_err("store failure");
    assert!(matches!(error, CoreError::Store(_)));
    assert_eq!(core.settings().await.expect("settings").ui, ui);
    assert!(
        store
            .get_setting(SETTING_NETWORK_KEY)
            .await
            .expect("read")
            .is_some()
    );

    core.shutdown().await.expect("shutdown");
    let persisted = Core::load_settings(store.clone())
        .await
        .expect("load persisted settings");
    assert_eq!(persisted.network, network);
    assert_eq!(persisted.paths, paths);
    assert_eq!(persisted.advanced, advanced);
    assert_eq!(persisted.ui, ui);
    assert_eq!(persisted.watch, watch);

    let persistence_dir = workspace.path().join("engine");
    let config = engine_config_from_settings(&persisted, &download_root, Some(&persistence_dir));
    assert_eq!(config.download_root, download_root);
    assert_eq!(config.persistence_dir, Some(persistence_dir));
    assert_eq!(config.listen_addr, SocketAddr::from(([0, 0, 0, 0], 6881)));
    assert_eq!(config.listen_mode, swarm_engine::ListenMode::TcpOnly);
    assert!(!config.enable_dht);
    assert!(config.enable_trackers);
    assert!(!config.enable_local_discovery);
    assert!(config.enable_upnp);
    assert_eq!(config.proxy_url, network.proxy_url);
    assert_eq!(config.max_pending_incoming_handshake_checks, 128);
    assert_eq!(config.rate_limits, SpeedLimits::UNLIMITED.to_engine());
}

#[tokio::test]
async fn file_priorities_and_tracker_statuses_forward_with_management_checks() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;

    let h0 = hash(0);
    let priorities = vec![FilePriority::High, FilePriority::Skip];
    let snapshot = core
        .add(AddTorrentRequest {
            source: source(h0, "alpha"),
            file_selection: FileSelection::All,
            file_priorities: Some(priorities.clone()),
            output_folder: None,
            trackers: Vec::new(),
            force_start: false,
        })
        .await
        .expect("add with priorities");
    assert_eq!(snapshot.info_hash, h0);
    assert_eq!(
        engine
            .added_options()
            .last()
            .expect("add forwarded")
            .file_priorities,
        Some(priorities.clone())
    );

    log.clear();
    let updated = core
        .set_file_priorities(h0, vec![FilePriority::Low, FilePriority::Normal])
        .await
        .expect("priorities update");
    assert_eq!(updated.info_hash, h0);
    assert_eq!(
        engine.lock().priorities.get(&h0),
        Some(&vec![FilePriority::Low, FilePriority::Normal])
    );
    assert!(
        log.entries()
            .contains(&engine_call("set_file_priorities", h0))
    );

    let missing = hash(99);
    assert_eq!(
        core.set_file_priorities(missing, vec![FilePriority::Normal])
            .await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    engine.queue_failure(
        "set_file_priorities",
        EngineError::InvalidSelection {
            rule: "priority_count",
        },
    );
    assert_eq!(
        core.set_file_priorities(h0, vec![FilePriority::Normal])
            .await,
        Err(CoreError::Engine(EngineError::InvalidSelection {
            rule: "priority_count"
        }))
    );

    let status = TrackerStatusSnapshot {
        url: "udp://tracker.example:6969/announce".to_owned(),
        state: TrackerAnnounceState::Disabled,
        message: Some("disabled_for_proxy".to_owned()),
        updated_at_ms: 42,
    };
    engine
        .lock()
        .tracker_statuses
        .insert(h0, vec![status.clone()]);
    assert_eq!(
        core.tracker_statuses(h0).await.expect("tracker statuses"),
        vec![status]
    );
    assert_eq!(
        core.tracker_statuses(missing).await,
        Err(CoreError::TorrentNotFound { info_hash: missing })
    );
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn kill_switch_pauses_active_torrents_and_resumes_when_interface_returns() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    core.set_queue_limits(super::QueueLimits::new(1, 1))
        .await
        .expect("queue limits");
    let (h0, snap0) = add_torrent(&core, 0, "alpha", false).await;
    assert_eq!(snap0.state, TorrentState::Downloading);
    let (h1, snap1) = add_torrent(&core, 1, "beta", false).await;
    assert_eq!(snap1.state, TorrentState::Queued);
    assert_eq!(
        engine.stats_of(h0).map(|s| s.state),
        Some(TorrentState::Downloading)
    );
    assert_eq!(
        engine.stats_of(h1).map(|s| s.state),
        Some(TorrentState::Paused)
    );

    let network = NetworkSettings {
        kill_switch: true,
        bind_device_name: Some("wg0".to_owned()),
        ..NetworkSettings::default()
    };
    engine.set_interface_up("wg0", false);
    core.set_network_settings(network.clone())
        .await
        .expect("enable kill switch");
    let down = core.list().await.expect("list while down");
    assert!(
        down.iter()
            .all(|snapshot| snapshot.state == TorrentState::Paused),
        "kill switch shows every torrent paused: {down:?}"
    );
    assert_eq!(
        engine.stats_of(h0).map(|s| s.state),
        Some(TorrentState::Paused)
    );
    assert_eq!(
        engine.stats_of(h1).map(|s| s.state),
        Some(TorrentState::Paused)
    );
    log.clear();
    core.sample().await.expect("sample while down");
    assert!(
        !log.entries()
            .iter()
            .any(|entry| entry.starts_with("engine.resume:")),
        "no torrent resumes while the interface is down"
    );
    // A user resume click during the outage must not start traffic either.
    let _ = core.resume(h0).await.expect("resume while down");
    assert!(
        !log.entries()
            .iter()
            .any(|entry| entry.starts_with("engine.resume:"))
    );

    engine.set_interface_up("wg0", true);
    core.sample().await.expect("sample after interface returns");
    let up = core.list().await.expect("list after interface returns");
    let h0_state = up
        .iter()
        .find(|snapshot| snapshot.info_hash == h0)
        .map(|snapshot| snapshot.state);
    let h1_state = up
        .iter()
        .find(|snapshot| snapshot.info_hash == h1)
        .map(|snapshot| snapshot.state);
    assert_eq!(h0_state, Some(TorrentState::Downloading));
    assert_eq!(h1_state, Some(TorrentState::Queued));
    assert_eq!(
        engine.stats_of(h0).map(|s| s.state),
        Some(TorrentState::Downloading)
    );
    assert_eq!(
        engine.stats_of(h1).map(|s| s.state),
        Some(TorrentState::Paused)
    );
    assert!(log.entries().contains(&engine_call("resume", h0)));

    // A torrent paused by the user while the interface is down stays paused
    // after the interface returns, and its slot goes to the waiting torrent.
    engine.set_interface_up("wg0", false);
    core.sample().await.expect("sample while down again");
    assert_eq!(
        engine.stats_of(h0).map(|s| s.state),
        Some(TorrentState::Paused)
    );
    core.pause(h0).await.expect("pause during outage");
    engine.set_interface_up("wg0", true);
    core.sample().await.expect("sample after second recovery");
    let h0_snap = core.snapshot(h0).await.expect("h0 snapshot");
    let h1_snap = core.snapshot(h1).await.expect("h1 snapshot");
    assert_eq!(h0_snap.state, TorrentState::Paused);
    assert_eq!(h0_snap.stats.state, TorrentState::Paused);
    assert_eq!(h1_snap.state, TorrentState::Downloading);
    assert_eq!(
        engine.stats_of(h1).map(|s| s.state),
        Some(TorrentState::Downloading)
    );

    // Disabling the kill switch restores normal behavior.
    core.set_network_settings(NetworkSettings::default())
        .await
        .expect("disable kill switch");
    core.resume(h0).await.expect("resume after disable");
    core.shutdown().await.expect("shutdown");
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn persistent_transfer_totals_are_persisted_restored_and_feed_global_stats() {
    let (engine, store, clock, log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let mut first = downloading(1_000);
    first.downloaded_bytes = Bytes::new(1_200);
    first.uploaded_bytes = Bytes::new(400);
    assert!(engine.set_stats(h0, first));
    let listed = core.sample().await.expect("sample totals");
    assert_eq!(
        listed
            .first()
            .expect("one torrent")
            .stats
            .downloaded_bytes
            .get(),
        1_200
    );
    assert_eq!(
        listed
            .first()
            .expect("one torrent")
            .stats
            .uploaded_bytes
            .get(),
        400
    );
    let meta = store
        .get_torrent(h0)
        .await
        .expect("stored torrent")
        .expect("meta");
    assert_eq!(meta.uploaded_bytes, 400);
    assert_eq!(meta.downloaded_bytes, 1_200);

    log.clear();
    core.sample().await.expect("unchanged sample");
    assert!(
        !log.entries()
            .iter()
            .any(|entry| entry == "store.set_transfer_totals"),
        "unchanged totals are not rewritten"
    );

    // The engine reports only cumulative bytes since its own process start;
    // core persists updates whenever totals change.
    let mut second = downloading(300);
    second.downloaded_bytes = Bytes::new(1_500);
    second.uploaded_bytes = Bytes::new(500);
    assert!(engine.set_stats(h0, second));
    core.sample().await.expect("sample updated totals");
    let meta = store
        .get_torrent(h0)
        .await
        .expect("stored torrent")
        .expect("meta");
    assert_eq!(meta.uploaded_bytes, 500);
    assert_eq!(meta.downloaded_bytes, 1_500);

    // Teardown samples once more so bytes transferred between the last sample
    // and shutdown are not lost.
    let mut final_stats = downloading(300);
    final_stats.downloaded_bytes = Bytes::new(1_800);
    final_stats.uploaded_bytes = Bytes::new(600);
    assert!(engine.set_stats(h0, final_stats));
    let global = core
        .global_stats()
        .await
        .expect("global stats before shutdown");
    assert_eq!(global.downloaded_bytes.get(), 1_500);
    core.shutdown().await.expect("shutdown");
    let meta = store
        .get_torrent(h0)
        .await
        .expect("stored torrent")
        .expect("meta");
    assert_eq!(meta.uploaded_bytes, 600);
    assert_eq!(meta.downloaded_bytes, 1_800);

    // Simulate a fresh engine process reporting zero lifetime bytes: the
    // displayed totals and ratios add the persisted base.
    engine.clear_shutdown_for_restart();
    assert!(engine.set_stats(h0, stats(TorrentState::Paused, 4_096, 0, 0, false)));
    let (restarted, _report) = start_core(&engine, &store, &clock).await;
    let restored = restarted.snapshot(h0).await.expect("restored snapshot");
    assert_eq!(restored.stats.downloaded_bytes.get(), 1_800);
    assert_eq!(restored.stats.uploaded_bytes.get(), 600);
    let mut session = downloading(200);
    session.downloaded_bytes = Bytes::new(200);
    session.uploaded_bytes = Bytes::new(100);
    assert!(engine.set_stats(h0, session));
    restarted.sample().await.expect("sample after restart");
    let after = restarted
        .snapshot(h0)
        .await
        .expect("snapshot after restart");
    assert_eq!(after.stats.downloaded_bytes.get(), 2_000);
    assert_eq!(after.stats.uploaded_bytes.get(), 700);
    assert_eq!(after.stats.progress_bytes.get(), 200);
    let global = restarted.global_stats().await.expect("global stats");
    assert_eq!(global.downloaded_bytes.get(), 2_000);
    let meta = store
        .get_torrent(h0)
        .await
        .expect("stored torrent")
        .expect("meta");
    assert_eq!(meta.uploaded_bytes, 700);
    assert_eq!(meta.downloaded_bytes, 2_000);
    restarted.shutdown().await.expect("shutdown restarted");
}

#[tokio::test]
async fn ratio_goal_uses_cumulative_downloaded_bytes_not_progress() {
    let (engine, store, clock, _log) = harness(8, 0).await;
    let (core, _report) = start_core(&engine, &store, &clock).await;
    core.set_seeding_default(SeedGoal::pause_at_ratio(ratio(25)))
        .await
        .expect("ratio goal");
    let (h0, _) = add_torrent(&core, 0, "alpha", false).await;
    let mut completed = complete(600);
    completed.downloaded_bytes = Bytes::new(2_000);
    assert!(engine.set_stats(h0, completed));
    let snapshots = core.sample().await.expect("sample");
    let snapshot = snapshots.first().expect("one torrent");
    // 600 / 2_000 = 0.30 >= 0.25, whereas 600 / 4_096 progress bytes would
    // not have reached the goal.
    assert!(snapshot.seed_goal_reached);
    assert_eq!(snapshot.state, TorrentState::Paused);
    core.shutdown().await.expect("shutdown");
}

mod search_tests {
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use async_trait::async_trait;
    use swarm_domain::{InfoHash, MagnetLink, Secret};
    use swarm_engine::TorrentEngine;
    use swarm_search::{
        CODE_SEARCH_DOWNLOAD_FAILED, CODE_SEARCH_PROVIDER_FAILED, CODE_SEARCH_RATE_LIMITED,
        CODE_SEARCH_UNAVAILABLE, DegradedIndexer, ProviderError, ProviderErrorKind, ProviderId,
        ProviderSearchRequest, ProviderSearchResult, SearchDownload, SearchProvider, SearchRelease,
        ValidatedTorrent,
    };
    use swarm_store::{SecretError, SecretKey, SecretStore, Store, validate_secret_value};
    use tokio::sync::{Barrier, Notify};
    use tokio_util::sync::CancellationToken;

    use super::{FakeEngine, RecordingStore, harness};
    use crate::PROWLARR_API_KEY_SECRET;
    use crate::clock::Clock;
    use crate::core::search::{ProviderBuildError, ProviderBuildInput, ProviderFactory};
    use crate::core::{
        Core, CoreError, CoreOptions, SEARCH_PROVIDER_LIMIT, SEARCH_RESULT_CAP,
        SearchProviderState, SearchRequest,
    };
    use crate::settings::{NetworkSettings, SETTING_SEARCH_KEY, SearchSettings};

    fn provider_error(kind: ProviderErrorKind, reason: &'static str) -> ProviderError {
        ProviderError::new(kind, reason)
    }

    fn release(
        provider: ProviderId,
        result_id: impl Into<String>,
        title: impl Into<String>,
        info_hash: InfoHash,
    ) -> SearchRelease {
        SearchRelease::test_magnet(provider, result_id, title, info_hash).expect("valid magnet")
    }

    fn torrent_bytes(info_hash: InfoHash, name: &str) -> Vec<u8> {
        let mut bytes = info_hash.as_bytes().to_vec();
        bytes.extend_from_slice(name.as_bytes());
        bytes
    }

    fn magnet_uri(info_hash: InfoHash, name: &str) -> MagnetLink {
        MagnetLink::parse(&format!(
            "magnet:?xt=urn:btih:{}&dn={name}",
            info_hash.to_hex()
        ))
        .expect("valid magnet")
    }

    enum SearchMode {
        Reply(Result<ProviderSearchResult, ProviderError>),
        Barrier {
            barrier: Arc<Barrier>,
            reply: Result<ProviderSearchResult, ProviderError>,
        },
        WaitForCancel,
    }

    struct FakeProvider {
        id: ProviderId,
        search: SearchMode,
        download: Result<SearchDownload, ProviderError>,
        calls: Arc<Mutex<Vec<String>>>,
        entered: Arc<Notify>,
    }

    fn fake_provider(
        id: ProviderId,
        search: SearchMode,
        download: Result<SearchDownload, ProviderError>,
        calls: Arc<Mutex<Vec<String>>>,
    ) -> Arc<FakeProvider> {
        Arc::new(FakeProvider {
            id,
            search,
            download,
            calls,
            entered: Arc::new(Notify::new()),
        })
    }

    #[async_trait]
    impl SearchProvider for FakeProvider {
        fn id(&self) -> ProviderId {
            self.id
        }

        async fn search(
            &self,
            request: ProviderSearchRequest,
            cancel: &CancellationToken,
        ) -> Result<ProviderSearchResult, ProviderError> {
            self.calls.lock().expect("calls").push(format!(
                "search:{}:{}:{}",
                self.id.as_str(),
                request.query,
                request.limit
            ));
            self.entered.notify_one();
            match &self.search {
                SearchMode::Reply(reply) => reply.clone(),
                SearchMode::Barrier { barrier, reply } => {
                    let wait = barrier.wait();
                    tokio::select! {
                        biased;
                        () = cancel.cancelled() => Err(provider_error(
                            ProviderErrorKind::Unavailable,
                            "cancelled",
                        )),
                        _ = wait => reply.clone(),
                    }
                }
                SearchMode::WaitForCancel => {
                    cancel.cancelled().await;
                    Err(provider_error(ProviderErrorKind::Unavailable, "cancelled"))
                }
            }
        }

        async fn download(
            &self,
            release: &SearchRelease,
            cancel: &CancellationToken,
        ) -> Result<SearchDownload, ProviderError> {
            self.calls.lock().expect("calls").push(format!(
                "download:{}:{}",
                self.id.as_str(),
                release.result_id
            ));
            if cancel.is_cancelled() {
                return Err(provider_error(
                    ProviderErrorKind::DownloadFailed,
                    "cancelled",
                ));
            }
            self.download.clone()
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct BuildRecord {
        provider: ProviderId,
        url: Option<String>,
        has_key: bool,
        proxy_url: Option<String>,
        bind_device_name: Option<String>,
    }

    struct FakeFactory {
        providers: BTreeMap<ProviderId, Arc<dyn SearchProvider>>,
        inputs: Mutex<Vec<BuildRecord>>,
    }

    impl FakeFactory {
        fn new(providers: Vec<Arc<FakeProvider>>) -> Arc<Self> {
            let mut map: BTreeMap<ProviderId, Arc<dyn SearchProvider>> = BTreeMap::new();
            for provider in providers {
                let id = provider.id;
                let erased: Arc<dyn SearchProvider> = provider;
                map.insert(id, erased);
            }
            Arc::new(Self {
                providers: map,
                inputs: Mutex::new(Vec::new()),
            })
        }

        fn inputs(&self) -> Vec<BuildRecord> {
            self.inputs.lock().expect("inputs").clone()
        }
    }

    impl ProviderFactory for FakeFactory {
        fn build(
            &self,
            provider: ProviderId,
            input: ProviderBuildInput<'_>,
        ) -> Result<Arc<dyn SearchProvider>, ProviderBuildError> {
            self.inputs.lock().expect("inputs").push(BuildRecord {
                provider,
                url: input.url.map(str::to_owned),
                has_key: input.api_key.is_some(),
                proxy_url: input.network.proxy_url.clone(),
                bind_device_name: input.network.bind_device_name.clone(),
            });
            self.providers.get(&provider).cloned().ok_or({
                ProviderBuildError::Failed {
                    code: CODE_SEARCH_PROVIDER_FAILED,
                    reason: "fake_missing",
                }
            })
        }
    }

    struct FakeSecretStore {
        entries: Mutex<BTreeMap<String, String>>,
        fail: Mutex<Option<&'static str>>,
    }

    impl FakeSecretStore {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                entries: Mutex::new(BTreeMap::new()),
                fail: Mutex::new(None),
            })
        }

        fn insert(&self, key: &str, value: &str) {
            self.entries
                .lock()
                .expect("entries")
                .insert(key.to_owned(), value.to_owned());
        }

        fn set_fail(&self, operation: Option<&'static str>) {
            *self.fail.lock().expect("fail") = operation;
        }

        fn failing(&self, operation: &'static str) -> bool {
            *self.fail.lock().expect("fail") == Some(operation)
        }

        fn get(&self, key: &str) -> Option<String> {
            self.entries.lock().expect("entries").get(key).cloned()
        }
    }

    #[async_trait]
    impl SecretStore for FakeSecretStore {
        async fn store(&self, key: &SecretKey, value: &Secret<String>) -> Result<(), SecretError> {
            if self.failing("store") {
                return Err(SecretError::Unavailable { operation: "store" });
            }
            validate_secret_value(value)?;
            self.entries
                .lock()
                .expect("entries")
                .insert(key.as_str().to_owned(), value.expose_secret().clone());
            Ok(())
        }

        async fn load(&self, key: &SecretKey) -> Result<Option<Secret<String>>, SecretError> {
            if self.failing("load") {
                return Err(SecretError::AccessDenied { operation: "load" });
            }
            Ok(self
                .entries
                .lock()
                .expect("entries")
                .get(key.as_str())
                .cloned()
                .map(Secret::new))
        }

        async fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
            if self.failing("delete") {
                return Err(SecretError::Unavailable {
                    operation: "delete",
                });
            }
            self.entries.lock().expect("entries").remove(key.as_str());
            Ok(())
        }
    }

    async fn start_with(
        providers: Vec<Arc<FakeProvider>>,
        secrets: Option<Arc<dyn SecretStore>>,
    ) -> (
        Arc<Core>,
        Arc<FakeFactory>,
        Arc<FakeEngine>,
        Arc<RecordingStore>,
    ) {
        let (engine, store, clock, _log) = harness(8, 0).await;
        let factory = FakeFactory::new(providers);
        let factory_dyn: Arc<dyn ProviderFactory> = factory.clone();
        let engine_dyn: Arc<dyn TorrentEngine> = engine.clone();
        let store_dyn: Arc<dyn Store> = store.clone();
        let clock_dyn: Arc<dyn Clock> = clock.clone();
        let (core, _report) = Core::start_with_factory(
            engine_dyn,
            store_dyn,
            clock_dyn,
            CoreOptions {
                sample_interval: None,
            },
            secrets,
            factory_dyn,
        )
        .await
        .expect("core starts");
        (Arc::new(core), factory, engine, store)
    }

    fn download_error() -> Result<SearchDownload, ProviderError> {
        Err(provider_error(
            ProviderErrorKind::DownloadFailed,
            "not_configured",
        ))
    }

    #[tokio::test]
    async fn search_uses_enabled_providers_and_reports_statuses() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut hashless = release(
            ProviderId::InternetArchive,
            "ia-0",
            "Archive item",
            InfoHash::from_bytes([9; 20]),
        );
        hashless.info_hash = None;
        hashless.size_bytes = Some(1_024);
        let ia = fake_provider(
            ProviderId::InternetArchive,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![
                    hashless,
                    release(
                        ProviderId::InternetArchive,
                        "ia-1",
                        "Archive torrent",
                        InfoHash::from_bytes([10; 20]),
                    ),
                ],
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::TorrentsCsv,
                    "tcsv-0",
                    "Disabled provider",
                    InfoHash::from_bytes([11; 20]),
                )],
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let (core, factory, _engine, _store) = start_with(vec![ia, tcsv], None).await;
        let response = core
            .search(SearchRequest {
                query: "  ubuntu  ".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search");
        assert_eq!(response.query, "ubuntu");
        assert_eq!(response.releases.len(), 2);
        assert!(!response.partial);
        let states: Vec<(ProviderId, &str, usize)> = response
            .providers
            .iter()
            .map(|status| (status.provider, status.state.as_str(), status.result_count))
            .collect();
        assert_eq!(
            states,
            vec![
                (ProviderId::InternetArchive, "ok", 2),
                (ProviderId::TorrentsCsv, "disabled", 0),
                (ProviderId::Prowlarr, "disabled", 0),
                (ProviderId::Torznab, "disabled", 0),
            ]
        );
        let first = response.releases.first().expect("result");
        assert_eq!(first.provider, ProviderId::InternetArchive);
        assert_eq!(first.result_id, "ia-0");
        assert_eq!(first.info_hash, None);
        assert_eq!(first.size_bytes, Some(1_024));
        assert_eq!(first.providers, vec![ProviderId::InternetArchive]);
        let calls = calls.lock().expect("calls").clone();
        assert_eq!(
            calls,
            vec![format!(
                "search:internet_archive:ubuntu:{SEARCH_PROVIDER_LIMIT}"
            )]
        );
        let inputs = factory.inputs();
        assert_eq!(inputs.len(), 1);
        assert_eq!(
            inputs.first().expect("input").provider,
            ProviderId::InternetArchive
        );
        core.shutdown().await.expect("shutdown");
    }

    #[allow(clippy::too_many_lines)]
    #[tokio::test]
    async fn search_runs_providers_concurrently_merges_and_forwards_network_policy() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let secrets = FakeSecretStore::new();
        secrets.insert(PROWLARR_API_KEY_SECRET, "prowlarr-key-value");
        let barrier = Arc::new(Barrier::new(3));

        let mut ia_dup = release(
            ProviderId::InternetArchive,
            "ia-0",
            "Shared release archive",
            InfoHash::from_bytes([20; 20]),
        );
        ia_dup.seeders = Some(5);
        ia_dup.source_label = Some("IA Label".to_owned());
        let mut ia_only = release(
            ProviderId::InternetArchive,
            "ia-1",
            "Archive only",
            InfoHash::from_bytes([21; 20]),
        );
        ia_only.seeders = Some(2);

        let mut csv_dup = release(
            ProviderId::TorrentsCsv,
            "tcsv-0",
            "Shared release csv",
            InfoHash::from_bytes([20; 20]),
        );
        csv_dup.seeders = Some(20);
        csv_dup.source_label = Some("CSV Label".to_owned());
        let mut csv_low = release(
            ProviderId::TorrentsCsv,
            "tcsv-1",
            "Shared duplicate low",
            InfoHash::from_bytes([20; 20]),
        );
        csv_low.seeders = Some(3);
        csv_low.source_label = Some("CSV Low".to_owned());

        let mut prowlarr_dup = release(
            ProviderId::Prowlarr,
            "prowlarr-0",
            "Shared release prowlarr",
            InfoHash::from_bytes([20; 20]),
        );
        prowlarr_dup.seeders = Some(10);
        prowlarr_dup.source_label = Some("Prowlarr Label".to_owned());
        let mut prowlarr_unique = release(
            ProviderId::Prowlarr,
            "prowlarr-1",
            "Prowlarr unique",
            InfoHash::from_bytes([22; 20]),
        );
        prowlarr_unique.seeders = Some(7);

        let ia = fake_provider(
            ProviderId::InternetArchive,
            SearchMode::Barrier {
                barrier: barrier.clone(),
                reply: Ok(ProviderSearchResult {
                    releases: vec![ia_dup, ia_only],
                    degraded: Vec::new(),
                }),
            },
            download_error(),
            calls.clone(),
        );
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Barrier {
                barrier: barrier.clone(),
                reply: Ok(ProviderSearchResult {
                    releases: vec![csv_dup, csv_low],
                    degraded: Vec::new(),
                }),
            },
            download_error(),
            calls.clone(),
        );
        let prowlarr = fake_provider(
            ProviderId::Prowlarr,
            SearchMode::Barrier {
                barrier,
                reply: Ok(ProviderSearchResult {
                    releases: vec![prowlarr_dup, prowlarr_unique],
                    degraded: Vec::new(),
                }),
            },
            download_error(),
            calls.clone(),
        );
        let (core, factory, _engine, store) = start_with(
            vec![ia, tcsv, prowlarr],
            Some(secrets.clone() as Arc<dyn SecretStore>),
        )
        .await;
        let network = NetworkSettings {
            proxy_url: Some("socks5://127.0.0.1:1080".to_owned()),
            bind_device_name: Some("eth0".to_owned()),
            ..NetworkSettings::default()
        };
        core.set_network_settings(network)
            .await
            .expect("network settings");
        core.set_search_settings(SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: true,
            prowlarr_enabled: true,
            prowlarr_url: Some("https://prowlarr.example.test".to_owned()),
            torznab_enabled: false,
            torznab_url: None,
        })
        .await
        .expect("search settings");

        let response = tokio::time::timeout(
            Duration::from_secs(5),
            core.search(SearchRequest {
                query: "linux iso".to_owned(),
                providers: Vec::new(),
            }),
        )
        .await
        .expect("providers run concurrently")
        .expect("search");
        assert!(!response.partial);
        let states: Vec<(ProviderId, &str, usize)> = response
            .providers
            .iter()
            .map(|status| (status.provider, status.state.as_str(), status.result_count))
            .collect();
        assert_eq!(
            states,
            vec![
                (ProviderId::InternetArchive, "ok", 2),
                (ProviderId::TorrentsCsv, "ok", 2),
                (ProviderId::Prowlarr, "ok", 2),
                (ProviderId::Torznab, "disabled", 0),
            ]
        );
        assert_eq!(response.releases.len(), 3);
        let merged = response.releases.first().expect("merged release");
        assert_eq!(merged.info_hash, Some(InfoHash::from_bytes([20; 20])));
        assert_eq!(merged.provider, ProviderId::TorrentsCsv);
        assert_eq!(merged.result_id, "tcsv-0");
        assert_eq!(merged.title, "Shared release csv");
        assert_eq!(merged.seeders, Some(20));
        assert_eq!(
            merged.providers,
            vec![
                ProviderId::InternetArchive,
                ProviderId::TorrentsCsv,
                ProviderId::Prowlarr
            ]
        );
        assert_eq!(
            merged.source_labels,
            vec![
                "CSV Label".to_owned(),
                "IA Label".to_owned(),
                "CSV Low".to_owned(),
                "Prowlarr Label".to_owned(),
            ]
        );
        let second = response.releases.get(1).expect("second release");
        assert_eq!(second.result_id, "ia-1");
        assert_eq!(second.providers, vec![ProviderId::InternetArchive]);
        let third = response.releases.get(2).expect("third release");
        assert_eq!(third.result_id, "prowlarr-1");
        assert_eq!(third.title, "Prowlarr unique");

        let inputs = factory.inputs();
        assert_eq!(inputs.len(), 3);
        for input in &inputs {
            assert_eq!(input.proxy_url.as_deref(), Some("socks5://127.0.0.1:1080"));
            assert_eq!(input.bind_device_name.as_deref(), Some("eth0"));
        }
        let prowlarr_input = inputs
            .iter()
            .find(|input| input.provider == ProviderId::Prowlarr)
            .expect("prowlarr built");
        assert_eq!(
            prowlarr_input.url.as_deref(),
            Some("https://prowlarr.example.test")
        );
        assert!(prowlarr_input.has_key);
        assert_eq!(
            calls.lock().expect("calls").len(),
            3,
            "each enabled provider searched once"
        );
        // The on-disk settings section never contains the API key.
        let raw = store
            .get_setting(SETTING_SEARCH_KEY)
            .await
            .expect("read settings")
            .expect("settings stored");
        assert!(!raw.contains("prowlarr-key-value"));
        core.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn search_reports_partial_failures_and_degraded_indexers() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let secrets = FakeSecretStore::new();
        secrets.insert(PROWLARR_API_KEY_SECRET, "prowlarr-key");
        let ia = fake_provider(
            ProviderId::InternetArchive,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::InternetArchive,
                    "ia-0",
                    "Archive result",
                    InfoHash::from_bytes([30; 20]),
                )],
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Reply(Err(ProviderError::rate_limited("rate_limited", Some(45)))),
            download_error(),
            calls.clone(),
        );
        let prowlarr = fake_provider(
            ProviderId::Prowlarr,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::Prowlarr,
                    "prowlarr-0",
                    "Prowlarr partial result",
                    InfoHash::from_bytes([31; 20]),
                )],
                degraded: vec![DegradedIndexer {
                    indexer_id: 7,
                    name: Some("Indexer A".to_owned()),
                    retry_after_secs: Some(30),
                }],
            })),
            download_error(),
            calls.clone(),
        );
        let torznab = fake_provider(
            ProviderId::Torznab,
            SearchMode::Reply(Err(provider_error(
                ProviderErrorKind::Failed,
                "response_invalid",
            ))),
            download_error(),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(
            vec![ia, tcsv, prowlarr, torznab],
            Some(secrets as Arc<dyn SecretStore>),
        )
        .await;
        core.set_search_settings(SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: true,
            prowlarr_enabled: true,
            prowlarr_url: Some("https://prowlarr.example.test".to_owned()),
            torznab_enabled: true,
            torznab_url: Some("https://torznab.example.test/api".to_owned()),
        })
        .await
        .expect("search settings");
        let response = core
            .search(SearchRequest {
                query: "partial".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search");
        assert!(response.partial);
        assert_eq!(response.releases.len(), 2);
        let statuses = &response.providers;
        assert_eq!(statuses.len(), 4);
        let ia_status = statuses.first().expect("ia status");
        assert_eq!(ia_status.provider, ProviderId::InternetArchive);
        assert_eq!(ia_status.state, SearchProviderState::Ok);
        assert_eq!(ia_status.result_count, 1);
        let tcsv_status = statuses.get(1).expect("tcsv status");
        assert_eq!(tcsv_status.state, SearchProviderState::Failed);
        assert_eq!(tcsv_status.code, Some(CODE_SEARCH_RATE_LIMITED));
        assert_eq!(tcsv_status.reason, Some("rate_limited"));
        assert_eq!(tcsv_status.retry_after_secs, Some(45));
        assert_eq!(tcsv_status.result_count, 0);
        let prowlarr_status = statuses.get(2).expect("prowlarr status");
        assert_eq!(prowlarr_status.state, SearchProviderState::Partial);
        assert_eq!(prowlarr_status.result_count, 1);
        assert_eq!(prowlarr_status.retry_after_secs, Some(30));
        let degraded = prowlarr_status.degraded.first().expect("degraded indexer");
        assert_eq!(degraded.indexer_id, 7);
        assert_eq!(degraded.name.as_deref(), Some("Indexer A"));
        assert_eq!(degraded.retry_after_secs, Some(30));
        let torznab_status = statuses.get(3).expect("torznab status");
        assert_eq!(torznab_status.state, SearchProviderState::Failed);
        assert_eq!(torznab_status.code, Some(CODE_SEARCH_PROVIDER_FAILED));
        assert_eq!(torznab_status.reason, Some("response_invalid"));
        assert_eq!(torznab_status.retry_after_secs, None);
        core.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn search_validates_queries_and_respects_provider_filters() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let ia = fake_provider(
            ProviderId::InternetArchive,
            SearchMode::Reply(Ok(ProviderSearchResult::default())),
            download_error(),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(vec![ia], None).await;
        for (query, rule) in [
            ("   ", "empty"),
            ("bad\u{0007}query", "control_character"),
            (&"a".repeat(129), "too_long"),
        ] {
            assert_eq!(
                core.search(SearchRequest {
                    query: query.to_owned(),
                    providers: Vec::new(),
                })
                .await,
                Err(CoreError::SearchInvalidQuery { rule })
            );
        }
        assert!(calls.lock().expect("calls").is_empty());
        let exact = "b".repeat(128);
        let response = core
            .search(SearchRequest {
                query: exact.clone(),
                providers: Vec::new(),
            })
            .await
            .expect("128 characters accepted");
        assert_eq!(response.query, exact);
        assert_eq!(calls.lock().expect("calls").len(), 1);

        let filtered = core
            .search(SearchRequest {
                query: "filtered".to_owned(),
                providers: vec![ProviderId::TorrentsCsv],
            })
            .await
            .expect("filtered search");
        assert_eq!(filtered.releases.len(), 0);
        assert_eq!(filtered.providers.len(), 1);
        let only = filtered.providers.first().expect("one status");
        assert_eq!(only.provider, ProviderId::TorrentsCsv);
        assert_eq!(only.state, SearchProviderState::Disabled);
        assert_eq!(
            calls.lock().expect("calls").len(),
            1,
            "excluded provider was not searched"
        );
        core.shutdown().await.expect("shutdown");
    }

    #[allow(clippy::too_many_lines)]
    #[tokio::test]
    async fn search_providers_configuration_keys_and_secret_errors() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let secrets = FakeSecretStore::new();
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::TorrentsCsv,
                    "tcsv-0",
                    "CSV result",
                    InfoHash::from_bytes([40; 20]),
                )],
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let prowlarr = fake_provider(
            ProviderId::Prowlarr,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::Prowlarr,
                    "prowlarr-0",
                    "Prowlarr result",
                    InfoHash::from_bytes([41; 20]),
                )],
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let torznab = fake_provider(
            ProviderId::Torznab,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::Torznab,
                    "torznab-0",
                    "Torznab result",
                    InfoHash::from_bytes([42; 20]),
                )],
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let (core, factory, _engine, store) = start_with(
            vec![tcsv, prowlarr, torznab],
            Some(secrets.clone() as Arc<dyn SecretStore>),
        )
        .await;
        let settings = SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: false,
            prowlarr_enabled: true,
            prowlarr_url: Some("https://prowlarr.example.test".to_owned()),
            torznab_enabled: true,
            torznab_url: Some("https://torznab.example.test/api".to_owned()),
        };
        core.set_search_settings(settings.clone())
            .await
            .expect("valid settings");
        assert_eq!(core.settings().await.expect("settings").search, settings);

        let bad_settings = SearchSettings {
            prowlarr_enabled: true,
            prowlarr_url: None,
            ..settings.clone()
        };
        assert_eq!(
            core.set_search_settings(bad_settings).await,
            Err(CoreError::InvalidInput {
                field: "prowlarr_url",
                rule: "required"
            })
        );
        assert_eq!(
            core.settings().await.expect("settings").search,
            settings,
            "invalid settings are not applied"
        );

        let response = core
            .search(SearchRequest {
                query: "linux".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search without prowlarr key");
        let prowlarr_status = response
            .providers
            .iter()
            .find(|status| status.provider == ProviderId::Prowlarr)
            .expect("prowlarr status");
        assert_eq!(prowlarr_status.state, SearchProviderState::NotConfigured);
        assert_eq!(prowlarr_status.reason, Some("api_key_missing"));
        assert_eq!(
            calls.lock().expect("calls").len(),
            2,
            "only keyless providers searched"
        );

        let infos = core.search_providers().await.expect("provider info");
        assert_eq!(infos.len(), 4);
        let ia_info = infos.first().expect("ia info");
        assert_eq!(ia_info.provider, ProviderId::InternetArchive);
        assert!(!ia_info.enabled);
        assert!(!ia_info.ready);
        assert!(!ia_info.key_configured);
        let tcsv_info = infos.get(1).expect("tcsv info");
        assert!(tcsv_info.enabled && tcsv_info.ready);
        assert_eq!(tcsv_info.reason, None);
        assert!(!tcsv_info.key_configured);
        let prowlarr_info = infos.get(2).expect("prowlarr info");
        assert!(prowlarr_info.enabled);
        assert!(!prowlarr_info.ready);
        assert_eq!(prowlarr_info.reason, Some("api_key_missing"));
        assert!(!prowlarr_info.key_configured);
        let torznab_info = infos.get(3).expect("torznab info");
        assert!(torznab_info.enabled && torznab_info.ready);
        assert_eq!(torznab_info.reason, None);
        assert!(!torznab_info.key_configured);

        assert_eq!(
            core.set_prowlarr_api_key(Secret::new(String::new())).await,
            Err(CoreError::InvalidInput {
                field: "api_key",
                rule: "empty"
            })
        );
        for bad_key in [
            " spaced ".to_owned(),
            "bad\u{0007}key".to_owned(),
            "k".repeat(1_025),
        ] {
            let error = core
                .set_prowlarr_api_key(Secret::new(bad_key))
                .await
                .expect_err("invalid key rejected");
            assert!(matches!(
                error,
                CoreError::InvalidInput {
                    field: "api_key",
                    ..
                }
            ));
        }
        assert_eq!(secrets.get(PROWLARR_API_KEY_SECRET), None);

        let secret_value = "super-secret-prowlarr-key";
        core.set_prowlarr_api_key(Secret::new(secret_value.to_owned()))
            .await
            .expect("store key");
        assert_eq!(
            secrets.get(PROWLARR_API_KEY_SECRET).as_deref(),
            Some(secret_value)
        );
        let raw = store
            .get_setting(SETTING_SEARCH_KEY)
            .await
            .expect("read settings")
            .expect("stored settings");
        assert!(!raw.contains(secret_value));
        assert!(!format!("{:?}", core.settings().await.expect("settings")).contains(secret_value));

        let response = core
            .search(SearchRequest {
                query: "linux".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search with prowlarr key");
        assert_eq!(
            response
                .providers
                .iter()
                .find(|status| status.provider == ProviderId::Prowlarr)
                .expect("prowlarr status")
                .state,
            SearchProviderState::Ok
        );
        assert!(!format!("{response:?}").contains(secret_value));
        let prowlarr_input = factory
            .inputs()
            .into_iter()
            .find(|input| input.provider == ProviderId::Prowlarr)
            .expect("prowlarr built with key");
        assert!(prowlarr_input.has_key);
        assert_eq!(
            prowlarr_input.url.as_deref(),
            Some("https://prowlarr.example.test")
        );
        let infos = core.search_providers().await.expect("provider info");
        let prowlarr_info = infos.get(2).expect("prowlarr info");
        assert!(prowlarr_info.ready);
        assert!(prowlarr_info.key_configured);

        secrets.set_fail(Some("store"));
        let error = core
            .set_prowlarr_api_key(Secret::new("another-secret-value".to_owned()))
            .await
            .expect_err("store failure");
        assert_eq!(
            error,
            CoreError::Secret {
                operation: "store",
                kind: "unavailable"
            }
        );
        assert!(!format!("{error:?} {error}").contains("another-secret-value"));
        secrets.set_fail(None);

        secrets.set_fail(Some("load"));
        let infos = core.search_providers().await.expect("provider info");
        let prowlarr_info = infos.get(2).expect("prowlarr info");
        assert!(!prowlarr_info.ready);
        assert_eq!(prowlarr_info.reason, Some("secret_unavailable"));
        assert!(!prowlarr_info.key_configured);
        let torznab_info = infos.get(3).expect("torznab info");
        assert!(!torznab_info.ready);
        assert_eq!(torznab_info.reason, Some("secret_unavailable"));
        let response = core
            .search(SearchRequest {
                query: "linux".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("keyed providers fail closed");
        for provider in [ProviderId::Prowlarr, ProviderId::Torznab] {
            let status = response
                .providers
                .iter()
                .find(|status| status.provider == provider)
                .expect("status");
            assert_eq!(status.state, SearchProviderState::NotConfigured);
            assert_eq!(status.reason, Some("secret_unavailable"));
        }
        assert!(matches!(
            core.test_prowlarr_connection().await,
            Err(CoreError::Secret {
                operation: "load",
                kind: "access_denied"
            })
        ));
        secrets.set_fail(None);

        core.clear_prowlarr_api_key().await.expect("clear key");
        assert_eq!(secrets.get(PROWLARR_API_KEY_SECRET), None);
        core.clear_prowlarr_api_key().await.expect("clear again");
        assert_eq!(
            core.test_prowlarr_connection().await,
            Err(CoreError::Secret {
                operation: "load",
                kind: "not_configured"
            })
        );
        secrets.set_fail(Some("delete"));
        assert_eq!(
            core.clear_prowlarr_api_key().await,
            Err(CoreError::Secret {
                operation: "delete",
                kind: "unavailable"
            })
        );
        secrets.set_fail(None);

        core.set_search_settings(SearchSettings::default())
            .await
            .expect("default settings");
        assert_eq!(
            core.test_prowlarr_connection().await,
            Err(CoreError::InvalidInput {
                field: "prowlarr_url",
                rule: "required"
            })
        );
        assert_eq!(
            core.test_torznab_connection().await,
            Err(CoreError::InvalidInput {
                field: "torznab_url",
                rule: "required"
            })
        );
        core.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn search_without_secret_store_reports_secret_unavailable() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let prowlarr = fake_provider(
            ProviderId::Prowlarr,
            SearchMode::Reply(Ok(ProviderSearchResult::default())),
            download_error(),
            calls.clone(),
        );
        let torznab = fake_provider(
            ProviderId::Torznab,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::Torznab,
                    "torznab-0",
                    "Torznab keyless",
                    InfoHash::from_bytes([45; 20]),
                )],
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(vec![prowlarr, torznab], None).await;
        core.set_search_settings(SearchSettings {
            torrents_csv_enabled: false,
            internet_archive_enabled: false,
            prowlarr_enabled: true,
            prowlarr_url: Some("https://prowlarr.example.test".to_owned()),
            torznab_enabled: true,
            torznab_url: Some("https://torznab.example.test/api".to_owned()),
        })
        .await
        .expect("search settings");
        let infos = core.search_providers().await.expect("provider info");
        let prowlarr_info = infos.get(2).expect("prowlarr info");
        assert!(prowlarr_info.enabled);
        assert!(!prowlarr_info.ready);
        assert_eq!(prowlarr_info.reason, Some("secret_unavailable"));
        assert!(!prowlarr_info.key_configured);
        let torznab_info = infos.get(3).expect("torznab info");
        assert!(torznab_info.enabled && torznab_info.ready);
        assert!(!torznab_info.key_configured);

        let response = core
            .search(SearchRequest {
                query: "keyless".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search");
        assert_eq!(response.releases.len(), 1);
        let prowlarr_status = response
            .providers
            .iter()
            .find(|status| status.provider == ProviderId::Prowlarr)
            .expect("prowlarr status");
        assert_eq!(prowlarr_status.state, SearchProviderState::NotConfigured);
        assert_eq!(prowlarr_status.reason, Some("secret_unavailable"));
        assert_eq!(
            calls.lock().expect("calls").len(),
            1,
            "torznab searched without a key, prowlarr did not run"
        );
        assert_eq!(
            core.set_prowlarr_api_key(Secret::new("key-value".to_owned()))
                .await,
            Err(CoreError::Secret {
                operation: "store",
                kind: "unavailable"
            })
        );
        assert_eq!(
            core.clear_torznab_api_key().await,
            Err(CoreError::Secret {
                operation: "delete",
                kind: "unavailable"
            })
        );
        assert_eq!(
            core.test_prowlarr_connection().await,
            Err(CoreError::Secret {
                operation: "load",
                kind: "unavailable"
            })
        );
        core.shutdown().await.expect("shutdown");
    }

    #[allow(clippy::too_many_lines)]
    #[tokio::test]
    async fn search_cancellation_supersedes_in_flight_and_clears_results() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let slow_ia = fake_provider(
            ProviderId::InternetArchive,
            SearchMode::WaitForCancel,
            download_error(),
            calls.clone(),
        );
        let tcsv_hash = InfoHash::from_bytes([50; 20]);
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::TorrentsCsv,
                    "tcsv-0",
                    "CSV release",
                    tcsv_hash,
                )],
                degraded: Vec::new(),
            })),
            Ok(SearchDownload::Magnet(magnet_uri(
                tcsv_hash,
                "DownloadedMagnet",
            ))),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(vec![slow_ia.clone(), tcsv], None).await;
        core.set_search_settings(SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: true,
            prowlarr_enabled: false,
            prowlarr_url: None,
            torznab_enabled: false,
            torznab_url: None,
        })
        .await
        .expect("search settings");

        let first_core = core.clone();
        let first = tokio::spawn(async move {
            first_core
                .search(SearchRequest {
                    query: "alpha".to_owned(),
                    providers: Vec::new(),
                })
                .await
        });
        slow_ia.entered.notified().await;
        let second = core
            .search(SearchRequest {
                query: "beta".to_owned(),
                providers: vec![ProviderId::TorrentsCsv],
            })
            .await
            .expect("second search succeeds");
        let first_result = tokio::time::timeout(Duration::from_secs(5), first)
            .await
            .expect("first search finished")
            .expect("first join");
        assert_eq!(first_result, Err(CoreError::SearchCancelled));
        assert_eq!(second.query, "beta");
        assert_eq!(second.releases.len(), 1);
        assert_eq!(second.providers.len(), 1);
        assert_eq!(second.releases.first().expect("result").result_id, "tcsv-0");

        let snapshot = core
            .download_search_result(ProviderId::TorrentsCsv, "tcsv-0")
            .await
            .expect("download active result");
        assert_eq!(snapshot.info_hash, tcsv_hash);
        assert_eq!(snapshot.name, "DownloadedMagnet");

        core.cancel_search().expect("cancel idle");
        assert_eq!(
            core.download_search_result(ProviderId::TorrentsCsv, "tcsv-0")
                .await,
            Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_DOWNLOAD_FAILED,
                reason: "result_not_found",
                retry_after_secs: None,
            })
        );

        let third_core = core.clone();
        let third = tokio::spawn(async move {
            third_core
                .search(SearchRequest {
                    query: "gamma".to_owned(),
                    providers: Vec::new(),
                })
                .await
        });
        slow_ia.entered.notified().await;
        core.cancel_search().expect("cancel in-flight");
        let third_result = tokio::time::timeout(Duration::from_secs(5), third)
            .await
            .expect("third search finished")
            .expect("third join");
        assert_eq!(third_result, Err(CoreError::SearchCancelled));

        let fourth = core
            .search(SearchRequest {
                query: "delta".to_owned(),
                providers: vec![ProviderId::TorrentsCsv],
            })
            .await
            .expect("search after cancel");
        assert_eq!(fourth.releases.len(), 1);
        core.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn search_download_adds_validated_torrent_and_magnet_results() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let torrent_hash = InfoHash::from_bytes([60; 20]);
        let magnet_hash = InfoHash::from_bytes([61; 20]);
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::TorrentsCsv,
                    "tcsv-0",
                    "Torrent release",
                    torrent_hash,
                )],
                degraded: Vec::new(),
            })),
            Ok(SearchDownload::Torrent(ValidatedTorrent {
                bytes: torrent_bytes(torrent_hash, "TorrentName").into(),
                info_hash: torrent_hash,
            })),
            calls.clone(),
        );
        let torznab = fake_provider(
            ProviderId::Torznab,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::Torznab,
                    "torznab-0",
                    "Magnet release",
                    magnet_hash,
                )],
                degraded: Vec::new(),
            })),
            Ok(SearchDownload::Magnet(magnet_uri(
                magnet_hash,
                "MagnetName",
            ))),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(vec![tcsv, torznab], None).await;
        core.set_search_settings(SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: false,
            prowlarr_enabled: false,
            prowlarr_url: None,
            torznab_enabled: true,
            torznab_url: Some("https://torznab.example.test/api".to_owned()),
        })
        .await
        .expect("search settings");
        let response = core
            .search(SearchRequest {
                query: "downloads".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search");
        assert_eq!(response.releases.len(), 2);

        let torrent = core
            .download_search_result(ProviderId::TorrentsCsv, "tcsv-0")
            .await
            .expect("download torrent bytes");
        assert_eq!(torrent.info_hash, torrent_hash);
        assert_eq!(torrent.name, "TorrentName");
        let magnet = core
            .download_search_result(ProviderId::Torznab, "torznab-0")
            .await
            .expect("download magnet");
        assert_eq!(magnet.info_hash, magnet_hash);
        assert_eq!(magnet.name, "MagnetName");
        assert_eq!(core.list().await.expect("list").len(), 2);
        let calls = calls.lock().expect("calls").clone();
        assert!(calls.contains(&"download:torrents_csv:tcsv-0".to_owned()));
        assert!(calls.contains(&"download:torznab:torznab-0".to_owned()));

        assert_eq!(
            core.download_search_result(ProviderId::TorrentsCsv, "missing")
                .await,
            Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_DOWNLOAD_FAILED,
                reason: "result_not_found",
                retry_after_secs: None,
            })
        );

        let filtered = core
            .search(SearchRequest {
                query: "downloads".to_owned(),
                providers: vec![ProviderId::Torznab],
            })
            .await
            .expect("filtered search");
        assert_eq!(filtered.releases.len(), 1);
        assert_eq!(
            core.download_search_result(ProviderId::TorrentsCsv, "tcsv-0")
                .await,
            Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_DOWNLOAD_FAILED,
                reason: "result_not_found",
                retry_after_secs: None,
            })
        );
        core.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn search_download_maps_provider_errors_and_disabled_providers() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases: vec![release(
                    ProviderId::TorrentsCsv,
                    "tcsv-0",
                    "Rate limited download",
                    InfoHash::from_bytes([70; 20]),
                )],
                degraded: Vec::new(),
            })),
            Err(ProviderError::rate_limited("rate_limited", Some(30))),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(vec![tcsv], None).await;
        core.set_search_settings(SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: false,
            prowlarr_enabled: false,
            prowlarr_url: None,
            torznab_enabled: false,
            torznab_url: None,
        })
        .await
        .expect("search settings");
        core.search(SearchRequest {
            query: "limited".to_owned(),
            providers: Vec::new(),
        })
        .await
        .expect("search");
        assert_eq!(
            core.download_search_result(ProviderId::TorrentsCsv, "tcsv-0")
                .await,
            Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_RATE_LIMITED,
                reason: "rate_limited",
                retry_after_secs: Some(30),
            })
        );
        core.set_search_settings(SearchSettings::default())
            .await
            .expect("disable provider");
        assert_eq!(
            core.download_search_result(ProviderId::TorrentsCsv, "tcsv-0")
                .await,
            Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_DOWNLOAD_FAILED,
                reason: "provider_disabled",
                retry_after_secs: None,
            })
        );

        // Provider construction failures are reported as typed provider failures.
        let (missing_factory_core, _factory, _engine, _store) = start_with(Vec::new(), None).await;
        missing_factory_core
            .set_search_settings(SearchSettings {
                torrents_csv_enabled: true,
                internet_archive_enabled: false,
                prowlarr_enabled: false,
                prowlarr_url: None,
                torznab_enabled: false,
                torznab_url: None,
            })
            .await
            .expect("search settings");
        let response = missing_factory_core
            .search(SearchRequest {
                query: "missing".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("factory failure reported per provider");
        let status = response
            .providers
            .iter()
            .find(|status| status.provider == ProviderId::TorrentsCsv)
            .expect("tcsv status");
        assert_eq!(status.state, SearchProviderState::Failed);
        assert_eq!(status.code, Some(CODE_SEARCH_PROVIDER_FAILED));
        assert_eq!(status.reason, Some("fake_missing"));
        assert!(response.partial);
        missing_factory_core.shutdown().await.expect("shutdown");
        core.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn search_caps_results_and_bounds_active_result_storage() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let mut releases = Vec::new();
        for index in 0..210_u32 {
            let mut item = release(
                ProviderId::InternetArchive,
                format!("ia-{index}"),
                format!("Item {index}"),
                InfoHash::from_bytes([80; 20]),
            );
            item.info_hash = None;
            releases.push(item);
        }
        let ia = fake_provider(
            ProviderId::InternetArchive,
            SearchMode::Reply(Ok(ProviderSearchResult {
                releases,
                degraded: Vec::new(),
            })),
            download_error(),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(vec![ia], None).await;
        let response = core
            .search(SearchRequest {
                query: "many".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search");
        assert_eq!(SEARCH_RESULT_CAP, 200);
        assert_eq!(response.releases.len(), SEARCH_RESULT_CAP);
        assert_eq!(response.releases.first().expect("first").result_id, "ia-0");
        assert_eq!(response.releases.last().expect("last").result_id, "ia-199");
        assert_eq!(
            response.providers.first().expect("status").result_count,
            210
        );
        assert_eq!(
            core.download_search_result(ProviderId::InternetArchive, "ia-200")
                .await,
            Err(CoreError::SearchDownloadFailed {
                code: CODE_SEARCH_DOWNLOAD_FAILED,
                reason: "result_not_found",
                retry_after_secs: None,
            })
        );
        core.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn search_provider_failures_keep_other_results_even_with_empty_success() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let ia = fake_provider(
            ProviderId::InternetArchive,
            SearchMode::Reply(Ok(ProviderSearchResult::default())),
            download_error(),
            calls.clone(),
        );
        let tcsv = fake_provider(
            ProviderId::TorrentsCsv,
            SearchMode::Reply(Err(provider_error(
                ProviderErrorKind::Unavailable,
                "timeout",
            ))),
            download_error(),
            calls.clone(),
        );
        let (core, _factory, _engine, _store) = start_with(vec![ia, tcsv], None).await;
        core.set_search_settings(SearchSettings {
            torrents_csv_enabled: true,
            internet_archive_enabled: true,
            prowlarr_enabled: false,
            prowlarr_url: None,
            torznab_enabled: false,
            torznab_url: None,
        })
        .await
        .expect("search settings");
        let response = core
            .search(SearchRequest {
                query: "empty".to_owned(),
                providers: Vec::new(),
            })
            .await
            .expect("search");
        assert_eq!(response.releases.len(), 0);
        assert!(response.partial);
        assert_eq!(
            response.providers.first().expect("ia").state,
            SearchProviderState::Ok
        );
        let tcsv_status = response.providers.get(1).expect("tcsv");
        assert_eq!(tcsv_status.state, SearchProviderState::Failed);
        assert_eq!(tcsv_status.code, Some(CODE_SEARCH_UNAVAILABLE));
        assert_eq!(tcsv_status.reason, Some("timeout"));
        core.shutdown().await.expect("shutdown");
    }
}
