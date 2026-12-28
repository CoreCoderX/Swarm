//! Read + seek stream over one torrent file.

use std::fmt;
use std::io::{Result as IoResult, SeekFrom};
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncSeek, ReadBuf};

/// Object-safe helper combining the async read and seek capabilities needed by
/// [`TorrentStream`].
trait StreamIo: AsyncRead + AsyncSeek + Send + Unpin {}

impl<T> StreamIo for T where T: AsyncRead + AsyncSeek + Send + Unpin {}

/// A readable, seekable stream over one file of a torrent.
///
/// The stream reads bytes on demand through the engine's piece prioritization
/// and waits for not-yet-downloaded pieces instead of returning errors. It is
/// created by [`crate::TorrentEngine::open_stream`].
pub struct TorrentStream {
    inner: Box<dyn StreamIo>,
}

impl TorrentStream {
    /// Wraps a backend file stream without exposing the backend type.
    pub(crate) fn new<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncSeek + Send + 'static,
    {
        // `Pin<Box<S>>` is `Unpin`, `Send`, and implements both async traits
        // even when `S` itself is not `Unpin`.
        Self {
            inner: Box::new(Pin::from(Box::new(stream))),
        }
    }
}

impl fmt::Debug for TorrentStream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TorrentStream")
    }
}

impl AsyncRead for TorrentStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<IoResult<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncSeek for TorrentStream {
    fn start_seek(mut self: Pin<&mut Self>, position: SeekFrom) -> IoResult<()> {
        Pin::new(&mut self.inner).start_seek(position)
    }

    fn poll_complete(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<IoResult<u64>> {
        Pin::new(&mut self.inner).poll_complete(cx)
    }
}
