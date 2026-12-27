//! Shared helpers for the T0.2 evaluation harness.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use librqbit::api::{Api, ApiTorrentListOpts};
use librqbit::http_api_types::PeerStatsFilter;
use librqbit::{
    AddTorrentOptions, AddTorrentResponse, ListOnlyResponse, ListenerMode, ListenerOptions,
    Session, SessionOptions, TorrentStats, TorrentStatsState,
};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tracing_subscriber::EnvFilter;

pub const KIB: u64 = 1024;
pub const MIB: u64 = 1024 * 1024;

/// librqbit keeps the handle alias in a private module; mirror it here.
pub type ManagedTorrentHandle = Arc<librqbit::ManagedTorrent>;

pub fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,engine_spike=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
}

pub fn elapsed_ms(start: std::time::Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub fn nz(value: u32) -> Result<NonZeroU32> {
    NonZeroU32::new(value).context("rate limit must be non-zero")
}

pub fn path_str(path: &Path) -> Result<String> {
    path.to_str()
        .map(ToOwned::to_owned)
        .with_context(|| format!("path is not valid UTF-8: {}", path.display()))
}

pub fn reset_dir(path: &Path) -> Result<()> {
    if path.exists() {
        std::fs::remove_dir_all(path)
            .with_context(|| format!("failed to clear {}", path.display()))?;
    }
    std::fs::create_dir_all(path)
        .with_context(|| format!("failed to create {}", path.display()))?;
    Ok(())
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

/// Fills `buf` (located at `offset` in the logical file) with deterministic bytes.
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
            let bytes = block.to_le_bytes();
            for (dst, src) in chunk.iter_mut().zip(bytes.iter()) {
                *dst = *src;
            }
        }
        if !remainder.is_empty() {
            let block = pattern_block(
                seed,
                base_block.wrapping_add(u64::try_from(total_len / 8).unwrap_or(u64::MAX)),
            );
            for (index, dst) in remainder.iter_mut().enumerate() {
                if let Some(src) = block.to_le_bytes().get(index) {
                    *dst = *src;
                }
            }
        }
        return;
    }
    for (index, byte) in buf.iter_mut().enumerate() {
        let pos = offset.wrapping_add(u64::try_from(index).unwrap_or(u64::MAX));
        let block = pattern_block(seed, pos / 8);
        let shift = (pos % 8).wrapping_mul(8);
        *byte = u8::try_from((block >> shift) & 0xff).unwrap_or(0);
    }
}

pub fn write_pattern_file(path: &Path, len: u64, seed: u64) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let mut file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut remaining = len;
    let mut offset = 0u64;
    while remaining > 0 {
        let take = remaining.min(u64::try_from(buf.len()).unwrap_or(0));
        let take_usize = usize::try_from(take).context("chunk length overflow")?;
        let slice = buf
            .get_mut(..take_usize)
            .context("chunk slice out of bounds")?;
        fill_pattern(seed, offset, slice);
        file.write_all(slice)
            .with_context(|| format!("failed writing {}", path.display()))?;
        offset = offset.wrapping_add(take);
        remaining = remaining.saturating_sub(take);
    }
    file.flush()?;
    Ok(())
}

