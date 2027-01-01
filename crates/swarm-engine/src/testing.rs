//! Loopback test harness for the embedded engine.
//!
//! Everything here is compiled only with the `testing` feature. It provides:
//!
//! - [`TestServer`]: a bounded, cancellable loopback HTTP tracker and static
//!   torrent server;
//! - [`TestSeeder`]: an in-process libqbit session that seeds one torrent over
//!   loopback;
//! - [`create_torrent_bytes`] and [`build_raw_torrent`]: deterministic torrent
//!   builders;
//! - deterministic byte-pattern generation, SHA-256 hashing, and bounded
//!   deadline polling helpers with failure messages that include the observed
//!   state;
//! - [`recv_event`]: bounded receive on the engine event channel.
//!
//! All background tasks are owned, observe a [`CancellationToken`], and are
//! joined when the owner stops.

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, IoSlice, Read as _, Seek as _, SeekFrom, Write as _};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bytes::Bytes;
use librqbit::limits::LimitsConfig;
use librqbit::spawn_utils::BlockingSpawner;
use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, CreateTorrentOptions, ListenerMode,
    ListenerOptions, ManagedTorrent, ManagedTorrentShared, Session, SessionOptions,
    TorrentMetadata, TorrentStatsState, create_torrent,
};
use sha2::{Digest, Sha256};
use swarm_domain::{Bytes as DomainBytes, InfoHash, MagnetLink, TorrentState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast;
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use crate::{EngineEvent, TorrentEngine, TorrentStream, TorrentSummary};

/// Creates an in-memory [`TorrentStream`] over `bytes` for engine fakes in
/// unit and integration tests.
///
/// The stream supports `AsyncRead` and `AsyncSeek` from byte zero; it performs
/// no piece waiting and never touches the filesystem.
#[must_use]
pub fn memory_stream(bytes: impl Into<Bytes>) -> TorrentStream {
    TorrentStream::new(std::io::Cursor::new(bytes.into()))
}

/// One kibibyte in bytes.
pub const KIB: u64 = 1_024;

/// One mebibyte in bytes.
pub const MIB: u64 = 1_024 * 1_024;

/// How often polling helpers re-check engine state.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Upper bound on a single HTTP request head accepted by the test server.
const MAX_REQUEST_HEAD_BYTES: usize = 16 * 1_024;

/// Timeout applied to request head reads.
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(3);

/// Timeout applied to response writes.
const RESPONSE_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Timeout applied to seeding initialization and initial completeness checks.
const SEEDER_READY_TIMEOUT: Duration = Duration::from_secs(60);

/// Failures produced by the loopback test harness.
///
/// These errors exist for tests and the CLI acceptance scenario only; they
/// never cross the production [`TorrentEngine`] boundary.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TestingError {
    /// A synchronous or asynchronous filesystem operation failed.
    #[error("io failure during {operation}: {source}")]
    Io {
        /// Short description of the failed operation.
        operation: &'static str,
        /// Underlying operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// The loopback HTTP server hit an internal error.
    #[error("test server failure: {reason}")]
    Server {
        /// Short description of the failure.
        reason: &'static str,
    },
    /// A shared mutex was poisoned by an earlier panic.
    #[error("lock poisoned: {target}")]
    LockPoisoned {
        /// Which lock was poisoned.
        target: &'static str,
    },
    /// The production engine returned an error.
    #[error("engine error during {operation}: {message}")]
    Engine {
        /// Operation that failed.
        operation: &'static str,
        /// Display form of the engine error.
        message: String,
    },
    /// The embedded backend rejected an operation.
    #[error("backend error during {operation}: {message}")]
    Backend {
        /// Operation that failed.
        operation: &'static str,
        /// Backend failure text (test diagnostics only).
        message: String,
    },
    /// A bounded wait deadline elapsed before the condition held.
    #[error("timed out waiting for {label}: {detail}")]
    Timeout {
        /// What was being awaited.
        label: &'static str,
        /// Last observed state.
        detail: String,
    },
    /// An unexpected state was observed before the wait could succeed.
    #[error("unexpected state while waiting for {label}: {detail}")]
    UnexpectedState {
        /// What was being awaited.
        label: &'static str,
        /// Observed state.
        detail: String,
    },
    /// Caller-supplied test input was not usable.
    #[error("invalid input for {label}: {detail}")]
    InvalidInput {
        /// Which input was rejected.
        label: &'static str,
        /// Why it was rejected.
        detail: String,
    },
    /// A hash comparison failed.
    #[error("hash mismatch for {label}: expected {expected}, got {actual}")]
    HashMismatch {
        /// Which artifact was compared.
        label: String,
        /// Expected lowercase hex digest.
        expected: String,
        /// Actual lowercase hex digest.
        actual: String,
    },
}

fn map_engine(operation: &'static str) -> impl Fn(crate::EngineError) -> TestingError {
    move |error| TestingError::Engine {
        operation,
        message: error.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Deterministic data generation and verification
// ---------------------------------------------------------------------------

const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(GOLDEN);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn pattern_block(seed: u64, block_index: u64) -> u64 {
    splitmix64(seed ^ block_index.wrapping_mul(GOLDEN))
}

/// Fills `buf`, located at `offset` in a logical file, with deterministic
/// bytes derived from `seed`.
///
/// Output depends only on `seed` and the byte offsets, so files can be
/// generated and verified in chunks of any size.
pub fn fill_pattern(seed: u64, offset: u64, buf: &mut [u8]) {
    if offset.is_multiple_of(8) {
        let base_block = offset / 8;
        let total_len = buf.len();
        let (chunks, remainder) = buf.as_chunks_mut::<8>();
        for (index, chunk) in chunks.iter_mut().enumerate() {
            let block = pattern_block(
                seed,
                base_block.wrapping_add(u64::try_from(index).unwrap_or(u64::MAX)),
            );
            for (dst, src) in chunk.iter_mut().zip(block.to_le_bytes().iter()) {
                *dst = *src;
            }
        }
        if !remainder.is_empty() {
            let block = pattern_block(
                seed,
                base_block.wrapping_add(u64::try_from(total_len / 8).unwrap_or(u64::MAX)),
            );
            let bytes = block.to_le_bytes();
            for (index, dst) in remainder.iter_mut().enumerate() {
                if let Some(src) = bytes.get(index) {
                    *dst = *src;
                }
            }
        }
        return;
    }
    for (index, byte) in buf.iter_mut().enumerate() {
        let position = offset.wrapping_add(u64::try_from(index).unwrap_or(u64::MAX));
        let block = pattern_block(seed, position / 8);
        let shift = (position % 8).wrapping_mul(8);
        *byte = u8::try_from((block >> shift) & 0xff).unwrap_or(0);
    }
}

/// Writes `len` deterministic pattern bytes to `path`, creating parent
/// directories as needed.
pub fn write_pattern_file(path: &Path, len: u64, seed: u64) -> Result<(), TestingError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| TestingError::Io {
            operation: "create pattern file parent directory",
            source,
        })?;
    }
    let mut file = File::create(path).map_err(|source| TestingError::Io {
        operation: "create pattern file",
        source,
    })?;
    let mut buf = vec![0u8; 64 * 1_024];
    let mut remaining = len;
    let mut offset = 0u64;
    while remaining > 0 {
        let take = remaining.min(u64::try_from(buf.len()).unwrap_or(0));
        let take_usize = usize::try_from(take).map_err(|_| TestingError::InvalidInput {
            label: "pattern chunk length",
            detail: String::from("chunk length exceeds usize"),
        })?;
        let slice = buf.get_mut(..take_usize).ok_or(TestingError::Server {
            reason: "pattern chunk slice out of range",
        })?;
        fill_pattern(seed, offset, slice);
        file.write_all(slice).map_err(|source| TestingError::Io {
            operation: "write pattern file",
            source,
        })?;
        offset = offset.wrapping_add(take);
        remaining = remaining.saturating_sub(take);
    }
    file.flush().map_err(|source| TestingError::Io {
        operation: "flush pattern file",
        source,
    })?;
    Ok(())
}

