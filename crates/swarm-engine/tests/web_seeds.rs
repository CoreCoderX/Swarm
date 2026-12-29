//! BEP 19 web-seed downloads: the vendored engine, the hardened HTTP client
//! and adapter wiring. Everything runs against loopback range servers; no
//! real network is used.

#![cfg(feature = "testing")]

mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{WAIT, loopback_config, start_engine, u32_from};
use swarm_domain::TorrentState;
use swarm_engine::testing::{
    KIB, TestingError, create_torrent_bytes, wait_for_completion, wait_for_pattern_file,
    wait_for_state, write_pattern_file,
};
use swarm_engine::{
    AddOptions, PreviewOptions, TorrentEngine, TorrentSource, WebSeedSnapshot, WebSeedState,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// One recorded HTTP request: path and optional `Range` header.
#[derive(Debug, Clone)]
struct RecordedRequest {
    path: String,
    range: Option<String>,
}

/// Minimal loopback HTTP server serving byte ranges of named files.
struct RangeServer {
    addr: SocketAddr,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    shutdown: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl RangeServer {
    async fn start(files: HashMap<String, Vec<u8>>) -> Result<Self, TestingError> {
        let listener =
            TcpListener::bind(("127.0.0.1", 0))
                .await
                .map_err(|_| TestingError::Backend {
                    operation: "bind_range_server",
                    message: "loopback bind failed".to_owned(),
                })?;
        let addr = listener.local_addr().map_err(|_| TestingError::Backend {
            operation: "bind_range_server",
            message: "local addr failed".to_owned(),
        })?;
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&requests);
        let (shutdown, mut stop) = tokio::sync::oneshot::channel::<()>();
        let files = Arc::new(files);
        let task = tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    _ = &mut stop => break,
                    accepted = listener.accept() => accepted,
                };
                let Ok((stream, _)) = accepted else {
                    break;
                };
                let files = Arc::clone(&files);
                let recorded = Arc::clone(&recorded);
                tokio::spawn(async move {
                    let _ = serve_connection(stream, &files, &recorded).await;
                });
            }
        });
        Ok(Self {
            addr,
            requests,
            shutdown,
            task,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    async fn stop(self) {
        let _ = self.shutdown.send(());
        let _ = self.task.await;
    }
}

async fn serve_connection(
    mut stream: tokio::net::TcpStream,
    files: &HashMap<String, Vec<u8>>,
    recorded: &Mutex<Vec<RecordedRequest>>,
) -> std::io::Result<()> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 512];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        let Some(part) = chunk.get(..read) else {
            return Ok(());
        };
        buffer.extend_from_slice(part);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 16 * 1024 {
            return Ok(());
        }
    }
    let head = String::from_utf8_lossy(&buffer);
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_owned();
    let mut range = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_owned());
        }
    }
    if let Ok(mut guard) = recorded.lock() {
        guard.push(RecordedRequest {
            path: path.clone(),
            range: range.clone(),
        });
    }
    let Some(body) = files.get(&path) else {
        stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await?;
        return Ok(());
    };
    let (status, extra, payload): (&str, String, &[u8]) = match range
        .as_deref()
        .and_then(|value| parse_range(value, body.len()))
        .and_then(|(start, end)| body.get(start..=end).map(|part| (start, end, part)))
    {
        Some((start, end, part)) => (
            "206 Partial Content",
            format!("Content-Range: bytes {start}-{end}/{}\r\n", body.len()),
            part,
        ),
        None => ("200 OK", String::new(), body.as_slice()),
    };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(payload).await?;
    Ok(())
}

fn parse_range(value: &str, total: usize) -> Option<(usize, usize)> {
    let rest = value.trim().strip_prefix("bytes=")?;
    let (start, end) = rest.split_once('-')?;
    let start: usize = start.parse().ok()?;
    let end: usize = end.parse().ok()?;
    if start > end || end >= total {
        return None;
    }
    Some((start, end))
}

