//! Web seeds (BEP 19, "GetRight style"): HTTP(S) servers that publish the content of a torrent
//! as plain files. A torrent downloads from them alongside its peers.
//!
//! Swarm ports only the minimal download machinery from upstream rqbit PR #739: web seeds are
//! derived from each torrent's metadata (`url-list`) or magnet link (`ws=`) when it is added and
//! have no mutable management API or persistence of their own.

mod worker;

use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
};

use crate::{ManagedTorrent, type_aliases::PeerHandle};
use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

pub(crate) use worker::spawn_web_seeds;

/// A piece completed by a peer or a web seed failed the hash check. The piece is back in the
/// queue by then.
#[derive(Debug, thiserror::Error)]
#[error("the piece failed the hash check")]
pub(crate) struct PieceHashFailed;

/// The handle under which the piece tracker knows web seed number `id` of a torrent: an
/// address in the discard-only prefix `100::/64` (RFC 6666), which no peer can have.
fn web_seed_handle(id: u32) -> PeerHandle {
    let [a, b, c, d] = id.to_be_bytes();
    SocketAddr::new(
        IpAddr::V6(Ipv6Addr::new(
            0x100,
            0,
            0,
            0,
            0,
            0,
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
        )),
        0,
    )
}

/// What a web seed of a torrent is doing.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebSeedState {
    /// Not being downloaded from: the torrent is paused or finished, or other web seeds are in
    /// use.
    Idle,
    /// Asking the web seed for pieces.
    Downloading,
    /// The web seed failed in a way that may pass (timeout, connection error, 5xx, 429): it is
    /// asked again after a delay that grows with each failure.
    BackingOff,
    /// The web seed is not used until the torrent is started again: its answers were unusable
    /// (no range support, wrong length, data that failed the hash check), or web seeds are
    /// disabled for the torrent or the session.
    Disabled,
}

/// The state of one web seed of a torrent.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct WebSeedStats {
    /// The validated web seed base URL.
    pub url: String,
    /// Current worker state.
    pub state: WebSeedState,
    /// Bytes received from the web seed that were written to the torrent's files, since the
    /// torrent was added in this process.
    pub downloaded_bytes: u64,
    /// The last error seen from the web seed in the current run, if any.
    pub last_error: Option<String>,
}

#[derive(Debug)]
struct Status {
    state: WebSeedState,
    last_error: Option<String>,
}

/// One web seed of a torrent.
#[derive(Debug)]
pub(crate) struct WebSeed {
    url: String,
    /// Who holds the pieces this web seed downloads, for the piece tracker.
    handle: PeerHandle,
    status: Mutex<Status>,
    downloaded_bytes: AtomicU64,
    /// Cancelled when the torrent stops being live.
    removed: CancellationToken,
}

impl WebSeed {
    fn new(url: String, id: u32) -> Self {
        Self {
            url,
            handle: web_seed_handle(id),
            status: Mutex::new(Status {
                state: WebSeedState::Idle,
                last_error: None,
            }),
            downloaded_bytes: AtomicU64::new(0),
            removed: CancellationToken::new(),
        }
    }

    pub(crate) fn handle(&self) -> PeerHandle {
        self.handle
    }

    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    pub(crate) fn state(&self) -> WebSeedState {
        self.status.lock().state
    }

    pub(crate) fn set_state(&self, state: WebSeedState) {
        self.status.lock().state = state;
    }

    /// Sets the state and remembers the error that led to it.
    pub(crate) fn set_error(&self, state: WebSeedState, error: String) {
        let mut g = self.status.lock();
        g.state = state;
        g.last_error = Some(error);
    }

    /// Forgets what happened in the previous run: a new run tries every web seed again.
    pub(crate) fn reset(&self) {
        let mut g = self.status.lock();
        g.state = WebSeedState::Idle;
        g.last_error = None;
    }

    pub(crate) fn add_downloaded(&self, bytes: u64) {
        self.downloaded_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub(crate) fn removed(&self) -> &CancellationToken {
        &self.removed
    }

    fn stats(&self) -> WebSeedStats {
        let g = self.status.lock();
        WebSeedStats {
            url: self.url.clone(),
            state: g.state,
            downloaded_bytes: self.downloaded_bytes.load(Ordering::Relaxed),
            last_error: g.last_error.clone(),
        }
    }
}

/// The web seeds of a torrent.
pub(crate) struct WebSeeds {
    list: RwLock<Vec<Arc<WebSeed>>>,
    /// Numbers the web seeds for their handles.
    _next_id: AtomicU32,
    /// Woken when a web seed is added or removed.
    changed: Notify,
}

impl WebSeeds {
    /// `urls` must be usable web seed URLs (see `librqbit_core::web_seed::push_web_seed`).
    pub(crate) fn new(urls: Vec<String>) -> Self {
        let list: Vec<_> = urls
            .into_iter()
            .zip(0u32..)
            .map(|(url, id)| Arc::new(WebSeed::new(url, id)))
            .collect();
        let next_id = u32::try_from(list.len()).unwrap_or(u32::MAX);
        Self {
            list: RwLock::new(list),
            _next_id: AtomicU32::new(next_id),
            changed: Notify::new(),
        }
    }

    pub(crate) fn is_disabled(&self) -> bool {
        false
    }

    pub(crate) fn stats(&self) -> Vec<WebSeedStats> {
        self.list.read().iter().map(|w| w.stats()).collect()
    }

    /// The web seeds, in the order they were added.
    pub(crate) fn snapshot(&self) -> Vec<Arc<WebSeed>> {
        self.list.read().clone()
    }

    pub(crate) fn changed(&self) -> &Notify {
        &self.changed
    }
}

impl ManagedTorrent {
    /// The web seeds (BEP 19) of the torrent and what each of them is doing.
    pub fn web_seeds(&self) -> Vec<WebSeedStats> {
        self.shared.web_seeds.stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn test_web_seeds_urls_and_stats() {
        let ws = WebSeeds::new(s(&["http://a/x", "https://b/y"]));
        assert_eq!(ws.stats()[0].url, "http://a/x");
        assert_eq!(ws.stats()[0].state, WebSeedState::Idle);
        assert_eq!(ws.snapshot().len(), 2);
        assert!(!ws.is_disabled());
        ws.snapshot()[0].set_state(WebSeedState::Downloading);
        assert_eq!(ws.stats()[0].state, WebSeedState::Downloading);
        ws.snapshot()[0].reset();
        assert_eq!(ws.stats()[0].state, WebSeedState::Idle);
    }
}
