//! `TorrentEngine` trait and its embedded librqbit implementation.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::dht::DhtPersistenceConfig;
use librqbit::http_api_types::PeerStatsFilter;
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ByteBufOwned, CloneToOwned,
    ConnectionOptions, CreateTorrentOptions, DhtSessionConfig, FilePriority as BackendFilePriority,
    ListenerMode, ListenerOptions, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig, TorrentMetaV1Info, TorrentStatsState,
    TrackerAnnounceState as BackendTrackerAnnounceState, ValidatedTorrentMetaV1Info,
    WebSeedState as BackendWebSeedState, create_torrent, torrent_from_bytes,
};
use swarm_domain::{
    Bytes as DomainBytes, FileIndex, InfoHash, MagnetLink, Rate, TorrentState,
    resolve_download_target, sanitize_path,
};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::config::{
    AddOptions, EngineConfig, FileSelection, ListenMode, MAX_CREATE_PIECE_LENGTH,
    MIN_CREATE_PIECE_LENGTH, PreviewOptions, RateLimits, TorrentSource, validate_directory,
    validate_torrent_url, validate_trackers,
};
use crate::error::{EngineError, EngineOperation};
use crate::stream::TorrentStream;
use crate::types::{
    CreateTorrentRequest, CreatedTorrent, EngineEvent, FilePriority, PeerConnectionKind,
    PeerSnapshot, PeerState, PieceMap, TorrentFile, TorrentPreview, TorrentStats, TorrentSummary,
    TrackerAnnounceState, TrackerStatusSnapshot, WebSeedSnapshot, WebSeedState,
};

/// Capacity of the bounded engine event broadcast channel.
const EVENT_CHANNEL_CAPACITY: usize = 64;

/// Largest `.torrent` document accepted from a file or URL.
const MAX_TORRENT_METADATA_BYTES: usize = 16 * 1024 * 1024;

/// Timeout for adding one torrent to the session.
const ADD_TIMEOUT: Duration = Duration::from_secs(30);

/// Timeout for magnet metadata resolution (outer bound on top of peer/tracker
/// retries).
const MAGNET_METADATA_TIMEOUT: Duration = Duration::from_secs(60);

/// Total timeout for fetching a `.torrent` document over HTTP(S).
const URL_FETCH_TIMEOUT: Duration = Duration::from_secs(35);

/// Timeout for waiting for initialization before a force-recheck.
const FORCE_RECHECK_INIT_TIMEOUT: Duration = Duration::from_secs(60);

/// Timeout for opening a torrent file stream (includes waiting for the
/// initial check).
const OPEN_STREAM_TIMEOUT: Duration = Duration::from_secs(30);

/// Timeout for hashing inputs and writing a created `.torrent` file.
const CREATE_TORRENT_TIMEOUT: Duration = Duration::from_secs(600);

/// The engine seam used by `swarm-core` and higher layers.
///
/// Identity is the canonical v1 [`InfoHash`]. Implementations return domain
/// types only; no backend type appears in any signature.
#[async_trait]
pub trait TorrentEngine: Send + Sync {
    /// Returns the bound peer listener address, when a listener is active.
    fn listen_addr(&self) -> Option<SocketAddr>;

    /// Returns whether the named network interface is operationally up.
    ///
    /// Unknown interfaces and operating-system errors return `false`, so a
    /// kill switch using this method fails closed.
    fn interface_operational(&self, name: &str) -> bool {
        crate::interface_operational(name)
    }

    /// Subscribes to engine events.
    ///
    /// The channel is bounded (64 events); slow subscribers may observe
    /// `RecvError::Lagged` and should recover from `list`/`summary`.
    fn subscribe(&self) -> broadcast::Receiver<EngineEvent>;

    /// Previews a torrent source without adding it.
    async fn preview(
        &self,
        source: TorrentSource,
        options: PreviewOptions,
    ) -> Result<TorrentPreview, EngineError>;

    /// Adds a torrent from a magnet link, a `.torrent` file, or an HTTP(S) URL.
    async fn add(
        &self,
        source: TorrentSource,
        options: AddOptions,
    ) -> Result<TorrentSummary, EngineError>;

    /// Pauses a torrent. Pausing an already paused torrent succeeds.
    async fn pause(&self, info_hash: InfoHash) -> Result<(), EngineError>;

    /// Resumes a torrent. Resuming an active torrent succeeds.
    async fn resume(&self, info_hash: InfoHash) -> Result<(), EngineError>;

    /// Removes a torrent, optionally deleting its files from disk.
    async fn remove(&self, info_hash: InfoHash, delete_files: bool) -> Result<(), EngineError>;

    /// Replaces the selected file set of a torrent.
    async fn set_file_selection(
        &self,
        info_hash: InfoHash,
        selection: FileSelection,
    ) -> Result<(), EngineError>;

    /// Replaces the per-file priority tiers of a torrent.
    ///
    /// `priorities` must contain one entry per metadata file in index order.
    /// `Skip` files are deselected; `High`, `Normal`, and `Low` files are
    /// selected and fetched in that tier order.
    async fn set_file_priorities(
        &self,
        info_hash: InfoHash,
        priorities: Vec<FilePriority>,
    ) -> Result<(), EngineError>;

