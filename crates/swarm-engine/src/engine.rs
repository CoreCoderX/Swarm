//! `TorrentEngine` trait and its embedded librqbit implementation.

use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use librqbit::api::{Api, TorrentIdOrHash};
use librqbit::dht::DhtPersistenceConfig;
use librqbit::http_api_types::PeerStatsFilter;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ByteBufOwned, CloneToOwned,
    DhtSessionConfig, ListenerMode, ListenerOptions, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig, TorrentMetaV1Info, TorrentStatsState, ValidatedTorrentMetaV1Info,
    torrent_from_bytes,
};
use swarm_domain::{
    Bytes as DomainBytes, FileIndex, InfoHash, MagnetLink, Rate, TorrentState,
    resolve_download_target, sanitize_path,
};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::config::{
    AddOptions, EngineConfig, FileSelection, ListenMode, RateLimits, TorrentSource,
    validate_directory, validate_torrent_url, validate_trackers,
};
use crate::error::{EngineError, EngineOperation};
use crate::stream::TorrentStream;
use crate::types::{
    EngineEvent, PeerConnectionKind, PeerSnapshot, PeerState, TorrentFile, TorrentStats,
    TorrentSummary,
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

/// Connect timeout for the `.torrent` fetch client.
const URL_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Request timeout for the `.torrent` fetch client.
const URL_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Timeout for waiting for initialization before a force-recheck.
const FORCE_RECHECK_INIT_TIMEOUT: Duration = Duration::from_secs(60);

/// Timeout for opening a torrent file stream (includes waiting for the
/// initial check).
const OPEN_STREAM_TIMEOUT: Duration = Duration::from_secs(30);

/// The engine seam used by `swarm-core` and higher layers.
///
/// Identity is the canonical v1 [`InfoHash`]. Implementations return domain
/// types only; no backend type appears in any signature.
#[async_trait]
pub trait TorrentEngine: Send + Sync {
    /// Returns the bound peer listener address, when a listener is active.
    fn listen_addr(&self) -> Option<SocketAddr>;

    /// Subscribes to engine events.
    ///
    /// The channel is bounded (64 events); slow subscribers may observe
    /// `RecvError::Lagged` and should recover from `list`/`summary`.
    fn subscribe(&self) -> broadcast::Receiver<EngineEvent>;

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

    /// Returns the torrent's tracker URLs, sorted and deduplicated.
    fn trackers(&self, info_hash: InfoHash) -> Result<Vec<String>, EngineError>;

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
    /// Files in metadata order with `selected = true`; current selection is
    /// derived from the handle's `only_files` list when a summary is built.
    files: Vec<TorrentFile>,
    torrent_bytes: Bytes,
    /// Incremented on every pause, resume, removal, or recheck request.
    /// A deferred resume scheduled during initialization only acts while its
    /// token is still current, so a later pause or removal cancels it.
    resume_token: AtomicU64,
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
    trackers: Vec<String>,
    paused: bool,
    initial_peers: Option<Vec<SocketAddr>>,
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
    download_root: PathBuf,
    shutdown_token: CancellationToken,
    shutdown_started: AtomicBool,
    events: broadcast::Sender<EngineEvent>,
    records: RwLock<BTreeMap<InfoHash, Arc<TorrentRecord>>>,
}

impl LibrqbitEngine {
    /// Validates the configuration, creates the required directories, starts
    /// the embedded session, and restores persisted torrents.
    pub async fn start(config: EngineConfig) -> Result<Self, EngineError> {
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

        let http = build_http_client()?;
        let shutdown_token = CancellationToken::new();
        let options = build_session_options(&config, &shutdown_token);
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
            download_root: config.download_root,
            shutdown_token,
            shutdown_started: AtomicBool::new(false),
            events,
            records: RwLock::new(records),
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

    async fn add_magnet(
        &self,
        link: MagnetLink,
        options: &AddOptions,
        option_trackers: &[String],
    ) -> Result<TorrentSummary, EngineError> {
        let operation = EngineOperation::AddMagnet;
        self.ensure_running(operation)?;
        let info_hash = link.info_hash();
        let uri = augmented_magnet_uri(&link, option_trackers);
        let add_options = AddTorrentOptions {
            list_only: true,
            paused: true,
            force_tracker_interval: Some(Duration::from_secs(1)),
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
        let mut prepared = prepare_from_torrent_bytes(
            preview.torrent_bytes,
            Some(info_hash),
            link.display_name(),
            options,
            option_trackers,
            &self.download_root,
        )?;
        prepared.initial_peers = Some(preview.seen_peers);
        self.add_prepared(prepared, operation).await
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
            trackers,
            paused,
            initial_peers,
        } = prepared;

        let mut add_options = AddTorrentOptions {
            paused,
            only_files: selection,
            overwrite: true,
            output_folder: Some(output_folder_string),
            initial_peers,
            ..Default::default()
        };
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
            resume_token: AtomicU64::new(0),
        });
        let summary = summary_for_record(&record);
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
        if matches!(record.handle.stats().state, TorrentStatsState::Paused) {
            return Ok(());
        }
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

    async fn force_recheck(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError> {
        let operation = EngineOperation::ForceRecheck;
        self.ensure_running(operation)?;
        let record = self.record(info_hash, operation)?;
        record.resume_token.fetch_add(1, Ordering::AcqRel);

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
            ..Default::default()
        };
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
            resume_token: AtomicU64::new(0),
        });
        let summary = summary_for_record(&new_record);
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
        let api = self.api.clone();
        let handle = Arc::clone(&record.handle);
        let stream = self
            .bounded(operation, OPEN_STREAM_TIMEOUT, async move {
                api.api_stream(torrent_ref(&handle), file.as_usize())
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
            .map(|record| summary_for_record(record))
            .collect())
    }

    fn summary(&self, info_hash: InfoHash) -> Result<TorrentSummary, EngineError> {
        let record = self.record(info_hash, EngineOperation::Summary)?;
        Ok(summary_for_record(&record))
    }

    fn stats(&self, info_hash: InfoHash) -> Result<TorrentStats, EngineError> {
        let record = self.record(info_hash, EngineOperation::Stats)?;
        Ok(stats_from_handle(&record.handle))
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
        let mut peers = Vec::new();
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
            peers.push(PeerSnapshot {
                address,
                client_name: peer.client_name,
                connection,
                state,
                downloaded_bytes: DomainBytes::new(peer.counters.fetched_bytes),
                uploaded_bytes: DomainBytes::new(peer.counters.uploaded_bytes),
                errors: peer.counters.errors,
            });
        }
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

fn build_http_client() -> Result<reqwest::Client, EngineError> {
    reqwest::Client::builder()
        .user_agent(concat!("Swarm/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(URL_CONNECT_TIMEOUT)
        .timeout(URL_REQUEST_TIMEOUT)
        .build()
        .map_err(|_| EngineError::Backend {
            operation: EngineOperation::Start,
        })
}

fn build_session_options(
    config: &EngineConfig,
    shutdown_token: &CancellationToken,
) -> SessionOptions {
    let dht = if config.enable_dht {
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
    let listener_mode = match config.listen_mode {
        ListenMode::TcpOnly => ListenerMode::TcpOnly,
        ListenMode::TcpAndUtp => ListenerMode::TcpAndUtp,
    };
    let listen = ListenerOptions {
        mode: listener_mode,
        listen_addr: config.listen_addr,
        enable_upnp_port_forwarding: config.enable_upnp,
        max_pending_incoming_handshake_checks: config.max_pending_incoming_handshake_checks,
        ..Default::default()
    };
    let persistence = config
        .persistence_dir
        .as_ref()
        .map(|dir| SessionPersistenceConfig::Json {
            folder: Some(dir.clone()),
        });
    SessionOptions {
        dht,
        disable_trackers: !config.enable_trackers,
        fastresume: true,
        persistence,
        listen: Some(listen),
        cancellation_token: Some(shutdown_token.clone()),
        ratelimits: config.rate_limits.to_backend(),
        disable_local_service_discovery: !config.enable_local_discovery,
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
        let files = files_for_selection(&parsed.files, only_files.as_deref());
        let name = display_name(&info, &parsed.files, handle.name().as_deref());
        let output_folder = handle.output_folder().to_path_buf();
        records.insert(
            info_hash,
            Arc::new(TorrentRecord {
                handle,
                info_hash,
                name,
                output_folder,
                files,
                torrent_bytes,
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
    let selection = options.file_selection.validate(parsed_files.files.len())?;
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

    Ok(PreparedTorrent {
        info_hash,
        name,
        files: parsed_files.files,
        torrent_bytes: bytes,
        output_folder,
        output_folder_string,
        selection,
        trackers,
        paused: options.paused,
        initial_peers: None,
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

fn stats_from_handle(handle: &ManagedTorrent) -> TorrentStats {
    let raw = handle.stats();
    let state = map_backend_state(raw.state, raw.finished);
    let (download_bps, upload_bps) = raw.live.as_ref().map_or((0, 0), |live| {
        (live.download_speed.as_bytes(), live.upload_speed.as_bytes())
    });
    TorrentStats {
        state,
        total_bytes: DomainBytes::new(raw.total_bytes),
        progress_bytes: DomainBytes::new(raw.progress_bytes),
        uploaded_bytes: DomainBytes::new(raw.uploaded_bytes),
        download_speed_bps: Rate::new(download_bps),
        upload_speed_bps: Rate::new(upload_bps),
        finished: raw.finished,
    }
}

fn files_for_selection(files: &[TorrentFile], only_files: Option<&[usize]>) -> Vec<TorrentFile> {
    files
        .iter()
        .map(|file| {
            let selected = match only_files {
                None => true,
                Some(indices) => indices.contains(&file.index.as_usize()),
            };
            TorrentFile {
                index: file.index,
                path: file.path.clone(),
                length: file.length,
                selected,
            }
        })
        .collect()
}

fn summary_for_record(record: &TorrentRecord) -> TorrentSummary {
    let stats = stats_from_handle(&record.handle);
    let only_files = record.handle.only_files();
    let files = files_for_selection(&record.files, only_files.as_deref());
    TorrentSummary {
        info_hash: record.info_hash,
        name: record.name.clone(),
        output_folder: record.output_folder.clone(),
        files,
        stats,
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

    use super::{
        TorrentFile, augmented_magnet_uri, classify_validation_error, fallback_stem,
        files_for_selection, map_backend_state, map_peer_state,
    };
    use crate::error::EngineError;
    use crate::types::PeerState;

    fn file(index: u32, path: &str, length: u64) -> TorrentFile {
        TorrentFile {
            index: FileIndex::new(index),
            path: sanitize_path(path).expect("valid relative path"),
            length: Bytes::new(length),
            selected: true,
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
        let all = files_for_selection(&files, None);
        assert!(all.iter().all(|entry| entry.selected));
        let selected = files_for_selection(&files, Some(&[1]));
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