/// Returns `true` when `path` exists, has exactly `len` bytes, and every byte
/// matches the deterministic pattern for `seed`.
pub fn file_matches_pattern(path: &Path, len: u64, seed: u64) -> Result<bool, TestingError> {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(TestingError::Io {
                operation: "read pattern file metadata",
                source,
            });
        }
    };
    if metadata.len() != len {
        return Ok(false);
    }
    let mut file = File::open(path).map_err(|source| TestingError::Io {
        operation: "open pattern file",
        source,
    })?;
    let mut actual = vec![0u8; 64 * 1_024];
    let mut expected = vec![0u8; 64 * 1_024];
    let mut remaining = len;
    let mut offset = 0u64;
    while remaining > 0 {
        let take = remaining.min(u64::try_from(actual.len()).unwrap_or(0));
        let take_usize = usize::try_from(take).map_err(|_| TestingError::InvalidInput {
            label: "pattern chunk length",
            detail: String::from("chunk length exceeds usize"),
        })?;
        let actual_slice = actual.get_mut(..take_usize).ok_or(TestingError::Server {
            reason: "actual pattern slice out of range",
        })?;
        let expected_slice = expected.get_mut(..take_usize).ok_or(TestingError::Server {
            reason: "expected pattern slice out of range",
        })?;
        file.read_exact(actual_slice)
            .map_err(|source| TestingError::Io {
                operation: "read pattern file",
                source,
            })?;
        fill_pattern(seed, offset, expected_slice);
        if actual_slice != expected_slice {
            return Ok(false);
        }
        offset = offset.wrapping_add(take);
        remaining = remaining.saturating_sub(take);
    }
    Ok(true)
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

/// Returns the lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    encode_hex(hasher.finalize().as_slice())
}

/// Returns the lowercase hex SHA-256 digest of the file at `path`.
pub async fn sha256_file(path: &Path) -> Result<String, TestingError> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || sha256_file_blocking(&owned))
        .await
        .map_err(|error| TestingError::Backend {
            operation: "join hash task",
            message: error.to_string(),
        })?
}

