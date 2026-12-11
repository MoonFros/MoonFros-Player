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

const BACKUP_MAGIC: &str = "MOONFROS-BACKUP-1";

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct BackupInfo {
    pub path: String,
    pub bytes: u64,
    pub schema_version: u32,
    pub profiles: i64,
    pub files: i64,
    pub created_at: String,
}

fn count(conn: &Connection, sql: &str) -> Result<i64, String> {
    conn.query_row(sql, [], |r| r.get(0)).map_err(|e| e.to_string())
}

/// Writes one file with a small text header and a consistent copy of the database.
/// The database holds the library, settings and profiles, so that is the backup.
pub(crate) fn create_backup(db: &Database, dest: &std::path::Path) -> Result<BackupInfo, String> {
    let conn = db
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    let schema_version = db::schema_version(&conn).map_err(|e| e.to_string())?;
    let profiles = count(&conn, "SELECT COUNT(*) FROM profiles")?;
    let files = count(&conn, "SELECT COUNT(*) FROM file_identities")?;

    let tmp = dest.with_extension("mfb-snapshot");
    let _ = std::fs::remove_file(&tmp);
    conn.execute(
        "VACUUM INTO ?1",
        rusqlite::params![tmp.to_string_lossy().to_string()],
    )
    .map_err(|e| format!("could not snapshot the database: {e}"))?;
    let payload = std::fs::read(&tmp).map_err(|e| format!("could not read the snapshot: {e}"))?;
    let _ = std::fs::remove_file(&tmp);

    let info = BackupInfo {
        path: dest.display().to_string(),
        bytes: 0,
        schema_version,
        profiles,
        files,
        created_at: conn
            .query_row("SELECT datetime('now')", [], |r| r.get(0))
            .unwrap_or_default(),
    };
    let header = serde_json::to_string(&info).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(payload.len() + header.len() + 64);
    out.extend_from_slice(BACKUP_MAGIC.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(header.as_bytes());
    out.push(b'\n');
    out.extend_from_slice(&payload);

    if let Some(dir) = dest.parent() {
        if !dir.as_os_str().is_empty() && !dir.is_dir() {
            return Err(format!("the folder {} does not exist", dir.display()));
        }
    }
    std::fs::write(dest, &out).map_err(|e| format!("could not write {}: {e}", dest.display()))?;

    let mut info = info;
    info.bytes = out.len() as u64;
    Ok(info)
}

/// Reads a backup header and payload. Rejects files that are not ours.
fn read_backup(src: &std::path::Path) -> Result<(BackupInfo, Vec<u8>), String> {
    let raw = std::fs::read(src).map_err(|e| format!("could not read {}: {e}", src.display()))?;
    let first = raw.iter().position(|b| *b == b'\n').ok_or("this file is not a MoonFros backup")?;
    if &raw[..first] != BACKUP_MAGIC.as_bytes() {
        return Err("this file is not a MoonFros backup".to_string());
    }
    let rest = &raw[first + 1..];
    let second = rest.iter().position(|b| *b == b'\n').ok_or("the backup header is damaged")?;
    let info: BackupInfo =
        serde_json::from_slice(&rest[..second]).map_err(|e| format!("the backup header is damaged: {e}"))?;
    let payload = rest[second + 1..].to_vec();
    if !payload.starts_with(b"SQLite format 3\0") {
        return Err("the backup does not hold a database".to_string());
    }
    Ok((info, payload))
}

/// Checks `src`, then swaps its database into the live file and reopens it.
pub(crate) fn restore_backup(db: &Database, src: &std::path::Path) -> Result<BackupInfo, String> {
    let (info, payload) = read_backup(src)?;

    let tmp = db.path.with_extension("mfb-restore");
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(&tmp, &payload).map_err(|e| format!("could not stage the restore: {e}"))?;

    let check = {
        let mut check = Connection::open(&tmp).map_err(|e| format!("the backup database will not open: {e}"))?;
        db::migrate(&mut check).map_err(|e| format!("the backup schema is not usable: {e}"))?;
        let version = db::schema_version(&check).map_err(|e| e.to_string())?;
        if version > db::SCHEMA_VERSION {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "the backup is from a newer version (schema {version})"
            ));
        }
        let integrity: String = check
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| format!("the backup database check failed: {e}"))?;
        if integrity != "ok" {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("the backup database is damaged: {integrity}"));
        }
        let profiles = count(&check, "SELECT COUNT(*) FROM profiles")?;
        if profiles == 0 {
            let _ = std::fs::remove_file(&tmp);
            return Err("the backup has no profiles".to_string());
        }
        check
    };
    drop(check);

    {
        let mut guard = db
            .conn
            .lock()
            .map_err(|_| "database lock was poisoned".to_string())?;
        let placeholder = Connection::open_in_memory()
            .map_err(|e| format!("could not close the live database: {e}"))?;
        let old = std::mem::replace(&mut *guard, placeholder);
        drop(old);
        // WAL side files belong to the old database; remove them before the swap.
        for suffix in ["-wal", "-shm"] {
            let path = PathBuf::from(format!("{}{suffix}", db.path.display()));
            let _ = std::fs::remove_file(path);
        }
        std::fs::copy(&tmp, &db.path).map_err(|e| format!("could not replace the database: {e}"))?;
        let mut fresh = db::open(&db.path).map_err(|e| format!("could not reopen the database: {e}"))?;
        db::migrate(&mut fresh).map_err(|e| format!("could not migrate the restored database: {e}"))?;
        *guard = fresh;
    }
    let _ = std::fs::remove_file(&tmp);

    let mut info = info;
    info.path = src.display().to_string();
    info.bytes = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    Ok(info)
}

