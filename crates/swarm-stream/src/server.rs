//! Loopback-only HTTP Range server for active playback sessions.
//!
//! Security invariants (ADR-0016, AGENTS.md §5.2):
//!
//! - binds `127.0.0.1` only on an OS-assigned port;
//! - every session route includes a 256-bit random token;
//! - `Host` must equal `127.0.0.1:{port}` (DNS-rebinding defense);
//! - missing `Origin` is allowed; a present `Origin` must be the loopback
//!   origin or a known Tauri application origin;
//! - `Sec-Fetch-*` headers, when present, must look like a media subresource
//!   fetch (`no-cors` with a media/empty destination, or `cors` with a
//!   media/track destination and a validated `Origin`); the CORS mode exists
//!   because WebView2 loads `<video crossorigin="anonymous">` and its
//!   `<track>` siblings in CORS mode;
//! - responses echo `Access-Control-Allow-Origin` (plus `Vary: Origin`) only
//!   for an allowed `Origin` validated above, never for a wildcard or
//!   rejected request;
//! - only `GET`/`HEAD` and a single `bytes=` range are accepted, with strict
//!   `416` responses for invalid, multi, or unsatisfiable ranges;
//! - bodies stream with a bounded 64 KiB read buffer so a slow client applies
//!   backpressure, and dropping the body drops the reader (cancelling engine
//!   waits on client disconnect).

use std::collections::HashMap;
use std::io::SeekFrom;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::header::{
    ACCEPT_RANGES, ACCESS_CONTROL_ALLOW_ORIGIN, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE,
    CONTENT_TYPE, HOST, ORIGIN, RANGE, VARY, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use bytes::Bytes;
use futures_util::TryStreamExt;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt, ReadBuf};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::io::ReaderStream;

/// Maximum active sessions (media + subtitles) served at once.
pub const MAX_STREAM_SESSIONS: usize = 32;

/// Read buffer size used when streaming a session body.
pub const STREAM_READ_BUFFER_BYTES: usize = 64 * 1024;

/// Token length in lowercase hexadecimal characters (32 random bytes).
pub const TOKEN_HEX_LEN: usize = 64;

/// Timeout for graceful HTTP server shutdown after cancellation.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// Errors produced while starting or using the stream server.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    /// Binding or serving the loopback listener failed.
    #[error("stream server IO failure: {0}")]
    Io(#[from] std::io::Error),
    /// The session cap was reached.
    #[error("stream session limit reached")]
    SessionLimit,
    /// The source failed to open or seek a reader.
    #[error("stream source failure")]
    Source,
    /// The server task ended unexpectedly.
    #[error("stream server unavailable")]
    Unavailable,
    /// A content type was malformed.
    #[error("invalid content type")]
    InvalidContentType,
    /// Token generation failed.
    #[error("random token generation failed")]
    Random,
}

/// Async reader over bytes of one session.
///
/// Object-safe helper combining async read and seek; every type implementing
/// `AsyncRead + AsyncSeek + Send + Unpin` implements this trait automatically.
pub trait StreamReader: AsyncRead + AsyncSeek + Send + Unpin {}
impl<T> StreamReader for T where T: AsyncRead + AsyncSeek + Send + Unpin {}

/// Factory for session readers; called once per request so each connection
/// (and byte range) gets its own independent stream.
#[async_trait]
pub trait StreamSource: Send + Sync {
    /// Opens a reader positioned at byte zero.
    async fn open(&self) -> Result<Box<dyn StreamReader>, StreamError>;
}

/// A registered session returned to the caller; dropping does not unregister.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamSession {
    /// Secret path token (64 lowercase hex characters).
    pub token: String,
    /// Full loopback URL suitable for `<video src>` or a subtitle track.
    pub url: String,
}

/// One registered session's content.
enum SessionContent {
    Bytes(Bytes),
    Source {
        source: Arc<dyn StreamSource>,
        len: u64,
    },
}

struct Session {
    content_type: HeaderValue,
    content: SessionContent,
}

impl Session {
    fn len(&self) -> u64 {
        match &self.content {
            SessionContent::Bytes(bytes) => u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            SessionContent::Source { len, .. } => *len,
        }
    }
}

struct ServerState {
    addr: SocketAddr,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    allowed_origins: Vec<String>,
    loopback_origin: String,
}

impl ServerState {
    fn register(&self, token: String, session: Session) -> Result<(), StreamError> {
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        if sessions.len() >= MAX_STREAM_SESSIONS {
            return Err(StreamError::SessionLimit);
        }
        if sessions.contains_key(&token) {
            return Err(StreamError::Random);
        }
        sessions.insert(token, Arc::new(session));
        Ok(())
    }

