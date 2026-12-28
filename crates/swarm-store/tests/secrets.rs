//! Verifies that secrets never reach SQLite, error values, or logs.
//!
//! This binary installs a process-wide tracing subscriber, so it intentionally
//! contains a single test.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use swarm_domain::{InfoHash, Secret};
use swarm_store::{
    NewTorrent, SecretError, SecretKey, SecretStore, SqliteStore, Store, validate_secret_value,
};
use tempfile::TempDir;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

const CANARY: &str = "sk-live-CANARY-9f3c2a7e-never-log";

#[derive(Default)]
struct MemorySecretStore {
    entries: Mutex<BTreeMap<String, String>>,
}

#[async_trait]
impl SecretStore for MemorySecretStore {
    async fn store(&self, key: &SecretKey, value: &Secret<String>) -> Result<(), SecretError> {
        validate_secret_value(value)?;
        let mut entries = self
            .entries
            .lock()
            .map_err(|_| SecretError::Unavailable { operation: "store" })?;
        entries.insert(key.as_str().to_owned(), value.expose_secret().clone());
        Ok(())
    }

    async fn load(&self, key: &SecretKey) -> Result<Option<Secret<String>>, SecretError> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| SecretError::Unavailable { operation: "load" })?;
        Ok(entries.get(key.as_str()).cloned().map(Secret::new))
    }

    async fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
        let mut entries = self.entries.lock().map_err(|_| SecretError::Unavailable {
            operation: "delete",
        })?;
        entries.remove(key.as_str());
        Ok(())
    }
}

#[derive(Default)]
struct FieldRecorder {
    fields: Vec<String>,
}

impl Visit for FieldRecorder {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.fields.push(format!("{}={value:?}", field.name()));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.fields.push(format!("{}={value}", field.name()));
    }
}

struct CaptureSubscriber {
    events: Arc<Mutex<Vec<String>>>,
}

impl Subscriber for CaptureSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _span: &Id, _values: &Record<'_>) {}

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut recorder = FieldRecorder::default();
        event.record(&mut recorder);
        if let Ok(mut events) = self.events.lock() {
            events.push(recorder.fields.join(" "));
        }
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[allow(clippy::expect_used)]
fn file_contains(path: &PathBuf, needle: &[u8]) -> bool {
    let bytes = fs::read(path).expect("read file");
    bytes.windows(needle.len()).any(|window| window == needle)
}

#[allow(clippy::expect_used, clippy::too_many_lines)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn secrets_never_reach_sqlite_errors_or_logs() {
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    tracing::subscriber::set_global_default(CaptureSubscriber {
        events: Arc::clone(&events),
    })
    .expect("install capture subscriber");

    let temp = TempDir::new().expect("temp dir");
    let path = temp.path().join("swarm.db");
    // Start from a corrupt file so the store emits its recovery warning; this
    // proves the capture subscriber is actually receiving store logs.
    fs::write(&path, b"not a sqlite database at all").expect("write corrupt db");
    let store = SqliteStore::open(&path).await.expect("recover store");
    {
        let captured = events.lock().expect("events lock");
        let joined = captured.join("\n");
        assert!(
            joined.contains("quarantined"),
            "expected recovery log, captured: {joined}"
        );
    }

    store
        .add_torrent(NewTorrent {
            info_hash: InfoHash::from_bytes([5; 20]),
            name: "legal-linux-iso".to_owned(),
            output_folder: if cfg!(windows) {
                PathBuf::from(r"C:\SwarmDownloads")
            } else {
                PathBuf::from("/swarm-downloads")
            },
            added_at_ms: 1,
        })
        .await
        .expect("add torrent");
    store
        .set_setting("ui.theme", "\"dark\"", 2)
        .await
        .expect("store non-secret setting");

    // Attempting to persist a credential through the settings repository is
    // rejected, and the error never echoes the attempted value.
    let value_json = format!("\"{CANARY}\"");
    let error = store
        .set_setting("prowlarr.api_key", &value_json, 3)
        .await
        .expect_err("secret-like setting key rejected");
    let rendered = format!("{error} {error:?}");
    assert!(!rendered.contains(CANARY));
    let get_error = store
        .get_setting("prowlarr.api_key")
        .await
        .expect_err("secret-like setting key rejected on read");
    assert!(!format!("{get_error} {get_error:?}").contains(CANARY));

    // The real secret store boundary keeps the value in memory (the desktop
    // implementation keeps it in the OS keychain instead).
    let vault = MemorySecretStore::default();
    let key = SecretKey::new("prowlarr.api_key").expect("valid key");
    let secret = Secret::new(CANARY.to_owned());
    vault.store(&key, &secret).await.expect("store secret");
    let loaded = vault
        .load(&key)
        .await
        .expect("load secret")
        .expect("present");
    assert_eq!(loaded.expose_secret(), CANARY);
    let redacted = format!("{loaded:?} {loaded}");
    assert!(!redacted.contains(CANARY));
    assert!(redacted.contains("REDACTED"));
    vault.delete(&key).await.expect("delete secret");
    assert!(vault.load(&key).await.expect("load after delete").is_none());
    let validation =
        validate_secret_value(&Secret::new(format!("{CANARY}\0"))).expect_err("NUL rejected");
    assert!(!format!("{validation} {validation:?}").contains(CANARY));

    drop(store);

    // Scan every byte of every database file in the data directory.
    let mut scanned_files = 0_usize;
    let mut scanned_bytes = 0_usize;
    for entry in fs::read_dir(temp.path()).expect("read data dir") {
        let entry = entry.expect("dir entry");
        let entry_path = entry.path();
        if !entry.metadata().expect("metadata").is_file() {
            continue;
        }
        assert!(
            !entry_path.to_string_lossy().contains(CANARY),
            "secret leaked into a file name"
        );
        let metadata = fs::metadata(&entry_path).expect("file metadata");
        scanned_bytes += usize::try_from(metadata.len()).unwrap_or(usize::MAX);
        scanned_files += 1;
        assert!(
            !file_contains(&entry_path, CANARY.as_bytes()),
            "secret leaked into {}",
            entry_path.display()
        );
    }
    assert!(scanned_files >= 1);
    assert!(scanned_bytes > 0);

    let captured = events.lock().expect("events lock");
    let joined = captured.join("\n");
    assert!(
        !joined.contains(CANARY),
        "secret leaked into logs: {joined}"
    );
    assert!(
        !joined.contains(&temp.path().to_string_lossy().to_string()),
        "logs must not contain user data paths: {joined}"
    );
}
