//! Phase 3 library: scan folders with walkdir, parse each file with the Phase 1
//! parser, store it in SQLite, and read it back for the browse screen.
//!
//! One media item is kept per file for now. Grouping files of the same episode
//! and metadata matching are later phases.

use std::path::Path;
use std::time::Instant;

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
pub struct ScanReport {
    pub folder: String,
    pub files_seen: u64,
    pub added: u64,
    pub updated: u64,
    pub missing: u64,
    pub errors: Vec<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderInfo {
    pub id: i64,
    pub path: String,
    pub files: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibEntry {
    pub id: i64,
    pub path: String,
    pub relative_path: String,
    pub title: String,
    pub kind: String,
    pub year: Option<i64>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub absolute: Option<i64>,
    pub size_bytes: i64,
    pub folder: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryOverview {
    pub folders: Vec<FolderInfo>,
    pub entries: Vec<LibEntry>,
    pub files: i64,
    pub movies: i64,
    pub episodes: i64,
    pub extras: i64,
}

/// Walks `root`, parses every video file, and upserts it into the database.
pub(crate) fn scan(conn: &mut Connection, root: &Path) -> Result<ScanReport, String> {
    let started = Instant::now();
    if !root.is_dir() {
        return Err(format!("not a folder: {}", root.display()));
    }
    let canonical = root
        .canonicalize()
        .map_err(|e| format!("could not resolve {}: {e}", root.display()))?;
    let folder_path = canonical.display().to_string();

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO library_folders(path, kind) VALUES(?1, 'mixed')
         ON CONFLICT(path) DO NOTHING",
        params![folder_path],
    )
    .map_err(|e| e.to_string())?;
    let folder_id: i64 = tx
        .query_row(
            "SELECT id FROM library_folders WHERE path = ?1",
            params![folder_path],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    // Everything under this folder starts as missing; each file we see clears it.
    tx.execute(
        "UPDATE file_identities SET missing = 1
         WHERE media_item_id IN (SELECT id FROM media_items WHERE library_folder_id = ?1)",
        params![folder_id],
    )
    .map_err(|e| e.to_string())?;

    let mut report = ScanReport {
        folder: folder_path.clone(),
        files_seen: 0,
        added: 0,
        updated: 0,
        missing: 0,
        errors: Vec::new(),
        duration_ms: 0,
    };

    for entry in WalkDir::new(&canonical).follow_links(false) {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                if report.errors.len() < 20 {
                    report.errors.push(e.to_string());
                }
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !moonfros_core::parser::is_video_path(path) {
            continue;
        }
        report.files_seen += 1;
        match upsert(&tx, folder_id, &canonical, path) {
            Ok(true) => report.added += 1,
            Ok(false) => report.updated += 1,
            Err(e) => {
                if report.errors.len() < 20 {
                    report.errors.push(format!("{}: {e}", path.display()));
                }
            }
        }
    }

    report.missing = tx
        .query_row(
            "SELECT COUNT(*) FROM file_identities fi
             JOIN media_items mi ON mi.id = fi.media_item_id
             WHERE mi.library_folder_id = ?1 AND fi.missing = 1",
            params![folder_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64;

    tx.commit().map_err(|e| e.to_string())?;
    report.duration_ms = started.elapsed().as_millis() as u64;
    Ok(report)
}

/// Returns `true` when the file was new.
fn upsert(tx: &Transaction, folder_id: i64, root: &Path, path: &Path) -> Result<bool, String> {
    let absolute = path.display().to_string();
    let relative = path
        .strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string();

    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let size = meta.len() as i64;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    let parsed = moonfros_core::parse_path(path);
    let title = if parsed.title.is_empty() {
        parsed.file_name.clone()
    } else {
        parsed.title.clone()
    };
    let kind = parsed.kind.as_str();
    let year = parsed.year.map(i64::from);
    let season = parsed.season.map(i64::from);
    let episode = parsed.episode.map(i64::from);
    let absolute_num = parsed.absolute_episode.map(i64::from);

    let existing: Option<(i64, i64)> = tx
        .query_row(
            "SELECT id, media_item_id FROM file_identities WHERE absolute_path = ?1",
            params![absolute],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    match existing {
        Some((file_id, media_id)) => {
            tx.execute(
                "UPDATE media_items
                 SET kind = ?1, parsed_title = ?2, parsed_year = ?3, season = ?4,
                     episode = ?5, absolute_number = ?6, title = ?7,
                     updated_at = datetime('now')
                 WHERE id = ?8",
                params![kind, title, year, season, episode, absolute_num, title, media_id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "UPDATE file_identities
                 SET relative_path = ?1, size_bytes = ?2, mtime_unix = ?3,
                     missing = 0, last_seen_at = datetime('now')
                 WHERE id = ?4",
                params![relative, size, mtime, file_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(false)
        }
        None => {
            tx.execute(
                "INSERT INTO media_items
                    (library_folder_id, kind, parsed_title, parsed_year, season,
                     episode, absolute_number, title)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![folder_id, kind, title, year, season, episode, absolute_num, title],
            )
            .map_err(|e| e.to_string())?;
            let media_id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO file_identities
                    (media_item_id, absolute_path, relative_path, size_bytes, mtime_unix)
                 VALUES(?1, ?2, ?3, ?4, ?5)",
                params![media_id, absolute, relative, size, mtime],
            )
            .map_err(|e| e.to_string())?;
            Ok(true)
        }
    }
}

/// Reads the whole library for the browse screen.
pub(crate) fn overview(conn: &Connection) -> Result<LibraryOverview, String> {
    let mut folders = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT lf.id, lf.path, COUNT(fi.id)
                 FROM library_folders lf
                 LEFT JOIN media_items mi ON mi.library_folder_id = lf.id
                 LEFT JOIN file_identities fi ON fi.media_item_id = mi.id AND fi.missing = 0
                 GROUP BY lf.id
                 ORDER BY lf.path COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(FolderInfo {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    files: r.get(2)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            folders.push(row.map_err(|e| e.to_string())?);
        }
    }

    let mut entries = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT mi.id, fi.absolute_path, fi.relative_path,
                        COALESCE(mi.title, mi.parsed_title, fi.relative_path),
                        mi.kind, mi.parsed_year, mi.season, mi.episode,
                        mi.absolute_number, fi.size_bytes, lf.path
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id AND fi.missing = 0
                 JOIN library_folders lf ON lf.id = mi.library_folder_id
                 ORDER BY mi.parsed_title COLLATE NOCASE, mi.season, mi.episode,
                          fi.relative_path COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(LibEntry {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    relative_path: r.get(2)?,
                    title: r.get(3)?,
                    kind: r.get(4)?,
                    year: r.get(5)?,
                    season: r.get(6)?,
                    episode: r.get(7)?,
                    absolute: r.get(8)?,
                    size_bytes: r.get(9)?,
                    folder: r.get(10)?,
                    tags: Vec::new(),
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            let mut entry = row.map_err(|e| e.to_string())?;
            entry.tags = moonfros_core::parse_path(&entry.path).tags();
            entries.push(entry);
        }
    }

    let files = entries.len() as i64;
    let movies = entries.iter().filter(|e| e.kind == "movie").count() as i64;
    let episodes = entries.iter().filter(|e| e.kind == "episode").count() as i64;
    let extras = files - movies - episodes;

    Ok(LibraryOverview {
        folders,
        entries,
        files,
        movies,
        episodes,
        extras,
    })
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn library_scan(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<ScanReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        scan(&mut conn, Path::new(&path))
    })
    .await
    .map_err(|e| format!("scan task failed: {e}"))?
}

#[tauri::command]
pub fn library_overview(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<LibraryOverview, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    overview(&conn)
}
