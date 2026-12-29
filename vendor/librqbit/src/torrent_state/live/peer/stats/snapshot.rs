use std::{collections::HashMap, sync::atomic::Ordering};

use serde::{Deserialize, Serialize};

use crate::{
    stream_connect::ConnectionKind,
    torrent_state::live::peer::{Peer, PeerState},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerCounters {
    pub incoming_connections: u32,
    pub fetched_bytes: u64,
    pub uploaded_bytes: u64,
    pub total_time_connecting_ms: u64,
    pub connection_attempts: u32,
    pub connections: u32,
    pub errors: u32,
    pub fetched_chunks: u32,
    pub downloaded_and_checked_pieces: u32,
    pub total_piece_download_ms: u64,
    pub times_stolen_from_me: u32,
    pub times_i_stole: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PeerStats {
    pub counters: PeerCounters,
    pub state: &'static str,
    pub conn_kind: Option<ConnectionKind>,
    pub client_name: Option<String>,
    /// Whether the peer connected to us (true) or we dialed it (false).
    pub incoming: bool,
    /// Whether the peer has the full torrent according to its bitfield.
    pub seeder: bool,
    /// Number of pieces the peer's bitfield advertises.
    pub pieces_have: u32,
    /// Total number of pieces in the torrent.
    pub pieces_total: u32,
    /// BEP 3 flags. We never choke peers, so `am_choking` is always false.
    pub am_choking: bool,
    pub am_interested: bool,
    pub peer_choking: bool,
    pub peer_interested: bool,
}

impl From<&super::atomic::PeerCountersAtomic> for PeerCounters {
    fn from(counters: &super::atomic::PeerCountersAtomic) -> Self {
        Self {
            incoming_connections: counters.incoming_connections.load(Ordering::Relaxed),
            fetched_bytes: counters.fetched_bytes.load(Ordering::Relaxed),
            uploaded_bytes: counters.uploaded_bytes.load(Ordering::Relaxed),
            total_time_connecting_ms: counters.total_time_connecting_ms.load(Ordering::Relaxed),
            connection_attempts: counters
                .outgoing_connection_attempts
                .load(Ordering::Relaxed),
            connections: counters.outgoing_connections.load(Ordering::Relaxed),
            errors: counters.errors.load(Ordering::Relaxed),
            fetched_chunks: counters.fetched_chunks.load(Ordering::Relaxed),
            downloaded_and_checked_pieces: counters
                .downloaded_and_checked_pieces
                .load(Ordering::Relaxed),
            total_piece_download_ms: counters.total_piece_download_ms.load(Ordering::Relaxed),
            times_i_stole: counters.times_i_stole.load(Ordering::Relaxed),
            times_stolen_from_me: counters.times_stolen_from_me.load(Ordering::Relaxed),
        }
    }
}

impl PeerStats {
    /// Builds a snapshot for one peer, given the torrent's total piece count.
    pub(crate) fn from_peer(peer: &Peer, pieces_total: usize) -> Self {
        let state = peer.get_state();
        let live = match state {
            PeerState::Live(l) => Some(l),
            _ => None,
        };
        let pieces_have = live
            .map(|l| u32::try_from(l.bitfield.count_ones()).unwrap_or(u32::MAX))
            .unwrap_or(0);
        let pieces_total = u32::try_from(pieces_total).unwrap_or(u32::MAX);
        Self {
            counters: peer.stats.counters.as_ref().into(),
            state: state.name(),
            conn_kind: live.map(|l| l.connection_kind),
            client_name: live.and_then(|l| l.client_name.clone()),
            incoming: live.is_some_and(|l| l.incoming),
            seeder: live.is_some_and(|l| l.seeder),
            pieces_have,
            pieces_total,
            am_choking: false,
            am_interested: live.is_some_and(|l| l.am_interested),
            peer_choking: live.is_some_and(|l| l.i_am_choked),
            peer_interested: live.is_some_and(|l| l.peer_interested),
        }
    }
}

impl From<&Peer> for PeerStats {
    fn from(peer: &Peer) -> Self {
        Self::from_peer(peer, 0)
    }
}

#[derive(Serialize)]
pub struct PeerStatsSnapshot {
    pub peers: HashMap<String, PeerStats>,
}

#[derive(Clone, Copy, Default, Deserialize)]
pub enum PeerStatsFilterState {
    #[serde(rename = "all")]
    All,
    #[default]
    #[serde(rename = "live")]
    Live,
}

impl PeerStatsFilterState {
    pub(crate) fn matches(&self, s: &PeerState) -> bool {
        matches!((self, s), (Self::All, _) | (Self::Live, PeerState::Live(_)))
    }
}

#[derive(Default, Deserialize)]
pub struct PeerStatsFilter {
    #[serde(default)]
    pub state: PeerStatsFilterState,
}
