//! SQLite implementation of [`Store`].
//!
//! Every query runs on Tokio's blocking pool over a single connection guarded
//! by a mutex, so async callers never block the runtime and statements are
//! serialized inside one process. File databases use WAL mode, full
//! synchronous durability, foreign keys, and `secure_delete`.
//!
//! Opening performs a full `PRAGMA integrity_check` before applying
//! migrations. If the file is unusable, it (together with any `-wal`, `-shm`,
//! or `-journal` sidecar) is renamed to a unique `*.corrupt[.N]` sibling rather
//! than deleted, and a fresh database is created. A database written by a
//! newer build is never modified.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use rusqlite::{Connection, OptionalExtension, Row, params};
use swarm_domain::{FileIndex, InfoHash};

use crate::error::{DatabaseErrorKind, StoreError, classify_database_error};
use crate::migrations::{CURRENT_SCHEMA_VERSION, apply_migrations, read_user_version};
use crate::model::{
    LabelSummary, MAX_SEARCH_HISTORY_ENTRIES, NewTorrent, PlaybackPosition, SearchHistoryEntry,
    TorrentMeta, normalize_label, normalize_search_query, validate_output_folder,
    validate_setting_key, validate_setting_value, validate_u64,
};
use crate::store::Store;

const OPEN_OPERATION: &str = "open";
const SQLITE_BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const SIDECAR_SUFFIXES: [&str; 3] = ["-wal", "-shm", "-journal"];
const MAX_QUARANTINE_ATTEMPTS: u32 = 1_000;

/// Why an existing database file (or its orphaned sidecar) was moved aside
/// while opening a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RecoveryReason {
    /// The file does not contain a SQLite database header.
    NotADatabase,
    /// SQLite reported the database image as malformed.
    IntegrityFailure,
    /// The main database file was absent but SQLite sidecar files remained.
    OrphanedSidecar,
}

impl RecoveryReason {
    /// Returns the stable `snake_case` token for this reason.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotADatabase => "not_a_database",
            Self::IntegrityFailure => "integrity_failure",
            Self::OrphanedSidecar => "orphaned_sidecar",
        }
    }
}

impl fmt::Display for RecoveryReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Details of a recovery performed while opening a store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// Why recovery happened.
    pub reason: RecoveryReason,
    /// Base path the unusable data was moved to.
    ///
    /// Sidecars are moved to sibling names with `-wal`, `-shm`, and `-journal`
    /// appended (for example `swarm.db.corrupt-wal`).
    pub quarantined_path: PathBuf,
}

/// Result of opening a database, including any corrupt-file recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenReport {
    /// Schema version active after migrations.
    pub schema_version: u32,
    /// Set when an unusable database or orphaned sidecar was quarantined.
    pub recovery: Option<Recovery>,
}

/// SQLite-backed [`Store`] implementation.
///
/// Cloning shares the same connection and open report. All async methods are
/// safe to call from multiple Tokio tasks; work is serialized on the blocking
/// pool.
#[derive(Clone)]
pub struct SqliteStore {
    inner: Arc<Inner>,
}

struct Inner {
    connection: Mutex<Connection>,
    report: OpenReport,
}

impl fmt::Debug for SqliteStore {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SqliteStore")
            .field("schema_version", &self.inner.report.schema_version)
            .field("recovered", &self.inner.report.recovery.is_some())
            .finish_non_exhaustive()
    }
}

impl SqliteStore {
    /// Opens, recovers, and migrates the SQLite database at `path`.
    ///
    /// Missing parent directories are created. A corrupt database is moved
    /// aside and replaced with a fresh one; see [`OpenReport`]. A database
    /// with a schema version newer than [`CURRENT_SCHEMA_VERSION`] fails with
    /// [`StoreError::SchemaTooNew`] and is left untouched.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        tokio::task::spawn_blocking(move || open_blocking(&path))
            .await
            .map_err(|_| StoreError::Task {
                operation: OPEN_OPERATION,
            })?
    }

    /// Opens an ephemeral in-memory database with the current schema.
    ///
    /// Intended for tests and simulations; data is discarded when the last
    /// clone is dropped.
    pub async fn open_in_memory() -> Result<Self, StoreError> {
        tokio::task::spawn_blocking(open_in_memory_blocking)
            .await
            .map_err(|_| StoreError::Task {
                operation: "open_in_memory",
            })?
    }

    /// Returns the open report captured during [`SqliteStore::open`].
    #[must_use]
    pub fn open_report(&self) -> &OpenReport {
        &self.inner.report
    }

    async fn with_connection<T, F>(&self, operation: &'static str, work: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || {
            let mut connection = inner
                .connection
                .lock()
                .map_err(|_| StoreError::Unavailable { operation })?;
            work(&mut connection)
        })
        .await
        .map_err(|_| StoreError::Task { operation })?
    }
}