pub fn file_matches_pattern(path: &Path, len: u64, seed: u64) -> Result<bool> {
    let meta = std::fs::metadata(path).with_context(|| format!("missing {}", path.display()))?;
    if meta.len() != len {
        return Ok(false);
    }
    let mut file =
        File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut actual = vec![0u8; 64 * 1024];
    let mut expected = vec![0u8; 64 * 1024];
    let mut remaining = len;
    let mut offset = 0u64;
    while remaining > 0 {
        let take = remaining.min(u64::try_from(actual.len()).unwrap_or(0));
        let take_usize = usize::try_from(take).context("chunk length overflow")?;
        let actual_slice = actual
            .get_mut(..take_usize)
            .context("actual slice out of bounds")?;
        let expected_slice = expected
            .get_mut(..take_usize)
            .context("expected slice out of bounds")?;
        file.read_exact(actual_slice)
            .with_context(|| format!("short read on {}", path.display()))?;
        fill_pattern(seed, offset, expected_slice);
        if actual_slice != expected_slice {
            return Ok(false);
        }
        offset = offset.wrapping_add(take);
        remaining = remaining.saturating_sub(take);
    }
    Ok(true)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn sha256_file_blocking(path: &Path) -> Result<String> {
    let mut file =
        File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .with_context(|| format!("failed reading {}", path.display()))?;
        if n == 0 {
            break;
        }
        let slice = buf.get(..n).context("read length out of bounds")?;
        hasher.update(slice);
    }
    Ok(hex(hasher.finalize().as_slice()))
}

pub async fn sha256_file(path: &Path) -> Result<String> {
    let owned = path.to_path_buf();
    tokio::task::spawn_blocking(move || sha256_file_blocking(&owned))
        .await
        .context("hash task join failed")?
}

pub fn zero_file_prefix(path: &Path, len: u64) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .open(path)
        .with_context(|| format!("failed to open {} for zeroing", path.display()))?;
    file.seek(SeekFrom::Start(0))?;
    let zeros = vec![0u8; 1024 * 1024];
    let mut remaining = len;
    while remaining > 0 {
        let take = remaining.min(u64::try_from(zeros.len()).unwrap_or(0));
        let take_usize = usize::try_from(take).context("zero chunk overflow")?;
        let slice = zeros
            .get(..take_usize)
            .context("zero slice out of bounds")?;
        file.write_all(slice)?;
        remaining = remaining.saturating_sub(take);
    }
    file.flush()?;
    Ok(())
}

pub fn read_bitv_bits(path: &Path) -> Result<u64> {
    let bytes =
        std::fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    let mut bits = 0u64;
    for byte in bytes {
        bits = bits.saturating_add(u64::from(byte.count_ones()));
    }
    Ok(bits)
}

// ---------------------------------------------------------------------------
// Process resource sampling (Windows FFI, zero stubs elsewhere)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct ProcessSample {
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: u64,
    pub pagefile_usage_bytes: u64,
    pub peak_pagefile_usage_bytes: u64,
    pub io_read_bytes: u64,
    pub io_write_bytes: u64,
    pub io_read_ops: u64,
    pub io_write_ops: u64,
}

#[cfg(windows)]
mod winapi {
    use super::ProcessSample;
    use anyhow::{Context, Result, ensure};
    use std::ffi::c_void;
    use std::mem::size_of;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
        fn GetProcessIoCounters(process: *mut c_void, counters: *mut IoCounters) -> i32;
    }

    pub fn sample() -> Result<ProcessSample> {
        let cb = u32::try_from(size_of::<ProcessMemoryCounters>())
            .context("ProcessMemoryCounters size overflow")?;
        let mut memory = ProcessMemoryCounters {
            cb,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let mut io = IoCounters::default();
        let (mem_ok, io_ok) = unsafe {
            let process = GetCurrentProcess();
            let mem = K32GetProcessMemoryInfo(process, &mut memory, cb);
            let io_res = GetProcessIoCounters(process, &mut io);
            (mem, io_res)
        };
        ensure!(mem_ok != 0, "K32GetProcessMemoryInfo failed");
        ensure!(io_ok != 0, "GetProcessIoCounters failed");
        let conv = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);
        Ok(ProcessSample {
            working_set_bytes: conv(memory.working_set_size),
            peak_working_set_bytes: conv(memory.peak_working_set_size),
            pagefile_usage_bytes: conv(memory.pagefile_usage),
            peak_pagefile_usage_bytes: conv(memory.peak_pagefile_usage),
            io_read_bytes: io.read_transfer_count,
            io_write_bytes: io.write_transfer_count,
            io_read_ops: io.read_operation_count,
            io_write_ops: io.write_operation_count,
        })
    }
}