    fn get(&self, token: &str) -> Option<Arc<Session>> {
        compact_token(token)?;
        let sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.get(token).cloned()
    }

    fn unregister(&self, token: &str) -> bool {
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        sessions.remove(token).is_some()
    }

    fn session_count(&self) -> usize {
        self.sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Validates request headers and returns the validated `Origin` when one
    /// was present.
    fn request_allowed(&self, headers: &HeaderMap) -> Result<Option<String>, StatusCode> {
        // Exact Host match (single header value) blocks DNS rebinding.
        let hosts: Vec<&HeaderValue> = headers.get_all(HOST).iter().collect();
        if hosts.len() != 1 {
            return Err(StatusCode::FORBIDDEN);
        }
        let Some(host) = hosts.first().and_then(|value| value.to_str().ok()) else {
            return Err(StatusCode::FORBIDDEN);
        };
        let expected_host = format!("127.0.0.1:{}", self.addr.port());
        if host != expected_host {
            return Err(StatusCode::FORBIDDEN);
        }

        // `Origin`: absent is allowed (same-origin navigation / media element
        // without CORS), present must match the exact loopback or Tauri origin.
        let origins: Vec<&HeaderValue> = headers.get_all(ORIGIN).iter().collect();
        let origin = match origins.as_slice() {
            [] => None,
            [origin] => {
                let Some(origin) = origin.to_str().ok() else {
                    return Err(StatusCode::FORBIDDEN);
                };
                if origin != self.loopback_origin
                    && !self.allowed_origins.iter().any(|allowed| allowed == origin)
                {
                    return Err(StatusCode::FORBIDDEN);
                }
                Some(origin.to_owned())
            }
            _ => return Err(StatusCode::FORBIDDEN),
        };

        // Fetch metadata: when any Sec-Fetch-* header is present, require a
        // media-like subresource fetch. Absent (non-browser clients) is fine.
        let has_fetch_meta = headers
            .keys()
            .any(|name| name.as_str().starts_with("sec-fetch-"));
        if has_fetch_meta {
            let modes: Vec<&HeaderValue> = headers.get_all("sec-fetch-mode").iter().collect();
            if modes.len() != 1 {
                return Err(StatusCode::FORBIDDEN);
            }
            let mode = modes.first().and_then(|v| v.to_str().ok());
            let dests: Vec<&HeaderValue> = headers.get_all("sec-fetch-dest").iter().collect();
            if dests.len() != 1 {
                return Err(StatusCode::FORBIDDEN);
            }
            let dest = dests.first().and_then(|v| v.to_str().ok());
            match mode {
                Some("no-cors") => {
                    if !matches!(dest, Some("video" | "audio" | "track" | "empty")) {
                        return Err(StatusCode::FORBIDDEN);
                    }
                }
                // Anonymous CORS mode is reserved for media elements fetching
                // their video/audio source or text tracks. `fetch()` from a
                // page (destination `empty`) and script destinations stay
                // rejected even for an allowed origin.
                Some("cors") if origin.is_some() => {
                    if !matches!(dest, Some("video" | "audio" | "track")) {
                        return Err(StatusCode::FORBIDDEN);
                    }
                }
                _ => return Err(StatusCode::FORBIDDEN),
            }
        }
        Ok(origin)
    }
}

/// Rejects malformed tokens before touching the session map.
fn compact_token(token: &str) -> Option<()> {
    if token.len() != TOKEN_HEX_LEN {
        return None;
    }
    if !token
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    Some(())
}

fn generate_token() -> Result<String, StreamError> {
    let mut bytes = [0_u8; TOKEN_HEX_LEN / 2];
    getrandom::fill(&mut bytes).map_err(|_| StreamError::Random)?;
    Ok(hex_encode(&bytes))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(hex_digit((byte >> 4) & 0x0f));
        out.push(hex_digit(byte & 0x0f));
    }
    out
}

fn hex_digit(nibble: u8) -> char {
    if nibble < 10 {
        char::from(b'0'.saturating_add(nibble))
    } else {
        char::from(b'a'.saturating_add(nibble.saturating_sub(10)))
    }
}

/// Loopback HTTP server owned by the core playback session manager.
pub struct StreamServer {
    state: Arc<ServerState>,
    shutdown: watch::Sender<bool>,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for StreamServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StreamServer")
            .field("addr", &self.state.addr)
            .field("sessions", &self.state.session_count())
            .finish_non_exhaustive()
    }
}