#[tauri::command]
pub fn backup_create(
    state: tauri::State<'_, Database>,
    path: String,
) -> Result<BackupInfo, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("give the backup a file path".to_string());
    }
    create_backup(&state, std::path::Path::new(trimmed))
}

#[tauri::command]
pub fn backup_restore(
    state: tauri::State<'_, Database>,
    path: String,
) -> Result<BackupInfo, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("give the backup a file path".to_string());
    }
    restore_backup(&state, std::path::Path::new(trimmed))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mf_backup_{name}_{}_{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn database(dir: &std::path::Path) -> Database {
        let path = dir.join("moonfros.db");
        let mut conn = db::open(&path).unwrap();
        db::migrate(&mut conn).unwrap();
        Database {
            path,
            conn: Mutex::new(conn),
        }
    }

    fn marker(db: &Database) -> Option<String> {
        let conn = db.conn.lock().unwrap();
        conn.query_row(
            "SELECT value FROM settings WHERE key = 'marker'",
            [],
            |r| r.get(0),
        )
        .ok()
    }

    #[test]
    fn a_backup_restores_old_data() {
        let dir = temp_dir("round");
        let db = database(&dir);
        {
            let conn = db.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO settings(key, value) VALUES('marker', 'before')",
                [],
            )
            .unwrap();
        }
        let file = dir.join("my.mfb");
        let info = create_backup(&db, &file).unwrap();
        assert_eq!(info.schema_version, db::SCHEMA_VERSION);
        assert_eq!(info.profiles, 1);
        assert!(info.bytes > 0);
        assert!(file.is_file());

        {
            let conn = db.conn.lock().unwrap();
            conn.execute("DELETE FROM settings WHERE key = 'marker'", [])
                .unwrap();
        }
        assert_eq!(marker(&db), None);

        let restored = restore_backup(&db, &file).unwrap();
        assert_eq!(restored.schema_version, db::SCHEMA_VERSION);
        assert_eq!(marker(&db).as_deref(), Some("before"));
        assert!(db.conn.lock().unwrap().query_row(
            "SELECT COUNT(*) FROM profiles",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap()
            >= 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn files_that_are_not_backups_are_refused() {
        let dir = temp_dir("foreign");
        let db = database(&dir);
        let file = dir.join("notes.txt");
        std::fs::write(&file, b"hello world").unwrap();
        let err = restore_backup(&db, &file).unwrap_err();
        assert!(err.contains("not a MoonFros backup"), "{err}");

        // A good header with a payload that is not a database.
        let good = dir.join("good.mfb");
        create_backup(&db, &good).unwrap();
        let raw = std::fs::read(&good).unwrap();
        let first = raw.iter().position(|b| *b == b'\n').unwrap();
        let rest = &raw[first + 1..];
        let second = rest.iter().position(|b| *b == b'\n').unwrap();
        let mut damaged = raw[..first + 1 + second + 1].to_vec();
        damaged.extend_from_slice(b"not a database");
        let damaged_path = dir.join("damaged.mfb");
        std::fs::write(&damaged_path, damaged).unwrap();
        let err = restore_backup(&db, &damaged_path).unwrap_err();
        assert!(err.contains("does not hold a database"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }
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