pub fn process_sample() -> Result<ProcessSample> {
    #[cfg(windows)]
    {
        winapi::sample()
    }
    #[cfg(not(windows))]
    {
        Ok(ProcessSample::default())
    }
}

pub fn dur_us(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

pub fn sample_json() -> Result<Value> {
    let sample = process_sample()?;
    Ok(json!({
        "working_set_bytes": sample.working_set_bytes,
        "working_set_mib": sample.working_set_bytes / MIB,
        "peak_working_set_bytes": sample.peak_working_set_bytes,
        "peak_working_set_mib": sample.peak_working_set_bytes / MIB,
        "pagefile_usage_bytes": sample.pagefile_usage_bytes,
        "pagefile_usage_mib": sample.pagefile_usage_bytes / MIB,
        "peak_pagefile_usage_bytes": sample.peak_pagefile_usage_bytes,
        "io_read_bytes": sample.io_read_bytes,
        "io_write_bytes": sample.io_write_bytes,
    }))
}

pub fn measure_lists(api: &Api, iterations: u32) -> Result<Value> {
    let iters = iterations.max(1);
    let iters_u64 = u64::from(iters);
    let mut plain_total = 0u64;
    let mut plain_max = 0u64;
    let mut plain_count = 0usize;
    for _ in 0..iters {
        let started = std::time::Instant::now();
        let list = api.api_torrent_list();
        let us = dur_us(started.elapsed());
        plain_total = plain_total.saturating_add(us);
        plain_max = plain_max.max(us);
        plain_count = list.torrents.len();
    }
    let mut stats_total = 0u64;
    let mut stats_max = 0u64;
    let mut stats_count = 0usize;
    let mut stats_with_stats = 0usize;
    for _ in 0..iters {
        let started = std::time::Instant::now();
        let list = api.api_torrent_list_ext(ApiTorrentListOpts { with_stats: true });
        let us = dur_us(started.elapsed());
        stats_total = stats_total.saturating_add(us);
        stats_max = stats_max.max(us);
        stats_count = list.torrents.len();
        stats_with_stats = list.torrents.iter().filter(|t| t.stats.is_some()).count();
    }
    Ok(json!({
        "iterations": iters,
        "count": plain_count,
        "plain_avg_us": plain_total / iters_u64,
        "plain_max_us": plain_max,
        "stats_count": stats_count,
        "stats_with_stats": stats_with_stats,
        "stats_avg_us": stats_total / iters_u64,
        "stats_max_us": stats_max,
    }))
}

pub fn persistence_summary(dir: &Path) -> Result<Value> {
    let mut session_json_bytes = 0u64;
    let mut torrent_files = 0u64;
    let mut bitv_files = 0u64;
    let mut bitv_bytes = 0u64;
    let mut bitv_set_bits = 0u64;
    let mut total_bytes = 0u64;
    let mut other_files = 0u64;
    let entries =
        std::fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("failed to list {}", dir.display()))?;
        let path = entry.path();
        let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
        total_bytes = total_bytes.saturating_add(len);
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("json") => {
                session_json_bytes = session_json_bytes.max(len);
            }
            Some("torrent") => {
                torrent_files = torrent_files.saturating_add(1);
            }
            Some("bitv") => {
                bitv_files = bitv_files.saturating_add(1);
                bitv_bytes = bitv_bytes.saturating_add(len);
                bitv_set_bits = bitv_set_bits.saturating_add(read_bitv_bits(&path)?);
            }
            _ => {
                other_files = other_files.saturating_add(1);
            }
        }
    }
    Ok(json!({
        "session_json_bytes": session_json_bytes,
        "session_json_mib": session_json_bytes / MIB,
        "torrent_files": torrent_files,
        "bitv_files": bitv_files,
        "bitv_bytes": bitv_bytes,
        "bitv_set_bits": bitv_set_bits,
        "other_files": other_files,
        "total_bytes": total_bytes,
        "total_mib": total_bytes / MIB,
    }))
}

