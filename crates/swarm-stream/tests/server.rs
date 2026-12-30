//! Loopback stream server integration tests (headers, ranges, limits, and
//! disconnect cancellation).

#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::io::SeekFrom;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use swarm_stream::server::StreamReader;
use swarm_stream::{MAX_STREAM_SESSIONS, StreamError, StreamServer, StreamSource};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;

#[derive(Debug)]
struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn has_header(&self, name: &str) -> bool {
        self.header(name).is_some()
    }
}

async fn send_raw(addr: std::net::SocketAddr, request: &str) -> HttpResponse {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    stream.write_all(request.as_bytes()).await.expect("write");
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut raw))
        .await
        .expect("response deadline")
        .expect("read response");
    parse_response(&raw)
}

fn parse_response(raw: &[u8]) -> HttpResponse {
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("header terminator");
    let head = std::str::from_utf8(&raw[..split]).expect("ascii head");
    let mut lines = head.split("\r\n");
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("numeric status");
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let body = raw[split + 4..].to_vec();
    HttpResponse {
        status,
        headers,
        body,
    }
}

fn host_header(addr: std::net::SocketAddr) -> String {
    format!("127.0.0.1:{}", addr.port())
}

fn get_request(addr: std::net::SocketAddr, path: &str, extra: &str) -> String {
    format!(
        "GET {path} HTTP/1.1\r\nHost: {}\r\n{extra}Connection: close\r\n\r\n",
        host_header(addr)
    )
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from(index % 251).unwrap_or(0))
        .collect()
}

