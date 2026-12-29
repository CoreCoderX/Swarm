//! Forward-only SQLite schema migrations.
//!
//! The schema version is stored in SQLite's `user_version` header field. Each
//! migration runs in its own transaction together with the `user_version`
//! update, so a failed migration leaves the previous schema intact. Databases
//! from a newer build (`user_version` above [`CURRENT_SCHEMA_VERSION`]) are
//! never modified.

use rusqlite::Connection;

use crate::error::{StoreError, classify_database_error};

/// Schema version created by this build.
pub const CURRENT_SCHEMA_VERSION: u32 = 3;

/// One forward-only schema step.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Migration {
    /// Version produced after this migration succeeds (one-based).
    pub(crate) version: u32,
    /// SQL executed atomically.
    pub(crate) sql: &'static str,
}

/// Version 1: torrents, settings, search history, and playback positions.
const V1: &str = "\
CREATE TABLE torrents (
    info_hash TEXT PRIMARY KEY NOT NULL CHECK (length(info_hash) = 40),
    name TEXT NOT NULL,
    output_folder TEXT NOT NULL,
    added_at_ms INTEGER NOT NULL CHECK (added_at_ms >= 0)
) STRICT;

CREATE TABLE settings (
    key TEXT PRIMARY KEY NOT NULL,
    value_json TEXT NOT NULL,
    updated_at_ms INTEGER NOT NULL CHECK (updated_at_ms >= 0)
) STRICT;

CREATE TABLE search_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    query TEXT NOT NULL UNIQUE,
    searched_at_ms INTEGER NOT NULL CHECK (searched_at_ms >= 0)
) STRICT;

CREATE TABLE playback_positions (
    info_hash TEXT NOT NULL REFERENCES torrents(info_hash) ON DELETE CASCADE,
    file_index INTEGER NOT NULL CHECK (file_index >= 0),
    position_ms INTEGER NOT NULL CHECK (position_ms >= 0),
    duration_ms INTEGER NOT NULL CHECK (duration_ms >= 0),
    watched INTEGER NOT NULL CHECK (watched IN (0, 1)),
    updated_at_ms INTEGER NOT NULL CHECK (updated_at_ms >= 0),
    PRIMARY KEY (info_hash, file_index)
) STRICT;
";

/// Version 2: queue positions on torrents plus labels and torrent-label links.
const V2: &str = "\
ALTER TABLE torrents
    ADD COLUMN queue_position INTEGER NOT NULL DEFAULT 0 CHECK (queue_position >= 0);

UPDATE torrents
SET queue_position = (
    SELECT COUNT(*)
    FROM torrents AS earlier
    WHERE earlier.added_at_ms < torrents.added_at_ms
       OR (earlier.added_at_ms = torrents.added_at_ms AND earlier.info_hash < torrents.info_hash)
);

CREATE INDEX idx_torrents_queue_position ON torrents(queue_position);

CREATE TABLE labels (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE
) STRICT;

CREATE TABLE torrent_labels (
    info_hash TEXT NOT NULL REFERENCES torrents(info_hash) ON DELETE CASCADE,
    label_id INTEGER NOT NULL REFERENCES labels(id) ON DELETE CASCADE,
    PRIMARY KEY (info_hash, label_id)
) STRICT;

CREATE INDEX idx_torrent_labels_label ON torrent_labels(label_id);
";

/// Version 3: cumulative upload/download totals used for ratio and seeding.
const V3: &str = "\
ALTER TABLE torrents
    ADD COLUMN uploaded_bytes INTEGER NOT NULL DEFAULT 0 CHECK (uploaded_bytes >= 0);

ALTER TABLE torrents
    ADD COLUMN downloaded_bytes INTEGER NOT NULL DEFAULT 0 CHECK (downloaded_bytes >= 0);
";

/// Ordered list of all migrations. Versions must be contiguous from 1.
pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: V1,
    },
    Migration {
        version: 2,
        sql: V2,
    },
    Migration {
        version: 3,
        sql: V3,
    },
];

/// Reads `PRAGMA user_version`.
pub(crate) fn read_user_version(conn: &Connection) -> Result<u32, StoreError> {
    let raw: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|error| StoreError::Database {
            operation: "read_schema_version",
            kind: classify_database_error(&error),
        })?;
    u32::try_from(raw).map_err(|_| StoreError::Database {
        operation: "read_schema_version",
        kind: crate::error::DatabaseErrorKind::Corrupt,
    })
}

/// Applies every migration between `current` and `target`, inclusive of
/// `target`. Used directly by migration tests.
#[cfg(test)]
pub(crate) fn apply_migrations_up_to(conn: &mut Connection, target: u32) -> Result<(), StoreError> {
    let current = read_user_version(conn)?;
    apply_range(conn, current, target)
}