fn open_blocking(path: &Path) -> Result<SqliteStore, StoreError> {
    validate_open_path(path)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|_| StoreError::Io {
            operation: "create_directory",
        })?;
    }
    let file_exists = path.try_exists().map_err(|_| StoreError::Io {
        operation: "inspect_database",
    })?;
    if file_exists {
        if !has_sqlite_header(path)? {
            // Reject non-database files before SQLite opens them: opening a
            // garbage file can make SQLite discard or rewrite an adjacent
            // stale WAL before quarantine has a chance to preserve it.
            return finish_recovery(path, RecoveryReason::NotADatabase);
        }
        return match probe_existing(path)? {
            Probe::Ready(connection) => {
                let (connection, report) = finish_open(connection, None, true)?;
                Ok(SqliteStore::from_parts(connection, report))
            }
            Probe::Corrupt(reason) => finish_recovery(path, reason),
        };
    }
    // The main database file is absent. Move any leftover SQLite sidecar files
    // aside so an orphaned WAL or rollback journal cannot be applied to the
    // fresh database.
    let stray = move_stray_sidecars(path)?;
    let connection = open_file_connection(path)?;
    let recovery = stray.map(|quarantined_path| Recovery {
        reason: RecoveryReason::OrphanedSidecar,
        quarantined_path,
    });
    let (connection, report) = finish_open(connection, recovery, true)?;
    Ok(SqliteStore::from_parts(connection, report))
}

const SQLITE_HEADER_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// Checks the on-disk header before letting SQLite open the file.
///
/// An empty file is left for SQLite to initialize. Any non-empty file that
/// does not start with the 16-byte SQLite magic is not a database.
fn has_sqlite_header(path: &Path) -> Result<bool, StoreError> {
    use std::io::Read as _;

    let mut file = fs::File::open(path).map_err(|_| StoreError::Io {
        operation: "inspect_database",
    })?;
    let length = file
        .metadata()
        .map_err(|_| StoreError::Io {
            operation: "inspect_database",
        })?
        .len();
    if length == 0 {
        return Ok(true);
    }
    if length < 16 {
        return Ok(false);
    }
    let mut header = [0_u8; 16];
    file.read_exact(&mut header).map_err(|_| StoreError::Io {
        operation: "inspect_database",
    })?;
    Ok(&header == SQLITE_HEADER_MAGIC)
}

fn finish_recovery(path: &Path, reason: RecoveryReason) -> Result<SqliteStore, StoreError> {
    let quarantined_path = quarantine_database(path)?;
    tracing::warn!(
        reason = reason.as_str(),
        "quarantined unusable database file and created a fresh database"
    );
    let connection = open_file_connection(path)?;
    let recovery = Recovery {
        reason,
        quarantined_path,
    };
    let (connection, report) = finish_open(connection, Some(recovery), true)?;
    Ok(SqliteStore::from_parts(connection, report))
}

fn open_in_memory_blocking() -> Result<SqliteStore, StoreError> {
    let connection =
        Connection::open_in_memory().map_err(|error| db_error("open_in_memory", &error))?;
    let (connection, report) = finish_open(connection, None, false)?;
    Ok(SqliteStore::from_parts(connection, report))
}

impl SqliteStore {
    fn from_parts(connection: Connection, report: OpenReport) -> Self {
        Self {
            inner: Arc::new(Inner {
                connection: Mutex::new(connection),
                report,
            }),
        }
    }
}

fn validate_open_path(path: &Path) -> Result<(), StoreError> {
    if path.as_os_str().is_empty() {
        return Err(StoreError::InvalidInput {
            field: "path",
            rule: "empty",
        });
    }
    if path.file_name().is_none() {
        return Err(StoreError::InvalidInput {
            field: "path",
            rule: "missing_filename",
        });
    }
    if path.is_dir() {
        return Err(StoreError::InvalidInput {
            field: "path",
            rule: "directory",
        });
    }
    Ok(())
}

fn open_file_connection(path: &Path) -> Result<Connection, StoreError> {
    Connection::open(path).map_err(|error| db_error(OPEN_OPERATION, &error))
}

fn finish_open(
    connection: Connection,
    recovery: Option<Recovery>,
    require_wal: bool,
) -> Result<(Connection, OpenReport), StoreError> {
    configure_connection(&connection, require_wal)?;
    let mut connection = connection;
    let schema_version = apply_migrations(&mut connection)?;
    Ok((
        connection,
        OpenReport {
            schema_version,
            recovery,
        },
    ))
}

fn configure_connection(connection: &Connection, require_wal: bool) -> Result<(), StoreError> {
    connection
        .busy_timeout(SQLITE_BUSY_TIMEOUT)
        .map_err(|error| db_error("configure", &error))?;
    let mode: String = connection
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(|error| db_error("configure", &error))?;
    if require_wal && !mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::Database {
            operation: "configure",
            kind: DatabaseErrorKind::Other,
        });
    }
    connection
        .execute_batch(
            "PRAGMA synchronous = FULL;\nPRAGMA foreign_keys = ON;\nPRAGMA secure_delete = ON;",
        )
        .map_err(|error| db_error("configure", &error))?;
    Ok(())
}

enum Probe {
    Ready(Connection),
    Corrupt(RecoveryReason),
}