fn sha256_file_blocking(path: &Path) -> Result<String, TestingError> {
    let mut file = File::open(path).map_err(|source| TestingError::Io {
        operation: "open file for hashing",
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1_024];
    loop {
        let read = file.read(&mut buf).map_err(|source| TestingError::Io {
            operation: "read file for hashing",
            source,
        })?;
        if read == 0 {
            break;
        }
        let slice = buf.get(..read).ok_or(TestingError::Server {
            reason: "hash read length out of range",
        })?;
        hasher.update(slice);
    }
    Ok(encode_hex(hasher.finalize().as_slice()))
}

/// Asserts that two hex digests match, returning a diagnostic error otherwise.
pub fn verify_hash(label: &str, expected: &str, actual: &str) -> Result<(), TestingError> {
    if expected == actual {
        Ok(())
    } else {
        Err(TestingError::HashMismatch {
            label: label.to_owned(),
            expected: expected.to_owned(),
            actual: actual.to_owned(),
        })
    }
}

/// Overwrites the first `len` bytes of `path` with zeros, simulating disk
/// corruption of verified data.
pub fn zero_file_prefix(path: &Path, len: u64) -> Result<(), TestingError> {
    let mut file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|source| TestingError::Io {
            operation: "open file for corruption",
            source,
        })?;
    file.seek(SeekFrom::Start(0))
        .map_err(|source| TestingError::Io {
            operation: "seek file for corruption",
            source,
        })?;
    let zeros = vec![0u8; 1_024 * 1_024];
    let mut remaining = len;
    while remaining > 0 {
        let take = remaining.min(u64::try_from(zeros.len()).unwrap_or(0));
        let take_usize = usize::try_from(take).map_err(|_| TestingError::InvalidInput {
            label: "zero chunk length",
            detail: String::from("chunk length exceeds usize"),
        })?;
        let slice = zeros.get(..take_usize).ok_or(TestingError::Server {
            reason: "zero slice out of range",
        })?;
        file.write_all(slice).map_err(|source| TestingError::Io {
            operation: "write corruption",
            source,
        })?;
        remaining = remaining.saturating_sub(take);
    }
    file.flush().map_err(|source| TestingError::Io {
        operation: "flush corruption",
        source,
    })?;
    Ok(())
}

/// Counts the set bits in a fastresume bitfield file.
///
/// Used to prove that progress was persisted before a restart without reading
/// the whole data file.
pub fn read_bitv_bits(path: &Path) -> Result<u64, TestingError> {
    let bytes = std::fs::read(path).map_err(|source| TestingError::Io {
        operation: "read bitfield file",
        source,
    })?;
    let mut bits = 0u64;
    for byte in bytes {
        bits = bits.saturating_add(u64::from(byte.count_ones()));
    }
    Ok(bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_torrent_builders_decode_with_librqbit() {
        let bytes = build_raw_torrent("evil", &[(&["sub", "file.bin"], 64)], 16_384, &[0_u8; 20]);
        let decoded = librqbit::torrent_from_bytes(&bytes);
        assert!(decoded.is_ok(), "raw torrent decode failed: {decoded:?}");
    }
}

/// Sums the set bits of every `.bitv` fastresume file in `persistence_dir`.
pub fn persisted_bitv_bits(persistence_dir: &Path) -> Result<u64, TestingError> {
    let entries = std::fs::read_dir(persistence_dir).map_err(|source| TestingError::Io {
        operation: "list persistence directory",
        source,
    })?;
    let mut total = 0u64;
    for entry in entries {
        let entry = entry.map_err(|source| TestingError::Io {
            operation: "read persistence directory entry",
            source,
        })?;
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) == Some("bitv") {
            total = total.saturating_add(read_bitv_bits(&path)?);
        }
    }
    Ok(total)
}

/// Polls until `path` matches the deterministic pattern for `seed`, with a
/// clear timeout message when the file never materializes correctly.
pub async fn wait_for_pattern_file(
    path: &Path,
    len: u64,
    seed: u64,
    timeout: Duration,
    label: &'static str,
) -> Result<(), TestingError> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if file_matches_pattern(path, len, seed)? {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            let state = match std::fs::metadata(path) {
                Ok(metadata) => format!("file length is {}", metadata.len()),
                Err(error) => format!("file is unavailable: {error}"),
            };
            return Err(TestingError::Timeout {
                label,
                detail: format!("expected {len} pattern bytes ({seed:#x}); {state}"),
            });
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

// ---------------------------------------------------------------------------
// Loopback HTTP tracker and static file server
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ServerState {
    peers: HashMap<String, Vec<SocketAddr>>,
    files: HashMap<String, Bytes>,
    announces: HashMap<String, u64>,
}

/// Loopback HTTP tracker and static `.torrent` server for tests.
///
/// The server binds an ephemeral port on `127.0.0.1`. All requests are handled
/// by tasks owned by the accept loop; [`TestServer::stop`] cancels the token
/// and joins the accept loop and every connection task.
pub struct TestServer {
    addr: SocketAddr,
    state: Arc<Mutex<ServerState>>,
    shutdown: CancellationToken,
    task: Option<JoinHandle<()>>,
}

impl TestServer {
    /// Binds a loopback listener and starts the accept loop.
    pub async fn start() -> Result<Self, TestingError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|source| TestingError::Io {
                operation: "bind test server",
                source,
            })?;
        let addr = listener.local_addr().map_err(|source| TestingError::Io {
            operation: "read test server address",
            source,
        })?;
        let state = Arc::new(Mutex::new(ServerState::default()));
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(serve_loop(listener, Arc::clone(&state), shutdown.clone()));
        Ok(Self {
            addr,
            state,
            shutdown,
            task: Some(task),
        })
    }

    /// Returns the base URL, for example `http://127.0.0.1:49152`.
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Returns the bound loopback port.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Returns the tracker URL for `key`, for example
    /// `http://127.0.0.1:49152/announce/demo`.
    pub fn tracker_url(&self, key: &str) -> String {
        format!("{}/announce/{key}", self.base_url())
    }

    /// Returns the request route corresponding to [`TestServer::tracker_url`].
    pub fn tracker_route(key: &str) -> String {
        format!("/announce/{key}")
    }

    /// Sets the peer addresses returned by the tracker for `route`.
    ///
    /// `route` is the request path, for example `/announce/demo`.
    pub fn set_peers(&self, route: &str, peers: Vec<SocketAddr>) -> Result<(), TestingError> {
        self.lock_state()?.peers.insert(route.to_owned(), peers);
        Ok(())
    }

    /// Serves `bytes` for GET requests to `route`, for example `/demo.torrent`.
    pub fn set_file(&self, route: &str, bytes: impl Into<Bytes>) -> Result<(), TestingError> {
        self.lock_state()?
            .files
            .insert(route.to_owned(), bytes.into());
        Ok(())
    }

    /// Returns how many tracker announces `route` has received.
    pub fn announce_count(&self, route: &str) -> Result<u64, TestingError> {
        Ok(self
            .lock_state()?
            .announces
            .get(route)
            .copied()
            .unwrap_or(0))
    }

    /// Cancels the accept loop and joins it and all connection tasks.
    pub async fn stop(&mut self) {
        self.shutdown.cancel();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }

    fn lock_state(&self) -> Result<MutexGuard<'_, ServerState>, TestingError> {
        self.state.lock().map_err(|_| TestingError::LockPoisoned {
            target: "test server state",
        })
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

