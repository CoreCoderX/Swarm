//! The persistence seam used by `swarm-core`.

use std::collections::BTreeMap;

use async_trait::async_trait;
use swarm_domain::{FileIndex, InfoHash};

use crate::error::StoreError;
use crate::model::{LabelSummary, NewTorrent, PlaybackPosition, SearchHistoryEntry, TorrentMeta};

/// Asynchronous repository interface over Swarm's application database.
///
/// `swarm-core` depends on this trait only; [`crate::SqliteStore`] is the
/// production implementation. Implementations must never block the async
/// runtime (the SQLite adapter runs every query on Tokio's blocking pool),
/// must be safe to share across tasks, and must keep secret material out of
/// the database.
#[async_trait]
pub trait Store: Send + Sync {
    /// Inserts a torrent with a fresh queue position at the back of the queue.
    ///
    /// Fails with [`StoreError::AlreadyExists`] when `torrent.info_hash` is
    /// already stored.
    async fn add_torrent(&self, torrent: NewTorrent) -> Result<TorrentMeta, StoreError>;

    /// Returns one stored torrent, or `Ok(None)` when it is absent.
    async fn get_torrent(&self, info_hash: InfoHash) -> Result<Option<TorrentMeta>, StoreError>;

    /// Returns every stored torrent ordered by `queue_position`, then info hash.
    async fn list_torrents(&self) -> Result<Vec<TorrentMeta>, StoreError>;

    /// Removes a torrent with its label links and playback positions.
    ///
    /// Returns `Ok(true)` when a row was deleted and `Ok(false)` when the
    /// torrent was already absent.
    async fn remove_torrent(&self, info_hash: InfoHash) -> Result<bool, StoreError>;

    /// Records the latest cumulative transfer totals for a stored torrent.
    ///
    /// Fails with [`StoreError::NotFound`] when the torrent is not stored.
    async fn set_transfer_totals(
        &self,
        info_hash: InfoHash,
        uploaded_bytes: u64,
        downloaded_bytes: u64,
    ) -> Result<(), StoreError>;

    /// Rewrites the complete queue order in one transaction.
    ///
    /// `order` must contain every stored torrent exactly once; otherwise the
    /// store returns [`StoreError::InvalidInput`] and leaves positions
    /// unchanged. Position `0` runs first.
    async fn set_queue_order(&self, order: &[InfoHash]) -> Result<(), StoreError>;

    /// Replaces the complete label set of a torrent in one transaction.
    ///
    /// Labels are trimmed, deduplicated case-insensitively, created on demand,
    /// and canonicalized to an existing label's spelling. Labels left unused by
    /// any torrent are removed. Returns the canonical labels assigned to the
    /// torrent in sorted order.
    async fn set_torrent_labels(
        &self,
        info_hash: InfoHash,
        labels: &[String],
    ) -> Result<Vec<String>, StoreError>;

    /// Lists labels that are currently attached to at least one torrent.
    async fn list_labels(&self) -> Result<Vec<LabelSummary>, StoreError>;

    /// Deletes a label (matched case-insensitively) from every torrent.
    ///
    /// Returns `Ok(true)` when the label existed.
    async fn delete_label(&self, name: &str) -> Result<bool, StoreError>;

    /// Reads a JSON setting value, or `Ok(None)` when the key is unset.
    async fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError>;

    /// Inserts or replaces a JSON setting value.
    ///
    /// Keys follow `snake_case`/dotted lower-case names; keys naming secrets
    /// (tokens, passwords, API keys) are rejected with the rule
    /// `secret_material` and must use [`crate::SecretStore`] instead.
    async fn set_setting(
        &self,
        key: &str,
        value_json: &str,
        updated_at_ms: u64,
    ) -> Result<(), StoreError>;

    /// Removes a setting, returning `Ok(true)` when it existed.
    async fn remove_setting(&self, key: &str) -> Result<bool, StoreError>;

    /// Returns every setting as a key-sorted map of raw JSON values.
    async fn list_settings(&self) -> Result<BTreeMap<String, String>, StoreError>;

    /// Records a search query, moving an existing identical query to the top.
    ///
    /// History is bounded to the newest [`crate::MAX_SEARCH_HISTORY_ENTRIES`]
    /// entries; older entries are pruned atomically.
    async fn record_search(
        &self,
        query: &str,
        searched_at_ms: u64,
    ) -> Result<SearchHistoryEntry, StoreError>;

    /// Returns up to `limit` search-history entries, newest first.
    async fn list_search_history(
        &self,
        limit: usize,
    ) -> Result<Vec<SearchHistoryEntry>, StoreError>;

    /// Deletes one search-history entry by row id.
    async fn delete_search_entry(&self, id: i64) -> Result<bool, StoreError>;

    /// Clears all search history and returns the number of removed entries.
    async fn clear_search_history(&self) -> Result<u64, StoreError>;

    /// Inserts or replaces the resume position for a torrent file.
    ///
    /// Fails with [`StoreError::NotFound`] when the torrent is not stored.
    async fn set_playback_position(&self, position: PlaybackPosition) -> Result<(), StoreError>;

    /// Returns the stored resume position for a torrent file, if any.
    async fn get_playback_position(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
    ) -> Result<Option<PlaybackPosition>, StoreError>;

    /// Lists resume positions for one torrent ordered by file index.
    async fn list_playback_positions(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<PlaybackPosition>, StoreError>;

    /// Removes one playback position, returning `Ok(true)` when it existed.
    async fn remove_playback_position(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
    ) -> Result<bool, StoreError>;
}