// ---------------------------------------------------------------------------
// Loopback tracker / static HTTP server
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ServerState {
    peers: HashMap<String, Vec<SocketAddr>>,
    files: HashMap<String, Bytes>,
    announces: HashMap<String, u64>,
}

pub struct TestServer {
    addr: SocketAddr,
    state: Arc<Mutex<ServerState>>,
    task: tokio::task::JoinHandle<()>,
}

impl TestServer {
    pub async fn start() -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .context("failed to bind loopback test server")?;
        let addr = listener
            .local_addr()
            .context("missing test server address")?;
        let state = Arc::new(Mutex::new(ServerState::default()));
        let task_state = state.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let conn_state = task_state.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, conn_state).await;
                });
            }
        });
        Ok(Self { addr, state, task })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn tracker_url(&self, key: &str) -> String {
        format!("http://{}/announce/{}", self.addr, key)
    }

    pub fn set_peers(&self, route: &str, peers: Vec<SocketAddr>) -> Result<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| anyhow!("test server state poisoned"))?;
        guard.peers.insert(route.to_owned(), peers);
        Ok(())
    }

    pub fn set_file(&self, route: &str, bytes: Bytes) -> Result<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| anyhow!("test server state poisoned"))?;
        guard.files.insert(route.to_owned(), bytes);
        Ok(())
    }

    pub fn announce_count(&self, route: &str) -> Result<u64> {
        let guard = self
            .state
            .lock()
            .map_err(|_| anyhow!("test server state poisoned"))?;
        Ok(guard.announces.get(route).copied().unwrap_or(0))
    }

    pub fn stop(&self) {
        self.task.abort();
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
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

async fn read_request_head(stream: &mut TcpStream) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut temp = [0u8; 2048];
    loop {
        let n = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut temp))
            .await
            .context("timed out reading request")??;
        if n == 0 {
            break;
        }
        let chunk = temp.get(..n).context("read length out of bounds")?;
        buf.extend_from_slice(chunk);
        if buf.windows(4).any(|window| window == b"\r\n\r\n") || buf.len() > 16 * 1024 {
            break;
        }
    }
    Ok(buf)
}