impl StreamServer {
    /// Binds `127.0.0.1:0` and starts serving on the current Tokio runtime.
    pub async fn start() -> Result<Self, StreamError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        let loopback_origin = format!("http://127.0.0.1:{}", addr.port());
        let allowed_origins = vec![
            "http://tauri.localhost".to_owned(),
            "https://tauri.localhost".to_owned(),
            "tauri://localhost".to_owned(),
            "http://localhost:1420".to_owned(),
        ];
        let state = Arc::new(ServerState {
            addr,
            sessions: Mutex::new(HashMap::new()),
            allowed_origins,
            loopback_origin,
        });
        let router = Router::new()
            .route("/stream/{token}", get(serve_session))
            .route("/subtitle/{token}", get(serve_subtitle))
            .with_state(Arc::clone(&state));
        let (shutdown, mut receiver) = watch::channel(false);
        let task = tokio::spawn(async move {
            let result = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    let _ = receiver.changed().await;
                })
                .await;
            if let Err(error) = result {
                tracing::warn!(
                    operation = "stream_server.serve",
                    error = %error,
                    "loopback stream server stopped with an error"
                );
            }
        });
        Ok(Self {
            state,
            shutdown,
            task: Mutex::new(Some(task)),
        })
    }

    /// Returns the bound loopback address (`127.0.0.1:<port>`).
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.state.addr
    }

    /// Number of registered sessions (media and subtitle).
    #[must_use]
    pub fn session_count(&self) -> usize {
        self.state.session_count()
    }

    /// Registers a media source with an explicit content type.
    pub fn register_source(
        &self,
        content_type: &str,
        source: Arc<dyn StreamSource>,
        len: u64,
    ) -> Result<StreamSession, StreamError> {
        let content_type = parse_content_type(content_type)?;
        let token = generate_token()?;
        self.state.register(
            token.clone(),
            Session {
                content_type,
                content: SessionContent::Source { source, len },
            },
        )?;
        Ok(StreamSession {
            url: self.session_url("stream", &token),
            token,
        })
    }

    /// Registers an in-memory media payload (used by tests and small synthetic
    /// playback fixtures).
    pub fn register_media_bytes(
        &self,
        content_type: &str,
        bytes: Bytes,
    ) -> Result<StreamSession, StreamError> {
        let content_type = parse_content_type(content_type)?;
        let token = generate_token()?;
        self.state.register(
            token.clone(),
            Session {
                content_type,
                content: SessionContent::Bytes(bytes),
            },
        )?;
        Ok(StreamSession {
            url: self.session_url("stream", &token),
            token,
        })
    }

    /// Registers a WebVTT subtitle payload under the subtitle route.
    pub fn register_subtitle(&self, bytes: Bytes) -> Result<StreamSession, StreamError> {
        let content_type = parse_content_type("text/vtt; charset=utf-8")?;
        let token = generate_token()?;
        self.state.register(
            token.clone(),
            Session {
                content_type,
                content: SessionContent::Bytes(bytes),
            },
        )?;
        Ok(StreamSession {
            url: self.session_url("subtitle", &token),
            token,
        })
    }

    /// Removes a session by token, returning whether it existed.
    pub fn unregister(&self, token: &str) -> bool {
        self.state.unregister(token)
    }

    /// Stops accepting new connections, signals open connections, and joins
    /// the server task.
    pub async fn shutdown(&self) -> Result<(), StreamError> {
        let _ = self.shutdown.send(true);
        let task = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(task) = task {
            let _ = tokio::time::timeout(SHUTDOWN_GRACE, task).await;
        }
        Ok(())
    }

    fn session_url(&self, route: &str, token: &str) -> String {
        format!(
            "http://127.0.0.1:{}/{route}/{token}",
            self.state.addr.port()
        )
    }
}

