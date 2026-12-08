//! Database ownership for the running app, plus the command the UI uses to prove
//! storage is real.

use std::path::PathBuf;
use std::sync::Mutex;

use moonfros_core::db;
use rusqlite::Connection;
use serde::Serialize;

pub struct Database {
    pub path: PathBuf,
    pub conn: Mutex<Connection>,
}

/// Opens the app database and brings the schema up to date.
pub fn open() -> Result<Database, Box<dyn std::error::Error>> {
    let path = crate::app_paths::database_path();
    let mut conn = db::open(&path)?;
    let applied = db::migrate(&mut conn)?;
    let version = db::schema_version(&conn)?;
    let tables = db::table_names(&conn)?;

    tracing::info!(
        database = %path.display(),
        schema_version = version,
        applied = ?applied,
        tables = tables.len(),
        "database ready"
    );

    Ok(Database {
        path,
        conn: Mutex::new(conn),
    })
}

#[derive(Serialize)]
pub struct DbStatus {
    pub path: String,
    pub schema_version: u32,
    pub applied_now: bool,
    pub tables: Vec<String>,
    pub size_bytes: u64,
    pub log_dir: String,
}

#[tauri::command]
pub fn db_status(state: tauri::State<Database>) -> Result<DbStatus, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;

    let version = db::schema_version(&conn).map_err(|e| e.to_string())?;
    let tables = db::table_names(&conn).map_err(|e| e.to_string())?;
    let size_bytes = std::fs::metadata(&state.path).map(|m| m.len()).unwrap_or(0);

    // A cheap write+read proves the file is not a read-only leftover.
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('last_startup_check', datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
        [],
    )
    .map_err(|e| format!("database is not writable: {e}"))?;

    Ok(DbStatus {
        path: state.path.display().to_string(),
        schema_version: version,
        applied_now: version == db::SCHEMA_VERSION,
        tables,
        size_bytes,
        log_dir: crate::logging::log_dir().display().to_string(),
    })
}
