//! Integration tests for the SQLite store: repositories, migrations, recovery,
//! persistence, and concurrency.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::Connection;
use swarm_domain::{FileIndex, InfoHash};
use swarm_store::{
    CURRENT_SCHEMA_VERSION, NewTorrent, PlaybackPosition, RecoveryReason, SqliteStore, Store,
    StoreError,
};
use tempfile::TempDir;

#[allow(clippy::expect_used)]
fn hash(seed: u8) -> InfoHash {
    InfoHash::from_bytes([seed; 20])
}

#[allow(clippy::expect_used)]
fn downloads_dir() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\SwarmDownloads")
    } else {
        PathBuf::from("/swarm-downloads")
    }
}

fn new_torrent(seed: u8, name: &str, added_at_ms: u64) -> NewTorrent {
    NewTorrent {
        info_hash: hash(seed),
        name: name.to_owned(),
        output_folder: downloads_dir(),
        added_at_ms,
    }
}

#[allow(clippy::expect_used)]
async fn open_memory() -> SqliteStore {
    SqliteStore::open_in_memory()
        .await
        .expect("in-memory store opens")
}

#[allow(clippy::expect_used)]
async fn add_default(store: &SqliteStore, seed: u8) {
    store
        .add_torrent(new_torrent(seed, &format!("torrent-{seed}"), 1_000))
        .await
        .expect("torrent added");
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn torrents_crud_and_queue_order_are_atomic() {
    let store = open_memory().await;
    assert_eq!(store.open_report().schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(store.open_report().recovery, None);
    assert_eq!(store.list_torrents().await.expect("empty list").len(), 0);

    let first = store
        .add_torrent(new_torrent(1, "first", 300))
        .await
        .expect("add first");
    assert_eq!(first.queue_position, 0);
    assert_eq!(first.added_at_ms, 300);
    assert_eq!(first.output_folder, downloads_dir());
    assert_eq!(first.labels.len(), 0);
    let second = store
        .add_torrent(new_torrent(2, "second", 100))
        .await
        .expect("add second");
    assert_eq!(second.queue_position, 1);
    let third = store
        .add_torrent(new_torrent(3, "third", 200))
        .await
        .expect("add third");
    assert_eq!(third.queue_position, 2);

    let duplicate = store
        .add_torrent(new_torrent(1, "duplicate", 400))
        .await
        .expect_err("duplicate hash rejected");
    assert_eq!(duplicate, StoreError::AlreadyExists { entity: "torrent" });

    let listed: Vec<InfoHash> = store
        .list_torrents()
        .await
        .expect("list torrents")
        .into_iter()
        .map(|torrent| torrent.info_hash)
        .collect();
    assert_eq!(listed, vec![hash(1), hash(2), hash(3)]);
    assert_eq!(
        store
            .get_torrent(hash(2))
            .await
            .expect("get torrent")
            .map(|torrent| torrent.name),
        Some("second".to_owned())
    );
    assert_eq!(store.get_torrent(hash(9)).await.expect("absent get"), None);

    let reordered = store.set_queue_order(&[hash(3), hash(1), hash(2)]).await;
    assert!(reordered.is_ok());
    let listed: Vec<(InfoHash, u64)> = store
        .list_torrents()
        .await
        .expect("list reordered")
        .into_iter()
        .map(|torrent| (torrent.info_hash, torrent.queue_position))
        .collect();
    assert_eq!(listed, vec![(hash(3), 0), (hash(1), 1), (hash(2), 2)]);

    // A mismatched order is rejected atomically and leaves positions intact.
    for bad_order in [
        vec![hash(3), hash(1)],
        vec![hash(3), hash(1), hash(2), hash(4)],
        vec![hash(3), hash(1), hash(1)],
        vec![hash(4), hash(1), hash(2)],
    ] {
        let error = store
            .set_queue_order(&bad_order)
            .await
            .expect_err("mismatched order rejected");
        assert!(matches!(
            error,
            StoreError::InvalidInput {
                field: "queue_order",
                rule: "mismatch"
            }
        ));
    }
    let positions: Vec<(InfoHash, u64)> = store
        .list_torrents()
        .await
        .expect("positions unchanged")
        .into_iter()
        .map(|torrent| (torrent.info_hash, torrent.queue_position))
        .collect();
    assert_eq!(positions, vec![(hash(3), 0), (hash(1), 1), (hash(2), 2)]);

    assert!(store.remove_torrent(hash(1)).await.expect("remove"));
    assert!(!store.remove_torrent(hash(1)).await.expect("remove absent"));
    assert_eq!(
        store.get_torrent(hash(1)).await.expect("removed absent"),
        None
    );
    let appended = store
        .add_torrent(new_torrent(4, "fourth", 500))
        .await
        .expect("append after removal");
    assert_eq!(appended.queue_position, 3);
    // Reordering the three remaining torrents compacts positions.
    store
        .set_queue_order(&[hash(4), hash(3), hash(2)])
        .await
        .expect("compact order");
    let positions: Vec<(InfoHash, u64)> = store
        .list_torrents()
        .await
        .expect("list compacted")
        .into_iter()
        .map(|torrent| (torrent.info_hash, torrent.queue_position))
        .collect();
    assert_eq!(positions, vec![(hash(4), 0), (hash(3), 1), (hash(2), 2)]);
}

#[tokio::test]
async fn torrent_input_is_validated_before_storage() {
    let store = open_memory().await;
    let mut relative = new_torrent(1, "relative", 1);
    relative.output_folder = PathBuf::from("relative/path");
    assert!(matches!(
        store.add_torrent(relative).await,
        Err(StoreError::InvalidInput {
            field: "output_folder",
            rule: "relative"
        })
    ));

    let mut empty_name = new_torrent(2, "", 1);
    empty_name.name.clear();
    assert!(matches!(
        store.add_torrent(empty_name).await,
        Err(StoreError::InvalidInput {
            field: "name",
            rule: "empty"
        })
    ));

    let control_name = new_torrent(3, "bad\nname", 1);
    assert!(matches!(
        store.add_torrent(control_name).await,
        Err(StoreError::InvalidInput {
            field: "name",
            rule: "control_character"
        })
    ));

    let long_name = new_torrent(4, &"n".repeat(1_025), 1);
    assert!(matches!(
        store.add_torrent(long_name).await,
        Err(StoreError::InvalidInput {
            field: "name",
            rule: "too_long"
        })
    ));

    let mut range_timestamp = new_torrent(5, "future", 1);
    range_timestamp.added_at_ms = u64::MAX;
    assert!(matches!(
        store.add_torrent(range_timestamp).await,
        Err(StoreError::InvalidInput {
            field: "added_at_ms",
            rule: "out_of_range"
        })
    ));
    assert_eq!(
        store.list_torrents().await.expect("nothing stored").len(),
        0
    );
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn labels_are_canonicalized_shared_and_cleaned_up() {
    let store = open_memory().await;
    add_default(&store, 1).await;
    add_default(&store, 2).await;

    let labels = store
        .set_torrent_labels(
            hash(1),
            &[
                " Movies ".to_owned(),
                "Sci-Fi".to_owned(),
                "movies".to_owned(),
            ],
        )
        .await
        .expect("set labels");
    assert_eq!(labels, vec!["Movies".to_owned(), "Sci-Fi".to_owned()]);

    let labels = store
        .set_torrent_labels(hash(2), &["sci-fi".to_owned(), "  Kids ".to_owned()])
        .await
        .expect("set second labels");
    assert_eq!(labels, vec!["Kids".to_owned(), "Sci-Fi".to_owned()]);

    let summaries: Vec<(String, u64)> = store
        .list_labels()
        .await
        .expect("list labels")
        .into_iter()
        .map(|label| (label.name, label.torrent_count))
        .collect();
    assert_eq!(
        summaries,
        vec![
            ("Kids".to_owned(), 1),
            ("Movies".to_owned(), 1),
            ("Sci-Fi".to_owned(), 2)
        ]
    );
    assert_eq!(
        store
            .get_torrent(hash(1))
            .await
            .expect("torrent 1")
            .expect("present")
            .labels,
        vec!["Movies".to_owned(), "Sci-Fi".to_owned()]
    );
    assert_eq!(
        store
            .get_torrent(hash(2))
            .await
            .expect("torrent 2")
            .expect("present")
            .labels,
        vec!["Kids".to_owned(), "Sci-Fi".to_owned()]
    );

    // Replacing labels prunes labels no torrent uses any more.
    let labels = store
        .set_torrent_labels(hash(1), &["kids".to_owned()])
        .await
        .expect("replace labels");
    assert_eq!(labels, vec!["Kids".to_owned()]);
    let summaries: Vec<(String, u64)> = store
        .list_labels()
        .await
        .expect("labels after replace")
        .into_iter()
        .map(|label| (label.name, label.torrent_count))
        .collect();
    assert_eq!(
        summaries,
        vec![("Kids".to_owned(), 2), ("Sci-Fi".to_owned(), 1)]
    );

    // An invalid label rejects the whole replacement.
    let error = store
        .set_torrent_labels(hash(1), &["Valid".to_owned(), "bad\nlabel".to_owned()])
        .await
        .expect_err("invalid label");
    assert!(matches!(
        error,
        StoreError::InvalidInput {
            field: "label",
            rule: "control_character"
        }
    ));
    assert_eq!(
        store
            .get_torrent(hash(1))
            .await
            .expect("torrent 1")
            .expect("present")
            .labels,
        vec!["Kids".to_owned()]
    );
    assert!(matches!(
        store.set_torrent_labels(hash(1), &["   ".to_owned()]).await,
        Err(StoreError::InvalidInput {
            field: "label",
            rule: "empty"
        })
    ));
    assert!(matches!(
        store.set_torrent_labels(hash(1), &["x".repeat(65)]).await,
        Err(StoreError::InvalidInput {
            field: "label",
            rule: "too_long"
        })
    ));
    assert_eq!(
        store
            .set_torrent_labels(hash(9), &["Kids".to_owned()])
            .await,
        Err(StoreError::NotFound { entity: "torrent" })
    );

    // Clearing labels removes unused label rows.
    assert_eq!(
        store
            .set_torrent_labels(hash(1), &[])
            .await
            .expect("clear labels"),
        Vec::<String>::new()
    );
    assert!(store.delete_label("sci-fi").await.expect("delete label"));
    assert!(!store.delete_label("Sci-Fi").await.expect("delete absent"));
    assert_eq!(
        store
            .get_torrent(hash(2))
            .await
            .expect("torrent 2")
            .expect("present")
            .labels,
        vec!["Kids".to_owned()]
    );
    // Removing the last torrent that uses a label prunes it.
    assert!(store.remove_torrent(hash(2)).await.expect("remove torrent"));
    assert_eq!(store.list_labels().await.expect("list labels").len(), 0);
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn settings_store_bounded_json_and_reject_secret_keys() {
    let store = open_memory().await;
    assert_eq!(
        store.list_settings().await.expect("empty settings"),
        BTreeMap::new()
    );
    assert_eq!(
        store
            .get_setting("ui.theme")
            .await
            .expect("missing setting"),
        None
    );

    store
        .set_setting("ui.theme", "\"dark\"", 100)
        .await
        .expect("set theme");
    store
        .set_setting("downloads.max_active", "4", 200)
        .await
        .expect("set max active");
    store
        .set_setting("ui.theme", "\"light\"", 300)
        .await
        .expect("overwrite theme");
    assert_eq!(
        store.get_setting("ui.theme").await.expect("get theme"),
        Some("\"light\"".to_owned())
    );
    let mut expected = BTreeMap::new();
    expected.insert("downloads.max_active".to_owned(), "4".to_owned());
    expected.insert("ui.theme".to_owned(), "\"light\"".to_owned());
    assert_eq!(
        store.list_settings().await.expect("list settings"),
        expected
    );
    assert!(
        store
            .remove_setting("ui.theme")
            .await
            .expect("remove theme")
    );
    assert!(
        !store
            .remove_setting("ui.theme")
            .await
            .expect("remove absent")
    );
    assert_eq!(
        store.get_setting("ui.theme").await.expect("removed theme"),
        None
    );

    for bad_key in ["Ui.theme", ".leading", "has space", ""] {
        let error = store
            .set_setting(bad_key, "1", 1)
            .await
            .expect_err("invalid key");
        assert!(matches!(
            error,
            StoreError::InvalidInput {
                field: "key",
                rule: "empty" | "invalid_character" | "invalid_edges"
            }
        ));
    }
    for secret_key in [
        "prowlarr.api_key",
        "proxy.password",
        "prowlarr.token",
        "service.credentials",
        "ssl.private_key",
    ] {
        let error = store
            .set_setting(secret_key, "\"sk-canary\"", 1)
            .await
            .expect_err("secret-like key rejected");
        assert_eq!(
            error,
            StoreError::InvalidInput {
                field: "key",
                rule: "secret_material"
            }
        );
        assert_eq!(
            store
                .get_setting(secret_key)
                .await
                .expect_err("get rejected"),
            error
        );
    }
    assert!(matches!(
        store.set_setting("ui.theme", "{not json", 1).await,
        Err(StoreError::InvalidInput {
            field: "value_json",
            rule: "invalid_json"
        })
    ));
    let oversized = format!("\"{}\"", "x".repeat(64 * 1024));
    assert!(matches!(
        store.set_setting("ui.theme", &oversized, 1).await,
        Err(StoreError::InvalidInput {
            field: "value_json",
            rule: "too_large"
        })
    ));
    assert!(matches!(
        store.set_setting("ui.theme", "1", u64::MAX).await,
        Err(StoreError::InvalidInput {
            field: "updated_at_ms",
            rule: "out_of_range"
        })
    ));
    assert_eq!(
        store
            .list_settings()
            .await
            .expect("only earlier rows")
            .len(),
        1
    );
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn search_history_dedupes_orders_prunes_and_clears() {
    let store = open_memory().await;
    let first = store
        .record_search("  linux iso  ", 1_000)
        .await
        .expect("record first");
    assert_eq!(first.query, "linux iso");
    assert_eq!(first.searched_at_ms, 1_000);
    let second = store
        .record_search("ubuntu", 2_000)
        .await
        .expect("record second");
    let again = store
        .record_search("linux iso", 3_000)
        .await
        .expect("record again");
    assert_eq!(again.id, first.id, "same query updates in place");
    assert_eq!(again.searched_at_ms, 3_000);
    store
        .record_search("debian", 2_500)
        .await
        .expect("record middle");

    let listed: Vec<(String, u64)> = store
        .list_search_history(10)
        .await
        .expect("list history")
        .into_iter()
        .map(|entry| (entry.query, entry.searched_at_ms))
        .collect();
    assert_eq!(
        listed,
        vec![
            ("linux iso".to_owned(), 3_000),
            ("debian".to_owned(), 2_500),
            ("ubuntu".to_owned(), 2_000)
        ]
    );
    let limited: Vec<String> = store
        .list_search_history(2)
        .await
        .expect("limited history")
        .into_iter()
        .map(|entry| entry.query)
        .collect();
    assert_eq!(limited, vec!["linux iso".to_owned(), "debian".to_owned()]);
    assert_eq!(
        store
            .list_search_history(0)
            .await
            .expect("zero limit")
            .len(),
        0
    );

    assert!(
        store
            .delete_search_entry(second.id)
            .await
            .expect("delete entry")
    );
    assert!(
        !store
            .delete_search_entry(second.id)
            .await
            .expect("delete absent")
    );

    for index in 0..105_u64 {
        store
            .record_search(&format!("query-{index:03}"), 10_000 + index)
            .await
            .expect("record bulk");
    }
    let history = store.list_search_history(1_000).await.expect("list bulk");
    assert_eq!(history.len(), 100);
    assert_eq!(
        history.first().map(|entry| entry.query.as_str()),
        Some("query-104")
    );
    assert_eq!(
        history.last().map(|entry| entry.query.as_str()),
        Some("query-005")
    );
    assert!(
        !history.iter().any(|entry| entry.query == "query-004"),
        "oldest entries are pruned"
    );

    // A timestamp older than every retained entry still keeps the new query.
    let late = store
        .record_search("late-arrival", 1)
        .await
        .expect("record older timestamp");
    let history = store
        .list_search_history(1_000)
        .await
        .expect("list with late");
    assert_eq!(history.len(), 100);
    assert_eq!(
        history.last().map(|entry| entry.id),
        Some(late.id),
        "clock-skewed query stays in the bounded history"
    );

    let cleared = store.clear_search_history().await.expect("clear history");
    assert_eq!(cleared, 100);
    assert_eq!(store.list_search_history(10).await.expect("empty").len(), 0);
    assert_eq!(store.clear_search_history().await.expect("clear empty"), 0);

    assert!(matches!(
        store.record_search("   ", 1).await,
        Err(StoreError::InvalidInput {
            field: "query",
            rule: "empty"
        })
    ));
    assert!(matches!(
        store.record_search("bad\tquery", 1).await,
        Err(StoreError::InvalidInput {
            field: "query",
            rule: "control_character"
        })
    ));
    assert!(matches!(
        store.record_search(&"q".repeat(513), 1).await,
        Err(StoreError::InvalidInput {
            field: "query",
            rule: "too_long"
        })
    ));
    assert!(matches!(
        store.record_search("valid", u64::MAX).await,
        Err(StoreError::InvalidInput {
            field: "searched_at_ms",
            rule: "out_of_range"
        })
    ));
}

#[tokio::test]
async fn playback_positions_validate_persist_and_cascade() {
    let store = open_memory().await;
    let position = PlaybackPosition {
        info_hash: hash(1),
        file_index: FileIndex::new(0),
        position_ms: 5_000,
        duration_ms: 10_000,
        watched: false,
        updated_at_ms: 100,
    };
    assert_eq!(
        store.set_playback_position(position.clone()).await,
        Err(StoreError::NotFound { entity: "torrent" })
    );

    add_default(&store, 1).await;
    store
        .set_playback_position(position.clone())
        .await
        .expect("set position");
    assert_eq!(
        store
            .get_playback_position(hash(1), FileIndex::new(0))
            .await
            .expect("get position"),
        Some(position.clone())
    );
    assert_eq!(
        store
            .get_playback_position(hash(1), FileIndex::new(7))
            .await
            .expect("absent position"),
        None
    );

    let mut updated = position.clone();
    updated.position_ms = 10_000;
    updated.watched = true;
    updated.updated_at_ms = 200;
    store
        .set_playback_position(updated.clone())
        .await
        .expect("update position");
    let mut second_file = position.clone();
    second_file.file_index = FileIndex::new(2);
    second_file.position_ms = 1;
    second_file.duration_ms = 0;
    store
        .set_playback_position(second_file.clone())
        .await
        .expect("unknown duration allowed");
    let all = store
        .list_playback_positions(hash(1))
        .await
        .expect("list positions");
    assert_eq!(all.len(), 2);
    assert_eq!(
        all.first().map(|entry| entry.file_index),
        Some(FileIndex::new(0))
    );
    assert_eq!(
        all.get(1).map(|entry| entry.file_index),
        Some(FileIndex::new(2))
    );

    let mut invalid = position.clone();
    invalid.position_ms = 10_001;
    assert!(matches!(
        store.set_playback_position(invalid).await,
        Err(StoreError::InvalidInput {
            field: "position_ms",
            rule: "exceeds_duration"
        })
    ));
    let mut overflow = position.clone();
    overflow.updated_at_ms = u64::MAX;
    assert!(matches!(
        store.set_playback_position(overflow).await,
        Err(StoreError::InvalidInput {
            field: "updated_at_ms",
            rule: "out_of_range"
        })
    ));

    assert!(
        store
            .remove_playback_position(hash(1), FileIndex::new(2))
            .await
            .expect("remove position")
    );
    assert!(
        !store
            .remove_playback_position(hash(1), FileIndex::new(2))
            .await
            .expect("remove absent")
    );
    assert!(store.remove_torrent(hash(1)).await.expect("remove torrent"));
    assert_eq!(
        store
            .list_playback_positions(hash(1))
            .await
            .expect("cascaded positions")
            .len(),
        0
    );
}

#[tokio::test]
async fn persistent_store_survives_reopen_and_concurrent_writers() {
    let temp = TempDir::new().expect("temp dir");
    let path = temp.path().join("nested").join("swarm.db");
    {
        let store = SqliteStore::open(&path).await.expect("open file store");
        assert_eq!(store.open_report().recovery, None);
        assert_eq!(store.open_report().schema_version, CURRENT_SCHEMA_VERSION);
        store
            .add_torrent(new_torrent(1, "persisted", 123))
            .await
            .expect("add persisted");
        store
            .set_torrent_labels(hash(1), &["Archive".to_owned()])
            .await
            .expect("labels");
        store
            .set_setting("ui.theme", "\"dark\"", 10)
            .await
            .expect("setting");
        store
            .record_search("persisted query", 20)
            .await
            .expect("search");
        store
            .set_playback_position(PlaybackPosition {
                info_hash: hash(1),
                file_index: FileIndex::new(0),
                position_ms: 42,
                duration_ms: 100,
                watched: false,
                updated_at_ms: 30,
            })
            .await
            .expect("position");
    }
    assert!(path.is_file());

    let store = SqliteStore::open(&path).await.expect("reopen file store");
    assert_eq!(store.open_report().recovery, None);
    let torrent = store
        .get_torrent(hash(1))
        .await
        .expect("get persisted")
        .expect("torrent present");
    assert_eq!(torrent.name, "persisted");
    assert_eq!(torrent.labels, vec!["Archive".to_owned()]);
    assert_eq!(torrent.queue_position, 0);
    assert_eq!(
        store.get_setting("ui.theme").await.expect("setting"),
        Some("\"dark\"".to_owned())
    );
    assert_eq!(
        store
            .list_search_history(10)
            .await
            .expect("search history")
            .first()
            .map(|entry| entry.query.as_str()),
        Some("persisted query")
    );
    assert_eq!(
        store
            .get_playback_position(hash(1), FileIndex::new(0))
            .await
            .expect("position")
            .map(|position| position.position_ms),
        Some(42)
    );

    // Share the store across Tokio tasks through the trait object.
    let shared: Arc<dyn Store> = Arc::new(store);
    let mut handles = Vec::new();
    for seed in 10..26_u8 {
        let writer = Arc::clone(&shared);
        handles.push(tokio::spawn(async move {
            writer
                .add_torrent(new_torrent(seed, &format!("concurrent-{seed}"), 999))
                .await
                .map(|meta| (meta.info_hash, meta.queue_position))
        }));
    }
    for handle in handles {
        let (info_hash, queue_position) = handle.await.expect("join writer").expect("add writer");
        assert!(queue_position >= 1);
        assert_ne!(info_hash, hash(1));
    }
    let torrents = shared.list_torrents().await.expect("list all");
    assert_eq!(torrents.len(), 17);
    let positions: Vec<u64> = torrents
        .iter()
        .map(|torrent| torrent.queue_position)
        .collect();
    let expected: Vec<u64> = (0..17).collect();
    assert_eq!(positions, expected);
}

#[allow(clippy::expect_used)]
fn copy_bytes(source: &Path) -> Vec<u8> {
    fs::read(source).expect("read database bytes")
}

fn sidecar(base: &Path, suffix: &str) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

#[tokio::test]
async fn recovers_from_non_database_file_and_preserves_original() {
    let temp = TempDir::new().expect("temp dir");
    let path = temp.path().join("swarm.db");
    let garbage = b"this is definitely not a sqlite database file".repeat(40);
    fs::write(&path, &garbage).expect("write garbage db");
    let wal = sidecar(&path, "-wal");
    fs::write(&wal, b"orphaned-wal-bytes").expect("write garbage wal");

    let store = SqliteStore::open(&path).await.expect("recover");
    let report = store.open_report();
    assert_eq!(report.schema_version, CURRENT_SCHEMA_VERSION);
    let recovery = report.recovery.as_ref().expect("recovery reported");
    assert_eq!(recovery.reason, RecoveryReason::NotADatabase);
    assert_eq!(
        recovery.quarantined_path,
        temp.path().join("swarm.db.corrupt")
    );
    assert_eq!(copy_bytes(&recovery.quarantined_path), garbage);
    let quarantined_wal = sidecar(&recovery.quarantined_path, "-wal");
    assert_eq!(copy_bytes(&quarantined_wal), b"orphaned-wal-bytes");
    // The fresh database creates its own WAL at the original path; the stale
    // bytes must no longer be there.
    assert_ne!(
        fs::read(&wal).unwrap_or_default(),
        b"orphaned-wal-bytes",
        "sidecar moved with the corrupt database"
    );

    store
        .add_torrent(new_torrent(1, "fresh", 1))
        .await
        .expect("fresh database is usable");
    assert_eq!(
        store
            .list_torrents()
            .await
            .expect("list fresh")
            .first()
            .map(|torrent| torrent.name.as_str()),
        Some("fresh")
    );

    // A second corruption uses the next free quarantine suffix.
    drop(store);
    fs::write(&path, &garbage).expect("corrupt replacement");
    let store = SqliteStore::open(&path).await.expect("recover again");
    let recovery = store
        .open_report()
        .recovery
        .as_ref()
        .expect("recovery reported");
    assert_eq!(
        recovery.quarantined_path,
        temp.path().join("swarm.db.corrupt.1")
    );
    assert!(recovery.quarantined_path.is_file());
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn recovers_from_corrupted_pages_after_a_valid_header() {
    let temp = TempDir::new().expect("temp dir");
    let path = temp.path().join("swarm.db");
    {
        let store = SqliteStore::open(&path).await.expect("open");
        for seed in 0..40_u8 {
            store
                .add_torrent(new_torrent(seed, &format!("seeded-{seed}"), 1))
                .await
                .expect("seed torrent");
        }
        let large_value = format!("\"{}\"", "payload".repeat(800));
        store
            .set_setting("ui.large_value", &large_value, 1)
            .await
            .expect("seed large setting");
    }
    let mut bytes = fs::read(&path).expect("read database");
    assert!(bytes.len() > 8_192, "database must span several pages");
    // Keep the SQLite header (page 1) intact and overwrite pages 2..3 with 0xFF.
    let overwrite_len = bytes.len().saturating_sub(4_096).min(6_000);
    for byte in bytes.iter_mut().skip(4_096).take(overwrite_len) {
        *byte = 0xFF;
    }
    fs::write(&path, &bytes).expect("write corrupted pages");
    let corrupted_copy = bytes.clone();

    let store = SqliteStore::open(&path)
        .await
        .expect("recover corrupt pages");
    let recovery = store
        .open_report()
        .recovery
        .as_ref()
        .expect("recovery reported");
    assert_eq!(recovery.reason, RecoveryReason::IntegrityFailure);
    assert_eq!(
        recovery.quarantined_path,
        temp.path().join("swarm.db.corrupt")
    );
    assert_eq!(copy_bytes(&recovery.quarantined_path), corrupted_copy);
    assert_eq!(store.list_torrents().await.expect("fresh list").len(), 0);
    add_default(&store, 200).await;
    assert_eq!(store.list_torrents().await.expect("list").len(), 1);
}

#[tokio::test]
async fn orphaned_sidecar_is_quarantined_when_database_is_missing() {
    let temp = TempDir::new().expect("temp dir");
    let path = temp.path().join("swarm.db");
    let wal = sidecar(&path, "-wal");
    fs::write(&wal, b"stale-wal-content").expect("write orphan wal");

    let store = SqliteStore::open(&path)
        .await
        .expect("open with orphan wal");
    let recovery = store
        .open_report()
        .recovery
        .as_ref()
        .expect("recovery reported");
    assert_eq!(recovery.reason, RecoveryReason::OrphanedSidecar);
    assert_eq!(
        recovery.quarantined_path,
        temp.path().join("swarm.db.corrupt")
    );
    let moved_wal = sidecar(&recovery.quarantined_path, "-wal");
    assert_eq!(copy_bytes(&moved_wal), b"stale-wal-content");
    assert_ne!(
        fs::read(&wal).unwrap_or_default(),
        b"stale-wal-content",
        "the fresh database got a new WAL rather than the stale one"
    );
    add_default(&store, 1).await;
    assert_eq!(store.list_torrents().await.expect("list").len(), 1);
}

#[tokio::test]
async fn newer_schema_is_rejected_without_quarantine_or_modification() {
    let temp = TempDir::new().expect("temp dir");
    let path = temp.path().join("swarm.db");
    {
        let store = SqliteStore::open(&path).await.expect("open");
        add_default(&store, 1).await;
    }
    {
        let connection = Connection::open(&path).expect("direct sqlite open");
        connection
            .execute_batch(&format!(
                "PRAGMA user_version = {};",
                CURRENT_SCHEMA_VERSION + 1
            ))
            .expect("bump schema version");
    }
    let before = fs::read(&path).expect("read before");

    let error = SqliteStore::open(&path)
        .await
        .expect_err("newer schema rejected");
    assert_eq!(
        error,
        StoreError::SchemaTooNew {
            found: CURRENT_SCHEMA_VERSION + 1,
            supported: CURRENT_SCHEMA_VERSION,
        }
    );
    assert_eq!(fs::read(&path).expect("read after"), before);
    assert!(!temp.path().join("swarm.db.corrupt").exists());
    let connection = Connection::open(&path).expect("reopen direct");
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version intact");
    assert_eq!(
        u32::try_from(version).expect("non-negative"),
        CURRENT_SCHEMA_VERSION + 1
    );
}

#[tokio::test]
async fn open_rejects_invalid_paths_and_creates_missing_parents() {
    let temp = TempDir::new().expect("temp dir");
    let error = SqliteStore::open(temp.path())
        .await
        .expect_err("directory path rejected");
    assert!(matches!(
        error,
        StoreError::InvalidInput {
            field: "path",
            rule: "directory"
        }
    ));
    let error = SqliteStore::open(Path::new(""))
        .await
        .expect_err("empty path rejected");
    assert!(matches!(
        error,
        StoreError::InvalidInput {
            field: "path",
            rule: "empty"
        }
    ));

    let nested = temp.path().join("a").join("b").join("swarm.db");
    let store = SqliteStore::open(&nested).await.expect("nested open");
    add_default(&store, 1).await;
    assert!(nested.is_file());
}