impl Drop for StreamServer {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

fn parse_content_type(value: &str) -> Result<HeaderValue, StreamError> {
    if value.is_empty() || value.len() > 128 || value.contains(['\r', '\n', '\0']) {
        return Err(StreamError::InvalidContentType);
    }
    HeaderValue::from_str(value).map_err(|_| StreamError::InvalidContentType)
}

/// Content type for a media file path known to the playback layer.
#[must_use]
pub fn media_content_type(path: &str) -> &'static str {
    let extension = path
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteRange {
    Full,
    Partial { start: u64, end: u64 },
}

/// Parses a single HTTP byte range. Any malformed, multi, or unsatisfiable
/// value maps to `None` (caller responds `416` with `Content-Range: bytes */len`).
pub(crate) fn parse_range(header: Option<&str>, len: u64) -> Option<ByteRange> {
    let Some(header) = header else {
        return Some(ByteRange::Full);
    };
    let header = header.trim();
    let (unit, spec) = header.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    if spec.contains(',') || spec.is_empty() {
        return None;
    }
    let (start_text, end_text) = spec.split_once('-')?;
    if start_text.is_empty() {
        // Suffix range: `bytes=-N`.
        if end_text.is_empty() || !end_text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let suffix: u64 = end_text.parse().ok()?;
        if suffix == 0 || len == 0 {
            return None;
        }
        let start = len.saturating_sub(suffix);
        return Some(ByteRange::Partial {
            start,
            end: len - 1,
        });
    }
    if !start_text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let start: u64 = start_text.parse().ok()?;
    if start >= len {
        return None;
    }
    let end = if end_text.is_empty() {
        len - 1
    } else {
        if !end_text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let parsed: u64 = end_text.parse().ok()?;
        if parsed < start {
            return None;
        }
        parsed.min(len - 1)
    };
    Some(ByteRange::Partial { start, end })
}

/// Reader over an in-memory `Bytes` buffer.
struct BytesReader {
    bytes: Bytes,
    position: u64,
}

impl AsyncRead for BytesReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let total = u64::try_from(self.bytes.len()).unwrap_or(u64::MAX);
        if self.position >= total {
            return Poll::Ready(Ok(()));
        }
        let offset = usize::try_from(self.position).unwrap_or(usize::MAX);
        let available = self.bytes.len().saturating_sub(offset);
        let take = available.min(buf.remaining());
        if take > 0 {
            let end = offset.saturating_add(take);
            if let Some(slice) = self.bytes.get(offset..end) {
                buf.put_slice(slice);
            }
            self.position = self
                .position
                .saturating_add(u64::try_from(take).unwrap_or(0));
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncSeek for BytesReader {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> std::io::Result<()> {
        let total = i64::try_from(self.bytes.len()).unwrap_or(i64::MAX);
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

async fn serve_session(
    State(state): State<Arc<ServerState>>,
    Path(token): Path<String>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    serve_route(state, token, method, headers).await
}

async fn serve_subtitle(
    State(state): State<Arc<ServerState>>,
    Path(token): Path<String>,
    method: Method,
    headers: HeaderMap,
) -> Response {
    serve_route(state, token, method, headers).await
}

async fn serve_route(
    state: Arc<ServerState>,
    token: String,
    method: Method,
    headers: HeaderMap,
) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let origin = match state.request_allowed(&headers) {
        Ok(origin) => origin,
        Err(status) => return plain_status(status),
    };
    // Only an `Origin` validated above is echoed back as a CORS grant.
    let cors_origin = origin.as_deref();
    let is_head = method == Method::HEAD;
    // `compact_token` is checked inside `get`; unknown or malformed tokens are
    // indistinguishable 404 responses.
    let Some(session) = state.get(&token) else {
        return with_cors(plain_status(StatusCode::NOT_FOUND), cors_origin);
    };
    let len = session.len();
    let range_header = match headers.get(RANGE) {
        Some(value) => match value.to_str() {
            Ok(text) => Some(text),
            Err(_) => {
                return with_cors(range_not_satisfiable(&session, len), cors_origin);
            }
        },
        None => None,
    };
    let Some(range) = parse_range(range_header, len) else {
        return with_cors(range_not_satisfiable(&session, len), cors_origin);
    };
    let (status, start, end) = match range {
        ByteRange::Full => (StatusCode::OK, 0_u64, len.saturating_sub(1)),
        ByteRange::Partial { start, end } => (StatusCode::PARTIAL_CONTENT, start, end),
    };
    let take = if len == 0 {
        0
    } else {
        end.saturating_sub(start).saturating_add(1)
    };
    let mut response = Response::builder()
        .status(status)
        .header(CONTENT_TYPE, session.content_type.clone())
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, "no-store")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(CONTENT_LENGTH, take.to_string());
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    let Ok(mut response) = response.body(Body::empty()) else {
        return plain_status(StatusCode::INTERNAL_SERVER_ERROR);
    };
    if is_head || take == 0 {
        return with_cors(response, cors_origin);
    }

    let body = match open_reader(&session, start).await {
        Ok(reader) => {
            let limited = reader.take(take);
            let stream = ReaderStream::with_capacity(limited, STREAM_READ_BUFFER_BYTES)
                .map_err(std::io::Error::other);
            Body::from_stream(stream)
        }
        Err(()) => {
            return with_cors(plain_status(StatusCode::SERVICE_UNAVAILABLE), cors_origin);
        }
    };
    *response.body_mut() = body;
    with_cors(response, cors_origin)
}

/// Adds `Access-Control-Allow-Origin` (echoing the validated origin) and
/// `Vary: Origin` to a response. Requests without a validated `Origin` never
/// receive CORS headers.
fn with_cors(mut response: Response, cors_origin: Option<&str>) -> Response {
    let Some(origin) = cors_origin else {
        return response;
    };
    let Ok(value) = HeaderValue::from_str(origin) else {
        return response;
    };
    response
        .headers_mut()
        .insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
    response
        .headers_mut()
        .insert(VARY, HeaderValue::from_static("Origin"));
    response
}

async fn open_reader(session: &Session, start: u64) -> Result<Box<dyn StreamReader>, ()> {
    let mut reader: Box<dyn StreamReader> = match &session.content {
        SessionContent::Bytes(bytes) => Box::new(BytesReader {
            bytes: bytes.clone(),
            position: 0,
        }),
        SessionContent::Source { source, .. } => source.open().await.map_err(|_| ())?,
    };
    if start > 0 {
        reader.seek(SeekFrom::Start(start)).await.map_err(|_| ())?;
    }
    Ok(reader)
}

fn range_not_satisfiable(_session: &Session, len: u64) -> Response {
    let value = format!("bytes */{len}");
    Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header(CONTENT_RANGE, value)
        .header(ACCEPT_RANGES, "bytes")
        .header(CACHE_CONTROL, "no-store")
        .header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(CONTENT_LENGTH, "0")
        .body(Body::empty())
        .unwrap_or_else(|_| plain_status(StatusCode::INTERNAL_SERVER_ERROR))
}

fn plain_status(status: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    if let Ok(value) = HeaderValue::from_str("no-store") {
        response.headers_mut().insert(CACHE_CONTROL, value);
    }
    if let Ok(value) = HeaderValue::from_str("nosniff") {
        response.headers_mut().insert(X_CONTENT_TYPE_OPTIONS, value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_range_single_forms() {
        assert_eq!(parse_range(None, 100), Some(ByteRange::Full));
        assert_eq!(
            parse_range(Some("bytes=0-9"), 100),
            Some(ByteRange::Partial { start: 0, end: 9 })
        );
        assert_eq!(
            parse_range(Some("bytes=10-"), 100),
            Some(ByteRange::Partial { start: 10, end: 99 })
        );
        assert_eq!(
            parse_range(Some("bytes=-10"), 100),
            Some(ByteRange::Partial { start: 90, end: 99 })
        );
        assert_eq!(
            parse_range(Some("bytes=-1000"), 100),
            Some(ByteRange::Partial { start: 0, end: 99 })
        );
        // End beyond EOF clamps.
        assert_eq!(
            parse_range(Some("bytes=90-999"), 100),
            Some(ByteRange::Partial { start: 90, end: 99 })
        );
    }

    #[test]
    fn parse_range_rejects_invalid_multi_and_unsatisfiable() {
        assert_eq!(parse_range(Some("bytes=0-1,4-5"), 100), None);
        assert_eq!(parse_range(Some("bytes=100-"), 100), None);
        assert_eq!(parse_range(Some("bytes=5-2"), 100), None);
        assert_eq!(parse_range(Some("bytes=-0"), 100), None);
        assert_eq!(parse_range(Some("bytes=abc"), 100), None);
        assert_eq!(parse_range(Some("items=0-1"), 100), None);
        assert_eq!(parse_range(Some("bytes=0-1"), 0), None);
        assert_eq!(parse_range(Some("bytes=-1"), 0), None);
        assert_eq!(parse_range(Some(""), 100), None);
    }

    #[test]
    fn tokens_are_64_lowercase_hex_and_random() {
        let first = generate_token().expect("token");
        let second = generate_token().expect("token");
        assert_eq!(first.len(), TOKEN_HEX_LEN);
        assert!(
            first
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_ne!(first, second);
        assert!(compact_token(&first).is_some());
        assert!(compact_token(&first.to_ascii_uppercase()).is_none());
        assert!(compact_token("short").is_none());
    }

    #[test]
    fn media_types_cover_common_containers() {
        assert_eq!(media_content_type("Movie.MP4"), "video/mp4");
        assert_eq!(media_content_type("a/b.mkv"), "video/x-matroska");
        assert_eq!(media_content_type("track.flac"), "audio/flac");
        assert_eq!(
            media_content_type("unknown.bin"),
            "application/octet-stream"
        );
    }
}
