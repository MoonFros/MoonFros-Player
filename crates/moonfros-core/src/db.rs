//! SQLite storage: opening a database, applying migrations, inspecting the schema.
//!
//! Migrations are append-only SQL files applied inside a transaction and tracked
//! with `PRAGMA user_version`. Bumping [`SCHEMA_VERSION`] without adding a
//! migration is a bug; adding a migration without bumping it is also a bug.

use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("migration {version} ({name}) failed: {source}")]
    Migration {
        version: u32,
        name: &'static str,
        source: rusqlite::Error,
    },

    #[error("this database is at schema v{found}, but this build only understands v{supported}")]
    TooNew { found: u32, supported: u32 },

    #[error("could not create {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
}

/// Every migration, in order. Append only.
pub const MIGRATIONS: &[(u32, &str, &str)] = &[
    (
        1,
        "initial schema",
        include_str!("../migrations/0001_init.sql"),
    ),
    (
        2,
        "profiles",
        include_str!("../migrations/0002_profiles.sql"),
    ),
    (
        3,
        "my list and ratings",
        include_str!("../migrations/0003_list_ratings.sql"),
    ),
    (
        4,
        "offline artwork",
        include_str!("../migrations/0004_offline.sql"),
    ),
    (
        5,
        "per-item metadata overrides",
        include_str!("../migrations/0005_item_metadata.sql"),
    ),
    (
        6,
        "reset accidental item overrides",
        include_str!("../migrations/0006_reset_item_overrides.sql"),
    ),
    (
        7,
        "reparse library once",
        include_str!("../migrations/0007_reparse.sql"),
    ),
    (
        8,
        "per-profile folders",
        include_str!("../migrations/0008_profile_folders.sql"),
    ),
    (
        9,
        "title details and bookmarks",
        include_str!("../migrations/0009_details_bookmarks.sql"),
    ),
    (
        10,
        "library folder health, pending content and missing-file dismissal",
        include_str!("../migrations/0010_library_monitor.sql"),
    ),
    (
        11,
        "persisted library alerts and metadata auto-find state",
        include_str!("../migrations/0011_library_health.sql"),
    ),
];

/// The schema version this build ships with.
pub const SCHEMA_VERSION: u32 = 11;

/// Opens (creating if needed) the database at `path` and applies the settings we
/// rely on everywhere: foreign keys enforced, WAL for concurrent reads while the
/// player writes progress.
pub fn open(path: &Path) -> Result<Connection, DbError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| DbError::Io {
            path: parent.display().to_string(),
            source,
        })?;
    }

    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(conn)
}

/// Current schema version recorded in the file (0 for a brand new database).
pub fn schema_version(conn: &Connection) -> Result<u32, DbError> {
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))?)
}

/// Applies every migration newer than the file's current version.
/// Returns the versions that were applied, oldest first.
pub fn migrate(conn: &mut Connection) -> Result<Vec<u32>, DbError> {
    let current = schema_version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(DbError::TooNew {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }

    let mut applied = Vec::new();
    for (version, name, sql) in MIGRATIONS {
        if *version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql).map_err(|source| DbError::Migration {
            version: *version,
            name,
            source,
        })?;
        // PRAGMA cannot be parameterised, but the value is our own constant.
        tx.pragma_update(None, "user_version", *version)?;
        tx.commit()?;
        applied.push(*version);
    }
    Ok(applied)
}

/// User tables in the database, alphabetically. Used by the startup self-check
/// and the diagnostics panel.
pub fn table_names(conn: &Connection) -> Result<Vec<String>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_db() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory database");
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn
    }

    #[test]
    fn fresh_database_starts_at_version_zero() {
        let conn = memory_db();
        assert_eq!(schema_version(&conn).unwrap(), 0);
    }

    #[test]
    fn migrations_apply_once_and_set_the_version() {
        let mut conn = memory_db();
        let applied = migrate(&mut conn).unwrap();
        assert_eq!(applied, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);

        // Running again is a no-op.
        let applied_again = migrate(&mut conn).unwrap();
        assert!(applied_again.is_empty());
        assert_eq!(schema_version(&conn).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn every_migration_creates_its_tables() {
        let mut conn = memory_db();
        migrate(&mut conn).unwrap();
        let tables = table_names(&conn).unwrap();
        for expected in [
            "bookmarks",
            "episodes",
            "file_identities",
            "library_folders",
            "match_overrides",
            "media_items",
            "my_list",
            "metadata_cache",
            "playback_progress",
            "profiles",
            "ratings",
            "settings",
            "shows",
            "volumes",
            "watch_sessions",
        ] {
            assert!(
                tables.iter().any(|t| t == expected),
                "missing table {expected} in {tables:?}"
            );
        }
    }

    #[test]
    fn default_profile_exists_after_migration() {
        let mut conn = memory_db();
        migrate(&mut conn).unwrap();
        let name: String = conn
            .query_row("SELECT name FROM profiles WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "Me");
    }

    #[test]
    fn upgrading_v1_keeps_progress_for_the_default_profile() {
        let mut conn = memory_db();
        // Apply only the first migration, write progress, then upgrade.
        let (v1, _, sql) = MIGRATIONS[0];
        assert_eq!(v1, 1);
        conn.execute_batch(sql).unwrap();
        conn.pragma_update(None, "user_version", 1u32).unwrap();
        conn.execute_batch(
            "INSERT INTO library_folders (id, path) VALUES (1, 'C:\\Media');
             INSERT INTO media_items (id, library_folder_id, kind, title)
                 VALUES (1, 1, 'movie', 'Old');
             INSERT INTO file_identities
                 (media_item_id, absolute_path, relative_path, size_bytes, mtime_unix)
                 VALUES (1, 'C:\\Media\\Old.mkv', 'Old.mkv', 10, 0);
             INSERT INTO playback_progress
                 (media_item_id, position_ms, duration_ms)
                 VALUES (1, 42000, 120000);",
        )
        .unwrap();

        let applied = migrate(&mut conn).unwrap();
        assert_eq!(applied, vec![2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        let row: (i64, i64, i64) = conn
            .query_row(
                "SELECT profile_id, position_ms, duration_ms FROM playback_progress",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (1, 42000, 120000));
    }

    #[test]
    fn refuses_a_database_from_a_newer_build() {
        let mut conn = memory_db();
        migrate(&mut conn).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        match migrate(&mut conn) {
            Err(DbError::TooNew { found, .. }) => assert_eq!(found, SCHEMA_VERSION + 1),
            other => panic!("expected TooNew, got {other:?}"),
        }
    }
}