fn pattern_at(offset: u64, len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| u8::try_from((offset + u64::try_from(index).unwrap_or(0)) % 251).unwrap_or(0))
        .collect()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn serves_full_partial_head_and_rejects_bad_requests() {
    let server = StreamServer::start().await.expect("server starts");
    let addr = server.addr();
    assert_eq!(addr.ip(), std::net::Ipv4Addr::LOCALHOST);
    let data = pattern(1000);
    let session = server
        .register_media_bytes("video/mp4", Bytes::from(data.clone()))
        .expect("register media");
    assert_eq!(session.token.len(), 64);
    assert!(
        session
            .url
            .starts_with(&format!("http://127.0.0.1:{}/stream/", addr.port()))
    );

    // Full GET: 200 with all headers and no CORS.
    let full = send_raw(
        addr,
        &get_request(addr, &format!("/stream/{}", session.token), ""),
    )
    .await;
    assert_eq!(full.status, 200);
    assert_eq!(full.header("content-type"), Some("video/mp4"));
    assert_eq!(full.header("accept-ranges"), Some("bytes"));
    assert_eq!(full.header("content-length"), Some("1000"));
    assert_eq!(full.header("cache-control"), Some("no-store"));
    assert_eq!(full.header("x-content-type-options"), Some("nosniff"));
    assert!(!full.has_header("access-control-allow-origin"));
    assert!(!full.has_header("access-control-allow-methods"));
    assert_eq!(full.body, data);

    // Partial range.
    let partial = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token),
            "Range: bytes=10-19\r\n",
        ),
    )
    .await;
    assert_eq!(partial.status, 206);
    assert_eq!(partial.header("content-range"), Some("bytes 10-19/1000"));
    assert_eq!(partial.header("content-length"), Some("10"));
    assert_eq!(partial.body, pattern_at(10, 10));

    // Clamped end.
    let clamped = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token),
            "Range: bytes=990-5000\r\n",
        ),
    )
    .await;
    assert_eq!(clamped.status, 206);
    assert_eq!(clamped.header("content-range"), Some("bytes 990-999/1000"));
    assert_eq!(clamped.body, pattern_at(990, 10));

    // Open-ended range.
    let open = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token),
            "Range: bytes=997-\r\n",
        ),
    )
    .await;
    assert_eq!(open.status, 206);
    assert_eq!(open.header("content-range"), Some("bytes 997-999/1000"));
    assert_eq!(open.body, pattern_at(997, 3));

    // Suffix range.
    let suffix = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token),
            "Range: bytes=-5\r\n",
        ),
    )
    .await;
    assert_eq!(suffix.status, 206);
    assert_eq!(suffix.header("content-range"), Some("bytes 995-999/1000"));
    assert_eq!(suffix.body, pattern_at(995, 5));

    // HEAD with range: headers only, no body.
    let head = send_raw(
        addr,
        &format!(
            "HEAD /stream/{} HTTP/1.1\r\nHost: {}\r\nRange: bytes=0-9\r\nConnection: close\r\n\r\n",
            session.token,
            host_header(addr)
        ),
    )
    .await;
    assert_eq!(head.status, 206);
    assert_eq!(head.header("content-length"), Some("10"));
    assert_eq!(head.header("content-range"), Some("bytes 0-9/1000"));
    assert_eq!(head.body, Vec::<u8>::new());

    // Invalid, multi, and unsatisfiable ranges all return 416 with */len.
    for range in [
        "bytes=1000-",
        "bytes=5-2",
        "bytes=0-1,3-4",
        "bytes=abc",
        "items=0-1",
        "bytes=-0",
    ] {
        let response = send_raw(
            addr,
            &get_request(
                addr,
                &format!("/stream/{}", session.token),
                &format!("Range: {range}\r\n"),
            ),
        )
        .await;
        assert_eq!(response.status, 416, "range {range}");
        assert_eq!(
            response.header("content-range"),
            Some("bytes */1000"),
            "range {range}"
        );
        assert_eq!(response.body, Vec::<u8>::new());
    }

    // Wrong, missing Host -> 403.
    let wrong_host = send_raw(
        addr,
        &format!(
            "GET /stream/{} HTTP/1.1\r\nHost: evil.example:{}\r\nConnection: close\r\n\r\n",
            session.token,
            addr.port()
        ),
    )
    .await;
    assert_eq!(wrong_host.status, 403);
    let missing_host = send_raw(
        addr,
        &format!(
            "GET /stream/{} HTTP/1.1\r\nConnection: close\r\n\r\n",
            session.token
        ),
    )
    .await;
    assert_eq!(missing_host.status, 403);

    // Origins: absent allowed (tested above); hostile/null rejected; Tauri and
    // same loopback allowed.
    for origin in ["http://evil.example", "null", "https://127.0.0.1:1"] {
        let response = send_raw(
            addr,
            &get_request(
                addr,
                &format!("/stream/{}", session.token),
                &format!("Origin: {origin}\r\n"),
            ),
        )
        .await;
        assert_eq!(response.status, 403, "origin {origin}");
    }
    for origin in [
        format!("http://127.0.0.1:{}", addr.port()),
        "http://tauri.localhost".to_owned(),
        "tauri://localhost".to_owned(),
        "http://localhost:1420".to_owned(),
    ] {
        let response = send_raw(
            addr,
            &get_request(
                addr,
                &format!("/stream/{}", session.token),
                &format!("Origin: {origin}\r\n"),
            ),
        )
        .await;
        assert_eq!(response.status, 200, "origin {origin}");
    }

    // Fetch metadata checks.
    let good_fetch = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token),
            "Sec-Fetch-Mode: no-cors\r\nSec-Fetch-Dest: video\r\nSec-Fetch-Site: cross-site\r\n",
        ),
    )
    .await;
    assert_eq!(good_fetch.status, 200);
    for (mode, dest) in [
        ("cors", "video"),
        ("same-origin", "video"),
        ("navigate", "document"),
        ("no-cors", "document"),
        ("no-cors", "script"),
    ] {
        let response = send_raw(
            addr,
            &get_request(
                addr,
                &format!("/stream/{}", session.token),
                &format!("Sec-Fetch-Mode: {mode}\r\nSec-Fetch-Dest: {dest}\r\n"),
            ),
        )
        .await;
        assert_eq!(response.status, 403, "fetch {mode}/{dest}");
    }

    // Unknown / malformed token -> 404.
    let unknown = send_raw(
        addr,
        &get_request(addr, &format!("/stream/{}", "0".repeat(64)), ""),
    )
    .await;
    assert_eq!(unknown.status, 404);
    let uppercase = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token.to_uppercase()),
            "",
        ),
    )
    .await;
    assert_eq!(uppercase.status, 404);
    let short = send_raw(addr, &get_request(addr, "/stream/abc", "")).await;
    assert_eq!(short.status, 404);

    // OPTIONS/POST rejected with no CORS headers.
    let options = send_raw(
        addr,
        &format!(
            "OPTIONS /stream/{} HTTP/1.1\r\nHost: {}\r\nOrigin: http://evil.example\r\nConnection: close\r\n\r\n",
            session.token,
            host_header(addr)
        ),
    )
    .await;
    assert_eq!(options.status, 405);
    assert!(!options.has_header("access-control-allow-origin"));
    let post = send_raw(
        addr,
        &format!(
            "POST /stream/{} HTTP/1.1\r\nHost: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            session.token,
            host_header(addr)
        ),
    )
    .await;
    assert_eq!(post.status, 405);

    // Subtitle route serves text/vtt with charset.
    let subtitle = server
        .register_subtitle(Bytes::from_static(
            b"WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nHi\n",
        ))
        .expect("register subtitle");
    assert!(subtitle.url.contains("/subtitle/"));
    let sub = send_raw(
        addr,
        &get_request(addr, &format!("/subtitle/{}", subtitle.token), ""),
    )
    .await;
    assert_eq!(sub.status, 200);
    assert_eq!(sub.header("content-type"), Some("text/vtt; charset=utf-8"));
    assert!(sub.body.starts_with(b"WEBVTT"));

    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn empty_session_serves_zero_length_and_rejects_any_range() {
    let server = StreamServer::start().await.expect("server starts");
    let addr = server.addr();
    let session = server
        .register_media_bytes("video/mp4", Bytes::new())
        .expect("register");
    let full = send_raw(
        addr,
        &get_request(addr, &format!("/stream/{}", session.token), ""),
    )
    .await;
    assert_eq!(full.status, 200);
    assert_eq!(full.header("content-length"), Some("0"));
    assert_eq!(full.body, Vec::<u8>::new());
    let ranged = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token),
            "Range: bytes=0-0\r\n",
        ),
    )
    .await;
    assert_eq!(ranged.status, 416);
    assert_eq!(ranged.header("content-range"), Some("bytes */0"));
}