fn probe_existing(path: &Path) -> Result<Probe, StoreError> {
    let connection = match Connection::open(path) {
        Ok(connection) => connection,
        Err(error) => {
            return match classify_database_error(&error) {
                DatabaseErrorKind::Corrupt => Ok(Probe::Corrupt(RecoveryReason::IntegrityFailure)),
                DatabaseErrorKind::NotADatabase => Ok(Probe::Corrupt(RecoveryReason::NotADatabase)),
                kind => Err(StoreError::Database {
                    operation: OPEN_OPERATION,
                    kind,
                }),
            };
        }
    };
    match check_integrity(&connection)? {
        Integrity::Ok => {}
        Integrity::NotADatabase => return Ok(Probe::Corrupt(RecoveryReason::NotADatabase)),
        Integrity::Corrupt => return Ok(Probe::Corrupt(RecoveryReason::IntegrityFailure)),
    }
    match read_user_version(&connection) {
        Ok(version) => {
            if version > CURRENT_SCHEMA_VERSION {
                return Err(StoreError::SchemaTooNew {
                    found: version,
                    supported: CURRENT_SCHEMA_VERSION,
                });
            }
            Ok(Probe::Ready(connection))
        }
        Err(StoreError::Database {
            kind: DatabaseErrorKind::NotADatabase,
            ..
        }) => Ok(Probe::Corrupt(RecoveryReason::NotADatabase)),
        Err(StoreError::Database {
            kind: DatabaseErrorKind::Corrupt,
            ..
        }) => Ok(Probe::Corrupt(RecoveryReason::IntegrityFailure)),
        Err(error) => Err(error),
    }
}

enum Integrity {
    Ok,
    Corrupt,
    NotADatabase,
}

fn check_integrity(connection: &Connection) -> Result<Integrity, StoreError> {
    let mut statement = match connection.prepare("PRAGMA integrity_check") {
        Ok(statement) => statement,
        Err(error) => return map_integrity_error(&error),
    };
    let rows = match statement.query_map([], |row| row.get::<_, String>(0)) {
        Ok(rows) => rows,
        Err(error) => return map_integrity_error(&error),
    };
    let mut saw_row = false;
    for row in rows {
        let value = match row {
            Ok(value) => value,
            Err(error) => return map_integrity_error(&error),
        };
        if saw_row || value != "ok" {
            return Ok(Integrity::Corrupt);
        }
        saw_row = true;
    }
    if saw_row {
        Ok(Integrity::Ok)
    } else {
        Ok(Integrity::Corrupt)
    }
}

fn map_integrity_error(error: &rusqlite::Error) -> Result<Integrity, StoreError> {
    match classify_database_error(error) {
        DatabaseErrorKind::NotADatabase => Ok(Integrity::NotADatabase),
        DatabaseErrorKind::Corrupt => Ok(Integrity::Corrupt),
        kind => Err(StoreError::Database {
            operation: "integrity_check",
            kind,
        }),
    }
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

fn path_exists(path: &Path) -> Result<bool, StoreError> {
    path.try_exists().map_err(|_| StoreError::Io {
        operation: "inspect_database",
    })
}

fn quarantine_candidate(path: &Path, attempt: u32) -> Result<PathBuf, StoreError> {
    let file_name = path.file_name().ok_or(StoreError::Recovery {
        operation: "naming",
    })?;
    let mut name = file_name.to_os_string();
    name.push(".corrupt");
    if attempt > 0 {
        name.push(".");
        name.push(attempt.to_string());
    }
    Ok(path.with_file_name(name))
}

fn candidate_is_free(target: &Path) -> Result<bool, StoreError> {
    if path_exists(target)? {
        return Ok(false);
    }
    for suffix in SIDECAR_SUFFIXES {
        if path_exists(&sidecar_path(target, suffix))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Renames the corrupt database and its sidecars to a unique sibling base.
///
/// Sidecars are moved first and rolled back on failure so a partial rename
/// never separates a database from its write-ahead log. The original data is
/// never deleted.
fn quarantine_database(path: &Path) -> Result<PathBuf, StoreError> {
    for attempt in 0..MAX_QUARANTINE_ATTEMPTS {
        let target = quarantine_candidate(path, attempt)?;
        if !candidate_is_free(&target)? {
            continue;
        }
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut failed = false;
        for suffix in SIDECAR_SUFFIXES {
            let source = sidecar_path(path, suffix);
            if !path_exists(&source)? {
                continue;
            }
            let destination = sidecar_path(&target, suffix);
            if fs::rename(&source, &destination).is_err() {
                failed = true;
                break;
            }
            moved.push((source, destination));
        }
        if !failed && fs::rename(path, &target).is_err() {
            failed = true;
        }
        if !failed {
            return Ok(target);
        }
        rollback_moves(moved);
        return Err(StoreError::Recovery {
            operation: "quarantine",
        });
    }
    Err(StoreError::Recovery {
        operation: "quarantine_naming",
    })
}

/// Moves orphaned SQLite sidecars aside when the main database file is absent.
fn move_stray_sidecars(path: &Path) -> Result<Option<PathBuf>, StoreError> {
    let mut present: Vec<&str> = Vec::new();
    for suffix in SIDECAR_SUFFIXES {
        if path_exists(&sidecar_path(path, suffix))? {
            present.push(suffix);
        }
    }
    if present.is_empty() {
        return Ok(None);
    }
    for attempt in 0..MAX_QUARANTINE_ATTEMPTS {
        let target = quarantine_candidate(path, attempt)?;
        if !candidate_is_free(&target)? {
            continue;
        }
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        for suffix in &present {
            let source = sidecar_path(path, suffix);
            let destination = sidecar_path(&target, suffix);
            if fs::rename(&source, &destination).is_err() {
                rollback_moves(moved);
                return Err(StoreError::Recovery {
                    operation: "quarantine_sidecar",
                });
            }
            moved.push((source, destination));
        }
        return Ok(Some(target));
    }
    Err(StoreError::Recovery {
        operation: "quarantine_naming",
    })
}

fn rollback_moves(moved: Vec<(PathBuf, PathBuf)>) {
    for (source, destination) in moved.into_iter().rev() {
        if fs::rename(&destination, &source).is_err() {
            tracing::warn!("failed to restore a database sidecar during quarantine rollback");
        }
    }
}

fn db_error(operation: &'static str, error: &rusqlite::Error) -> StoreError {
    StoreError::Database {
        operation,
        kind: classify_database_error(error),
    }
}

struct RawTorrent {
    info_hash: String,
    name: String,
    output_folder: String,
    added_at_ms: u64,
    queue_position: u64,
    uploaded_bytes: u64,
    downloaded_bytes: u64,
}

fn read_torrent_row(row: &Row<'_>) -> rusqlite::Result<RawTorrent> {
    Ok(RawTorrent {
        info_hash: row.get(0)?,
        name: row.get(1)?,
        output_folder: row.get(2)?,
        added_at_ms: row.get(3)?,
        queue_position: row.get(4)?,
        uploaded_bytes: row.get(5)?,
        downloaded_bytes: row.get(6)?,
    })
}

fn parse_stored_hash(text: &str, operation: &'static str) -> Result<InfoHash, StoreError> {
    text.parse::<InfoHash>().map_err(|_| StoreError::Database {
        operation,
        kind: DatabaseErrorKind::Corrupt,
    })
}

fn load_labels(
    connection: &Connection,
    operation: &'static str,
    info_hash: InfoHash,
) -> Result<Vec<String>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT l.name FROM labels AS l \
             JOIN torrent_labels AS tl ON tl.label_id = l.id \
             WHERE tl.info_hash = ?1 \
             ORDER BY l.name COLLATE NOCASE, l.name",
        )
        .map_err(|error| db_error(operation, &error))?;
    let rows = statement
        .query_map(params![info_hash.to_hex()], |row| row.get::<_, String>(0))
        .map_err(|error| db_error(operation, &error))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|error| db_error(operation, &error))
}