async fn serve_loop(
    listener: TcpListener,
    state: Arc<Mutex<ServerState>>,
    shutdown: CancellationToken,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            joined = connections.join_next(), if !connections.is_empty() => {
                drop(joined);
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _peer)) => {
                        let connection_state = Arc::clone(&state);
                        let connection_shutdown = shutdown.clone();
                        connections.spawn(async move {
                            let _ = handle_connection(stream, connection_state, connection_shutdown).await;
                        });
                    }
                    Err(_) => break,
                }
            }
        }
    }
    shutdown.cancel();
    while connections.join_next().await.is_some() {}
}

fn compact_ipv4(peers: &[SocketAddr]) -> Vec<u8> {
    let mut out = Vec::new();
    for peer in peers {
        if let SocketAddr::V4(v4) = peer {
            out.extend_from_slice(&v4.ip().octets());
            out.extend_from_slice(&v4.port().to_be_bytes());
        }
    }
    out
}

async fn read_request_head(stream: &mut TcpStream) -> Result<Vec<u8>, TestingError> {
    let mut buf = Vec::new();
    let mut temp = [0u8; 2_048];
    loop {
        let read = tokio::time::timeout(REQUEST_READ_TIMEOUT, stream.read(&mut temp))
            .await
            .map_err(|_| TestingError::Server {
                reason: "timed out reading request head",
            })?
            .map_err(|source| TestingError::Io {
                operation: "read test server request",
                source,
            })?;
        if read == 0 {
            break;
        }
        let chunk = temp.get(..read).ok_or(TestingError::Server {
            reason: "request read length out of range",
        })?;
        if buf.len().saturating_add(chunk.len()) > MAX_REQUEST_HEAD_BYTES {
            return Err(TestingError::Server {
                reason: "request head exceeds size limit",
            });
        }
        buf.extend_from_slice(chunk);
        if buf.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    Ok(buf)
}

fn format_announce_body(peers: &[SocketAddr]) -> Vec<u8> {
    let compact = compact_ipv4(peers);
    let complete = u64::try_from(peers.len()).unwrap_or(0);
    let mut body = Vec::new();
    body.extend_from_slice(
        format!("d8:completei{complete}e10:incompletei0e8:intervali1e5:peers").as_bytes(),
    );
    body.extend_from_slice(format!("{}:", compact.len()).as_bytes());
    body.extend_from_slice(&compact);
    body.push(b'e');
    body
}

async fn handle_connection(
    mut stream: TcpStream,
    state: Arc<Mutex<ServerState>>,
    shutdown: CancellationToken,
) -> Result<(), TestingError> {
    tokio::select! {
        biased;
        () = shutdown.cancelled() => Ok(()),
        result = serve_request(&mut stream, &state) => result,
    }
}

async fn serve_request(
    stream: &mut TcpStream,
    state: &Mutex<ServerState>,
) -> Result<(), TestingError> {
    let head = read_request_head(stream).await?;
    let text = String::from_utf8_lossy(&head);
    let first_line = text.lines().next().unwrap_or_default();
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    if method != "GET" {
        return write_http_response(stream, 405, "text/plain", b"method not allowed").await;
    }
    let route = target.split('?').next().unwrap_or(target);
    if route.starts_with("/announce/") {
        let body = {
            let mut guard = state.lock().map_err(|_| TestingError::LockPoisoned {
                target: "test server state",
            })?;
            let entry = guard.announces.entry(route.to_owned()).or_insert(0);
            *entry = entry.saturating_add(1);
            let peers = guard.peers.get(route).cloned().unwrap_or_default();
            format_announce_body(&peers)
        };
        return write_http_response(stream, 200, "text/plain", &body).await;
    }
    let file = {
        let guard = state.lock().map_err(|_| TestingError::LockPoisoned {
            target: "test server state",
        })?;
        guard.files.get(route).cloned()
    };
    match file {
        Some(bytes) => write_http_response(stream, 200, "application/x-bittorrent", &bytes).await,
        None => write_http_response(stream, 404, "text/plain", b"not found").await,
    }
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<(), TestingError> {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let write = async {
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body).await?;
        stream.flush().await?;
        Ok::<(), std::io::Error>(())
    };
    tokio::time::timeout(RESPONSE_WRITE_TIMEOUT, write)
        .await
        .map_err(|_| TestingError::Server {
            reason: "timed out writing response",
        })?
        .map_err(|source| TestingError::Io {
            operation: "write test server response",
            source,
        })
}

// ---------------------------------------------------------------------------
// Torrent builders
// ---------------------------------------------------------------------------

/// Result of building a torrent with librqbit's creator.
#[derive(Debug, Clone)]
pub struct CreatedTorrent {
    /// Serialized `.torrent` bytes.
    pub bytes: Bytes,
    /// Canonical v1 info hash.
    pub info_hash: InfoHash,
    /// Magnet link carrying the info hash and the torrent's trackers.
    pub magnet: MagnetLink,
    /// Directory containing the torrent's files as laid out by the creator.
    ///
    /// For a multi-file torrent this is the input directory; for a single-file
    /// torrent this is the file's parent directory.
    pub output_folder: std::path::PathBuf,
}

/// Creates a torrent from `path` with deterministic piece length and trackers.
///
/// `name` overrides the torrent display name; `trackers` become the torrent's
/// announce list. The returned magnet URI contains the same trackers.
pub async fn create_torrent_bytes(
    path: &Path,
    name: Option<&str>,
    trackers: Vec<String>,
    piece_length: u32,
) -> Result<CreatedTorrent, TestingError> {
    let spawner = BlockingSpawner::new(2);
    let result = create_torrent(
        path,
        CreateTorrentOptions {
            name,
            trackers: trackers.clone(),
            piece_length: Some(piece_length),
            private: false,
        },
        &spawner,
    )
    .await
    .map_err(|error| TestingError::Backend {
        operation: "create_torrent",
        message: error.to_string(),
    })?;
    let info_hash = InfoHash::from_bytes(result.info_hash().0);
    let bytes = result.as_bytes().map_err(|error| TestingError::Backend {
        operation: "serialize_torrent",
        message: error.to_string(),
    })?;
    let mut uri = format!("magnet:?xt=urn:btih:{}", info_hash.to_hex());
    for tracker in &trackers {
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("tr", tracker)
            .finish();
        uri.push('&');
        uri.push_str(&encoded);
    }
    let magnet = MagnetLink::parse(&uri).map_err(|error| TestingError::InvalidInput {
        label: "created magnet",
        detail: error.to_string(),
    })?;
    Ok(CreatedTorrent {
        bytes,
        info_hash,
        magnet,
        output_folder: result.output_folder,
    })
}

/// Builds a minimal multi-file v1 torrent with arbitrary path components.
///
/// This exists to exercise metadata rejection paths that the creator never
/// produces (parent traversal, reserved device names, and similar). It writes
/// the caller-supplied piece hashes verbatim; the torrent is only safe for
/// tests that expect rejection before any data transfer.
pub fn build_raw_torrent(
    name: &str,
    files: &[(&[&str], u64)],
    piece_length: u32,
    pieces: &[u8],
) -> Bytes {
    let converted: Vec<(Vec<&[u8]>, u64)> = files
        .iter()
        .map(|(components, length)| {
            (
                components
                    .iter()
                    .map(|component| component.as_bytes())
                    .collect(),
                *length,
            )
        })
        .collect();
    let borrowed: Vec<(&[&[u8]], u64)> = converted
        .iter()
        .map(|(components, length)| (components.as_slice(), *length))
        .collect();
    build_raw_torrent_with_components(name, &borrowed, piece_length, pieces)
}

/// Builds a minimal multi-file v1 torrent whose path components are raw bytes.
///
/// Like [`build_raw_torrent`], this is only for tests that assert metadata
/// rejection before any data transfer; piece hashes are caller-supplied.
pub fn build_raw_torrent_with_components(
    name: &str,
    files: &[(&[&[u8]], u64)],
    piece_length: u32,
    pieces: &[u8],
) -> Bytes {
    let mut out = Vec::new();
    out.extend_from_slice(b"d4:infod5:filesl");
    for (components, length) in files {
        push_raw_file_dict(&mut out, components, *length, None, None);
    }
    out.push(b'e');
    push_info_tail(&mut out, name, piece_length, pieces);
    out.push(b'e');
    Bytes::from(out)
}

/// Builds a minimal multi-file v1 torrent whose only entry carries the BEP 47
/// symlink attribute and a symlink target.
///
/// Only for tests that assert symlink entries are rejected before any data
/// transfer; piece hashes are caller-supplied.
pub fn build_raw_symlink_torrent(
    name: &str,
    components: &[&str],
    target: &[&str],
    piece_length: u32,
    pieces: &[u8],
) -> Bytes {
    let component_bytes: Vec<&[u8]> = components
        .iter()
        .map(|component| component.as_bytes())
        .collect();
    let target_bytes: Vec<&[u8]> = target.iter().map(|part| part.as_bytes()).collect();
    let mut out = Vec::new();
    out.extend_from_slice(b"d4:infod5:filesl");
    push_raw_file_dict(
        &mut out,
        &component_bytes,
        64,
        Some(b"l"),
        Some(&target_bytes),
    );
    out.push(b'e');
    push_info_tail(&mut out, name, piece_length, pieces);
    out.push(b'e');
    Bytes::from(out)
}

fn push_raw_file_dict(
    out: &mut Vec<u8>,
    components: &[&[u8]],
    length: u64,
    attr: Option<&[u8]>,
    symlink_target: Option<&[&[u8]]>,
) {
    out.push(b'd');
    if let Some(attr) = attr {
        push_bencode_bytes(out, b"attr");
        push_bencode_bytes(out, attr);
    }
    push_bencode_bytes(out, b"length");
    out.extend_from_slice(format!("i{length}e").as_bytes());
    push_bencode_bytes(out, b"path");
    out.push(b'l');
    for component in components {
        push_bencode_bytes(out, component);
    }
    out.push(b'e');
    if let Some(target) = symlink_target {
        push_bencode_bytes(out, b"symlink path");
        out.push(b'l');
        for part in target {
            push_bencode_bytes(out, part);
        }
        out.push(b'e');
    }
    out.push(b'e');
}

fn push_info_tail(out: &mut Vec<u8>, name: &str, piece_length: u32, pieces: &[u8]) {
    push_bencode_bytes(out, b"name");
    push_bencode_bytes(out, name.as_bytes());
    push_bencode_bytes(out, b"piece length");
    out.extend_from_slice(format!("i{piece_length}e").as_bytes());
    push_bencode_bytes(out, b"pieces");
    push_bencode_bytes(out, pieces);
    out.push(b'e');
}

fn push_bencode_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(bytes.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(bytes);
}

// ---------------------------------------------------------------------------
// Write-fault injection (disk-full)
// ---------------------------------------------------------------------------

/// Shared switch that makes a test engine's storage factory fail writes.
///
/// This is compiled only with the `testing` feature and is never reachable
/// from production builds. Toggling it on simulates a full disk at the storage
/// boundary: librqbit treats a failed piece write as fatal, the torrent enters
/// its error state (core-visible as `Failed`), and resuming after the switch
/// is cleared re-runs the initial check and repairs only missing pieces.
#[derive(Debug, Clone, Default)]
pub struct WriteFault {
    active: Arc<AtomicBool>,
}

impl WriteFault {
    /// Creates an inactive write-fault switch.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Activates or clears the fault. Takes effect on the next piece write.
    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::SeqCst);
    }

    /// Returns whether piece writes currently fail.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    fn error() -> anyhow::Error {
        anyhow::Error::new(io::Error::new(
            io::ErrorKind::StorageFull,
            "injected disk-full write fault",
        ))
    }
}