#[tokio::test]
async fn session_cap_is_enforced_and_unregister_frees_slots() {
    let server = StreamServer::start().await.expect("server starts");
    let mut tokens = Vec::new();
    for _ in 0..MAX_STREAM_SESSIONS {
        let session = server
            .register_media_bytes("video/mp4", Bytes::from_static(b"x"))
            .expect("under cap");
        tokens.push(session.token);
    }
    assert_eq!(server.session_count(), MAX_STREAM_SESSIONS);
    let over = server.register_media_bytes("video/mp4", Bytes::from_static(b"x"));
    assert!(matches!(over, Err(StreamError::SessionLimit)));
    let first = tokens.first().expect("first token").clone();
    assert!(server.unregister(&first));
    assert!(!server.unregister(&first));
    assert_eq!(server.session_count(), MAX_STREAM_SESSIONS - 1);
    server
        .register_subtitle(Bytes::from_static(b"WEBVTT\n"))
        .expect("slot freed");
    server.shutdown().await.expect("shutdown");
}

#[derive(Default)]
struct Counters {
    opens: AtomicU64,
    dropped: AtomicU64,
    bytes_read: AtomicU64,
}

struct PatternReader {
    position: u64,
    len: u64,
    counters: Arc<Counters>,
}

impl Drop for PatternReader {
    fn drop(&mut self) {
        self.counters.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

impl AsyncRead for PatternReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        if self.position >= self.len {
            return Poll::Ready(Ok(()));
        }
        let remaining = usize::try_from(self.len - self.position).unwrap_or(usize::MAX);
        let take = remaining.min(buf.remaining());
        if take > 0 {
            let start = self.position;
            let mut bytes = vec![0_u8; take];
            for (index, slot) in bytes.iter_mut().enumerate() {
                let offset = start.saturating_add(u64::try_from(index).unwrap_or(0));
                *slot = u8::try_from(offset % 251).unwrap_or(0);
            }
            buf.put_slice(&bytes);
            self.position = self
                .position
                .saturating_add(u64::try_from(take).unwrap_or(0));
            self.counters
                .bytes_read
                .fetch_add(u64::try_from(take).unwrap_or(0), Ordering::SeqCst);
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncSeek for PatternReader {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> std::io::Result<()> {
        let total = i64::try_from(self.len).unwrap_or(i64::MAX);
        let current = i64::try_from(self.position).unwrap_or(i64::MAX);
        let target = match position {
            SeekFrom::Start(offset) => i64::try_from(offset).unwrap_or(i64::MAX),
            SeekFrom::End(delta) => total.saturating_add(delta),
            SeekFrom::Current(delta) => current.saturating_add(delta),
        };
        if target < 0 || target > total {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek out of range",
            ));
        }
        self.position = u64::try_from(target).unwrap_or(0);
        Ok(())
    }

    fn poll_complete(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<u64>> {
        Poll::Ready(Ok(self.position))
    }
}

struct PatternSource {
    len: u64,
    counters: Arc<Counters>,
}

#[async_trait]
impl StreamSource for PatternSource {
    async fn open(&self) -> Result<Box<dyn StreamReader>, StreamError> {
        self.counters.opens.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(PatternReader {
            position: 0,
            len: self.len,
            counters: Arc::clone(&self.counters),
        }))
    }
}

async fn wait_until(mut condition: impl FnMut() -> bool, label: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if condition() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {label}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn source_range_seeks_and_reader_drops_at_eof() {
    let server = StreamServer::start().await.expect("server starts");
    let addr = server.addr();
    let counters = Arc::new(Counters::default());
    let source = Arc::new(PatternSource {
        len: 10_000,
        counters: Arc::clone(&counters),
    });
    let session = server
        .register_source("video/mp4", source, 10_000)
        .expect("register source");
    let response = send_raw(
        addr,
        &get_request(
            addr,
            &format!("/stream/{}", session.token),
            "Range: bytes=1000-1099\r\n",
        ),
    )
    .await;
    assert_eq!(response.status, 206);
    assert_eq!(response.body, pattern_at(1000, 100));
    assert_eq!(counters.opens.load(Ordering::SeqCst), 1);
    assert_eq!(counters.bytes_read.load(Ordering::SeqCst), 100);
    wait_until(
        || counters.dropped.load(Ordering::SeqCst) == 1,
        "reader drop after EOF",
    )
    .await;
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn backpressure_bounds_reads_and_disconnect_drops_reader() {
    let server = StreamServer::start().await.expect("server starts");
    let addr = server.addr();
    let total: u64 = 64 * 1024 * 1024;
    let counters = Arc::new(Counters::default());
    let source = Arc::new(PatternSource {
        len: total,
        counters: Arc::clone(&counters),
    });
    let session = server
        .register_source("video/mp4", source, total)
        .expect("register source");
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let request = get_request(addr, &format!("/stream/{}", session.token), "");
    stream.write_all(request.as_bytes()).await.expect("write");
    // Wait for the first body bytes to be read, then verify the server does not
    // drain the whole 64 MiB into memory while the client is not reading.
    wait_until(
        || counters.bytes_read.load(Ordering::SeqCst) > 0,
        "first body read",
    )
    .await;
    tokio::time::timeout(Duration::from_millis(250), async {
        loop {
            assert!(
                counters.bytes_read.load(Ordering::SeqCst) < 8 * 1024 * 1024,
                "server buffered too much data without client reads"
            );
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect_err("observation window elapsed");
    let buffered = counters.bytes_read.load(Ordering::SeqCst);
    assert!(buffered < 8 * 1024 * 1024, "buffered {buffered} bytes");

    // Read a small amount, then disconnect abruptly; the pending reader must be
    // dropped promptly so the engine stream cancellation runs.
    let mut chunk = vec![0_u8; 4096];
    tokio::time::timeout(Duration::from_secs(5), stream.read_exact(&mut chunk))
        .await
        .expect("read chunk deadline")
        .expect("read chunk");
    drop(stream);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let opens = counters.opens.load(Ordering::SeqCst);
        let dropped = counters.dropped.load(Ordering::SeqCst);
        if opens > 0 && dropped == opens {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "reader was not dropped after disconnect (opens {opens}, dropped {dropped})"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    server.shutdown().await.expect("shutdown");
}