async fn handle_connection(mut stream: TcpStream, state: Arc<Mutex<ServerState>>) -> Result<()> {
    let head = read_request_head(&mut stream).await?;
    let text = String::from_utf8_lossy(&head);
    let first_line = text.lines().next().unwrap_or_default();
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    if method != "GET" {
        write_http_response(&mut stream, 405, "text/plain", b"method not allowed").await?;
        return Ok(());
    }
    let route = target.split('?').next().unwrap_or(target);
    if route.starts_with("/announce") {
        let peers = {
            let mut guard = state
                .lock()
                .map_err(|_| anyhow!("test server state poisoned"))?;
            let entry = guard.announces.entry(route.to_owned()).or_insert(0);
            *entry = entry.saturating_add(1);
            guard.peers.get(route).cloned().unwrap_or_default()
        };
        let compact = compact_ipv4(&peers);
        let complete = u64::try_from(peers.len()).unwrap_or(0);
        let mut body = Vec::new();
        body.extend_from_slice(
            format!("d8:completei{complete}e10:incompletei0e8:intervali1e5:peers").as_bytes(),
        );
        body.extend_from_slice(format!("{}:", compact.len()).as_bytes());
        body.extend_from_slice(&compact);
        body.push(b'e');
        write_http_response(&mut stream, 200, "text/plain", &body).await?;
        return Ok(());
    }
    let file = {
        let guard = state
            .lock()
            .map_err(|_| anyhow!("test server state poisoned"))?;
        guard.files.get(route).cloned()
    };
    match file {
        Some(bytes) => {
            write_http_response(&mut stream, 200, "application/x-bittorrent", &bytes).await?;
        }
        None => {
            write_http_response(&mut stream, 404, "text/plain", b"not found").await?;
        }
    }
    Ok(())
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> Result<()> {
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
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// librqbit session helpers
// ---------------------------------------------------------------------------

pub fn local_session_options(listen_addr: SocketAddr, mode: ListenerMode) -> SessionOptions {
    SessionOptions {
        dht: None,
        disable_local_service_discovery: true,
        listen: Some(ListenerOptions {
            mode,
            listen_addr,
            enable_upnp_port_forwarding: false,
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn expect_added(response: AddTorrentResponse) -> Result<(usize, ManagedTorrentHandle)> {
    match response {
        AddTorrentResponse::Added(id, handle) => Ok((id, handle)),
        AddTorrentResponse::AlreadyManaged(id, _) => {
            bail!("torrent was already managed (id {id})")
        }
        AddTorrentResponse::ListOnly(_) => bail!("expected added response, got list-only"),
    }
}

pub fn expect_list_only(response: AddTorrentResponse) -> Result<ListOnlyResponse> {
    match response {
        AddTorrentResponse::ListOnly(resp) => Ok(resp),
        AddTorrentResponse::Added(_, _) => bail!("expected list-only response, got added"),
        AddTorrentResponse::AlreadyManaged(id, _) => {
            bail!("expected list-only response, already managed id {id}")
        }
    }
}

pub fn state_name(state: &TorrentStatsState) -> &'static str {
    match state {
        TorrentStatsState::Initializing { paused: true } => "initializing_paused",
        TorrentStatsState::Initializing { paused: false } => "initializing",
        TorrentStatsState::Live => "live",
        TorrentStatsState::Paused => "paused",
        TorrentStatsState::Error => "error",
    }
}

pub fn stats_summary(stats: &TorrentStats) -> Value {
    let mut value = serde_json::to_value(stats).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "state".to_owned(),
            Value::String(state_name(&stats.state).to_owned()),
        );
        object.insert("finished".to_owned(), Value::Bool(stats.finished));
    }
    value
}

pub async fn stop_session(session: &Arc<Session>) {
    session.stop().await;
}

pub async fn wait_for_live(
    handle: &ManagedTorrentHandle,
    timeout: Duration,
    label: &str,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let stats = handle.stats();
        match stats.state {
            TorrentStatsState::Live => return Ok(()),
            TorrentStatsState::Error => {
                bail!("{label}: torrent entered error state: {:?}", stats.error)
            }
            _ => {}
        }
        if tokio::time::Instant::now() >= deadline {
            bail!(
                "{label}: timed out waiting for live state (state={}, progress={})",
                state_name(&stats.state),
                stats.progress_bytes
            );
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn wait_for_paused(
    handle: &ManagedTorrentHandle,
    timeout: Duration,
    label: &str,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let stats = handle.stats();
        match stats.state {
            TorrentStatsState::Paused => return Ok(()),
            TorrentStatsState::Error => {
                bail!("{label}: torrent entered error state: {:?}", stats.error)
            }
            _ => {}
        }
        if tokio::time::Instant::now() >= deadline {
            bail!(
                "{label}: timed out waiting for paused state (state={})",
                state_name(&stats.state)
            );
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn wait_until_initialized(
    handle: &ManagedTorrentHandle,
    timeout: Duration,
    label: &str,
) -> Result<()> {
    tokio::time::timeout(timeout, handle.wait_until_initialized())
        .await
        .map_err(|_| anyhow!("{label}: timed out waiting for initialization"))?
        .with_context(|| format!("{label}: initialization failed"))
}

pub async fn wait_until_completed(
    handle: &ManagedTorrentHandle,
    timeout: Duration,
    label: &str,
) -> Result<()> {
    tokio::time::timeout(timeout, handle.wait_until_completed())
        .await
        .map_err(|_| {
            let stats = handle.stats();
            anyhow!(
                "{label}: timed out waiting for completion (state={}, progress={}/{})",
                state_name(&stats.state),
                stats.progress_bytes,
                stats.total_bytes
            )
        })?
        .with_context(|| format!("{label}: completion failed"))
}

pub async fn wait_progress_at_least(
    handle: &ManagedTorrentHandle,
    threshold: u64,
    timeout: Duration,
    label: &str,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let stats = handle.stats();
        if stats.progress_bytes >= threshold {
            return Ok(());
        }
        if matches!(stats.state, TorrentStatsState::Error) {
            bail!("{label}: torrent entered error state: {:?}", stats.error);
        }
        if tokio::time::Instant::now() >= deadline {
            bail!(
                "{label}: timed out waiting for progress >= {threshold} (got {})",
                stats.progress_bytes
            );
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub async fn wait_file_progress(
    handle: &ManagedTorrentHandle,
    file_index: usize,
    expected_bytes: u64,
    timeout: Duration,
    label: &str,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let stats = handle.stats();
        let current = stats.file_progress.get(file_index).copied().unwrap_or(0);
        if current >= expected_bytes {
            return Ok(());
        }
        if matches!(stats.state, TorrentStatsState::Error) {
            bail!("{label}: torrent entered error state: {:?}", stats.error);
        }
        if tokio::time::Instant::now() >= deadline {
            bail!(
                "{label}: timed out waiting for file {file_index} progress >= {expected_bytes} (got {current})"
            );
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub fn peer_snapshot_value(api: &Api, id: usize) -> Result<Value> {
    let snapshot = api
        .api_peer_stats(id.into(), PeerStatsFilter::default())
        .map_err(|e| anyhow!("api_peer_stats failed: {e}"))?;
    Ok(serde_json::to_value(snapshot)?)
}

pub fn peer_stats_all_value(api: &Api, id: usize) -> Result<Value> {
    let filter: PeerStatsFilter = serde_json::from_value(json!({"state": "all"}))
        .context("failed to build all-state peer stats filter")?;
    let snapshot = api
        .api_peer_stats(id.into(), filter)
        .map_err(|e| anyhow!("api_peer_stats(all) failed: {e}"))?;
    Ok(serde_json::to_value(snapshot)?)
}

pub fn peer_count(snapshot: &Value) -> usize {
    snapshot
        .get("peers")
        .and_then(Value::as_object)
        .map(|map| map.len())
        .unwrap_or(0)
}

pub fn peer_conn_kinds(snapshot: &Value) -> Vec<String> {
    let mut kinds = Vec::new();
    if let Some(peers) = snapshot.get("peers").and_then(Value::as_object) {
        for peer in peers.values() {
            if let Some(kind) = peer.get("conn_kind").and_then(Value::as_str) {
                kinds.push(kind.to_owned());
            }
        }
    }
    kinds.sort();
    kinds
}

pub fn torrent_list_count(api: &Api) -> usize {
    api.api_torrent_list().torrents.len()
}

pub fn announced(server: &TestServer, key: &str) -> u64 {
    server
        .announce_count(&format!("/announce/{key}"))
        .unwrap_or(0)
}

pub fn add_opts(output_folder: &Path) -> Result<AddTorrentOptions> {
    Ok(AddTorrentOptions {
        output_folder: Some(path_str(output_folder)?),
        overwrite: true,
        force_tracker_interval: Some(Duration::from_secs(1)),
        ..Default::default()
    })
}

pub async fn read_exact_timeout<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut [u8],
    timeout: Duration,
    label: &str,
) -> Result<()> {
    tokio::time::timeout(timeout, reader.read_exact(buf))
        .await
        .map_err(|_| anyhow!("{label}: timed out reading {} bytes", buf.len()))?
        .with_context(|| format!("{label}: read failed"))?;
    Ok(())
}