/// Migrates the database to [`CURRENT_SCHEMA_VERSION`].
pub(crate) fn apply_migrations(conn: &mut Connection) -> Result<u32, StoreError> {
    let current = read_user_version(conn)?;
    if current > CURRENT_SCHEMA_VERSION {
        return Err(StoreError::SchemaTooNew {
            found: current,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    apply_range(conn, current, CURRENT_SCHEMA_VERSION)?;
    Ok(CURRENT_SCHEMA_VERSION)
}

fn apply_range(conn: &mut Connection, current: u32, target: u32) -> Result<(), StoreError> {
    if current > CURRENT_SCHEMA_VERSION {
        return Err(StoreError::SchemaTooNew {
            found: current,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    if target > CURRENT_SCHEMA_VERSION {
        return Err(StoreError::Migration { version: target });
    }
    for version in (current + 1)..=target {
        let migration = MIGRATIONS
            .iter()
            .find(|candidate| candidate.version == version)
            .ok_or(StoreError::Migration { version })?;
        apply_one(conn, migration)?;
    }
    Ok(())
}

/// Applies one migration and its version bump inside a single transaction.
fn apply_one(conn: &mut Connection, migration: &Migration) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(|_| StoreError::Migration {
        version: migration.version,
    })?;
    tx.execute_batch(migration.sql)
        .map_err(|_| StoreError::Migration {
            version: migration.version,
        })?;
    // `PRAGMA user_version` does not accept bound parameters. The version is a
    // compile-time `u32` from the migration table, never user input.
    tx.execute_batch(&format!("PRAGMA user_version = {};", migration.version))
        .map_err(|_| StoreError::Migration {
            version: migration.version,
        })?;
    tx.commit().map_err(|_| StoreError::Migration {
        version: migration.version,
    })
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, params};
    use tempfile::TempDir;

    use super::{
        CURRENT_SCHEMA_VERSION, MIGRATIONS, Migration, apply_migrations, apply_migrations_up_to,
        apply_one, read_user_version,
    };
    use crate::StoreError;

    const HASH_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const HASH_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn migration_list_is_contiguous_and_matches_current_version() {
        assert_eq!(
            MIGRATIONS.len(),
            usize::try_from(CURRENT_SCHEMA_VERSION).expect("schema version fits usize")
        );
        for (index, migration) in MIGRATIONS.iter().enumerate() {
            let expected = u32::try_from(index + 1).expect("index fits u32");
            assert_eq!(migration.version, expected);
            assert_ne!(migration.sql.trim(), "");
        }
        assert_eq!(
            MIGRATIONS.last().map(|migration| migration.version),
            Some(CURRENT_SCHEMA_VERSION)
        );
    }

    #[test]
    fn fresh_database_migrates_to_the_current_version() {
        let temp = TempDir::new().expect("temp dir");
        let mut conn = Connection::open(temp.path().join("fresh.db")).expect("open sqlite");
        assert_eq!(read_user_version(&conn).expect("initial version"), 0);
        assert_eq!(
            apply_migrations(&mut conn).expect("migrate"),
            CURRENT_SCHEMA_VERSION
        );
        assert_eq!(
            read_user_version(&conn).expect("migrated version"),
            CURRENT_SCHEMA_VERSION
        );
        // Reopening an already-current database is a no-op.
        assert_eq!(
            apply_migrations(&mut conn).expect("idempotent migrate"),
            CURRENT_SCHEMA_VERSION
        );
    }

    /// Seeds rows valid for schema version 1 so the upgrade path to the current
    /// schema has real data to preserve.
    fn seed_v1_data(conn: &Connection) {
        conn.execute(
            "INSERT INTO torrents (info_hash, name, output_folder, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![HASH_A, "Later", "/downloads", 200_i64],
        )
        .expect("seed torrent a");
        conn.execute(
            "INSERT INTO torrents (info_hash, name, output_folder, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![HASH_B, "Earlier", "/downloads", 100_i64],
        )
        .expect("seed torrent b");
        // Same timestamp as HASH_A: hash order breaks the tie.
        conn.execute(
            "INSERT INTO torrents (info_hash, name, output_folder, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![
                "0000000000000000000000000000000000000000",
                "Tie",
                "/downloads",
                200_i64
            ],
        )
        .expect("seed torrent tie");
        conn.execute(
            "INSERT INTO settings (key, value_json, updated_at_ms) VALUES (?1, ?2, ?3)",
            params!["ui.theme", "\"dark\"", 10_i64],
        )
        .expect("seed setting");
        conn.execute(
            "INSERT INTO search_history (query, searched_at_ms) VALUES (?1, ?2)",
            params!["ubuntu iso", 20_i64],
        )
        .expect("seed search");
        conn.execute(
            "INSERT INTO playback_positions (info_hash, file_index, position_ms, duration_ms, watched, updated_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![HASH_A, 0_i64, 1_500_i64, 10_000_i64, 0_i64, 30_i64],
        )
        .expect("seed playback position");
    }

    #[test]
    fn migrations_apply_forward_from_every_previous_version() {
        for previous in 0..CURRENT_SCHEMA_VERSION {
            let temp = TempDir::new().expect("temp dir");
            let path = temp.path().join(format!("from-v{previous}.db"));
            {
                let mut conn = Connection::open(&path).expect("open previous db");
                conn.execute_batch("PRAGMA foreign_keys = ON;")
                    .expect("pragmas");
                apply_migrations_up_to(&mut conn, previous).expect("apply previous migrations");
                assert_eq!(
                    read_user_version(&conn).expect("previous version"),
                    previous
                );
                if previous == 1 {
                    seed_v1_data(&conn);
                }
            }
            {
                let mut conn = Connection::open(&path).expect("reopen db");
                conn.execute_batch("PRAGMA foreign_keys = ON;")
                    .expect("pragmas");
                assert_eq!(
                    apply_migrations(&mut conn).expect("forward migration"),
                    CURRENT_SCHEMA_VERSION
                );
                assert_eq!(
                    read_user_version(&conn).expect("final version"),
                    CURRENT_SCHEMA_VERSION
                );
                if previous == 1 {
                    verify_v1_data_preserved(&conn);
                }
                // Every prior-version database now accepts the newest tables.
                conn.execute("INSERT INTO labels (name) VALUES (?1)", params!["Movies"])
                    .expect("labels table exists after migration");
                conn.execute("DELETE FROM labels", [])
                    .expect("cleanup label");
            }
        }
    }

    fn verify_v1_data_preserved(conn: &Connection) {
        let earlier_position: i64 = conn
            .query_row(
                "SELECT queue_position FROM torrents WHERE info_hash = ?1",
                params![HASH_B],
                |row| row.get(0),
            )
            .expect("earlier torrent position");
        assert_eq!(earlier_position, 0);
        let tie_position: i64 = conn
            .query_row(
                "SELECT queue_position FROM torrents WHERE info_hash = ?1",
                params!["0000000000000000000000000000000000000000"],
                |row| row.get(0),
            )
            .expect("tie torrent position");
        assert_eq!(tie_position, 1);
        let later_position: i64 = conn
            .query_row(
                "SELECT queue_position FROM torrents WHERE info_hash = ?1",
                params![HASH_A],
                |row| row.get(0),
            )
            .expect("later torrent position");
        assert_eq!(later_position, 2);

        let name: String = conn
            .query_row(
                "SELECT name FROM torrents WHERE info_hash = ?1",
                params![HASH_A],
                |row| row.get(0),
            )
            .expect("torrent name preserved");
        assert_eq!(name, "Later");
        let setting: String = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'ui.theme'",
                [],
                |row| row.get(0),
            )
            .expect("setting preserved");
        assert_eq!(setting, "\"dark\"");
        let query: String = conn
            .query_row("SELECT query FROM search_history", [], |row| row.get(0))
            .expect("search history preserved");
        assert_eq!(query, "ubuntu iso");
        let positions: i64 = conn
            .query_row("SELECT COUNT(*) FROM playback_positions", [], |row| {
                row.get(0)
            })
            .expect("playback positions preserved");
        assert_eq!(positions, 1);
        let totals: (i64, i64) = conn
            .query_row(
                "SELECT uploaded_bytes, downloaded_bytes FROM torrents WHERE info_hash = ?1",
                params![HASH_A],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("transfer totals defaulted");
        assert_eq!(totals, (0, 0));
    }

    #[test]
    fn newer_schema_is_rejected_and_left_untouched() {
        let temp = TempDir::new().expect("temp dir");
        let mut conn = Connection::open(temp.path().join("newer.db")).expect("open sqlite");
        apply_migrations(&mut conn).expect("migrate");
        let newer = CURRENT_SCHEMA_VERSION + 1;
        conn.execute_batch(&format!("PRAGMA user_version = {newer};"))
            .expect("bump version");
        let error = apply_migrations(&mut conn).expect_err("newer schema rejected");
        assert_eq!(
            error,
            StoreError::SchemaTooNew {
                found: newer,
                supported: CURRENT_SCHEMA_VERSION,
            }
        );
        assert_eq!(read_user_version(&conn).expect("version preserved"), newer);
    }

    #[test]
    fn failed_migration_rolls_back_its_partial_sql_and_version() {
        let temp = TempDir::new().expect("temp dir");
        let mut conn = Connection::open(temp.path().join("rollback.db")).expect("open sqlite");
        let broken = Migration {
            version: 1,
            sql: "CREATE TABLE partial_table (id INTEGER PRIMARY KEY);\nINSERT INTO missing_table VALUES (1);",
        };
        let error = apply_one(&mut conn, &broken).expect_err("broken migration fails");
        assert_eq!(error, StoreError::Migration { version: 1 });
        assert_eq!(read_user_version(&conn).expect("version unchanged"), 0);
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'partial_table'",
                [],
                |row| row.get(0),
            )
            .expect("count partial table");
        assert_eq!(tables, 0);
    }
}