fn load_all_labels(
    connection: &Connection,
    operation: &'static str,
) -> Result<HashMap<InfoHash, Vec<String>>, StoreError> {
    let mut statement = connection
        .prepare(
            "SELECT tl.info_hash, l.name FROM torrent_labels AS tl \
             JOIN labels AS l ON l.id = tl.label_id \
             ORDER BY l.name COLLATE NOCASE, l.name",
        )
        .map_err(|error| db_error(operation, &error))?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| db_error(operation, &error))?;
    let mut labels: HashMap<InfoHash, Vec<String>> = HashMap::new();
    for row in rows {
        let (hash_text, label) = row.map_err(|error| db_error(operation, &error))?;
        let info_hash = parse_stored_hash(&hash_text, operation)?;
        labels.entry(info_hash).or_default().push(label);
    }
    Ok(labels)
}

fn hydrate_torrent(
    connection: &Connection,
    operation: &'static str,
    raw: RawTorrent,
) -> Result<TorrentMeta, StoreError> {
    let info_hash = parse_stored_hash(&raw.info_hash, operation)?;
    let labels = load_labels(connection, operation, info_hash)?;
    Ok(TorrentMeta {
        info_hash,
        name: raw.name,
        output_folder: PathBuf::from(raw.output_folder),
        added_at_ms: raw.added_at_ms,
        queue_position: raw.queue_position,
        labels,
        uploaded_bytes: raw.uploaded_bytes,
        downloaded_bytes: raw.downloaded_bytes,
    })
}

fn normalize_label_list(labels: &[String]) -> Result<Vec<String>, StoreError> {
    let mut normalized = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in labels {
        let label = normalize_label(raw)?;
        if seen.insert(label.to_lowercase()) {
            normalized.push(label);
        }
    }
    Ok(normalized)
}

struct RawPlayback {
    info_hash: String,
    file_index: u32,
    position_ms: u64,
    duration_ms: u64,
    watched: bool,
    updated_at_ms: u64,
}

fn read_playback_row(row: &Row<'_>) -> rusqlite::Result<RawPlayback> {
    Ok(RawPlayback {
        info_hash: row.get(0)?,
        file_index: row.get(1)?,
        position_ms: row.get(2)?,
        duration_ms: row.get(3)?,
        watched: row.get(4)?,
        updated_at_ms: row.get(5)?,
    })
}