/// Waits until the single web seed reports the expected delivered bytes and
/// has gone idle after the torrent finished.
async fn wait_for_web_seed_idle(
    engine: &dyn TorrentEngine,
    info_hash: swarm_domain::InfoHash,
    expected_bytes: u64,
    label: &'static str,
) -> Result<WebSeedSnapshot, TestingError> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let seeds = engine
            .web_seeds(info_hash)
            .map_err(|_| TestingError::UnexpectedState {
                label,
                detail: "web seed snapshot unavailable".to_owned(),
            })?;
        if seeds.len() == 1
            && let Some(seed) = seeds.into_iter().next()
            && seed.downloaded_bytes.get() == expected_bytes
            && seed.state == WebSeedState::Idle
        {
            return Ok(seed);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(TestingError::UnexpectedState {
                label,
                detail: "web seed did not report the delivered byte count and idle state"
                    .to_owned(),
            });
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Inserts a BEP 19 `url-list` value into serialized `.torrent` bytes.
fn torrent_with_url_list(mut torrent: Vec<u8>, raw_value: &[u8]) -> Vec<u8> {
    assert_eq!(torrent.pop(), Some(b'e'), "top-level dict terminator");
    torrent.extend_from_slice(b"8:url-list");
    torrent.extend_from_slice(raw_value);
    torrent.push(b'e');
    torrent
}

fn url_list_value(urls: &[String]) -> Vec<u8> {
    let mut value = Vec::new();
    value.push(b'l');
    for url in urls {
        value.extend_from_slice(format!("{}:", url.len()).as_bytes());
        value.extend_from_slice(url.as_bytes());
    }
    value.push(b'e');
    value
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn single_file_downloads_from_a_web_seed_without_peers() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_root = workspace.path().join("seed");
    let source = seed_root.join("single-demo.bin");
    let len = 160 * KIB;
    write_pattern_file(&source, len, 71)?;
    let data = std::fs::read(&source).expect("read source");

    let torrent =
        create_torrent_bytes(&source, Some("single-demo"), Vec::new(), u32_from(32 * KIB)).await?;
    let mut server_files = HashMap::new();
    server_files.insert("/files/single-demo.bin".to_owned(), data);
    let server = RangeServer::start(server_files).await?;
    let url = server.url("/files/single-demo.bin");
    let bytes = torrent_with_url_list(
        torrent.bytes.to_vec(),
        &url_list_value(std::slice::from_ref(&url)),
    );

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    engine
        .add(TorrentSource::TorrentFile(bytes), AddOptions::default())
        .await
        .expect("add web-seed torrent");
    wait_for_completion(&engine, torrent.info_hash, WAIT, "single web seed").await?;
    let output = download_root.join("single-demo");
    wait_for_pattern_file(&output, len, 71, WAIT, "downloaded single file").await?;
    let seed =
        wait_for_web_seed_idle(&engine, torrent.info_hash, len, "single web seed stats").await?;
    assert_eq!(seed.url, url);
    let requests = server.requests();
    assert!(!requests.is_empty(), "the web seed must be contacted");
    assert!(
        requests
            .iter()
            .all(|request| request.path == "/files/single-demo.bin"),
        "unexpected web seed paths: {requests:?}"
    );
    assert!(
        requests.iter().all(|request| request
            .range
            .as_deref()
            .is_some_and(|r| r.starts_with("bytes="))),
        "every web-seed request must ask for a byte range: {requests:?}"
    );
    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multi_file_downloads_from_a_web_seed_without_peers() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_root = workspace.path().join("seed").join("web-demo");
    let files = [
        ("one.bin", 96 * KIB, 81_u64),
        ("nested/two.bin", 200 * KIB, 82),
    ];
    for (relative, len, seed) in files {
        write_pattern_file(&seed_root.join(relative), len, seed)?;
    }

    let torrent =
        create_torrent_bytes(&seed_root, Some("web-demo"), Vec::new(), u32_from(32 * KIB)).await?;
    let mut server_files = HashMap::new();
    server_files.insert(
        "/files/web-demo/one.bin".to_owned(),
        std::fs::read(seed_root.join("one.bin")).expect("read one"),
    );
    server_files.insert(
        "/files/web-demo/nested/two.bin".to_owned(),
        std::fs::read(seed_root.join("nested/two.bin")).expect("read two"),
    );
    let server = RangeServer::start(server_files).await?;
    let url = server.url("/files/");
    let bytes = torrent_with_url_list(
        torrent.bytes.to_vec(),
        &url_list_value(std::slice::from_ref(&url)),
    );

    let download_root = workspace.path().join("downloads");
    let engine = start_engine(loopback_config(&download_root)).await;
    engine
        .add(TorrentSource::TorrentFile(bytes), AddOptions::default())
        .await
        .expect("add multi-file web-seed torrent");
    wait_for_completion(&engine, torrent.info_hash, WAIT, "multi web seed").await?;
    for (relative, len, seed) in files {
        let output = download_root.join("web-demo").join(relative);
        wait_for_pattern_file(&output, len, seed, WAIT, "downloaded multi file").await?;
    }
    let total_bytes = 296 * KIB;
    let seed = wait_for_web_seed_idle(
        &engine,
        torrent.info_hash,
        total_bytes,
        "multi web seed stats",
    )
    .await?;
    assert_eq!(seed.url, url);
    let paths: Vec<String> = server
        .requests()
        .into_iter()
        .map(|request| request.path)
        .collect();
    assert!(
        paths.iter().any(|path| path == "/files/web-demo/one.bin"),
        "first file requested: {paths:?}"
    );
    assert!(
        paths
            .iter()
            .any(|path| path == "/files/web-demo/nested/two.bin"),
        "nested file requested with the BEP 19 path: {paths:?}"
    );
    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_web_seed_is_never_contacted() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_root = workspace.path().join("seed");
    let source = seed_root.join("private-demo.bin");
    let len = 128 * KIB;
    write_pattern_file(&source, len, 91)?;
    let data = std::fs::read(&source).expect("read source");

    let torrent = create_torrent_bytes(
        &source,
        Some("private-demo"),
        Vec::new(),
        u32_from(32 * KIB),
    )
    .await?;
    let mut server_files = HashMap::new();
    server_files.insert("/private-demo.bin".to_owned(), data);
    let server = RangeServer::start(server_files).await?;
    let url = server.url("/private-demo.bin");
    let bytes = torrent_with_url_list(torrent.bytes.to_vec(), &url_list_value(&[url]));

    let download_root = workspace.path().join("downloads");
    // Explicitly production network policy: the loopback seed is rejected
    // before any request is sent.
    let mut config = loopback_config(&download_root);
    config.allow_private_test_network = false;
    let engine = start_engine(config).await;
    engine
        .add(TorrentSource::TorrentFile(bytes), AddOptions::default())
        .await
        .expect("hostile url-list must not make the torrent unreadable");
    wait_for_state(
        &engine,
        torrent.info_hash,
        TorrentState::Downloading,
        WAIT,
        "torrent active without web seed",
    )
    .await?;
    // Negative assertion: give the worker loop a bounded chance to (not)
    // send a request. Nothing else drives the download because there are no
    // trackers or peers.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        server.requests().is_empty(),
        "a private web seed must never be contacted"
    );
    let summary = engine
        .summary(torrent.info_hash)
        .expect("summary of active torrent");
    assert_eq!(summary.stats.progress_bytes.get(), 0);
    assert!(!summary.stats.finished);
    engine.shutdown().await.expect("shutdown");
    server.stop().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_and_unsafe_url_lists_are_ignored() -> Result<(), TestingError> {
    let workspace = TempDir::new().expect("temp workspace");
    let seed_root = workspace.path().join("seed");
    let source = seed_root.join("safe.bin");
    write_pattern_file(&source, 64 * KIB, 99)?;
    let torrent =
        create_torrent_bytes(&source, Some("safe-demo"), Vec::new(), u32_from(32 * KIB)).await?;

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("integer", b"i42e".to_vec()),
        ("dictionary", b"d1:ai1ee".to_vec()),
        (
            "unsafe schemes",
            url_list_value(&[
                "ftp://example.com/file".to_owned(),
                "file:///etc/passwd".to_owned(),
                "javascript:alert(1)".to_owned(),
                "http://user:pass@example.com/file".to_owned(),
            ]),
        ),
        ("garbage entries", b"l3:abc4:nulli7e3:ftp3:zzze".to_vec()),
    ];
    for (label, raw) in cases {
        let bytes = torrent_with_url_list(torrent.bytes.to_vec(), &raw);
        let preview = engine_preview(&workspace, bytes).await?;
        assert_eq!(
            preview.info_hash, torrent.info_hash,
            "{label}: metadata still parses"
        );
    }
    Ok(())
}

async fn engine_preview(
    workspace: &TempDir,
    bytes: Vec<u8>,
) -> Result<swarm_engine::TorrentPreview, TestingError> {
    let download_root = workspace.path().join("preview-downloads");
    std::fs::create_dir_all(&download_root).map_err(|_| TestingError::Backend {
        operation: "preview",
        message: "create preview root".to_owned(),
    })?;
    let engine = start_engine(loopback_config(&download_root)).await;
    let preview = engine
        .preview(
            TorrentSource::TorrentFile(bytes),
            PreviewOptions {
                output_folder: None,
                trackers: Vec::new(),
            },
        )
        .await
        .map_err(|_| TestingError::Backend {
            operation: "preview",
            message: "preview failed".to_owned(),
        })?;
    engine.shutdown().await.map_err(|_| TestingError::Backend {
        operation: "preview",
        message: "shutdown".to_owned(),
    })?;
    Ok(preview)
}