/// Builds a storage factory that writes through to the filesystem unless
/// `fault` is active.
pub(crate) fn faulting_storage_factory(fault: WriteFault) -> BoxStorageFactory {
    FaultingStorageFactory {
        inner: FilesystemStorageFactory::default(),
        fault,
    }
    .boxed()
}

#[derive(Clone)]
struct FaultingStorageFactory {
    inner: FilesystemStorageFactory,
    fault: WriteFault,
}

impl StorageFactory for FaultingStorageFactory {
    type Storage = FaultingStorage;

    fn create(
        &self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<Self::Storage> {
        let inner = self.inner.create(shared, metadata)?;
        Ok(FaultingStorage {
            inner: Box::new(inner),
            fault: self.fault.clone(),
        })
    }

    fn is_type_id(&self, type_id: TypeId) -> bool {
        // Session persistence only supports the filesystem factory; keep it
        // recognizable through the test wrapper.
        self.inner.is_type_id(type_id)
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

struct FaultingStorage {
    inner: Box<dyn TorrentStorage>,
    fault: WriteFault,
}

impl TorrentStorage for FaultingStorage {
    fn init(
        &mut self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<()> {
        self.inner.init(shared, metadata)
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        self.inner.pread_exact(file_id, offset, buf)
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        if self.fault.is_active() {
            return Err(WriteFault::error());
        }
        self.inner.pwrite_all(file_id, offset, buf)
    }

    fn pwrite_all_vectored(
        &self,
        file_id: usize,
        offset: u64,
        bufs: [IoSlice<'_>; 2],
    ) -> anyhow::Result<usize> {
        if self.fault.is_active() {
            return Err(WriteFault::error());
        }
        self.inner.pwrite_all_vectored(file_id, offset, bufs)
    }

    fn remove_file(&self, file_id: usize, filename: &Path) -> anyhow::Result<()> {
        self.inner.remove_file(file_id, filename)
    }

    fn remove_directory_if_empty(&self, path: &Path) -> anyhow::Result<()> {
        self.inner.remove_directory_if_empty(path)
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        self.inner.ensure_file_length(file_id, length)
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self {
            inner: self.inner.take()?,
            fault: self.fault.clone(),
        }))
    }

    // `on_piece_completed` is left to its default: the wrapped filesystem
    // storage does not override it, so there is nothing to forward.
}

// ---------------------------------------------------------------------------
// In-process seeder
// ---------------------------------------------------------------------------

/// In-process seeding session backed by the embedded backend.
///
/// The seeder listens on loopback TCP, has DHT, trackers, and local discovery
/// disabled, and verifies that every hosted torrent is complete before the
/// constructor returns.
pub struct TestSeeder {
    session: Arc<Session>,
    listen_addr: SocketAddr,
    shutdown: CancellationToken,
    stopped: bool,
}

impl TestSeeder {
    /// Starts a loopback-only seeder for `torrent_bytes`.
    ///
    /// `content_dir` must contain the torrent's files at their relative paths
    /// (for example the [`CreatedTorrent::output_folder`] returned when the
    /// torrent was created, or the directory holding a single-file torrent's
    /// file).
    pub async fn start(torrent_bytes: Bytes, content_dir: &Path) -> Result<Self, TestingError> {
        Self::start_with_upload_limit(torrent_bytes, content_dir, None).await
    }

    /// Starts a loopback-only seeder whose upload rate is capped at
    /// `upload_bps` bytes per second, emulating a slow swarm for streaming
    /// prioritization tests.
    pub async fn start_with_upload_limit(
        torrent_bytes: Bytes,
        content_dir: &Path,
        upload_bps: Option<u32>,
    ) -> Result<Self, TestingError> {
        Self::start_many(vec![(torrent_bytes, content_dir.to_path_buf())], upload_bps).await
    }

    /// Starts one loopback-only seeder session hosting several torrents.
    ///
    /// Each entry carries the serialized `.torrent` and the directory holding
    /// that torrent's files. All torrents share one listener and the optional
    /// aggregate upload cap, which keeps large soak swarms inexpensive. Every
    /// hosted torrent is verified complete before returning.
    pub async fn start_many<I, B>(entries: I, upload_bps: Option<u32>) -> Result<Self, TestingError>
    where
        I: IntoIterator<Item = (B, PathBuf)>,
        B: Into<Bytes>,
    {
        let entries: Vec<(Bytes, PathBuf)> = entries
            .into_iter()
            .map(|(bytes, path)| (bytes.into(), path))
            .collect();
        let Some((_, first_content_dir)) = entries.first() else {
            return Err(TestingError::InvalidInput {
                label: "seeder entries",
                detail: String::from("at least one torrent is required"),
            });
        };
        let first_content_dir = first_content_dir.clone();
        for (_, content_dir) in &entries {
            std::fs::create_dir_all(content_dir).map_err(|source| TestingError::Io {
                operation: "create seeder content directory",
                source,
            })?;
        }
        let shutdown = CancellationToken::new();
        let options = SessionOptions {
            dht: None,
            disable_trackers: true,
            disable_local_service_discovery: true,
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpOnly,
                listen_addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                enable_upnp_port_forwarding: false,
                max_pending_incoming_handshake_checks: 4_096,
                ..ListenerOptions::default()
            }),
            ratelimits: LimitsConfig {
                upload_bps: upload_bps.and_then(std::num::NonZeroU32::new),
                download_bps: None,
            },
            cancellation_token: Some(shutdown.clone()),
            ..SessionOptions::default()
        };
        let session = Session::new_with_opts(first_content_dir, options)
            .await
            .map_err(|error| TestingError::Backend {
                operation: "start_test_seeder",
                message: error.to_string(),
            })?;
        let outcome = prepare_seeder_many(session.clone(), entries, &shutdown).await;
        match outcome {
            Ok(listen_addr) => Ok(Self {
                session,
                listen_addr,
                shutdown,
                stopped: false,
            }),
            Err(error) => {
                session.stop().await;
                Err(error)
            }
        }
    }

    /// Returns the loopback TCP address the seeder listens on.
    pub fn listen_addr(&self) -> SocketAddr {
        self.listen_addr
    }

    /// Stops the seeder session. Repeated calls are no-ops.
    pub async fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.shutdown.cancel();
        self.session.stop().await;
    }
}