    /// Re-verifies all files on disk and repairs corrupted or missing data.
    async fn force_recheck(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError>;

    /// Opens a readable, seekable stream for one file of a torrent.
    async fn open_stream(
        &self,
        info_hash: InfoHash,
        file: FileIndex,
    ) -> Result<TorrentStream, EngineError>;

    /// Stops the session gracefully. Repeated calls succeed.
    async fn shutdown(&self) -> Result<(), EngineError>;

    /// Lists every managed torrent, ordered by info hash.
    fn list(&self) -> Result<Vec<TorrentSummary>, EngineError>;

    /// Returns the summary for one managed torrent.
    fn summary(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError>;

    /// Returns the latest statistics for one managed torrent.
    fn stats(&self, info_hash: InfoHash) -> Result<TorrentStats, EngineError>;

    /// Returns a snapshot of live peers, ordered by address.
    ///
    /// Torrents that are not live return an empty list.
    fn peers(&self, info_hash: InfoHash) -> Result<Vec<PeerSnapshot>, EngineError>;

    /// Returns the torrent's BEP 19 web seeds with their current state and
    /// delivered bytes, in metadata order.
    fn web_seeds(&self, info_hash: InfoHash) -> Result<Vec<WebSeedSnapshot>, EngineError>;

    /// Returns the torrent's tracker URLs, sorted and deduplicated.
    fn trackers(&self, info_hash: InfoHash) -> Result<Vec<String>, EngineError>;

    /// Returns the last known announce status of each tracker, sorted by URL.
    fn tracker_statuses(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<TrackerStatusSnapshot>, EngineError>;

    /// Replaces the torrent's tracker list, keeping files and progress.
    async fn set_trackers(
        &self,
        info_hash: InfoHash,
        trackers: Vec<String>,
    ) -> Result<(), EngineError>;

    /// Returns the torrent's piece have-map.
    fn piece_map(&self, info_hash: InfoHash) -> Result<PieceMap, EngineError>;

    /// Replaces the torrent's per-torrent transfer limits.
    async fn set_torrent_rate_limits(
        &self,
        info_hash: InfoHash,
        limits: RateLimits,
    ) -> Result<(), EngineError>;

    /// Creates a `.torrent` file from a local file or directory.
    async fn create_torrent(
        &self,
        request: CreateTorrentRequest,
    ) -> Result<CreatedTorrent, EngineError>;

    /// Updates session-wide upload and download limits.
    fn set_rate_limits(&self, limits: RateLimits) -> Result<(), EngineError>;
}

/// One managed torrent and the metadata needed to rebuild summaries and to
/// force a re-check without asking the network again.
struct TorrentRecord {
    handle: Arc<ManagedTorrent>,
    info_hash: InfoHash,
    name: String,
    output_folder: PathBuf,
    /// Files in metadata order; current selection flags and priority tiers
    /// are derived from the handle when a summary is built.
    files: Vec<TorrentFile>,
    torrent_bytes: Bytes,
    /// Piece length in bytes from the torrent metadata.
    piece_length: u32,
    /// Total piece count from the torrent metadata.
    total_pieces: u32,
    /// Current per-torrent transfer limits; updated in place on the live backend.
    rate_limits: RwLock<RateLimits>,
    /// Uploaded bytes committed by completed live sessions. The backend only
    /// reports `uploaded_bytes` while a torrent is live and resets it to zero
    /// on pause, so Swarm banks the live counter before leaving that state.
    uploaded_base: AtomicU64,
    /// Live-session uploaded bytes already folded into `uploaded_base`.
    session_harvested: AtomicU64,
    /// Downloaded bytes committed by completed live sessions. The backend
    /// resets its cumulative live download counter whenever a new live state
    /// starts, so Swarm banks it the same way as uploaded bytes.
    downloaded_base: AtomicU64,
    /// Live-session downloaded bytes already folded into `downloaded_base`.
    downloaded_session_harvested: AtomicU64,
    /// Last byte counters and timestamp used to derive per-peer rates.
    peer_rates: Mutex<BTreeMap<String, PeerRateSample>>,
    /// Incremented on every pause, resume, removal, or recheck request.
    /// A deferred resume scheduled during initialization only acts while its
    /// token is still current, so a later pause or removal cancels it.
    resume_token: AtomicU64,
}

/// Previous byte counters for one peer address, used to derive transfer rates.
#[derive(Debug, Clone, Copy)]
struct PeerRateSample {
    downloaded: u64,
    uploaded: u64,
    at: Instant,
    download_bps: u64,
    upload_bps: u64,
}

impl TorrentRecord {
    /// Folds uploaded and downloaded bytes observed in the current live
    /// session into the record's cumulative bases.
    fn harvest_live_totals(&self) {
        let raw = self.handle.stats();
        if !matches!(raw.state, TorrentStatsState::Live) {
            return;
        }
        harvest_counter(
            &self.uploaded_base,
            &self.session_harvested,
            raw.uploaded_bytes,
        );
        harvest_counter(
            &self.downloaded_base,
            &self.downloaded_session_harvested,
            raw.live
                .as_ref()
                .map_or(0, |live| live.snapshot.downloaded_and_checked_bytes),
        );
    }

    fn total_uploaded_from(&self, raw: &librqbit::TorrentStats) -> u64 {
        total_counter(
            &self.uploaded_base,
            &self.session_harvested,
            raw,
            raw.uploaded_bytes,
        )
    }

    fn total_downloaded_from(&self, raw: &librqbit::TorrentStats) -> u64 {
        let live_downloaded = raw
            .live
            .as_ref()
            .map_or(0, |live| live.snapshot.downloaded_and_checked_bytes);
        total_counter(
            &self.downloaded_base,
            &self.downloaded_session_harvested,
            raw,
            live_downloaded,
        )
    }

    /// Marks a not-yet-live or resumed session so its counters start fresh.
    fn reset_session_harvested(&self) {
        self.session_harvested.store(0, Ordering::Release);
        self.downloaded_session_harvested
            .store(0, Ordering::Release);
    }
}

fn harvest_counter(base: &AtomicU64, harvested: &AtomicU64, session: u64) {
    let seen = harvested.load(Ordering::Acquire);
    if session > seen {
        base.fetch_add(session - seen, Ordering::AcqRel);
        harvested.store(session, Ordering::Release);
    }
}

fn total_counter(
    base: &AtomicU64,
    harvested: &AtomicU64,
    raw: &librqbit::TorrentStats,
    session: u64,
) -> u64 {
    let committed = base.load(Ordering::Acquire);
    if matches!(raw.state, TorrentStatsState::Live) {
        let seen = harvested.load(Ordering::Acquire);
        committed.saturating_add(session.saturating_sub(seen))
    } else {
        committed
    }
}

/// Parsed file list plus BEP 47 padding markers aligned by index.
struct ParsedFiles {
    files: Vec<TorrentFile>,
    padding: Vec<bool>,
}

/// Fully validated torrent ready to be handed to the backend.
struct PreparedTorrent {
    info_hash: InfoHash,
    name: String,
    files: Vec<TorrentFile>,
    torrent_bytes: Bytes,
    output_folder: PathBuf,
    output_folder_string: String,
    selection: Option<Vec<usize>>,
    file_priorities: Option<Vec<FilePriority>>,
    trackers: Vec<String>,
    paused: bool,
    initial_peers: Option<Vec<SocketAddr>>,
    piece_length: u32,
    total_pieces: u32,
    rate_limits: RateLimits,
}

/// Embedded librqbit engine.
///
/// The engine is cheap to share as `Arc<dyn TorrentEngine>`; all methods take
/// `&self`. Sync reads take a short `std::sync::RwLock` over the torrent index
/// and release it before any backend call or `.await`.
pub struct LibrqbitEngine {
    session: Arc<Session>,
    api: Api,
    http: reqwest::Client,
    allow_private_network: bool,
    download_root: PathBuf,
    shutdown_token: CancellationToken,
    shutdown_started: AtomicBool,
    events: broadcast::Sender<EngineEvent>,
    records: RwLock<BTreeMap<InfoHash, Arc<TorrentRecord>>>,
    #[cfg(any(test, feature = "testing"))]
    force_tracker_interval: Option<Duration>,
}

impl LibrqbitEngine {
    /// Validates the configuration, creates the required directories, starts
    /// the embedded session, and restores persisted torrents.
    pub async fn start(config: EngineConfig) -> Result<Self, EngineError> {
        Self::start_inner(config, None).await
    }

    /// Starts an engine whose session storage fails piece writes while
    /// `write_fault` is active (test-only disk-full injection).
    #[cfg(feature = "testing")]
    pub async fn start_with_write_fault(
        config: EngineConfig,
        write_fault: crate::testing::WriteFault,
    ) -> Result<Self, EngineError> {
        Self::start_inner(
            config,
            Some(crate::testing::faulting_storage_factory(write_fault)),
        )
        .await
    }

    async fn start_inner(
        config: EngineConfig,
        storage_factory: Option<librqbit::storage::BoxStorageFactory>,
    ) -> Result<Self, EngineError> {
        config.validate()?;

        tokio::fs::create_dir_all(&config.download_root)
            .await
            .map_err(|_| EngineError::Io {
                operation: EngineOperation::Start,
            })?;
        if let Some(persistence_dir) = &config.persistence_dir {
            tokio::fs::create_dir_all(persistence_dir)
                .await
                .map_err(|_| EngineError::Io {
                    operation: EngineOperation::Start,
                })?;
        }

        let http = crate::net::build_http_client(&config)?;
        let allow_private_network = crate::net::private_network_test_override(&config);
        let web_seed_client = crate::net::build_web_seed_client(&config)?;
        let shutdown_token = CancellationToken::new();
        let mut options = build_session_options(
            &config,
            &shutdown_token,
            Some(web_seed_client),
            allow_private_network,
        );
        if let Some(storage_factory) = storage_factory {
            options.default_storage_factory = Some(storage_factory);
        }
        let session = Session::new_with_opts(config.download_root.clone(), options)
            .await
            .map_err(|_| EngineError::Backend {
                operation: EngineOperation::Start,
            })?;
        let api = Api::new(session.clone(), None);
        let records = restore_records(&session)?;
        let (events, _initial_receiver) = broadcast::channel(EVENT_CHANNEL_CAPACITY);

        tracing::debug!(
            operation = EngineOperation::Start.as_str(),
            "torrent engine started"
        );

        Ok(Self {
            session,
            api,
            http,
            allow_private_network,
            download_root: config.download_root,
            shutdown_token,
            shutdown_started: AtomicBool::new(false),
            events,
            records: RwLock::new(records),
            #[cfg(any(test, feature = "testing"))]
            force_tracker_interval: config.force_tracker_interval,
        })
    }

    /// Returns the configured download root.
    #[must_use]
    pub fn download_root(&self) -> &Path {
        &self.download_root
    }

    fn ensure_running(&self, operation: EngineOperation) -> Result<(), EngineError> {
        if self.shutdown_token.is_cancelled() {
            return Err(EngineError::Cancelled { operation });
        }
        Ok(())
    }

    fn record(
        &self,
        info_hash: InfoHash,
        operation: EngineOperation,
    ) -> Result<Arc<TorrentRecord>, EngineError> {
        let records = self
            .records
            .read()
            .map_err(|_| EngineError::Backend { operation })?;
        records
            .get(&info_hash)
            .cloned()
            .ok_or(EngineError::TorrentNotFound { info_hash })
    }

    async fn bounded<T, F>(
        &self,
        operation: EngineOperation,
        timeout: Duration,
        future: F,
    ) -> Result<T, EngineError>
    where
        F: Future<Output = Result<T, EngineError>>,
    {
        tokio::select! {
            biased;
            () = self.shutdown_token.cancelled() => Err(EngineError::Cancelled { operation }),
            result = tokio::time::timeout(timeout, future) => match result {
                Ok(value) => value,
                Err(_) => Err(EngineError::Timeout { operation }),
            },
        }
    }

    async fn fetch_torrent_bytes(&self, url: &Url) -> Result<Bytes, EngineError> {
        let operation = EngineOperation::AddUrl;
        if !crate::net::initial_url_allowed(url, self.allow_private_network) {
            return Err(EngineError::InvalidUrl {
                rule: "unsafe_address",
            });
        }
        let http = self.http.clone();
        let request_url = url.clone();
        let future = async move {
            let mut response = http.get(request_url).send().await.map_err(|error| {
                if error.is_timeout() {
                    EngineError::Timeout { operation }
                } else {
                    EngineError::Backend { operation }
                }
            })?;
            if !response.status().is_success() {
                return Err(EngineError::InvalidUrl {
                    rule: "http_status",
                });
            }
            if !is_torrent_content_type(response.headers()) {
                return Err(EngineError::InvalidUrl {
                    rule: "content_type",
                });
            }
            let mut bytes = Vec::new();
            loop {
                let chunk = response.chunk().await.map_err(|error| {
                    if error.is_timeout() {
                        EngineError::Timeout { operation }
                    } else {
                        EngineError::Backend { operation }
                    }
                })?;
                let Some(chunk) = chunk else {
                    break;
                };
                let new_len = bytes
                    .len()
                    .checked_add(chunk.len())
                    .ok_or(EngineError::InvalidUrl { rule: "too_large" })?;
                if new_len > MAX_TORRENT_METADATA_BYTES {
                    return Err(EngineError::InvalidUrl { rule: "too_large" });
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(Bytes::from(bytes))
        };
        self.bounded(operation, URL_FETCH_TIMEOUT, future).await
    }

    /// Resolves magnet metadata over the network with `list_only`, returning
    /// the raw torrent bytes and seen peer addresses.
    async fn resolve_magnet_metadata(
        &self,
        link: &MagnetLink,
        option_trackers: &[String],
        operation: EngineOperation,
    ) -> Result<(Bytes, Vec<SocketAddr>), EngineError> {
        self.ensure_running(operation)?;
        let info_hash = link.info_hash();
        let uri = augmented_magnet_uri(link, option_trackers);
        let add_options = AddTorrentOptions {
            list_only: true,
            paused: true,
            force_tracker_interval: Some(Duration::from_secs(1)),
            trackers: if option_trackers.is_empty() {
                None
            } else {
                Some(option_trackers.to_vec())
            },
            ..Default::default()
        };
        let session = Arc::clone(&self.session);
        let preview_future = async move {
            match session
                .add_torrent(AddTorrent::from_url(uri), Some(add_options))
                .await
            {
                Ok(response) => Ok(response),
                Err(_) => Err(EngineError::MetadataUnavailable { info_hash }),
            }
        };

        let response = tokio::select! {
            biased;
            () = self.shutdown_token.cancelled() => {
                return Err(EngineError::Cancelled { operation });
            }
            result = tokio::time::timeout(MAGNET_METADATA_TIMEOUT, preview_future) => {
                match result {
                    Ok(Ok(response)) => response,
                    Ok(Err(error)) => return Err(error),
                    Err(_) => return Err(EngineError::MetadataTimeout { info_hash }),
                }
            }
        };

        let AddTorrentResponse::ListOnly(preview) = response else {
            return Err(EngineError::Backend { operation });
        };
        if InfoHash::from_bytes(preview.info_hash.0) != info_hash {
            return Err(EngineError::MetadataUnavailable { info_hash });
        }
        Ok((preview.torrent_bytes, preview.seen_peers))
    }

    async fn add_magnet(
        &self,
        link: MagnetLink,
        options: &AddOptions,
        option_trackers: &[String],
    ) -> Result<TorrentSummary, EngineError> {
        let operation = EngineOperation::AddMagnet;
        let info_hash = link.info_hash();
        let (torrent_bytes, seen_peers) = self
            .resolve_magnet_metadata(&link, option_trackers, operation)
            .await?;
        let mut prepared = prepare_from_torrent_bytes(
            torrent_bytes,
            Some(info_hash),
            link.display_name(),
            options,
            option_trackers,
            &self.download_root,
        )?;
        prepared.initial_peers = Some(seen_peers);
        self.add_prepared(prepared, operation).await
    }

    /// Waits until a record is initialized and captures the options needed to
    /// re-add it with the same paused state, file selection, and folder.
    async fn snapshot_for_readd(
        &self,
        record: &Arc<TorrentRecord>,
        operation: EngineOperation,
    ) -> Result<ReaddSnapshot, EngineError> {
        record.resume_token.fetch_add(1, Ordering::AcqRel);
        record.harvest_live_totals();
        let warm_handle = Arc::clone(&record.handle);
        self.bounded(operation, FORCE_RECHECK_INIT_TIMEOUT, async move {
            warm_handle
                .wait_until_initialized()
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await?;
        let output_folder_string = record
            .output_folder
            .to_str()
            .ok_or(EngineError::InvalidOutputFolder {
                rule: "invalid_root",
            })?
            .to_owned();
        let mut old_trackers: Vec<String> = record
            .handle
            .shared()
            .trackers
            .iter()
            .map(ToString::to_string)
            .collect();
        old_trackers.sort();
        old_trackers.dedup();
        Ok(ReaddSnapshot {
            paused: record.handle.is_paused(),
            only_files: record.handle.only_files(),
            file_priorities: record.handle.file_priorities(),
            output_folder_string,
            old_trackers,
        })
    }

    async fn delete_for_readd(
        &self,
        record: &Arc<TorrentRecord>,
        operation: EngineOperation,
    ) -> Result<(), EngineError> {
        let session = Arc::clone(&self.session);
        let handle = Arc::clone(&record.handle);
        self.bounded(operation, ADD_TIMEOUT, async move {
            session
                .delete(torrent_ref(&handle), false)
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await?;
        let mut records = self
            .records
            .write()
            .map_err(|_| EngineError::Backend { operation })?;
        records.remove(&record.info_hash);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn add_after_readd(
        &self,
        record: &TorrentRecord,
        snapshot: &ReaddSnapshot,
        trackers: Vec<String>,
        torrent_bytes: Bytes,
        rate_limits: RateLimits,
        operation: EngineOperation,
    ) -> Result<Arc<TorrentRecord>, EngineError> {
        let mut add_options = AddTorrentOptions {
            paused: snapshot.paused,
            only_files: snapshot.only_files.clone(),
            overwrite: true,
            output_folder: Some(snapshot.output_folder_string.clone()),
            ratelimits: rate_limits.to_backend(),
            ..Default::default()
        };
        if !snapshot.file_priorities.is_empty() {
            add_options.file_priorities = Some(snapshot.file_priorities.clone());
        }
        if !trackers.is_empty() {
            add_options.trackers = Some(trackers);
        }
        let session = Arc::clone(&self.session);
        let add = AddTorrent::from_bytes(torrent_bytes.clone());
        let response = self
            .bounded(operation, ADD_TIMEOUT, async move {
                session
                    .add_torrent(add, Some(add_options))
                    .await
                    .map_err(|_| EngineError::Backend { operation })
            })
            .await?;
        let handle = match response {
            AddTorrentResponse::Added(_, handle) => handle,
            AddTorrentResponse::AlreadyManaged(_, _) => {
                return Err(EngineError::TorrentExists {
                    info_hash: record.info_hash,
                });
            }
            AddTorrentResponse::ListOnly(_) => {
                return Err(EngineError::Backend { operation });
            }
        };
        let new_record = Arc::new(TorrentRecord {
            output_folder: handle.output_folder().to_path_buf(),
            handle,
            info_hash: record.info_hash,
            name: record.name.clone(),
            files: record.files.clone(),
            torrent_bytes,
            piece_length: record.piece_length,
            total_pieces: record.total_pieces,
            rate_limits: RwLock::new(rate_limits),
            uploaded_base: AtomicU64::new(record.uploaded_base.load(Ordering::Acquire)),
            session_harvested: AtomicU64::new(0),
            downloaded_base: AtomicU64::new(record.downloaded_base.load(Ordering::Acquire)),
            downloaded_session_harvested: AtomicU64::new(0),
            peer_rates: Mutex::new(BTreeMap::new()),
            resume_token: AtomicU64::new(0),
        });
        {
            let mut records = self
                .records
                .write()
                .map_err(|_| EngineError::Backend { operation })?;
            records.insert(record.info_hash, Arc::clone(&new_record));
        }
        Ok(new_record)
    }

    /// Re-adds a torrent with new trackers and/or limits, keeping files and
    /// progress. On failure it tries to restore the previous settings.
    async fn readd(
        &self,
        record: &Arc<TorrentRecord>,
        operation: EngineOperation,
        new_trackers: Option<Vec<String>>,
        new_bytes: Option<Bytes>,
        rate_limits: RateLimits,
    ) -> Result<Arc<TorrentRecord>, EngineError> {
        let snapshot = self.snapshot_for_readd(record, operation).await?;
        self.delete_for_readd(record, operation).await?;
        let (trackers, torrent_bytes) = match new_bytes {
            Some(bytes) => (Vec::new(), bytes),
            None => (
                new_trackers.unwrap_or_else(|| snapshot.old_trackers.clone()),
                record.torrent_bytes.clone(),
            ),
        };
        match self
            .add_after_readd(
                record,
                &snapshot,
                trackers,
                torrent_bytes,
                rate_limits,
                operation,
            )
            .await
        {
            Ok(new_record) => Ok(new_record),
            Err(error) => {
                let restore_limits = *record
                    .rate_limits
                    .read()
                    .map_err(|_| EngineError::Backend { operation })?;
                if let Ok(restored) = self
                    .add_after_readd(
                        record,
                        &snapshot,
                        snapshot.old_trackers.clone(),
                        record.torrent_bytes.clone(),
                        restore_limits,
                        operation,
                    )
                    .await
                {
                    tracing::warn!(
                        operation = operation.as_str(),
                        rule = "readd_restored",
                        "re-add failed; previous torrent options restored"
                    );
                    drop(restored);
                }
                Err(error)
            }
        }
    }

    async fn add_prepared(
        &self,
        prepared: PreparedTorrent,
        operation: EngineOperation,
    ) -> Result<TorrentSummary, EngineError> {
        self.ensure_running(operation)?;
        let PreparedTorrent {
            info_hash,
            name,
            files,
            torrent_bytes,
            output_folder,
            output_folder_string,
            selection,
            file_priorities,
            trackers,
            paused,
            initial_peers,
            piece_length,
            total_pieces,
            rate_limits,
        } = prepared;

        let mut add_options = AddTorrentOptions {
            paused,
            only_files: selection,
            overwrite: true,
            output_folder: Some(output_folder_string),
            initial_peers,
            ratelimits: rate_limits.to_backend(),
            ..Default::default()
        };
        #[cfg(any(test, feature = "testing"))]
        {
            add_options.force_tracker_interval = self.force_tracker_interval;
        }
        apply_file_priorities(&mut add_options, file_priorities.as_deref());
        if !trackers.is_empty() {
            add_options.trackers = Some(trackers);
        }

        let session = Arc::clone(&self.session);
        let add = AddTorrent::from_bytes(torrent_bytes.clone());
        let response = self
            .bounded(operation, ADD_TIMEOUT, async move {
                session
                    .add_torrent(add, Some(add_options))
                    .await
                    .map_err(|_| EngineError::Backend { operation })
            })
            .await?;

        let handle = match response {
            AddTorrentResponse::Added(_, handle) => handle,
            AddTorrentResponse::AlreadyManaged(_, _) => {
                return Err(EngineError::TorrentExists { info_hash });
            }
            AddTorrentResponse::ListOnly(_) => {
                return Err(EngineError::Backend { operation });
            }
        };
        let actual_output_folder = handle.output_folder().to_path_buf();
        if actual_output_folder != output_folder {
            tracing::warn!(
                operation = operation.as_str(),
                "backend output folder differed from the validated target"
            );
        }
        let record = Arc::new(TorrentRecord {
            handle,
            info_hash,
            name: name.clone(),
            output_folder: actual_output_folder,
            files,
            torrent_bytes,
            piece_length,
            total_pieces,
            rate_limits: RwLock::new(rate_limits),
            uploaded_base: AtomicU64::new(0),
            session_harvested: AtomicU64::new(0),
            downloaded_base: AtomicU64::new(0),
            downloaded_session_harvested: AtomicU64::new(0),
            peer_rates: Mutex::new(BTreeMap::new()),
            resume_token: AtomicU64::new(0),
        });
        let summary = summary_for_record(&record, &self.api);
        {
            let mut records = self
                .records
                .write()
                .map_err(|_| EngineError::Backend { operation })?;
            if records.contains_key(&info_hash) {
                return Err(EngineError::TorrentExists { info_hash });
            }
            records.insert(info_hash, Arc::clone(&record));
        }
        let _ = self.events.send(EngineEvent::MetadataResolved {
            info_hash,
            name,
            files: summary.files.clone(),
        });
        Ok(summary)
    }
}

#[async_trait]
impl TorrentEngine for LibrqbitEngine {
    fn listen_addr(&self) -> Option<SocketAddr> {
        self.session.listen_addr()
    }

    fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events.subscribe()
    }

    async fn preview(
        &self,
        source: TorrentSource,
        options: PreviewOptions,
    ) -> Result<TorrentPreview, EngineError> {
        let operation = EngineOperation::Preview;
        self.ensure_running(operation)?;
        options.validate()?;
        let trackers = validate_trackers(&options.trackers)?;
        let add_options = options.to_add_options();
        let prepared = match source {
            TorrentSource::TorrentFile(bytes) => prepare_from_torrent_bytes(
                Bytes::from(bytes),
                None,
                None,
                &add_options,
                &trackers,
                &self.download_root,
            )?,
            TorrentSource::Url(raw) => {
                let url = validate_torrent_url(&raw)?;
                let bytes = self.fetch_torrent_bytes(&url).await?;
                prepare_from_torrent_bytes(
                    bytes,
                    None,
                    None,
                    &add_options,
                    &trackers,
                    &self.download_root,
                )?
            }
            TorrentSource::Magnet(link) => {
                let info_hash = link.info_hash();
                let (bytes, _seen_peers) = self
                    .resolve_magnet_metadata(&link, &trackers, operation)
                    .await?;
                prepare_from_torrent_bytes(
                    bytes,
                    Some(info_hash),
                    link.display_name(),
                    &add_options,
                    &trackers,
                    &self.download_root,
                )?
            }
        };
        Ok(preview_from_prepared(prepared))
    }

    async fn add(
        &self,
        source: TorrentSource,
        options: AddOptions,
    ) -> Result<TorrentSummary, EngineError> {
        let operation = EngineOperation::AddTorrent;
        self.ensure_running(operation)?;
        options.validate()?;
        let option_trackers = options.validated_trackers()?;

        match source {
            TorrentSource::TorrentFile(bytes) => {
                let prepared = prepare_from_torrent_bytes(
                    Bytes::from(bytes),
                    None,
                    None,
                    &options,
                    &option_trackers,
                    &self.download_root,
                )?;
                self.add_prepared(prepared, operation).await
            }
            TorrentSource::Url(raw) => {
                let url = validate_torrent_url(&raw)?;
                let bytes = self.fetch_torrent_bytes(&url).await?;
                let prepared = prepare_from_torrent_bytes(
                    bytes,
                    None,
                    None,
                    &options,
                    &option_trackers,
                    &self.download_root,
                )?;
                self.add_prepared(prepared, EngineOperation::AddUrl).await
            }
            TorrentSource::Magnet(link) => self.add_magnet(link, &options, &option_trackers).await,
        }
    }

    async fn pause(&self, info_hash: InfoHash) -> Result<(), EngineError> {
        let operation = EngineOperation::Pause;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        record.resume_token.fetch_add(1, Ordering::AcqRel);
        if matches!(
            record.handle.stats().state,
            TorrentStatsState::Paused | TorrentStatsState::Error
        ) {
            // A paused or errored torrent is already stopped. Treating pause as
            // a no-op lets the core release a failed torrent's queue slot
            // without turning the bookkeeping pause into another backend error.
            return Ok(());
        }
        record.harvest_live_totals();
        let session = Arc::clone(&self.session);
        let handle = Arc::clone(&record.handle);
        self.bounded(operation, ADD_TIMEOUT, async move {
            session
                .pause(&handle)
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await
    }

    async fn resume(&self, info_hash: InfoHash) -> Result<(), EngineError> {
        let operation = EngineOperation::Resume;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        let token = record
            .resume_token
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let handle = Arc::clone(&record.handle);
        match handle.stats().state {
            TorrentStatsState::Live => Ok(()),
            TorrentStatsState::Initializing { .. } => {
                record.reset_session_harvested();
                // librqbit's `Session::unpause` calls `ManagedTorrent::start`,
                // which drops the fresh peer stream (and with it tracker
                // comms) while the initial check is still running, leaving the
                // torrent paused forever. Defer the unpause until initialization
                // settles; the resume token lets a later pause or removal
                // cancel it.
                let session = Arc::clone(&self.session);
                let shutdown = self.shutdown_token.clone();
                tokio::spawn(async move {
                    let initialized = tokio::select! {
                        biased;
                        () = shutdown.cancelled() => return,
                        result = handle.wait_until_initialized() => result,
                    };
                    if initialized.is_err()
                        || record.resume_token.load(Ordering::Acquire) != token
                        || matches!(handle.stats().state, TorrentStatsState::Live)
                    {
                        return;
                    }
                    if session.unpause(&handle).await.is_err() {
                        tracing::warn!(
                            operation = "resume",
                            "deferred unpause after initialization failed"
                        );
                    }
                });
                Ok(())
            }
            _ => {
                record.reset_session_harvested();
                let session = Arc::clone(&self.session);
                self.bounded(operation, ADD_TIMEOUT, async move {
                    session
                        .unpause(&handle)
                        .await
                        .map_err(|_| EngineError::Backend { operation })
                })
                .await
            }
        }
    }

    async fn remove(&self, info_hash: InfoHash, delete_files: bool) -> Result<(), EngineError> {
        let operation = EngineOperation::Remove;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        record.resume_token.fetch_add(1, Ordering::AcqRel);
        let session = Arc::clone(&self.session);
        let handle = Arc::clone(&record.handle);
        self.bounded(operation, ADD_TIMEOUT, async move {
            session
                .delete(torrent_ref(&handle), delete_files)
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await?;
        let removed = {
            let mut records = self
                .records
                .write()
                .map_err(|_| EngineError::Backend { operation })?;
            records.remove(&info_hash)
        };
        if removed.is_none() {
            return Err(EngineError::TorrentNotFound { info_hash });
        }
        Ok(())
    }

    async fn set_file_selection(
        &self,
        info_hash: InfoHash,
        selection: FileSelection,
    ) -> Result<(), EngineError> {
        let operation = EngineOperation::SetFileSelection;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        let validated = selection.validate(record.files.len())?;
        let only_files: HashSet<usize> = match validated {
            Some(indices) => indices.into_iter().collect(),
            None => (0..record.files.len()).collect(),
        };
        let session = Arc::clone(&self.session);
        let handle = Arc::clone(&record.handle);
        self.bounded(operation, ADD_TIMEOUT, async move {
            session
                .update_only_files(&handle, &only_files)
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await
    }

    async fn set_file_priorities(
        &self,
        info_hash: InfoHash,
        priorities: Vec<FilePriority>,
    ) -> Result<(), EngineError> {
        let operation = EngineOperation::SetFilePriorities;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        if priorities.len() != record.files.len() {
            return Err(EngineError::InvalidSelection {
                rule: "priority_count",
            });
        }
        let backend: Vec<BackendFilePriority> =
            priorities.into_iter().map(to_backend_priority).collect();
        let warm_handle = Arc::clone(&record.handle);
        self.bounded(operation, ADD_TIMEOUT, async move {
            warm_handle
                .wait_until_initialized()
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await?;
        let session = Arc::clone(&self.session);
        let handle = Arc::clone(&record.handle);
        self.bounded(operation, ADD_TIMEOUT, async move {
            session
                .update_file_priorities(&handle, &backend)
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await
    }

    #[allow(clippy::too_many_lines)]
    async fn force_recheck(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError> {
        let operation = EngineOperation::ForceRecheck;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        record.resume_token.fetch_add(1, Ordering::AcqRel);
        record.harvest_live_totals();

        let warm_handle = Arc::clone(&record.handle);
        self.bounded(operation, FORCE_RECHECK_INIT_TIMEOUT, async move {
            warm_handle
                .wait_until_initialized()
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await?;

        let paused = record.handle.is_paused();
        let only_files = record.handle.only_files();
        let file_priorities = record.handle.file_priorities();
        let mut trackers: Vec<String> = record
            .handle
            .shared()
            .trackers
            .iter()
            .map(ToString::to_string)
            .collect();
        trackers.sort();
        let output_folder_string = record
            .output_folder
            .to_str()
            .ok_or(EngineError::InvalidOutputFolder {
                rule: "invalid_root",
            })?
            .to_owned();
        let current_limits = *record
            .rate_limits
            .read()
            .map_err(|_| EngineError::Backend { operation })?;

        let session = Arc::clone(&self.session);
        let delete_session = Arc::clone(&self.session);
        let old_handle = Arc::clone(&record.handle);
        self.bounded(operation, ADD_TIMEOUT, async move {
            delete_session
                .delete(torrent_ref(&old_handle), false)
                .await
                .map_err(|_| EngineError::Backend { operation })
        })
        .await?;
        {
            let mut records = self
                .records
                .write()
                .map_err(|_| EngineError::Backend { operation })?;
            records.remove(&info_hash);
        }

        let mut add_options = AddTorrentOptions {
            paused,
            only_files,
            overwrite: true,
            output_folder: Some(output_folder_string),
            ratelimits: current_limits.to_backend(),
            ..Default::default()
        };
        if !file_priorities.is_empty() {
            add_options.file_priorities = Some(file_priorities);
        }
        if !trackers.is_empty() {
            add_options.trackers = Some(trackers);
        }
        let torrent_bytes = record.torrent_bytes.clone();
        let add = AddTorrent::from_bytes(torrent_bytes.clone());
        let response = self
            .bounded(operation, ADD_TIMEOUT, async move {
                session
                    .add_torrent(add, Some(add_options))
                    .await
                    .map_err(|_| EngineError::Backend { operation })
            })
            .await?;
        let new_handle = match response {
            AddTorrentResponse::Added(_, handle) => handle,
            AddTorrentResponse::AlreadyManaged(_, _) => {
                return Err(EngineError::TorrentExists { info_hash });
            }
            AddTorrentResponse::ListOnly(_) => {
                return Err(EngineError::Backend { operation });
            }
        };
        let new_record = Arc::new(TorrentRecord {
            output_folder: new_handle.output_folder().to_path_buf(),
            handle: new_handle,
            info_hash,
            name: record.name.clone(),
            files: record.files.clone(),
            torrent_bytes,
            piece_length: record.piece_length,
            total_pieces: record.total_pieces,
            rate_limits: RwLock::new(current_limits),
            uploaded_base: AtomicU64::new(record.uploaded_base.load(Ordering::Acquire)),
            session_harvested: AtomicU64::new(0),
            downloaded_base: AtomicU64::new(record.downloaded_base.load(Ordering::Acquire)),
            downloaded_session_harvested: AtomicU64::new(0),
            peer_rates: Mutex::new(BTreeMap::new()),
            resume_token: AtomicU64::new(0),
        });
        let summary = summary_for_record(&new_record, &self.api);
        {
            let mut records = self
                .records
                .write()
                .map_err(|_| EngineError::Backend { operation })?;
            records.insert(info_hash, new_record);
        }
        Ok(summary)
    }

    async fn open_stream(
        &self,
        info_hash: InfoHash,
        file: FileIndex,
    ) -> Result<TorrentStream, EngineError> {
        let operation = EngineOperation::OpenStream;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        if file.as_usize() >= record.files.len() {
            return Err(EngineError::InvalidFile {
                rule: "out_of_range",
            });
        }
        let file_name = record
            .files
            .get(file.as_usize())
            .map(|entry| entry.path.as_str().to_owned())
            .ok_or(EngineError::InvalidFile {
                rule: "out_of_range",
            })?;
        let options = librqbit::StreamOptions {
            tail_index: has_tail_index_extension(&file_name),
            ..librqbit::StreamOptions::default()
        };
        let api = self.api.clone();
        let handle = Arc::clone(&record.handle);
        let stream = self
            .bounded(operation, OPEN_STREAM_TIMEOUT, async move {
                api.api_stream_with_options(torrent_ref(&handle), file.as_usize(), options)
                    .await
                    .map_err(|_| EngineError::Backend { operation })
            })
            .await?;
        Ok(TorrentStream::new(stream))
    }

    async fn shutdown(&self) -> Result<(), EngineError> {
        if self.shutdown_started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.shutdown_token.cancel();
        self.session.stop().await;
        tracing::debug!(
            operation = EngineOperation::Shutdown.as_str(),
            "torrent engine stopped"
        );
        Ok(())
    }

    fn list(&self) -> Result<Vec<TorrentSummary>, EngineError> {
        let records = self.records.read().map_err(|_| EngineError::Backend {
            operation: EngineOperation::List,
        })?;
        Ok(records
            .values()
            .map(|record| summary_for_record(record, &self.api))
            .collect())
    }

    fn summary(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError> {
        let record = self.record(info_hash, EngineOperation::Summary)?;
        Ok(summary_for_record(&record, &self.api))
    }

    fn stats(&self, info_hash: InfoHash) -> Result<TorrentStats, EngineError> {
        let record = self.record(info_hash, EngineOperation::Stats)?;
        Ok(stats_from_record(&record, &self.api))
    }

    fn peers(&self, info_hash: InfoHash) -> Result<Vec<PeerSnapshot>, EngineError> {
        let operation = EngineOperation::Peers;
        let record = self.record(info_hash, operation)?;
        if record.handle.live().is_none() {
            return Ok(Vec::new());
        }
        let snapshot = self
            .api
            .api_peer_stats(torrent_ref(&record.handle), PeerStatsFilter::default())
            .map_err(|_| EngineError::Backend { operation })?;
        let now = Instant::now();
        let mut samples = record
            .peer_rates
            .lock()
            .map_err(|_| EngineError::Backend { operation })?;
        let mut peers = Vec::new();
        let mut seen = HashSet::new();
        for (address, peer) in snapshot.peers {
            let Some(state) = map_peer_state(peer.state) else {
                continue;
            };
            let connection = peer.conn_kind.as_ref().and_then(|kind| {
                match kind.to_string().to_ascii_lowercase().as_str() {
                    "tcp" => Some(PeerConnectionKind::Tcp),
                    "utp" => Some(PeerConnectionKind::Utp),
                    "socks" => Some(PeerConnectionKind::Socks),
                    _ => None,
                }
            });
            let sample = sample_peer_rates(
                samples.get(&address).copied(),
                peer.counters.fetched_bytes,
                peer.counters.uploaded_bytes,
                now,
            );
            samples.insert(address.clone(), sample);
            seen.insert(address.clone());
            peers.push(PeerSnapshot {
                address,
                client_name: peer.client_name,
                connection,
                state,
                downloaded_bytes: DomainBytes::new(peer.counters.fetched_bytes),
                uploaded_bytes: DomainBytes::new(peer.counters.uploaded_bytes),
                errors: peer.counters.errors,
                incoming: peer.incoming,
                seeder: peer.seeder,
                pieces_have: peer.pieces_have,
                pieces_total: peer.pieces_total,
                am_choking: peer.am_choking,
                am_interested: peer.am_interested,
                peer_choking: peer.peer_choking,
                peer_interested: peer.peer_interested,
                download_speed_bps: Rate::new(sample.download_bps),
                upload_speed_bps: Rate::new(sample.upload_bps),
            });
        }
        samples.retain(|address, _| seen.contains(address));
        drop(samples);
        peers.sort_by(|left, right| left.address.cmp(&right.address));
        Ok(peers)
    }

    fn trackers(&self, info_hash: InfoHash) -> Result<Vec<String>, EngineError> {
        let operation = EngineOperation::Trackers;
        let record = self.record(info_hash, operation)?;
        let mut trackers: Vec<String> = record
            .handle
            .shared()
            .trackers
            .iter()
            .map(ToString::to_string)
            .collect();
        trackers.sort();
        trackers.dedup();
        Ok(trackers)
    }

    fn tracker_statuses(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<TrackerStatusSnapshot>, EngineError> {
        let operation = EngineOperation::Trackers;
        let record = self.record(info_hash, operation)?;
        Ok(record
            .handle
            .shared()
            .tracker_statuses
            .snapshot()
            .into_iter()
            .map(|status| TrackerStatusSnapshot {
                url: status.url,
                state: match status.state {
                    BackendTrackerAnnounceState::Disabled => TrackerAnnounceState::Disabled,
                    BackendTrackerAnnounceState::Announcing => TrackerAnnounceState::Announcing,
                    BackendTrackerAnnounceState::Working => TrackerAnnounceState::Working,
                    BackendTrackerAnnounceState::Error => TrackerAnnounceState::Error,
                },
                message: status.message,
                updated_at_ms: status.updated_at_ms,
            })
            .collect())
    }

    async fn set_trackers(
        &self,
        info_hash: InfoHash,
        trackers: Vec<String>,
    ) -> Result<(), EngineError> {
        let operation = EngineOperation::SetTrackers;
        self.ensure_running(operation)?;
        let normalized = validate_trackers(&trackers)?;
        let record = self.record(info_hash, operation)?;
        let mut existing: Vec<String> = record
            .handle
            .shared()
            .trackers
            .iter()
            .map(ToString::to_string)
            .collect();
        existing.sort();
        existing.dedup();
        let mut wanted = normalized.clone();
        wanted.sort();
        wanted.dedup();
        if existing == wanted {
            return Ok(());
        }
        let limits = *record
            .rate_limits
            .read()
            .map_err(|_| EngineError::Backend { operation })?;
        let rewritten = crate::tracker_edit::rewrite_trackers(&record.torrent_bytes, &normalized)
            .map_err(|()| EngineError::Backend { operation })?;
        self.readd(
            &record,
            operation,
            None,
            Some(Bytes::from(rewritten)),
            limits,
        )
        .await?;
        Ok(())
    }

    fn piece_map(&self, info_hash: InfoHash) -> Result<PieceMap, EngineError> {
        let operation = EngineOperation::PieceMap;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        let total_pieces = record.total_pieces;
        let mut pieces = vec![0u8; usize::try_from(total_pieces).unwrap_or(0)];
        if let Ok((haves, _len)) = self.api.api_dump_haves(torrent_ref(&record.handle)) {
            let raw = haves.as_raw_slice();
            for (index, slot) in pieces.iter_mut().enumerate() {
                let byte = raw.get(index / 8).copied().unwrap_or(0);
                let mask = 0x80_u8 >> (index % 8);
                if byte & mask != 0 {
                    *slot = 1;
                }
            }
        }
        let mut availability = vec![0u32; usize::try_from(total_pieces).unwrap_or(0)];
        if let Some(live) = record.handle.piece_availability() {
            for (slot, count) in availability.iter_mut().zip(live) {
                *slot = count;
            }
        }
        Ok(PieceMap {
            piece_length: record.piece_length,
            total_pieces,
            pieces,
            availability,
        })
    }

    fn web_seeds(&self, info_hash: InfoHash) -> Result<Vec<WebSeedSnapshot>, EngineError> {
        let operation = EngineOperation::WebSeeds;
        let record = self.record(info_hash, operation)?;
        Ok(record
            .handle
            .web_seeds()
            .into_iter()
            .map(|seed| WebSeedSnapshot {
                url: seed.url,
                state: match seed.state {
                    BackendWebSeedState::Idle => WebSeedState::Idle,
                    BackendWebSeedState::Downloading => WebSeedState::Downloading,
                    BackendWebSeedState::BackingOff => WebSeedState::BackingOff,
                    BackendWebSeedState::Disabled => WebSeedState::Disabled,
                },
                downloaded_bytes: DomainBytes::new(seed.downloaded_bytes),
            })
            .collect())
    }

    async fn set_torrent_rate_limits(
        &self,
        info_hash: InfoHash,
        limits: RateLimits,
    ) -> Result<(), EngineError> {
        let operation = EngineOperation::SetTorrentRateLimits;
        self.ensure_running(operation)?;
        limits.validate()?;
        let record = self.record(info_hash, operation)?;
        let mut stored = record
            .rate_limits
            .write()
            .map_err(|_| EngineError::Backend { operation })?;
        if *stored == limits {
            return Ok(());
        }
        record.handle.set_ratelimits(limits.to_backend());
        *stored = limits;
        Ok(())
    }

    async fn create_torrent(
        &self,
        request: CreateTorrentRequest,
    ) -> Result<CreatedTorrent, EngineError> {
        let operation = EngineOperation::CreateTorrent;
        self.ensure_running(operation)?;
        validate_create_torrent_request(&request)?;
        let trackers = validate_trackers(&request.trackers)?;
        let source_path = request.path.clone();
        let name = request.name.clone();
        let piece_length = request.piece_length;
        let creator_trackers = trackers.clone();
        let result = self
            .bounded(operation, CREATE_TORRENT_TIMEOUT, async move {
                let spawner = BlockingSpawner::new(2);
                create_torrent(
                    &source_path,
                    CreateTorrentOptions {
                        name: name.as_deref(),
                        trackers: creator_trackers,
                        piece_length,
                        private: request.private,
                    },
                    &spawner,
                )
                .await
                .map_err(|_| EngineError::Backend { operation })
            })
            .await?;
        let bytes = result
            .as_bytes()
            .map_err(|_| EngineError::Backend { operation })?;
        let bytes_vec = bytes.to_vec();
        let add_options = AddOptions::default();
        let parsed = prepare_from_torrent_bytes(
            bytes,
            None,
            request.name.as_deref(),
            &add_options,
            &trackers,
            &self.download_root,
        )?;
        let total = parsed
            .files
            .iter()
            .fold(0u64, |acc, file| acc.saturating_add(file.length.get()));
        let magnet = build_magnet_uri(parsed.info_hash, &parsed.trackers);
        let output_path = request.output_path;
        tokio::fs::write(&output_path, &bytes_vec)
            .await
            .map_err(|_| EngineError::Io { operation })?;
        Ok(CreatedTorrent {
            info_hash: parsed.info_hash,
            name: parsed.name,
            total_bytes: DomainBytes::new(total),
            file_count: parsed.files.len(),
            output_path,
            bytes: bytes_vec,
            magnet,
        })
    }

    fn set_rate_limits(&self, limits: RateLimits) -> Result<(), EngineError> {
        self.ensure_running(EngineOperation::SetRateLimits)?;
        limits.validate()?;
        let backend = limits.to_backend();
        self.session
            .ratelimits
            .set_download_bps(backend.download_bps);
        self.session.ratelimits.set_upload_bps(backend.upload_bps);
        Ok(())
    }
}

/// Captured options used when a torrent is re-added to the backend.
struct ReaddSnapshot {
    paused: bool,
    only_files: Option<Vec<usize>>,
    file_priorities: Vec<BackendFilePriority>,
    output_folder_string: String,
    old_trackers: Vec<String>,
}

/// Returns whether a file extension commonly stores its container index at
/// the end of the file (`moov` for MP4-family, `cues` for Matroska/WebM).
fn has_tail_index_extension(path: &str) -> bool {
    let Some(extension) = Path::new(path).extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "mp4" | "m4v" | "mov" | "mkv" | "webm"
    )
}

fn validate_create_torrent_request(request: &CreateTorrentRequest) -> Result<(), EngineError> {
    validate_directory(&request.path).map_err(|()| EngineError::InvalidConfig {
        field: "path",
        rule: "invalid_root",
    })?;
    let Some(file_name) = request.output_path.file_name() else {
        return Err(EngineError::InvalidConfig {
            field: "output_path",
            rule: "missing_file_name",
        });
    };
    if file_name.is_empty() || request.output_path.to_str().is_none() {
        return Err(EngineError::InvalidConfig {
            field: "output_path",
            rule: "missing_file_name",
        });
    }
    let Some(parent) = request.output_path.parent() else {
        return Err(EngineError::InvalidConfig {
            field: "output_path",
            rule: "invalid_root",
        });
    };
    if !request.output_path.is_absolute() || parent.as_os_str().is_empty() {
        return Err(EngineError::InvalidConfig {
            field: "output_path",
            rule: "invalid_root",
        });
    }
    if !parent.is_dir() {
        return Err(EngineError::InvalidConfig {
            field: "output_path",
            rule: "parent_missing",
        });
    }
    if let Some(name) = &request.name {
        let valid_chars = !name.is_empty()
            && name.chars().count() <= 1_024
            && !name.chars().any(char::is_control)
            && name.trim() == name;
        if !valid_chars {
            return Err(EngineError::InvalidConfig {
                field: "name",
                rule: "invalid_name",
            });
        }
        if let Ok(path) = sanitize_path(name)
            && path.components().len() == 1
        {
            // Safe single component.
        } else {
            return Err(EngineError::InvalidConfig {
                field: "name",
                rule: "unsafe_path",
            });
        }
    }
    if let Some(piece_length) = request.piece_length {
        let in_range = (MIN_CREATE_PIECE_LENGTH..=MAX_CREATE_PIECE_LENGTH).contains(&piece_length);
        if !in_range || !piece_length.is_power_of_two() {
            return Err(EngineError::InvalidConfig {
                field: "piece_length",
                rule: "out_of_range",
            });
        }
    }
    Ok(())
}

fn build_magnet_uri(info_hash: InfoHash, trackers: &[String]) -> String {
    let mut uri = format!("magnet:?xt=urn:btih:{}", info_hash.to_hex());
    for tracker in trackers {
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("tr", tracker)
            .finish();
        uri.push('&');
        uri.push_str(&encoded);
    }
    uri
}

fn preview_from_prepared(prepared: PreparedTorrent) -> TorrentPreview {
    let total = prepared
        .files
        .iter()
        .fold(0u64, |acc, file| acc.saturating_add(file.length.get()));
    TorrentPreview {
        info_hash: prepared.info_hash,
        name: prepared.name,
        output_folder: prepared.output_folder,
        files: prepared.files,
        total_bytes: DomainBytes::new(total),
        trackers: prepared.trackers,
    }
}

fn is_torrent_content_type(headers: &reqwest::header::HeaderMap) -> bool {
    let Some(value) = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let media_type = value.split(';').next().unwrap_or_default().trim();
    media_type.eq_ignore_ascii_case("application/x-bittorrent")
        || media_type.eq_ignore_ascii_case("application/octet-stream")
}

fn build_session_options(
    config: &EngineConfig,
    shutdown_token: &CancellationToken,
    web_seed_http_client: Option<reqwest::Client>,
    allow_private_network: bool,
) -> SessionOptions {
    // A configured proxy fails closed: the listener (TCP, uTP, and UPnP), DHT,
    // local service discovery, and UDP trackers are disabled because none of
    // them can be carried over the SOCKS5 TCP proxy. The vendor session also
    // rejects any proxy configuration that enables them.
    let proxied = config.proxy_url.is_some();
    let dht = if config.enable_dht && !proxied {
        let persistence = config
            .persistence_dir
            .as_ref()
            .map(|dir| DhtPersistenceConfig {
                dump_interval: None,
                config_filename: Some(dir.join("dht.json")),
            });
        Some(DhtSessionConfig {
            bootstrap_addrs: None,
            port: None,
            persistence,
        })
    } else {
        None
    };
    let listen = if proxied {
        None
    } else {
        let listener_mode = match config.listen_mode {
            ListenMode::TcpOnly => ListenerMode::TcpOnly,
            ListenMode::TcpAndUtp => ListenerMode::TcpAndUtp,
        };
        Some(ListenerOptions {
            mode: listener_mode,
            listen_addr: config.listen_addr,
            enable_upnp_port_forwarding: config.enable_upnp,
            max_pending_incoming_handshake_checks: config.max_pending_incoming_handshake_checks,
            ..Default::default()
        })
    };
    let persistence = config
        .persistence_dir
        .as_ref()
        .map(|dir| SessionPersistenceConfig::Json {
            folder: Some(dir.clone()),
        });
    let connect = config
        .proxy_url
        .as_ref()
        .map(|proxy_url| ConnectionOptions {
            proxy_url: Some(proxy_url.clone()),
            ..Default::default()
        });
    SessionOptions {
        dht,
        bind_device_name: config.bind_device_name.clone(),
        disable_trackers: !config.enable_trackers,
        fastresume: true,
        persistence,
        listen,
        connect,
        cancellation_token: Some(shutdown_token.clone()),
        ratelimits: config.rate_limits.to_backend(),
        disable_local_service_discovery: proxied || !config.enable_local_discovery,
        web_seed_http_client,
        web_seed_allow_private_hosts: allow_private_network,
        ..Default::default()
    }
}

fn restore_records(
    session: &Arc<Session>,
) -> Result<BTreeMap<InfoHash, Arc<TorrentRecord>>, EngineError> {
    let handles: Vec<Arc<ManagedTorrent>> = session.with_torrents(|torrents| {
        torrents
            .map(|(_id, handle)| Arc::clone(handle))
            .collect::<Vec<_>>()
    });
    let mut records = BTreeMap::new();
    for handle in handles {
        let (info, torrent_bytes) = handle
            .with_metadata(|metadata| (metadata.info.clone(), metadata.torrent_bytes.clone()))
            .map_err(|_| EngineError::Backend {
                operation: EngineOperation::Start,
            })?;
        let info_hash = InfoHash::from_bytes(handle.shared().info_hash.0);
        let parsed = parse_files(&info)?;
        let only_files = handle.only_files();
        let priorities = handle.file_priorities();
        let files = files_for_selection(&parsed.files, only_files.as_deref(), &priorities);
        let name = display_name(&info, &parsed.files, handle.name().as_deref());
        let output_folder = handle.output_folder().to_path_buf();
        let piece_length = info.info().piece_length;
        let total_pieces =
            u32::try_from(info.info().pieces.as_ref().len() / 20).unwrap_or(u32::MAX);
        records.insert(
            info_hash,
            Arc::new(TorrentRecord {
                handle,
                info_hash,
                name,
                output_folder,
                files,
                torrent_bytes,
                piece_length,
                total_pieces,
                rate_limits: RwLock::new(RateLimits::UNLIMITED),
                uploaded_base: AtomicU64::new(0),
                session_harvested: AtomicU64::new(0),
                downloaded_base: AtomicU64::new(0),
                downloaded_session_harvested: AtomicU64::new(0),
                peer_rates: Mutex::new(BTreeMap::new()),
                resume_token: AtomicU64::new(0),
            }),
        );
    }
    Ok(records)
}

fn prepare_from_torrent_bytes(
    bytes: Bytes,
    expected_hash: Option<InfoHash>,
    name_hint: Option<&str>,
    options: &AddOptions,
    option_trackers: &[String],
    download_root: &Path,
) -> Result<PreparedTorrent, EngineError> {
    if bytes.is_empty() {
        return Err(EngineError::InvalidTorrent { rule: "empty" });
    }
    if bytes.len() > MAX_TORRENT_METADATA_BYTES {
        return Err(EngineError::InvalidTorrent { rule: "too_large" });
    }
    let parsed =
        torrent_from_bytes(&bytes).map_err(|_| EngineError::InvalidTorrent { rule: "decode" })?;
    let info_hash = InfoHash::from_bytes(parsed.info_hash.0);
    if let Some(expected) = expected_hash
        && info_hash != expected
    {
        return Err(EngineError::MetadataUnavailable {
            info_hash: expected,
        });
    }
    // Embedded announce URLs come from untrusted metadata, so apply the same
    // scheme, port, length, character, and credential rules as caller-supplied
    // trackers; invalid entries are ignored instead of failing the torrent.
    let mut torrent_trackers = Vec::new();
    for raw in parsed.iter_announce() {
        if let Ok(tracker) = std::str::from_utf8(raw.as_ref())
            && let Ok(normalized) = validate_trackers(&[tracker.to_owned()])
        {
            torrent_trackers.extend(normalized);
        }
    }
    let info = parsed.info.data.clone_to_owned(None);
    drop(parsed);

    let validated = validate_metadata(info)?;
    let parsed_files = parse_files(&validated)?;
    let file_count = parsed_files.files.len();
    let selection = match &options.file_priorities {
        Some(priorities) => {
            if priorities.len() != file_count {
                return Err(EngineError::InvalidSelection {
                    rule: "priority_count",
                });
            }
            let selected: Vec<usize> = priorities
                .iter()
                .enumerate()
                .filter_map(|(index, priority)| priority.is_selected().then_some(index))
                .collect();
            (selected.len() != file_count).then_some(selected)
        }
        None => options.file_selection.validate(file_count)?,
    };
    let name = display_name(&validated, &parsed_files.files, name_hint);

    let output_folder = resolve_output_folder(
        &validated,
        &parsed_files.files,
        name_hint,
        options,
        download_root,
    )?;
    validate_download_targets(&output_folder, &parsed_files)?;
    let output_folder_string = output_folder
        .to_str()
        .ok_or(EngineError::InvalidOutputFolder {
            rule: "invalid_root",
        })?
        .to_owned();

    let mut trackers: Vec<String> = Vec::new();
    for tracker in torrent_trackers
        .into_iter()
        .chain(option_trackers.iter().cloned())
    {
        if !trackers.iter().any(|existing| existing == &tracker) {
            trackers.push(tracker);
        }
    }

    let piece_length = validated.info().piece_length;
    let total_pieces =
        u32::try_from(validated.info().pieces.as_ref().len() / 20).unwrap_or(u32::MAX);

    Ok(PreparedTorrent {
        info_hash,
        name,
        files: parsed_files.files,
        torrent_bytes: bytes,
        output_folder,
        output_folder_string,
        selection,
        file_priorities: options.file_priorities.clone(),
        trackers,
        paused: options.paused,
        initial_peers: None,
        piece_length,
        total_pieces,
        rate_limits: options.rate_limits,
    })
}

fn validate_metadata(
    info: TorrentMetaV1Info<ByteBufOwned>,
) -> Result<ValidatedTorrentMetaV1Info<ByteBufOwned>, EngineError> {
    info.validate()
        .map_err(|error| classify_validation_error(&error.to_string()))
}

fn classify_validation_error(message: &str) -> EngineError {
    let lower = message.to_ascii_lowercase();
    if lower.contains("path traversal") {
        return EngineError::UnsafePath {
            rule: "parent_traversal",
        };
    }
    if lower.contains("suspicious separator") {
        return EngineError::UnsafePath { rule: "separator" };
    }
    if lower.contains("0 length") {
        return EngineError::InvalidTorrent {
            rule: "zero_length",
        };
    }
    if lower.contains("duplicate filenames") {
        return EngineError::InvalidTorrent {
            rule: "duplicate_filenames",
        };
    }
    if lower.contains("no files in torrent") {
        return EngineError::InvalidTorrent { rule: "no_files" };
    }
    if lower.contains("empty filename") || lower.contains("file with no name") {
        return EngineError::InvalidTorrent {
            rule: "empty_filename",
        };
    }
    if lower.contains("both in single and multi-file") {
        return EngineError::InvalidTorrent {
            rule: "invalid_mode",
        };
    }
    EngineError::InvalidTorrent {
        rule: "invalid_metadata",
    }
}

fn parse_files(
    info: &ValidatedTorrentMetaV1Info<ByteBufOwned>,
) -> Result<ParsedFiles, EngineError> {
    let mut files = Vec::new();
    let mut padding = Vec::new();
    for (index, details) in info.iter_file_details().enumerate() {
        let attrs = details.attrs();
        if attrs.symlink {
            return Err(EngineError::UnsafePath { rule: "symlink" });
        }
        let mut joined = String::new();
        for (component_index, raw) in details.filename.iter_components_bytes().enumerate() {
            let component = std::str::from_utf8(raw).map_err(|_| EngineError::UnsafePath {
                rule: "invalid_encoding",
            })?;
            if component_index > 0 {
                joined.push('/');
            }
            joined.push_str(component);
        }
        let path = sanitize_path(&joined)
            .map_err(|error| EngineError::UnsafePath { rule: error.rule() })?;
        let index_u32 = u32::try_from(index).map_err(|_| EngineError::InvalidTorrent {
            rule: "too_many_files",
        })?;
        files.push(TorrentFile {
            index: FileIndex::new(index_u32),
            path,
            length: DomainBytes::new(details.len),
            selected: true,
            priority: FilePriority::Normal,
        });
        padding.push(attrs.padding);
    }
    if files.is_empty() {
        return Err(EngineError::InvalidTorrent { rule: "no_files" });
    }
    Ok(ParsedFiles { files, padding })
}

fn display_name(
    info: &ValidatedTorrentMetaV1Info<ByteBufOwned>,
    files: &[TorrentFile],
    hint: Option<&str>,
) -> String {
    if let Some(name) = info.name() {
        return name.into_owned();
    }
    if let Some(hint) = hint
        && !hint.is_empty()
    {
        return hint.to_owned();
    }
    fallback_stem(files).unwrap_or_else(|| String::from("torrent"))
}

fn fallback_stem(files: &[TorrentFile]) -> Option<String> {
    let longest = files.iter().max_by_key(|file| file.length.get())?;
    let component = longest.path.components().last()?;
    let stem = Path::new(component).file_stem()?.to_str()?;
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_owned())
    }
}

fn resolve_output_folder(
    info: &ValidatedTorrentMetaV1Info<ByteBufOwned>,
    files: &[TorrentFile],
    hint: Option<&str>,
    options: &AddOptions,
    download_root: &Path,
) -> Result<PathBuf, EngineError> {
    if let Some(output_folder) = &options.output_folder {
        validate_directory(output_folder).map_err(|()| EngineError::InvalidOutputFolder {
            rule: "invalid_root",
        })?;
        return Ok(output_folder.clone());
    }

    let multi_file = info.info().files.is_some();
    if !multi_file {
        return Ok(download_root.to_path_buf());
    }

    let raw_name = info
        .name()
        .map(std::borrow::Cow::into_owned)
        .filter(|name| !name.is_empty())
        .or_else(|| hint.filter(|name| !name.is_empty()).map(ToOwned::to_owned))
        .or_else(|| fallback_stem(files))
        .ok_or(EngineError::UnsafePath {
            rule: "missing_name",
        })?;
    let safe_name =
        sanitize_path(&raw_name).map_err(|error| EngineError::UnsafePath { rule: error.rule() })?;
    if safe_name.components().len() != 1 {
        return Err(EngineError::UnsafePath {
            rule: "name_not_single_component",
        });
    }
    resolve_download_target(download_root, &safe_name)
        .map_err(|error| EngineError::UnsafePath { rule: error.rule() })?;
    Ok(download_root.join(safe_name.as_str()))
}

fn validate_download_targets(
    output_folder: &Path,
    parsed: &ParsedFiles,
) -> Result<(), EngineError> {
    for (file, is_padding) in parsed.files.iter().zip(parsed.padding.iter()) {
        if *is_padding {
            continue;
        }
        resolve_download_target(output_folder, &file.path)
            .map_err(|error| EngineError::UnsafePath { rule: error.rule() })?;
    }
    Ok(())
}

fn augmented_magnet_uri(link: &MagnetLink, extra_trackers: &[String]) -> String {
    let mut uri = link.to_uri();
    for tracker in extra_trackers {
        if link.trackers().iter().any(|existing| existing == tracker) {
            continue;
        }
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("tr", tracker)
            .finish();
        uri.push('&');
        uri.push_str(&encoded);
    }
    uri
}

fn torrent_ref(handle: &ManagedTorrent) -> TorrentIdOrHash {
    let id: TorrentIdOrHash = handle.id().into();
    id
}

fn map_backend_state(state: TorrentStatsState, finished: bool) -> TorrentState {
    match state {
        TorrentStatsState::Initializing { .. } => TorrentState::Checking,
        TorrentStatsState::Live if finished => TorrentState::Seeding,
        TorrentStatsState::Live => TorrentState::Downloading,
        TorrentStatsState::Paused => TorrentState::Paused,
        TorrentStatsState::Error => TorrentState::Failed,
    }
}

fn stats_from_record(record: &TorrentRecord, api: &Api) -> TorrentStats {
    let raw = record.handle.stats();
    let state = map_backend_state(raw.state, raw.finished);
    let (download_bps, upload_bps) = raw.live.as_ref().map_or((0, 0), |live| {
        (live.download_speed.as_bytes(), live.upload_speed.as_bytes())
    });
    // The backend only reports the selected total once a torrent is Live or
    // Paused; while initializing it reports the full metadata length. Compute
    // the selected total from the file selection so the contract holds in
    // every state.
    let only_files = record.handle.only_files();
    let total_bytes = record
        .files
        .iter()
        .filter(|file| match only_files.as_deref() {
            None => true,
            Some(indices) => indices.contains(&file.index.as_usize()),
        })
        .fold(0_u64, |total, file| total.saturating_add(file.length.get()));
    let progress_bytes = selected_progress_bytes(record, api, &raw, total_bytes);
    TorrentStats {
        state,
        total_bytes: DomainBytes::new(total_bytes),
        progress_bytes: DomainBytes::new(progress_bytes),
        downloaded_bytes: DomainBytes::new(record.total_downloaded_from(&raw)),
        uploaded_bytes: DomainBytes::new(record.total_uploaded_from(&raw)),
        download_speed_bps: Rate::new(download_bps),
        upload_speed_bps: Rate::new(upload_bps),
        finished: raw.finished,
    }
}

/// Counts verified bytes that belong to currently selected files.
///
/// librqbit reports progress per selected piece, and a piece that straddles
/// the boundary between a selected and a skipped file counts its skipped tail
/// too. Recompute progress from the have-piece bitfield per selected file so
/// it never exceeds [`TorrentStats::total_bytes`].
fn selected_progress_bytes(
    record: &TorrentRecord,
    api: &Api,
    raw: &librqbit::TorrentStats,
    total_bytes: u64,
) -> u64 {
    if raw.finished {
        return total_bytes;
    }
    if !matches!(
        raw.state,
        TorrentStatsState::Live | TorrentStatsState::Paused
    ) {
        return raw.progress_bytes.min(total_bytes);
    }
    let Ok((haves, _)) = api.api_dump_haves(torrent_ref(&record.handle)) else {
        return raw.progress_bytes.min(total_bytes);
    };
    let only_files = record.handle.only_files();
    let piece_length = u64::from(record.piece_length);
    if piece_length == 0 {
        return raw.progress_bytes.min(total_bytes);
    }
    let full_len = record
        .files
        .iter()
        .fold(0_u64, |sum, file| sum.saturating_add(file.length.get()));
    let raw_bits = haves.as_raw_slice();
    let mut file_start = 0_u64;
    let mut progress = 0_u64;
    for file in &record.files {
        let len = file.length.get();
        let selected = only_files
            .as_ref()
            .is_none_or(|indices| indices.contains(&file.index.as_usize()));
        if selected && len > 0 {
            let file_end = file_start.saturating_add(len);
            let first_piece = file_start / piece_length;
            let last_piece = (file_end - 1) / piece_length;
            for piece in first_piece..=last_piece {
                let byte_index = usize::try_from(piece / 8).unwrap_or(usize::MAX);
                let mask = 0x80_u8 >> (piece % 8);
                if raw_bits.get(byte_index).is_none_or(|byte| byte & mask == 0) {
                    continue;
                }
                let piece_start = piece.saturating_mul(piece_length);
                let piece_end = piece_start
                    .saturating_add(full_len.saturating_sub(piece_start).min(piece_length));
                let overlap_start = file_start.max(piece_start);
                let overlap_end = file_end.min(piece_end);
                if overlap_end > overlap_start {
                    progress = progress.saturating_add(overlap_end - overlap_start);
                }
            }
        }
        file_start = file_start.saturating_add(len);
    }
    progress.min(total_bytes)
}

fn files_for_selection(
    files: &[TorrentFile],
    only_files: Option<&[usize]>,
    priorities: &[BackendFilePriority],
) -> Vec<TorrentFile> {
    files
        .iter()
        .map(|file| {
            let index = file.index.as_usize();
            let selected = match only_files {
                None => true,
                Some(indices) => indices.contains(&index),
            };
            let stored = priorities
                .get(index)
                .copied()
                .map(from_backend_priority)
                .filter(|priority| priority.is_selected() == selected);
            let priority = stored.unwrap_or(if selected {
                FilePriority::Normal
            } else {
                FilePriority::Skip
            });
            TorrentFile {
                index: file.index,
                path: file.path.clone(),
                length: file.length,
                selected,
                priority,
            }
        })
        .collect()
}

fn summary_for_record(record: &TorrentRecord, api: &Api) -> TorrentSummary {
    let stats = stats_from_record(record, api);
    let only_files = record.handle.only_files();
    let priorities = record.handle.file_priorities();
    let files = files_for_selection(&record.files, only_files.as_deref(), &priorities);
    TorrentSummary {
        info_hash: record.info_hash,
        name: record.name.clone(),
        output_folder: record.output_folder.clone(),
        files,
        stats,
    }
}

fn apply_file_priorities(options: &mut AddTorrentOptions, priorities: Option<&[FilePriority]>) {
    if let Some(priorities) = priorities {
        options.file_priorities = Some(
            priorities
                .iter()
                .copied()
                .map(to_backend_priority)
                .collect(),
        );
    }
}

fn to_backend_priority(priority: FilePriority) -> BackendFilePriority {
    match priority {
        FilePriority::Skip => BackendFilePriority::Skip,
        FilePriority::Low => BackendFilePriority::Low,
        FilePriority::Normal => BackendFilePriority::Normal,
        FilePriority::High => BackendFilePriority::High,
    }
}

fn from_backend_priority(priority: BackendFilePriority) -> FilePriority {
    match priority {
        BackendFilePriority::Skip => FilePriority::Skip,
        BackendFilePriority::Low => FilePriority::Low,
        BackendFilePriority::Normal => FilePriority::Normal,
        BackendFilePriority::High => FilePriority::High,
    }
}

/// Minimum interval between per-peer rate samples. Calls made sooner reuse the
/// last computed rate instead of dividing by a near-zero elapsed time.
const PEER_RATE_MIN_INTERVAL: Duration = Duration::from_millis(250);

fn sample_peer_rates(
    previous: Option<PeerRateSample>,
    downloaded: u64,
    uploaded: u64,
    now: Instant,
) -> PeerRateSample {
    let Some(previous) = previous else {
        return PeerRateSample {
            downloaded,
            uploaded,
            at: now,
            download_bps: 0,
            upload_bps: 0,
        };
    };
    // A counter decrease means the peer slot was reused by a new connection.
    if downloaded < previous.downloaded || uploaded < previous.uploaded {
        return PeerRateSample {
            downloaded,
            uploaded,
            at: now,
            download_bps: 0,
            upload_bps: 0,
        };
    }
    let elapsed = now.saturating_duration_since(previous.at);
    if elapsed < PEER_RATE_MIN_INTERVAL {
        return previous;
    }
    let elapsed_ms = elapsed.as_millis().max(1);
    let download_delta = downloaded - previous.downloaded;
    let upload_delta = uploaded - previous.uploaded;
    let per_second = |delta: u64| -> u64 {
        let scaled = u128::from(delta).saturating_mul(1_000) / elapsed_ms;
        u64::try_from(scaled).unwrap_or(u64::MAX)
    };
    PeerRateSample {
        downloaded,
        uploaded,
        at: now,
        download_bps: per_second(download_delta),
        upload_bps: per_second(upload_delta),
    }
}

fn map_peer_state(state: &str) -> Option<PeerState> {
    match state {
        "queued" => Some(PeerState::Queued),
        "connecting" => Some(PeerState::Connecting),
        "live" => Some(PeerState::Live),
        "dead" => Some(PeerState::Dead),
        "not needed" => Some(PeerState::NotNeeded),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use librqbit::TorrentStatsState;
    use swarm_domain::{Bytes, FileIndex, MagnetLink, TorrentState, sanitize_path};

    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use super::{
        TorrentFile, augmented_magnet_uri, build_session_options, classify_validation_error,
        fallback_stem, files_for_selection, from_backend_priority, has_tail_index_extension,
        map_backend_state, map_peer_state, sample_peer_rates, to_backend_priority,
    };
    use crate::config::{EngineConfig, ListenMode};
    use crate::error::EngineError;
    use crate::types::{FilePriority, PeerState};
    use tokio_util::sync::CancellationToken;

    fn file(index: u32, path: &str, length: u64) -> TorrentFile {
        TorrentFile {
            index: FileIndex::new(index),
            path: sanitize_path(path).expect("valid relative path"),
            length: Bytes::new(length),
            selected: true,
            priority: FilePriority::Normal,
        }
    }

    #[test]
    fn maps_backend_states_to_domain_states() {
        assert_eq!(
            map_backend_state(TorrentStatsState::Initializing { paused: false }, false),
            TorrentState::Checking
        );
        assert_eq!(
            map_backend_state(TorrentStatsState::Live, false),
            TorrentState::Downloading
        );
        assert_eq!(
            map_backend_state(TorrentStatsState::Live, true),
            TorrentState::Seeding
        );
        assert_eq!(
            map_backend_state(TorrentStatsState::Paused, false),
            TorrentState::Paused
        );
        assert_eq!(
            map_backend_state(TorrentStatsState::Error, false),
            TorrentState::Failed
        );
    }

    #[test]
    fn maps_known_peer_states_and_ignores_unknown() {
        assert_eq!(map_peer_state("queued"), Some(PeerState::Queued));
        assert_eq!(map_peer_state("connecting"), Some(PeerState::Connecting));
        assert_eq!(map_peer_state("live"), Some(PeerState::Live));
        assert_eq!(map_peer_state("dead"), Some(PeerState::Dead));
        assert_eq!(map_peer_state("not needed"), Some(PeerState::NotNeeded));
        assert_eq!(map_peer_state("future-state"), None);
    }

    #[test]
    fn classifies_backend_validation_messages_without_exposing_them() {
        assert_eq!(
            classify_validation_error("path traversal detected, \"..\" in filename"),
            EngineError::UnsafePath {
                rule: "parent_traversal"
            }
        );
        assert_eq!(
            classify_validation_error("suspicious separator in filename"),
            EngineError::UnsafePath { rule: "separator" }
        );
        assert_eq!(
            classify_validation_error("torrent with 0 length is useless"),
            EngineError::InvalidTorrent {
                rule: "zero_length"
            }
        );
        assert_eq!(
            classify_validation_error("something unexpected"),
            EngineError::InvalidTorrent {
                rule: "invalid_metadata"
            }
        );
    }

    #[test]
    fn selection_flags_are_derived_from_only_files() {
        let files = vec![file(0, "a.bin", 10), file(1, "b.bin", 20)];
        let all = files_for_selection(&files, None, &[]);
        assert!(all.iter().all(|entry| entry.selected));
        let selected = files_for_selection(&files, Some(&[1]), &[]);
        assert_eq!(selected.iter().filter(|entry| entry.selected).count(), 1);
        assert_eq!(
            selected
                .iter()
                .find(|entry| entry.index == FileIndex::new(1))
                .map(|entry| entry.selected),
            Some(true)
        );
    }

    #[test]
    fn fallback_name_uses_longest_file_stem() {
        let files = vec![file(0, "short.bin", 10), file(1, "dir/long.name.bin", 50)];
        assert_eq!(fallback_stem(&files).as_deref(), Some("long.name"));
    }

    #[test]
    fn proxy_session_options_fail_closed_for_unproxiable_transports() {
        let mut config = EngineConfig::new(PathBuf::from("/tmp/swarm-proxy-options"));
        config.enable_dht = true;
        config.enable_local_discovery = true;
        config.enable_upnp = true;
        config.listen_mode = ListenMode::TcpAndUtp;
        config.proxy_url = Some("socks5h://127.0.0.1:1080".to_owned());
        let token = CancellationToken::new();
        let options = build_session_options(&config, &token, None, false);
        assert!(options.listen.is_none());
        assert!(options.dht.is_none());
        assert!(options.disable_local_service_discovery);
        assert_eq!(
            options
                .connect
                .as_ref()
                .and_then(|connect| connect.proxy_url.as_deref()),
            Some("socks5h://127.0.0.1:1080")
        );

        // Without a proxy the same switches are honored.
        config.proxy_url = None;
        let options = build_session_options(&config, &token, None, false);
        assert!(options.listen.is_some());
        assert!(options.dht.is_some());
        assert!(!options.disable_local_service_discovery);
        assert!(options.connect.is_none());
    }

    #[test]
    fn priority_tiers_round_trip_to_the_backend() {
        for priority in [
            FilePriority::Skip,
            FilePriority::Low,
            FilePriority::Normal,
            FilePriority::High,
        ] {
            assert_eq!(
                from_backend_priority(to_backend_priority(priority)),
                priority
            );
        }
    }

    #[test]
    fn files_report_stored_priorities_and_selection() {
        let files = vec![file(0, "a.bin", 10), file(1, "b.bin", 20)];
        let priorities = [
            to_backend_priority(FilePriority::High),
            to_backend_priority(FilePriority::Skip),
        ];
        let mapped = files_for_selection(&files, Some(&[0]), &priorities);
        assert_eq!(
            mapped.first().map(|entry| entry.priority),
            Some(FilePriority::High)
        );
        assert_eq!(
            mapped.get(1).map(|entry| entry.priority),
            Some(FilePriority::Skip)
        );
        assert!(mapped.first().is_some_and(|entry| entry.selected));
        assert!(mapped.get(1).is_some_and(|entry| !entry.selected));
    }

    #[test]
    fn peer_rate_sampling_uses_elapsed_time_and_rejects_counter_resets() {
        let start = Instant::now();
        let first = sample_peer_rates(None, 1_000, 500, start);
        assert_eq!((first.download_bps, first.upload_bps), (0, 0));
        let second = sample_peer_rates(Some(first), 3_000, 1_500, start + Duration::from_secs(2));
        assert_eq!((second.download_bps, second.upload_bps), (1_000, 500));
        // Calls inside the sampling window reuse the previous rate.
        let early = sample_peer_rates(
            Some(second),
            3_100,
            1_500,
            start + Duration::from_millis(50),
        );
        assert_eq!((early.download_bps, early.upload_bps), (1_000, 500));
        // A counter decrease indicates a reused peer slot and restarts at zero.
        let reset = sample_peer_rates(Some(second), 10, 0, start + Duration::from_secs(4));
        assert_eq!((reset.download_bps, reset.upload_bps), (0, 0));
    }

    #[test]
    fn tail_index_extensions_cover_mp4_family_and_matroska() {
        for path in [
            "episode.mp4",
            "clip.M4V",
            "movie.mov",
            "show.mkv",
            "web.webm",
            "dir/name.MP4",
        ] {
            assert!(has_tail_index_extension(path), "{path}");
        }
        for path in [
            "stream.bin",
            "noext",
            "archive.mp4.zip",
            "dir.mp4/file",
            "dir.with.dots/file",
            "trailing.",
            ".mp4",
        ] {
            assert!(!has_tail_index_extension(path), "{path}");
        }
    }

    #[test]
    fn augmented_magnet_uri_appends_missing_trackers() {
        let link = MagnetLink::parse(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=http%3A%2F%2Fa.example%2Fannounce",
        )
        .expect("valid magnet");
        let uri = augmented_magnet_uri(&link, &["http://b.example/announce".to_owned()]);
        assert!(uri.contains("tr=http%3A%2F%2Fb.example%2Fannounce"));
        let duplicate = augmented_magnet_uri(&link, &["http://a.example/announce".to_owned()]);
        assert_eq!(duplicate, link.to_uri());
    }
}