fn hydrate_playback(
    raw: &RawPlayback,
    operation: &'static str,
) -> Result<PlaybackPosition, StoreError> {
    Ok(PlaybackPosition {
        info_hash: parse_stored_hash(&raw.info_hash, operation)?,
        file_index: FileIndex::new(raw.file_index),
        position_ms: raw.position_ms,
        duration_ms: raw.duration_ms,
        watched: raw.watched,
        updated_at_ms: raw.updated_at_ms,
    })
}

#[async_trait]
impl Store for SqliteStore {
    async fn add_torrent(&self, torrent: NewTorrent) -> Result<TorrentMeta, StoreError> {
        torrent.validate()?;
        self.with_connection("add_torrent", move |connection| {
            let output_text = validate_output_folder(&torrent.output_folder)?;
            let info_hash = torrent.info_hash;
            let hex = info_hash.to_hex();
            let tx = connection
                .transaction()
                .map_err(|error| db_error("add_torrent", &error))?;
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM torrents WHERE info_hash = ?1)",
                    params![hex],
                    |row| row.get(0),
                )
                .map_err(|error| db_error("add_torrent", &error))?;
            if exists {
                return Err(StoreError::AlreadyExists { entity: "torrent" });
            }
            let queue_position: u64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(queue_position) + 1, 0) FROM torrents",
                    [],
                    |row| row.get(0),
                )
                .map_err(|error| db_error("add_torrent", &error))?;
            tx.execute(
                "INSERT INTO torrents (info_hash, name, output_folder, added_at_ms, queue_position) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    hex,
                    torrent.name,
                    output_text,
                    torrent.added_at_ms,
                    queue_position
                ],
            )
            .map_err(|error| db_error("add_torrent", &error))?;
            tx.commit()
                .map_err(|error| db_error("add_torrent", &error))?;
            Ok(TorrentMeta {
                info_hash,
                name: torrent.name,
                output_folder: torrent.output_folder,
                added_at_ms: torrent.added_at_ms,
                queue_position,
                labels: Vec::new(),
                uploaded_bytes: 0,
                downloaded_bytes: 0,
            })
        })
        .await
    }

    async fn get_torrent(&self, info_hash: InfoHash) -> Result<Option<TorrentMeta>, StoreError> {
        self.with_connection("get_torrent", move |connection| {
            let raw = connection
                .query_row(
                    "SELECT info_hash, name, output_folder, added_at_ms, queue_position, \
                            uploaded_bytes, downloaded_bytes \
                     FROM torrents WHERE info_hash = ?1",
                    params![info_hash.to_hex()],
                    read_torrent_row,
                )
                .optional()
                .map_err(|error| db_error("get_torrent", &error))?;
            match raw {
                None => Ok(None),
                Some(raw) => Ok(Some(hydrate_torrent(connection, "get_torrent", raw)?)),
            }
        })
        .await
    }

    async fn list_torrents(&self) -> Result<Vec<TorrentMeta>, StoreError> {
        self.with_connection("list_torrents", move |connection| {
            let mut statement = connection
                .prepare(
                    "SELECT info_hash, name, output_folder, added_at_ms, queue_position, \
                            uploaded_bytes, downloaded_bytes \
                     FROM torrents ORDER BY queue_position ASC, info_hash ASC",
                )
                .map_err(|error| db_error("list_torrents", &error))?;
            let rows = statement
                .query_map([], read_torrent_row)
                .map_err(|error| db_error("list_torrents", &error))?;
            let raw_torrents = rows
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|error| db_error("list_torrents", &error))?;
            drop(statement);
            let mut labels = load_all_labels(connection, "list_torrents")?;
            let mut torrents = Vec::with_capacity(raw_torrents.len());
            for raw in raw_torrents {
                let info_hash = parse_stored_hash(&raw.info_hash, "list_torrents")?;
                let torrent_labels = labels.remove(&info_hash).unwrap_or_default();
                torrents.push(TorrentMeta {
                    info_hash,
                    name: raw.name,
                    output_folder: PathBuf::from(raw.output_folder),
                    added_at_ms: raw.added_at_ms,
                    queue_position: raw.queue_position,
                    labels: torrent_labels,
                    uploaded_bytes: raw.uploaded_bytes,
                    downloaded_bytes: raw.downloaded_bytes,
                });
            }
            Ok(torrents)
        })
        .await
    }

    async fn remove_torrent(&self, info_hash: InfoHash) -> Result<bool, StoreError> {
        self.with_connection("remove_torrent", move |connection| {
            let tx = connection
                .transaction()
                .map_err(|error| db_error("remove_torrent", &error))?;
            let deleted = tx
                .execute(
                    "DELETE FROM torrents WHERE info_hash = ?1",
                    params![info_hash.to_hex()],
                )
                .map_err(|error| db_error("remove_torrent", &error))?;
            tx.execute(
                "DELETE FROM labels WHERE id NOT IN (SELECT DISTINCT label_id FROM torrent_labels)",
                [],
            )
            .map_err(|error| db_error("remove_torrent", &error))?;
            tx.commit()
                .map_err(|error| db_error("remove_torrent", &error))?;
            Ok(deleted > 0)
        })
        .await
    }

    async fn set_transfer_totals(
        &self,
        info_hash: InfoHash,
        uploaded_bytes: u64,
        downloaded_bytes: u64,
    ) -> Result<(), StoreError> {
        validate_u64("uploaded_bytes", uploaded_bytes)?;
        validate_u64("downloaded_bytes", downloaded_bytes)?;
        self.with_connection("set_transfer_totals", move |connection| {
            let updated = connection
                .execute(
                    "UPDATE torrents SET uploaded_bytes = ?1, downloaded_bytes = ?2 \
                     WHERE info_hash = ?3",
                    params![uploaded_bytes, downloaded_bytes, info_hash.to_hex()],
                )
                .map_err(|error| db_error("set_transfer_totals", &error))?;
            if updated == 0 {
                return Err(StoreError::NotFound { entity: "torrent" });
            }
            Ok(())
        })
        .await
    }

    async fn set_queue_order(&self, order: &[InfoHash]) -> Result<(), StoreError> {
        let order = order.to_vec();
        self.with_connection("set_queue_order", move |connection| {
            let tx = connection
                .transaction()
                .map_err(|error| db_error("set_queue_order", &error))?;
            let existing = {
                let mut statement = tx
                    .prepare("SELECT info_hash FROM torrents")
                    .map_err(|error| db_error("set_queue_order", &error))?;
                let rows = statement
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|error| db_error("set_queue_order", &error))?;
                let mut hashes = Vec::new();
                for row in rows {
                    let text = row.map_err(|error| db_error("set_queue_order", &error))?;
                    hashes.push(parse_stored_hash(&text, "set_queue_order")?);
                }
                hashes
            };
            let existing_set: BTreeSet<InfoHash> = existing.iter().copied().collect();
            let order_set: BTreeSet<InfoHash> = order.iter().copied().collect();
            if existing_set.len() != existing.len()
                || order_set.len() != order.len()
                || existing_set != order_set
            {
                return Err(StoreError::InvalidInput {
                    field: "queue_order",
                    rule: "mismatch",
                });
            }
            {
                let mut update = tx
                    .prepare("UPDATE torrents SET queue_position = ?1 WHERE info_hash = ?2")
                    .map_err(|error| db_error("set_queue_order", &error))?;
                for (index, info_hash) in order.iter().enumerate() {
                    let position = u64::try_from(index).map_err(|_| StoreError::InvalidInput {
                        field: "queue_order",
                        rule: "too_large",
                    })?;
                    update
                        .execute(params![position, info_hash.to_hex()])
                        .map_err(|error| db_error("set_queue_order", &error))?;
                }
            }
            tx.commit()
                .map_err(|error| db_error("set_queue_order", &error))?;
            Ok(())
        })
        .await
    }

    async fn set_torrent_labels(
        &self,
        info_hash: InfoHash,
        labels: &[String],
    ) -> Result<Vec<String>, StoreError> {
        let normalized = normalize_label_list(labels)?;
        self.with_connection("set_torrent_labels", move |connection| {
            let hex = info_hash.to_hex();
            let tx = connection
                .transaction()
                .map_err(|error| db_error("set_torrent_labels", &error))?;
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM torrents WHERE info_hash = ?1)",
                    params![hex],
                    |row| row.get(0),
                )
                .map_err(|error| db_error("set_torrent_labels", &error))?;
            if !exists {
                return Err(StoreError::NotFound { entity: "torrent" });
            }
            tx.execute(
                "DELETE FROM torrent_labels WHERE info_hash = ?1",
                params![hex],
            )
            .map_err(|error| db_error("set_torrent_labels", &error))?;
            let mut assigned = Vec::with_capacity(normalized.len());
            for label in &normalized {
                tx.execute(
                    "INSERT INTO labels (name) VALUES (?1) ON CONFLICT(name) DO NOTHING",
                    params![label],
                )
                .map_err(|error| db_error("set_torrent_labels", &error))?;
                let (label_id, canonical): (i64, String) = tx
                    .query_row(
                        "SELECT id, name FROM labels WHERE name = ?1",
                        params![label],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .map_err(|error| db_error("set_torrent_labels", &error))?;
                tx.execute(
                    "INSERT OR IGNORE INTO torrent_labels (info_hash, label_id) VALUES (?1, ?2)",
                    params![hex, label_id],
                )
                .map_err(|error| db_error("set_torrent_labels", &error))?;
                assigned.push(canonical);
            }
            tx.execute(
                "DELETE FROM labels WHERE id NOT IN (SELECT DISTINCT label_id FROM torrent_labels)",
                [],
            )
            .map_err(|error| db_error("set_torrent_labels", &error))?;
            tx.commit()
                .map_err(|error| db_error("set_torrent_labels", &error))?;
            assigned.sort_by(|left, right| {
                left.to_lowercase()
                    .cmp(&right.to_lowercase())
                    .then_with(|| left.cmp(right))
            });
            assigned.dedup();
            Ok(assigned)
        })
        .await
    }

    async fn list_labels(&self) -> Result<Vec<LabelSummary>, StoreError> {
        self.with_connection("list_labels", move |connection| {
            let mut statement = connection
                .prepare(
                    "SELECT l.name, COUNT(tl.info_hash) FROM labels AS l \
                     JOIN torrent_labels AS tl ON tl.label_id = l.id \
                     GROUP BY l.id, l.name ORDER BY l.name COLLATE NOCASE, l.name",
                )
                .map_err(|error| db_error("list_labels", &error))?;
            let rows = statement
                .query_map([], |row| {
                    Ok(LabelSummary {
                        name: row.get(0)?,
                        torrent_count: row.get(1)?,
                    })
                })
                .map_err(|error| db_error("list_labels", &error))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|error| db_error("list_labels", &error))
        })
        .await
    }

    async fn delete_label(&self, name: &str) -> Result<bool, StoreError> {
        let normalized = normalize_label(name)?;
        self.with_connection("delete_label", move |connection| {
            let deleted = connection
                .execute("DELETE FROM labels WHERE name = ?1", params![normalized])
                .map_err(|error| db_error("delete_label", &error))?;
            Ok(deleted > 0)
        })
        .await
    }

    async fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        validate_setting_key(key)?;
        let key = key.to_owned();
        self.with_connection("get_setting", move |connection| {
            connection
                .query_row(
                    "SELECT value_json FROM settings WHERE key = ?1",
                    params![key],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|error| db_error("get_setting", &error))
        })
        .await
    }

    async fn set_setting(
        &self,
        key: &str,
        value_json: &str,
        updated_at_ms: u64,
    ) -> Result<(), StoreError> {
        validate_setting_key(key)?;
        validate_setting_value(value_json)?;
        validate_u64("updated_at_ms", updated_at_ms)?;
        let key = key.to_owned();
        let value_json = value_json.to_owned();
        self.with_connection("set_setting", move |connection| {
            connection
                .execute(
                    "INSERT INTO settings (key, value_json, updated_at_ms) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(key) DO UPDATE SET \
                     value_json = excluded.value_json, updated_at_ms = excluded.updated_at_ms",
                    params![key, value_json, updated_at_ms],
                )
                .map_err(|error| db_error("set_setting", &error))?;
            Ok(())
        })
        .await
    }

    async fn remove_setting(&self, key: &str) -> Result<bool, StoreError> {
        validate_setting_key(key)?;
        let key = key.to_owned();
        self.with_connection("remove_setting", move |connection| {
            let deleted = connection
                .execute("DELETE FROM settings WHERE key = ?1", params![key])
                .map_err(|error| db_error("remove_setting", &error))?;
            Ok(deleted > 0)
        })
        .await
    }

    async fn list_settings(&self) -> Result<BTreeMap<String, String>, StoreError> {
        self.with_connection("list_settings", move |connection| {
            let mut statement = connection
                .prepare("SELECT key, value_json FROM settings ORDER BY key ASC")
                .map_err(|error| db_error("list_settings", &error))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(|error| db_error("list_settings", &error))?;
            let mut settings = BTreeMap::new();
            for row in rows {
                let (key, value) = row.map_err(|error| db_error("list_settings", &error))?;
                settings.insert(key, value);
            }
            Ok(settings)
        })
        .await
    }

    async fn record_search(
        &self,
        query: &str,
        searched_at_ms: u64,
    ) -> Result<SearchHistoryEntry, StoreError> {
        let query = normalize_search_query(query)?;
        validate_u64("searched_at_ms", searched_at_ms)?;
        self.with_connection("record_search", move |connection| {
            let keep_others =
                i64::try_from(MAX_SEARCH_HISTORY_ENTRIES.saturating_sub(1)).unwrap_or(i64::MAX);
            let tx = connection
                .transaction()
                .map_err(|error| db_error("record_search", &error))?;
            tx.execute(
                "INSERT INTO search_history (query, searched_at_ms) VALUES (?1, ?2) \
                 ON CONFLICT(query) DO UPDATE SET searched_at_ms = excluded.searched_at_ms",
                params![query, searched_at_ms],
            )
            .map_err(|error| db_error("record_search", &error))?;
            // Keep the just-recorded query even if its timestamp is older than
            // every existing entry (for example after a clock adjustment).
            tx.execute(
                "DELETE FROM search_history WHERE query <> ?1 AND id NOT IN ( \
                 SELECT id FROM search_history WHERE query <> ?1 \
                 ORDER BY searched_at_ms DESC, id DESC LIMIT ?2)",
                params![query, keep_others],
            )
            .map_err(|error| db_error("record_search", &error))?;
            let entry = tx
                .query_row(
                    "SELECT id, query, searched_at_ms FROM search_history WHERE query = ?1",
                    params![query],
                    |row| {
                        Ok(SearchHistoryEntry {
                            id: row.get(0)?,
                            query: row.get(1)?,
                            searched_at_ms: row.get(2)?,
                        })
                    },
                )
                .map_err(|error| db_error("record_search", &error))?;
            tx.commit()
                .map_err(|error| db_error("record_search", &error))?;
            Ok(entry)
        })
        .await
    }

    async fn list_search_history(
        &self,
        limit: usize,
    ) -> Result<Vec<SearchHistoryEntry>, StoreError> {
        let capped = limit.min(MAX_SEARCH_HISTORY_ENTRIES);
        let limit = i64::try_from(capped).unwrap_or(i64::MAX);
        self.with_connection("list_search_history", move |connection| {
            let mut statement = connection
                .prepare(
                    "SELECT id, query, searched_at_ms FROM search_history \
                     ORDER BY searched_at_ms DESC, id DESC LIMIT ?1",
                )
                .map_err(|error| db_error("list_search_history", &error))?;
            let rows = statement
                .query_map(params![limit], |row| {
                    Ok(SearchHistoryEntry {
                        id: row.get(0)?,
                        query: row.get(1)?,
                        searched_at_ms: row.get(2)?,
                    })
                })
                .map_err(|error| db_error("list_search_history", &error))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|error| db_error("list_search_history", &error))
        })
        .await
    }

    async fn delete_search_entry(&self, id: i64) -> Result<bool, StoreError> {
        self.with_connection("delete_search_entry", move |connection| {
            let deleted = connection
                .execute("DELETE FROM search_history WHERE id = ?1", params![id])
                .map_err(|error| db_error("delete_search_entry", &error))?;
            Ok(deleted > 0)
        })
        .await
    }

    async fn clear_search_history(&self) -> Result<u64, StoreError> {
        self.with_connection("clear_search_history", move |connection| {
            let deleted = connection
                .execute("DELETE FROM search_history", [])
                .map_err(|error| db_error("clear_search_history", &error))?;
            u64::try_from(deleted).map_err(|_| StoreError::Database {
                operation: "clear_search_history",
                kind: DatabaseErrorKind::Other,
            })
        })
        .await
    }

    async fn set_playback_position(&self, position: PlaybackPosition) -> Result<(), StoreError> {
        position.validate()?;
        self.with_connection("set_playback_position", move |connection| {
            let hex = position.info_hash.to_hex();
            let tx = connection
                .transaction()
                .map_err(|error| db_error("set_playback_position", &error))?;
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM torrents WHERE info_hash = ?1)",
                    params![hex],
                    |row| row.get(0),
                )
                .map_err(|error| db_error("set_playback_position", &error))?;
            if !exists {
                return Err(StoreError::NotFound { entity: "torrent" });
            }
            tx.execute(
                "INSERT INTO playback_positions \
                 (info_hash, file_index, position_ms, duration_ms, watched, updated_at_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(info_hash, file_index) DO UPDATE SET \
                 position_ms = excluded.position_ms, duration_ms = excluded.duration_ms, \
                 watched = excluded.watched, updated_at_ms = excluded.updated_at_ms",
                params![
                    hex,
                    position.file_index.get(),
                    position.position_ms,
                    position.duration_ms,
                    position.watched,
                    position.updated_at_ms
                ],
            )
            .map_err(|error| db_error("set_playback_position", &error))?;
            tx.commit()
                .map_err(|error| db_error("set_playback_position", &error))?;
            Ok(())
        })
        .await
    }

    async fn get_playback_position(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
    ) -> Result<Option<PlaybackPosition>, StoreError> {
        self.with_connection("get_playback_position", move |connection| {
            let raw = connection
                .query_row(
                    "SELECT info_hash, file_index, position_ms, duration_ms, watched, updated_at_ms \
                     FROM playback_positions WHERE info_hash = ?1 AND file_index = ?2",
                    params![info_hash.to_hex(), file_index.get()],
                    read_playback_row,
                )
                .optional()
                .map_err(|error| db_error("get_playback_position", &error))?;
            raw.map(|raw| hydrate_playback(&raw, "get_playback_position"))
                .transpose()
        })
        .await
    }

    async fn list_playback_positions(
        &self,
        info_hash: InfoHash,
    ) -> Result<Vec<PlaybackPosition>, StoreError> {
        self.with_connection("list_playback_positions", move |connection| {
            let mut statement = connection
                .prepare(
                    "SELECT info_hash, file_index, position_ms, duration_ms, watched, updated_at_ms \
                     FROM playback_positions WHERE info_hash = ?1 ORDER BY file_index ASC",
                )
                .map_err(|error| db_error("list_playback_positions", &error))?;
            let rows = statement
                .query_map(params![info_hash.to_hex()], read_playback_row)
                .map_err(|error| db_error("list_playback_positions", &error))?;
            let raw_rows = rows
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|error| db_error("list_playback_positions", &error))?;
            raw_rows
                .iter()
                .map(|raw| hydrate_playback(raw, "list_playback_positions"))
                .collect()
        })
        .await
    }

    async fn remove_playback_position(
        &self,
        info_hash: InfoHash,
        file_index: FileIndex,
    ) -> Result<bool, StoreError> {
        self.with_connection("remove_playback_position", move |connection| {
            let deleted = connection
                .execute(
                    "DELETE FROM playback_positions WHERE info_hash = ?1 AND file_index = ?2",
                    params![info_hash.to_hex(), file_index.get()],
                )
                .map_err(|error| db_error("remove_playback_position", &error))?;
            Ok(deleted > 0)
        })
        .await
    }
}