impl Drop for TestSeeder {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

async fn prepare_seeder_many(
    session: Arc<Session>,
    entries: Vec<(Bytes, PathBuf)>,
    shutdown: &CancellationToken,
) -> Result<SocketAddr, TestingError> {
    for (torrent_bytes, content_dir) in entries {
        prepare_seeder(session.clone(), torrent_bytes, &content_dir, shutdown).await?;
    }
    session.listen_addr().ok_or(TestingError::UnexpectedState {
        label: "test seeder",
        detail: String::from("seeder session has no listen address"),
    })
}

async fn prepare_seeder(
    session: Arc<Session>,
    torrent_bytes: Bytes,
    content_dir: &Path,
    shutdown: &CancellationToken,
) -> Result<(), TestingError> {
    let output_folder = content_dir
        .to_str()
        .ok_or(TestingError::InvalidInput {
            label: "seeder content directory",
            detail: String::from("path is not valid UTF-8"),
        })?
        .to_owned();
    let options = AddTorrentOptions {
        output_folder: Some(output_folder),
        overwrite: true,
        paused: false,
        ..AddTorrentOptions::default()
    };
    let response = session
        .add_torrent(AddTorrent::from_bytes(torrent_bytes), Some(options))
        .await
        .map_err(|error| TestingError::Backend {
            operation: "add_test_seeder_torrent",
            message: error.to_string(),
        })?;
    let handle = match response {
        AddTorrentResponse::Added(_, handle) => handle,
        AddTorrentResponse::AlreadyManaged(_, _) => {
            return Err(TestingError::UnexpectedState {
                label: "test seeder",
                detail: String::from("torrent is already managed by the seeder session"),
            });
        }
        AddTorrentResponse::ListOnly(_) => {
            return Err(TestingError::UnexpectedState {
                label: "test seeder",
                detail: String::from("backend returned list-only for a seeder add"),
            });
        }
    };
    wait_seeder_initialized(&handle, shutdown).await?;
    wait_seeder_complete(&handle, shutdown).await?;
    Ok(())
}

async fn wait_seeder_initialized(
    handle: &Arc<ManagedTorrent>,
    shutdown: &CancellationToken,
) -> Result<(), TestingError> {
    tokio::select! {
        biased;
        () = shutdown.cancelled() => Err(TestingError::UnexpectedState {
            label: "test seeder initialization",
            detail: String::from("cancelled while initializing"),
        }),
        result = tokio::time::timeout(SEEDER_READY_TIMEOUT, handle.wait_until_initialized()) => {
            match result {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(TestingError::Backend {
                    operation: "initialize_test_seeder",
                    message: error.to_string(),
                }),
                Err(_) => Err(TestingError::Timeout {
                    label: "test seeder initialization",
                    detail: String::from("seeder torrent did not initialize"),
                }),
            }
        }
    }
}

async fn wait_seeder_complete(
    handle: &Arc<ManagedTorrent>,
    shutdown: &CancellationToken,
) -> Result<(), TestingError> {
    let deadline = tokio::time::Instant::now() + SEEDER_READY_TIMEOUT;
    loop {
        let stats = handle.stats();
        if matches!(stats.state, TorrentStatsState::Error) {
            return Err(TestingError::UnexpectedState {
                label: "test seeder",
                detail: String::from("seeder torrent entered error state"),
            });
        }
        if matches!(stats.state, TorrentStatsState::Live)
            && stats.finished
            && stats.progress_bytes == stats.total_bytes
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(TestingError::Timeout {
                label: "test seeder completeness",
                detail: format!(
                    "state={:?} progress={}/{}",
                    stats.state, stats.progress_bytes, stats.total_bytes
                ),
            });
        }
        tokio::select! {
            biased;
            () = shutdown.cancelled() => {
                return Err(TestingError::UnexpectedState {
                    label: "test seeder completeness",
                    detail: String::from("cancelled while waiting for completeness"),
                });
            }
            () = tokio::time::sleep(POLL_INTERVAL) => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Bounded-deadline polling helpers
// ---------------------------------------------------------------------------

fn summary_detail(summary: &TorrentSummary) -> String {
    format!(
        "state={:?} progress={}/{} finished={}",
        summary.stats.state,
        summary.stats.progress_bytes.get(),
        summary.stats.total_bytes.get(),
        summary.stats.finished
    )
}

/// Polls `engine.summary(info_hash)` until `predicate` holds or `timeout`
/// elapses.
///
/// On expiry the error detail includes the last observed state and progress so
/// the failure message explains what stalled.
pub async fn wait_for_summary<F>(
    engine: &dyn TorrentEngine,
    info_hash: InfoHash,
    timeout: Duration,
    label: &'static str,
    predicate: F,
) -> Result<TorrentSummary, TestingError>
where
    F: Fn(&TorrentSummary) -> bool,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let summary = engine.summary(info_hash).map_err(map_engine("summary"))?;
        if predicate(&summary) {
            return Ok(summary);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(TestingError::Timeout {
                label,
                detail: summary_detail(&summary),
            });
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Waits until the torrent reaches the expected lifecycle state.
///
/// Entering `Failed` when another state was expected fails immediately with
/// the observed summary.
pub async fn wait_for_state(
    engine: &dyn TorrentEngine,
    info_hash: InfoHash,
    expected: TorrentState,
    timeout: Duration,
    label: &'static str,
) -> Result<TorrentSummary, TestingError> {
    let summary = wait_for_summary(engine, info_hash, timeout, label, |summary| {
        summary.stats.state == expected
            || (expected != TorrentState::Failed && summary.stats.state == TorrentState::Failed)
    })
    .await?;
    if summary.stats.state == expected {
        Ok(summary)
    } else {
        Err(TestingError::UnexpectedState {
            label,
            detail: format!("torrent failed: {}", summary_detail(&summary)),
        })
    }
}

/// Waits until the torrent is fully verified on disk (`finished` with all
/// bytes accounted for), returning the final summary.
pub async fn wait_for_completion(
    engine: &dyn TorrentEngine,
    info_hash: InfoHash,
    timeout: Duration,
    label: &'static str,
) -> Result<TorrentSummary, TestingError> {
    let summary = wait_for_summary(engine, info_hash, timeout, label, |summary| {
        (summary.stats.finished && summary.stats.progress_bytes == summary.stats.total_bytes)
            || summary.stats.state == TorrentState::Failed
    })
    .await?;
    if summary.stats.state == TorrentState::Failed {
        return Err(TestingError::UnexpectedState {
            label,
            detail: format!("torrent failed: {}", summary_detail(&summary)),
        });
    }
    Ok(summary)
}

/// Waits until at least `min_progress` bytes are downloaded after initial
/// verification, or the torrent fails.
///
/// Progress reported while a restored or new torrent is in
/// [`TorrentState::Checking`] measures initial checksum verification, not
/// downloaded data, so those snapshots are skipped.
pub async fn wait_for_progress(
    engine: &dyn TorrentEngine,
    info_hash: InfoHash,
    min_progress: DomainBytes,
    timeout: Duration,
    label: &'static str,
) -> Result<TorrentSummary, TestingError> {
    let summary = wait_for_summary(engine, info_hash, timeout, label, |summary| {
        summary.stats.state == TorrentState::Failed
            || (summary.stats.state != TorrentState::Checking
                && summary.stats.progress_bytes.get() >= min_progress.get())
    })
    .await?;
    if summary.stats.state == TorrentState::Failed {
        return Err(TestingError::UnexpectedState {
            label,
            detail: format!("torrent failed: {}", summary_detail(&summary)),
        });
    }
    Ok(summary)
}

/// Waits until `path` exists with exactly `expected_len` bytes.
pub async fn wait_for_file_len(
    path: &Path,
    expected_len: u64,
    timeout: Duration,
    label: &'static str,
) -> Result<(), TestingError> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        match tokio::fs::metadata(path).await {
            Ok(metadata) if metadata.len() == expected_len => return Ok(()),
            Ok(metadata) => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(TestingError::Timeout {
                        label,
                        detail: format!(
                            "file length is {}, expected {expected_len}",
                            metadata.len()
                        ),
                    });
                }
            }
            Err(error) => {
                if tokio::time::Instant::now() >= deadline {
                    return Err(TestingError::Timeout {
                        label,
                        detail: format!("file is not available: {error}"),
                    });
                }
            }
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Receives the next engine event, failing on timeout, a closed channel, or a
/// lagged subscriber.
pub async fn recv_event(
    receiver: &mut broadcast::Receiver<EngineEvent>,
    timeout: Duration,
    label: &'static str,
) -> Result<EngineEvent, TestingError> {
    match tokio::time::timeout(timeout, receiver.recv()).await {
        Ok(Ok(event)) => Ok(event),
        Ok(Err(broadcast::error::RecvError::Closed)) => Err(TestingError::UnexpectedState {
            label,
            detail: String::from("event channel closed"),
        }),
        Ok(Err(broadcast::error::RecvError::Lagged(skipped))) => {
            Err(TestingError::UnexpectedState {
                label,
                detail: format!("event subscriber lagged by {skipped} events"),
            })
        }
        Err(_) => Err(TestingError::Timeout {
            label,
            detail: String::from("no engine event received before deadline"),
        }),
    }
}
