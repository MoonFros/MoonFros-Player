//! Library: scan folders with walkdir, parse each file with the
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
    pub missing: i64,
    pub online: bool,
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
    /// Stable identity for the show/folder this file belongs to. Episodes that
    /// live under the same show folder share this key even when their file
    /// names disagree, which is what the Netflix-style series pages use.
    pub series_key: String,
    /// Human-readable name of the show folder (or the parsed title for loose
    /// files), used as the series title before metadata arrives.
    pub series_title: String,
    pub tags: Vec<String>,
    pub added_at: String,
    pub meta_title: Option<String>,
    pub meta_year: Option<i64>,
    pub meta_overview: Option<String>,
    pub meta_poster: Option<String>,
    pub meta_backdrop: Option<String>,
    pub meta_provider: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub watched: bool,
    pub watched_at: Option<String>,
    pub rating: Option<i64>,
    pub in_list: bool,
    /// A per-file metadata choice: this item is deliberately independent of
    /// its folder's series and is shown as a movie.
    pub standalone: bool,
    pub has_override: bool,
    /// Short quality labels for the card: 4K, 1080p, 720p, HDR, Dual Audio.
    pub quality: Vec<String>,
    pub width: i64,
    pub height: i64,
    /// Richer metadata from the last enrichment pass, when available.
    /// Genres, cast, crew, studios, keywords, rating and runtime come from
    /// here for discovery, advanced search and the title details page.
    pub details: Option<moonfros_core::TitleDetails>,
}

/// Human-readable quality labels from a file's size and filename.
pub fn quality_badges(width: i64, height: i64, tags: &[String], audio_tracks: usize) -> Vec<String> {
    let mut out = Vec::new();
    let has = |needle: &str| tags.iter().any(|t| t.eq_ignore_ascii_case(needle));
    if width >= 3800 || height >= 2000 {
        out.push("4K".to_string());
    } else if width >= 1900 || height >= 1060 {
        out.push("1080p".to_string());
    } else if width >= 1260 || height >= 700 {
        out.push("720p".to_string());
    } else if width == 0 && height == 0 {
        // No probe data yet: fall back to the resolution tag in the filename.
        if has("2160p") || has("4K") {
            out.push("4K".to_string());
        } else if has("1080p") {
            out.push("1080p".to_string());
        } else if has("720p") {
            out.push("720p".to_string());
        }
    }
    if has("HDR") || has("HDR10") || has("DV") {
        out.push("HDR".to_string());
    }
    if audio_tracks > 1 || has("Dual Audio") {
        out.push("Dual Audio".to_string());
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub position_ms: i64,
    pub duration_ms: i64,
    pub watched: bool,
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

/// Windows `canonicalize` returns a verbatim path (`\\?\C:\...`). Strip it so
/// folder rows are readable and compare equal across runs.
fn clean_string(input: &str) -> String {
    if let Some(rest) = input.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = input.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        input.to_string()
    }
}

fn clean_path(path: &Path) -> String {
    clean_string(&path.display().to_string())
}

/// Folder names that describe a collection rather than a single show.
fn generic_folder(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "movies" | "movie" | "films" | "tv" | "tv shows" | "shows" | "series"
            | "anime" | "animation" | "video" | "videos" | "downloads" | "media"
            | "library" | "new folder" | "root"
    )
}

fn season_folder(name: &str) -> bool {
    let collapsed: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if let Some(rest) = collapsed.strip_prefix("season") {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    if let Some(rest) = collapsed.strip_prefix('s') {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    collapsed.starts_with("special") || collapsed == "extras" || collapsed == "featurettes"
}

fn series_identity(folder: &str, relative: &str, parsed_title: &str) -> (String, String) {
    let normalized = relative.replace('\\', "/");
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|p| !p.is_empty())
        .collect();
    // A show folder anywhere in the relative path is the strongest signal.
    // Season folders and generic collection folders are skipped.
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        if season_folder(part) || generic_folder(part) {
            continue;
        }
        let title = part.trim();
        return (moonfros_core::metadata::normalize_title(title), title.to_string());
    }
    // Files sitting directly in a scanned folder: that folder is the show,
    // unless it is a generic collection folder (then use the parsed title).
    let base = Path::new(folder)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(folder);
    let title = if generic_folder(base) || base.trim().is_empty() {
        parsed_title.trim()
    } else {
        base.trim()
    };
    if title.is_empty() {
        return ("unknown".to_string(), "Unknown".to_string());
    }
    (moonfros_core::metadata::normalize_title(title), title.to_string())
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
    let folder_path = clean_path(&canonical);

    let tx = conn.transaction().map_err(|e| e.to_string())?;

    // Older scans stored the verbatim prefix. Clean those rows first so the
    // upsert below matches instead of creating a second folder.
    {
        let mut stmt = tx
            .prepare("SELECT id, path FROM library_folders")
            .map_err(|e| e.to_string())?;
        let rows: Vec<(i64, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        for (id, existing) in rows {
            let cleaned = clean_string(&existing);
            if cleaned != existing {
                tx.execute(
                    "UPDATE OR IGNORE library_folders SET path = ?1 WHERE id = ?2",
                    params![cleaned, id],
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }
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
    // Scanning while a profile is active gives that profile access to the folder.
    let profile = crate::profiles::active_id(&tx)?;
    tx.execute(
        "INSERT OR IGNORE INTO profile_folders (profile_id, folder_id) VALUES (?1, ?2)",
        params![profile, folder_id],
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

/// Re-parses every scanned file with the current parser. Used after a parser
/// upgrade so existing rows get the new episode detection without a full rescan.
pub(crate) fn reparse_all(conn: &mut Connection) -> Result<u64, String> {
    let paths: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT mi.id, fi.absolute_path FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut changed = 0u64;
    for (id, path) in paths {
        let parsed = moonfros_core::parse_path(&path);
        let title = if parsed.title.is_empty() {
            parsed.file_name.clone()
        } else {
            parsed.title.clone()
        };
        let updated = tx
            .execute(
                "UPDATE media_items SET kind = ?1, parsed_title = ?2, parsed_year = ?3,
                     season = ?4, episode = ?5, absolute_number = ?6,
                     title = CASE WHEN title IS parsed_title OR title IS NULL THEN ?2 ELSE title END,
                     updated_at = datetime('now')
                 WHERE id = ?7",
                params![
                    parsed.kind.as_str(),
                    title,
                    parsed.year.map(i64::from),
                    parsed.season.map(i64::from),
                    parsed.episode.map(i64::from),
                    parsed.absolute_episode.map(i64::from),
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
        changed += updated as u64;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(changed)
}

/// Reads the whole library for the browse screen.
pub(crate) fn overview(conn: &Connection) -> Result<LibraryOverview, String> {
    let active_profile = crate::profiles::active_id(conn)?;
    let mut folders = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT lf.id, lf.path,
                        COUNT(CASE WHEN fi.missing = 0 THEN 1 END),
                        COUNT(CASE WHEN fi.missing = 1 THEN 1 END)
                 FROM library_folders lf
                 JOIN profile_folders pf ON pf.folder_id = lf.id AND pf.profile_id = ?1
                 LEFT JOIN media_items mi ON mi.library_folder_id = lf.id
                 LEFT JOIN file_identities fi ON fi.media_item_id = mi.id
                 GROUP BY lf.id
                 ORDER BY lf.path COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![active_profile], |r| {
                let path: String = r.get(1)?;
                Ok(FolderInfo {
                    id: r.get(0)?,
                    online: std::path::Path::new(&path).exists(),
                    path,
                    files: r.get(2)?,
                    missing: r.get(3)?,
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
                        CASE WHEN COALESCE(im.standalone, 0) = 1 THEN 'movie' ELSE mi.kind END,
                        mi.parsed_year, mi.season, mi.episode,
                        mi.absolute_number, fi.size_bytes, lf.path,
                        mi.created_at,
                        COALESCE(im.title, sh.title), COALESCE(im.year, sh.year),
                        COALESCE(im.overview, sh.overview),
                        COALESCE(im.poster_local, im.poster_path, sh.poster_local, sh.poster_path),
                        sh.backdrop_path,
                        COALESCE(im.provider, sh.provider),
                        COALESCE(pp.position_ms, 0), COALESCE(pp.duration_ms, 0),
                        COALESCE(pp.watched, 0), pp.updated_at,
                        ra.value, ml.id IS NOT NULL,
                        COALESCE(fi.width, 0), COALESCE(fi.height, 0),
                        COALESCE(im.standalone, 0), im.media_item_id IS NOT NULL,
                        COALESCE(sh.id, 0), sh.details_json
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id AND fi.missing = 0
                 JOIN library_folders lf ON lf.id = mi.library_folder_id
                 JOIN profile_folders pf ON pf.folder_id = lf.id AND pf.profile_id = ?1
                 LEFT JOIN shows sh ON sh.id = mi.show_id
                 LEFT JOIN item_metadata im ON im.media_item_id = mi.id
                 LEFT JOIN playback_progress pp
                        ON pp.media_item_id = mi.id AND pp.profile_id = ?1
                 LEFT JOIN ratings ra
                        ON ra.media_item_id = mi.id AND ra.profile_id = ?1
                 LEFT JOIN my_list ml
                        ON ml.media_item_id = mi.id AND ml.profile_id = ?1
                       AND ml.kind = 'favorite'
                 ORDER BY mi.parsed_title COLLATE NOCASE, mi.season, mi.episode,
                          fi.relative_path COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![active_profile], |r| {
                Ok((LibEntry {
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
                    series_key: String::new(),
                    series_title: String::new(),
                    tags: Vec::new(),
                    added_at: r.get(11)?,
                    meta_title: r.get(12)?,
                    meta_year: r.get(13)?,
                    meta_overview: r.get(14)?,
                    meta_poster: r.get(15)?,
                    meta_backdrop: r.get(16)?,
                    meta_provider: r.get(17)?,
                    position_ms: r.get(18)?,
                    duration_ms: r.get(19)?,
                    watched: r.get::<_, i64>(20)? != 0,
                    watched_at: r.get(21)?,
                    rating: r.get(22)?,
                    in_list: r.get::<_, i64>(23)? != 0,
                    standalone: r.get::<_, i64>(26)? != 0,
                    has_override: r.get::<_, i64>(27)? != 0,
                    quality: Vec::new(),
                    width: r.get::<_, i64>(24)?,
                    height: r.get::<_, i64>(25)?,
                    details: None,
                }, r.get::<_, i64>(28)?, r.get::<_, Option<String>>(29)?))
            })
            .map_err(|e| e.to_string())?;
        // Details belong to the show, so parse each show's JSON once.
        let mut details_cache: std::collections::HashMap<i64, Option<moonfros_core::TitleDetails>> =
            std::collections::HashMap::new();
        for row in rows {
            let (mut entry, show_id, raw_details) = row.map_err(|e| e.to_string())?;
            let (series_key, series_title) =
                series_identity(&entry.folder, &entry.relative_path, &entry.title);
            entry.series_key = series_key;
            entry.series_title = series_title;
            entry.tags = moonfros_core::parse_path(&entry.path).tags();
            entry.quality = quality_badges(entry.width, entry.height, &entry.tags, 0);
            entry.details = details_cache
                .entry(show_id)
                .or_insert_with(|| {
                    raw_details
                        .as_deref()
                        .and_then(|raw| serde_json::from_str::<moonfros_core::TitleDetails>(raw).ok())
                })
                .clone();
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

/// Finds the library item that owns `path`, if the file is scanned.
pub(crate) fn media_item_for_path(conn: &Connection, path: &str) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT media_item_id FROM file_identities WHERE absolute_path = ?1",
        params![path],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Saves the play position for a library file. A file is watched at 95%.
/// Progress belongs to the active profile.
/// Returns false when the path is not in the library or the duration is zero.
pub(crate) fn save_progress(
    conn: &Connection,
    path: &str,
    position_ms: i64,
    duration_ms: i64,
) -> Result<bool, String> {
    if duration_ms <= 0 {
        return Ok(false);
    }
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Ok(false);
    };
    let profile_id = crate::profiles::active_id(conn)?;
    let position_ms = position_ms.clamp(0, duration_ms);
    let watched = position_ms * 20 >= duration_ms * 19;
    conn.execute(
        "INSERT INTO playback_progress
            (profile_id, media_item_id, position_ms, duration_ms, watched, finished_at, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5, CASE WHEN ?5 = 1 THEN datetime('now') END, datetime('now'))
         ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
             position_ms = excluded.position_ms,
             duration_ms = excluded.duration_ms,
             watched = excluded.watched,
             finished_at = COALESCE(playback_progress.finished_at, excluded.finished_at),
             updated_at = datetime('now')",
        params![profile_id, media_id, position_ms, duration_ms, watched as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Opens a watch-history row for the active profile. Returns its id, or None
/// when the file is not in the library.
pub(crate) fn start_session(conn: &Connection, path: &str) -> Result<Option<i64>, String> {
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Ok(None);
    };
    let profile_id = crate::profiles::active_id(conn)?;
    let start = progress_for_path(conn, path)?
        .map(|p| p.position_ms)
        .unwrap_or(0);
    conn.execute(
        "INSERT INTO watch_sessions (profile_id, media_item_id, start_position_ms)
         VALUES(?1, ?2, ?3)",
        params![profile_id, media_id, start],
    )
    .map_err(|e| e.to_string())?;
    Ok(Some(conn.last_insert_rowid()))
}

/// Closes a watch-history row and records how far it got.
pub(crate) fn end_session(
    conn: &Connection,
    session_id: i64,
    end_position_ms: i64,
) -> Result<bool, String> {
    let changed = conn
        .execute(
            "UPDATE watch_sessions
             SET ended_at = datetime('now'),
                 end_position_ms = ?1,
                 seconds_watched = CAST((julianday('now') - julianday(started_at)) * 86400 AS INTEGER)
             WHERE id = ?2",
            params![end_position_ms.max(0), session_id],
        )
        .map_err(|e| e.to_string())?;
    Ok(changed > 0)
}

/// Metadata fetched for an item, ready to be stored next to it.
#[derive(Debug, Clone)]
pub struct ItemMetadata {
    pub provider: String,
    pub provider_id: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
}

/// Stores fetched metadata for the library item that owns `path`.
/// Returns false when the path is not in the library.
pub(crate) fn save_metadata(
    conn: &Connection,
    path: &str,
    meta: &ItemMetadata,
) -> Result<bool, String> {
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Ok(false);
    };
    conn.execute(
        "INSERT INTO shows (title, year, provider, provider_id, overview, poster_path, backdrop_path)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(provider, provider_id) WHERE provider_id IS NOT NULL DO UPDATE SET
             title = excluded.title,
             year = excluded.year,
             overview = excluded.overview,
             -- A new poster URL means the old local file no longer applies.
             poster_local = CASE
                 WHEN shows.poster_path IS excluded.poster_path THEN shows.poster_local
                 ELSE NULL
             END,
             poster_path = excluded.poster_path,
             backdrop_path = excluded.backdrop_path,
             updated_at = datetime('now')",
        params![
            meta.title,
            meta.year,
            meta.provider,
            meta.provider_id,
            meta.overview,
            meta.poster_url,
            meta.backdrop_url,
        ],
    )
    .map_err(|e| e.to_string())?;
    let show_id: i64 = conn
        .query_row(
            "SELECT id FROM shows WHERE provider = ?1 AND provider_id = ?2",
            params![meta.provider, meta.provider_id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    // Metadata found for one episode belongs to the whole show folder. Items
    // with their own per-file override stay out of this group on purpose.
    let (target_key, _) = {
        let (folder, relative, title): (String, String, String) = conn
            .query_row(
                "SELECT lf.path, fi.relative_path, COALESCE(mi.title, mi.parsed_title, '')
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id
                 JOIN library_folders lf ON lf.id = mi.library_folder_id
                 WHERE mi.id = ?1",
                params![media_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| e.to_string())?;
        series_identity(&folder, &relative, &title)
    };
    let candidates: Vec<(i64, String, String, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT mi.id, lf.path, fi.relative_path,
                        COALESCE(mi.title, mi.parsed_title, '')
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id
                 JOIN library_folders lf ON lf.id = mi.library_folder_id
                 LEFT JOIN item_metadata im ON im.media_item_id = mi.id
                 WHERE im.media_item_id IS NULL",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    for (id, folder, relative, title) in candidates {
        let (key, _) = series_identity(&folder, &relative, &title);
        if key == target_key {
            conn.execute(
                "UPDATE media_items SET show_id = ?1, updated_at = datetime('now') WHERE id = ?2",
                params![show_id, id],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(true)
}

pub(crate) fn progress_for_path(
    conn: &Connection,
    path: &str,
) -> Result<Option<Progress>, String> {
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Ok(None);
    };
    let profile_id = crate::profiles::active_id(conn)?;
    conn.query_row(
        "SELECT position_ms, duration_ms, watched
         FROM playback_progress WHERE profile_id = ?1 AND media_item_id = ?2",
        params![profile_id, media_id],
        |r| {
            Ok(Progress {
                position_ms: r.get(0)?,
                duration_ms: r.get(1)?,
                watched: r.get::<_, i64>(2)? != 0,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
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
pub fn progress_save(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
    position: i64,
    duration: i64,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    save_progress(&conn, &path, position, duration)
}

#[tauri::command]
pub fn progress_get(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<Option<Progress>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    progress_for_path(&conn, &path)
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub title: String,
    pub path: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub seconds: i64,
    pub end_position_ms: i64,
    pub media_item_id: i64,
    pub days_ago: i64,
}

/// Watch history for the active profile, newest first.
pub(crate) fn history(conn: &Connection, limit: i64) -> Result<Vec<HistoryEntry>, String> {
    let profile_id = crate::profiles::active_id(conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT ws.id,
                    COALESCE(mi.title, mi.parsed_title, fi.relative_path),
                    fi.absolute_path,
                    ws.started_at, ws.ended_at, ws.seconds_watched, ws.end_position_ms,
                    ws.media_item_id,
                    CAST(julianday('now') - julianday(date(ws.started_at)) AS INTEGER)
             FROM watch_sessions ws
             JOIN media_items mi ON mi.id = ws.media_item_id
             JOIN file_identities fi ON fi.media_item_id = mi.id AND fi.missing = 0
             WHERE ws.profile_id = ?1
             ORDER BY ws.started_at DESC
             LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile_id, limit], |r| {
            Ok(HistoryEntry {
                id: r.get(0)?,
                title: r.get(1)?,
                path: r.get(2)?,
                started_at: r.get(3)?,
                ended_at: r.get(4)?,
                seconds: r.get(5)?,
                end_position_ms: r.get(6)?,
                media_item_id: r.get(7)?,
                days_ago: r.get(8)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Removes a library folder and everything scanned from it.
pub(crate) fn remove_folder(conn: &Connection, path: &str) -> Result<bool, String> {
    let changed = conn
        .execute("DELETE FROM library_folders WHERE path = ?1", params![path])
        .map_err(|e| e.to_string())?;
    if changed > 0 {
        // Rows without a folder cannot be shown; drop them too.
        conn.execute(
            "DELETE FROM media_items WHERE library_folder_id IS NULL",
            [],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(changed > 0)
}

/// Deletes file rows marked missing, then any item left without a file.
/// Returns (files removed, items removed).
pub(crate) fn cleanup_missing(conn: &Connection) -> Result<(i64, i64), String> {
    let files = conn
        .execute("DELETE FROM file_identities WHERE missing = 1", [])
        .map_err(|e| e.to_string())? as i64;
    let items = conn
        .execute(
            "DELETE FROM media_items
             WHERE NOT EXISTS (SELECT 1 FROM file_identities fi WHERE fi.media_item_id = media_items.id)",
            [],
        )
        .map_err(|e| e.to_string())? as i64;
    Ok((files, items))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NextEpisode {
    pub path: String,
    pub title: String,
    pub season: i64,
    pub episode: i64,
}

/// The next episode of the show that `path` belongs to, if one is in the library.
pub(crate) fn next_episode(conn: &Connection, path: &str) -> Result<Option<NextEpisode>, String> {
    let entries = overview(conn)?.entries;
    let Some(cur) = entries.iter().find(|e| e.path == path) else {
        return Ok(None);
    };
    if cur.kind != "episode" {
        return Ok(None);
    }
    // Anime files often have no season; treat those as season 0 and fall back
    // to the absolute episode number.
    let number_of = |e: &LibEntry| -> (i64, i64) {
        let season = e.season.unwrap_or(0);
        let episode = e.episode.or(e.absolute).unwrap_or(0);
        (season, episode)
    };
    let current = number_of(cur);
    if current.1 == 0 {
        return Ok(None);
    }
    let mut best: Option<&LibEntry> = None;
    for e in &entries {
        if e.path == path || e.kind != "episode" || e.series_key != cur.series_key {
            continue;
        }
        let key = number_of(e);
        if key.1 == 0 || key <= current {
            continue;
        }
        let better = match best {
            None => true,
            Some(b) => key < number_of(b),
        };
        if better {
            best = Some(e);
        }
    }
    Ok(best.map(|e| NextEpisode {
        path: e.path.clone(),
        title: e.meta_title.clone().unwrap_or_else(|| e.title.clone()),
                    season: e.season.unwrap_or(0),
            episode: e.episode.or(e.absolute).unwrap_or(0),
    }))
}

#[tauri::command]
pub fn next_episode_get(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<Option<NextEpisode>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    next_episode(&conn, &path)
}

#[derive(Debug, Clone, Serialize)]
pub struct ListEntry {
    pub media_item_id: i64,
    pub path: String,
    pub title: String,
    pub kind: String,
    pub poster: Option<String>,
    pub rating: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RecapBucket {
    pub label: String,
    pub seconds: i64,
    pub sessions: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Recap {
    pub total_seconds: i64,
    pub total_sessions: i64,
    pub titles: i64,
    /// `YYYY-MM` keys, newest first.
    pub months: Vec<RecapBucket>,
    /// `YYYY` keys, newest first.
    pub years: Vec<RecapBucket>,
    pub movies_seconds: i64,
    pub episodes_seconds: i64,
    pub movies_sessions: i64,
    pub episodes_sessions: i64,
    pub average_seconds: i64,
    pub active_month: Option<String>,
    pub active_weekday: Option<String>,
    /// Watch time by weekday, Monday first.
    pub weekdays: Vec<RecapBucket>,
    /// Watch time by hour of the day, 00 to 23.
    pub hours: Vec<RecapBucket>,
    pub longest_streak_days: i64,
    pub top_genres: Vec<RecapCount>,
    pub top_cast: Vec<RecapCount>,
    pub top_directors: Vec<RecapCount>,
    pub top_titles: Vec<RecapTitle>,
    /// Short "label: value" lines for the viewing personality card.
    pub personality: Vec<RecapLine>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RecapCount {
    pub label: String,
    pub seconds: i64,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RecapTitle {
    pub title: String,
    pub seconds: i64,
    pub sessions: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RecapLine {
    pub label: String,
    pub value: String,
}

const WEEKDAYS: [&str; 7] = [
    "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
];
const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August",
    "September", "October", "November", "December",
];

/// Days since 1970-01-01 for a `YYYY-MM-DD` date (civil calendar).
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

type CounterMap = std::collections::HashMap<String, (String, i64, i64)>;

fn bump(map: &mut CounterMap, label: &str, seconds: i64) {
    let label = label.trim();
    if label.is_empty() {
        return;
    }
    let entry = map
        .entry(label.to_lowercase())
        .or_insert_with(|| (label.to_string(), 0, 0));
    entry.1 += seconds;
    entry.2 += 1;
}

fn top_counts(map: &CounterMap, limit: usize) -> Vec<RecapCount> {
    let mut out: Vec<RecapCount> = map
        .values()
        .map(|(label, seconds, count)| RecapCount {
            label: label.clone(),
            seconds: *seconds,
            count: *count,
        })
        .collect();
    out.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.label.cmp(&b.label))
    });
    out.truncate(limit);
    out
}

fn month_name(key: &str) -> String {
    let mut parts = key.split('-');
    let year = parts.next().unwrap_or("");
    let month: usize = parts.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    match MONTH_NAMES.get(month.wrapping_sub(1)) {
        Some(name) if !year.is_empty() => format!("{name} {year}"),
        _ => key.to_string(),
    }
}

fn buckets(conn: &Connection, profile_id: i64, pattern: &str) -> Result<Vec<RecapBucket>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT strftime(?2, started_at) AS label,
                    COALESCE(SUM(MAX(seconds_watched, 0)), 0), COUNT(*)
             FROM watch_sessions
             WHERE profile_id = ?1
             GROUP BY label
             ORDER BY label DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile_id, pattern], |r| {
            Ok(RecapBucket {
                label: r.get(0)?,
                seconds: r.get(1)?,
                sessions: r.get(2)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Watch time for the active profile, grouped by month and by year.
pub(crate) fn recap(conn: &Connection) -> Result<Recap, String> {
    let profile_id = crate::profiles::active_id(conn)?;
    let totals: (i64, i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(MAX(seconds_watched, 0)), 0), COUNT(*),
                    COUNT(DISTINCT media_item_id)
             FROM watch_sessions WHERE profile_id = ?1",
            params![profile_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.to_string())?;
    let months = buckets(conn, profile_id, "%Y-%m")?;
    let years = buckets(conn, profile_id, "%Y")?;

    // One pass over the profile's sessions with the title each one belongs to.
    let sessions: Vec<(
        i64,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = {
        let mut stmt = conn
            .prepare(
                "SELECT MAX(ws.seconds_watched, 0), ws.started_at,
                        CASE WHEN COALESCE(im.standalone, 0) = 1 THEN 'movie' ELSE mi.kind END,
                        COALESCE(NULLIF(im.title, ''), NULLIF(sh.title, ''), NULLIF(mi.title, ''),
                                 NULLIF(mi.parsed_title, ''), 'Untitled'),
                        sh.details_json,
                        strftime('%w', ws.started_at),
                        strftime('%H', ws.started_at)
                 FROM watch_sessions ws
                 JOIN media_items mi ON mi.id = ws.media_item_id
                 LEFT JOIN shows sh ON sh.id = mi.show_id
                 LEFT JOIN item_metadata im ON im.media_item_id = mi.id
                 WHERE ws.profile_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![profile_id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };

    let mut movies_seconds = 0i64;
    let mut episodes_seconds = 0i64;
    let mut movies_sessions = 0i64;
    let mut episodes_sessions = 0i64;
    let mut weekday_seconds = [0i64; 7];
    let mut weekday_sessions = [0i64; 7];
    let mut hour_seconds = [0i64; 24];
    let mut hour_sessions = [0i64; 24];
    let mut decade_seconds: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    let mut day_marks: Vec<i64> = Vec::new();
    let mut genres: CounterMap = CounterMap::new();
    let mut cast: CounterMap = CounterMap::new();
    let mut directors: CounterMap = CounterMap::new();
    let mut title_totals: std::collections::HashMap<String, (i64, i64)> = std::collections::HashMap::new();
    let mut details_cache: std::collections::HashMap<String, moonfros_core::TitleDetails> =
        std::collections::HashMap::new();

    for (seconds, started_at, kind, title, details_json, weekday, hour) in &sessions {
        let seconds = (*seconds).max(0);
        if kind == "movie" {
            movies_seconds += seconds;
            movies_sessions += 1;
        } else {
            episodes_seconds += seconds;
            episodes_sessions += 1;
        }
        if let Some(w) = weekday.as_deref().and_then(|w| w.parse::<usize>().ok()) {
            if w < 7 {
                weekday_seconds[w] += seconds;
                weekday_sessions[w] += 1;
            }
        }
        if let Some(h) = hour.as_deref().and_then(|h| h.parse::<usize>().ok()) {
            if h < 24 {
                hour_seconds[h] += seconds;
                hour_sessions[h] += 1;
            }
        }
        if let Some(day) = day_number(started_at.get(..10).unwrap_or("")) {
            day_marks.push(day);
        }
        let entry = title_totals.entry(title.clone()).or_insert((0, 0));
        entry.0 += seconds;
        entry.1 += 1;
        let Some(raw) = details_json.as_deref().filter(|r| !r.trim().is_empty()) else {
            continue;
        };
        let details = details_cache.entry(raw.to_string()).or_insert_with(|| {
            serde_json::from_str::<moonfros_core::TitleDetails>(raw).unwrap_or_default()
        });
        for g in details.genres.iter().take(6) {
            bump(&mut genres, g, seconds);
        }
        for c in details.cast.iter().take(5) {
            bump(&mut cast, c, seconds);
        }
        for d in details.directors.iter().take(3) {
            bump(&mut directors, d, seconds);
        }
        if let Some(year) = details
            .first_air_date
            .as_deref()
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse::<i64>().ok())
        {
            *decade_seconds.entry(year / 10 * 10).or_insert(0) += seconds;
        }
    }

    // Longest run of consecutive days with at least one session.
    day_marks.sort_unstable();
    day_marks.dedup();
    let mut longest_streak = 0i64;
    let mut run = 0i64;
    let mut prev: Option<i64> = None;
    for day in day_marks {
        run = if prev.map(|p| day == p + 1).unwrap_or(false) { run + 1 } else { 1 };
        longest_streak = longest_streak.max(run);
        prev = Some(day);
    }

    let active_month = months
        .iter()
        .max_by_key(|b| b.seconds)
        .filter(|b| b.seconds > 0)
        .map(|b| month_name(&b.label));
    let active_weekday = weekday_seconds
        .iter()
        .enumerate()
        .max_by_key(|(_, seconds)| **seconds)
        .filter(|(_, seconds)| **seconds > 0)
        .map(|(i, _)| WEEKDAYS[i].to_string());

    let mut top_titles: Vec<RecapTitle> = title_totals
        .iter()
        .map(|(title, (seconds, count))| RecapTitle {
            title: title.clone(),
            seconds: *seconds,
            sessions: *count,
        })
        .collect();
    top_titles.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| b.sessions.cmp(&a.sessions))
            .then_with(|| a.title.cmp(&b.title))
    });
    top_titles.truncate(10);

    // Monday-first weekday list, then the 24 hours of the day.
    let weekdays: Vec<RecapBucket> = (0..7)
        .map(|i| {
            let sunday_based = (i + 1) % 7;
            RecapBucket {
                label: WEEKDAYS[sunday_based].to_string(),
                seconds: weekday_seconds[sunday_based],
                sessions: weekday_sessions[sunday_based],
            }
        })
        .collect();
    let hours: Vec<RecapBucket> = (0..24)
        .map(|h| RecapBucket {
            label: format!("{h:02}"),
            seconds: hour_seconds[h],
            sessions: hour_sessions[h],
        })
        .collect();

    let top_genres = top_counts(&genres, 5);
    let top_cast = top_counts(&cast, 5);
    let top_directors = top_counts(&directors, 5);
    let average_seconds = if totals.1 > 0 { totals.0 / totals.1 } else { 0 };

    // Viewing personality: plain lines built only from the numbers above.
    let mut personality: Vec<RecapLine> = Vec::new();
    if let Some(g) = top_genres.first() {
        personality.push(RecapLine {
            label: "Favourite genre".to_string(),
            value: g.label.clone(),
        });
    }
    if movies_seconds + episodes_seconds > 0 {
        personality.push(RecapLine {
            label: "Most-watched category".to_string(),
            value: if movies_seconds >= episodes_seconds {
                "Movies".to_string()
            } else {
                "Episodes".to_string()
            },
        });
    }
    if let Some((decade, _)) = decade_seconds.iter().max_by_key(|(_, seconds)| **seconds) {
        personality.push(RecapLine {
            label: "Favourite decade".to_string(),
            value: format!("{decade}s"),
        });
    }
    if let Some(d) = top_directors.first() {
        personality.push(RecapLine {
            label: "Most-watched director".to_string(),
            value: d.label.clone(),
        });
    }
    if average_seconds > 0 {
        let value = if average_seconds < 30 * 60 {
            "Under 30 minutes"
        } else if average_seconds < 60 * 60 {
            "30–60 minutes"
        } else if average_seconds < 120 * 60 {
            "1–2 hours"
        } else {
            "Over 2 hours"
        };
        personality.push(RecapLine {
            label: "Preferred length".to_string(),
            value: value.to_string(),
        });
    }

    Ok(Recap {
        total_seconds: totals.0,
        total_sessions: totals.1,
        titles: totals.2,
        months,
        years,
        movies_seconds,
        episodes_seconds,
        movies_sessions,
        episodes_sessions,
        average_seconds,
        active_month,
        active_weekday,
        weekdays,
        hours,
        longest_streak_days: longest_streak,
        top_genres,
        top_cast,
        top_directors,
        top_titles,
        personality,
    })
}

/// Everything on the active profile's My List.
pub(crate) fn my_list(conn: &Connection) -> Result<Vec<ListEntry>, String> {
    let profile_id = crate::profiles::active_id(conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT mi.id, fi.absolute_path,
                    COALESCE(im.title, sh.title, mi.title, mi.parsed_title, fi.relative_path),
                    CASE WHEN COALESCE(im.standalone, 0) = 1 THEN 'movie' ELSE mi.kind END,
                    COALESCE(im.poster_local, im.poster_path, sh.poster_local, sh.poster_path), ra.value
             FROM my_list ml
             JOIN media_items mi ON mi.id = ml.media_item_id
             JOIN file_identities fi ON fi.media_item_id = mi.id AND fi.missing = 0
             LEFT JOIN shows sh ON sh.id = mi.show_id
             LEFT JOIN item_metadata im ON im.media_item_id = mi.id
             LEFT JOIN ratings ra
                    ON ra.media_item_id = mi.id AND ra.profile_id = ml.profile_id
             WHERE ml.profile_id = ?1 AND ml.kind = 'favorite'
             ORDER BY ml.created_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile_id], |r| {
            Ok(ListEntry {
                media_item_id: r.get(0)?,
                path: r.get(1)?,
                title: r.get(2)?,
                kind: r.get(3)?,
                poster: r.get(4)?,
                rating: r.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Adds the item when it is not on the list, removes it when it is.
/// Returns true when the item is on the list afterwards.
pub(crate) fn toggle_list(conn: &Connection, path: &str) -> Result<bool, String> {
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Err("that file is not in the library".to_string());
    };
    let profile_id = crate::profiles::active_id(conn)?;
    let removed = conn
        .execute(
            "DELETE FROM my_list
             WHERE profile_id = ?1 AND media_item_id = ?2 AND kind = 'favorite'",
            params![profile_id, media_id],
        )
        .map_err(|e| e.to_string())?;
    if removed > 0 {
        return Ok(false);
    }
    conn.execute(
        "INSERT INTO my_list (profile_id, media_item_id, kind) VALUES(?1, ?2, 'favorite')",
        params![profile_id, media_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Sets a thumb rating. value 1 = up, -1 = down, 0 clears it.
pub(crate) fn set_rating(
    conn: &Connection,
    path: &str,
    value: i64,
) -> Result<Option<i64>, String> {
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Err("that file is not in the library".to_string());
    };
    let profile_id = crate::profiles::active_id(conn)?;
    if value == 0 {
        conn.execute(
            "DELETE FROM ratings WHERE profile_id = ?1 AND media_item_id = ?2",
            params![profile_id, media_id],
        )
        .map_err(|e| e.to_string())?;
        return Ok(None);
    }
    let value = if value > 0 { 1 } else { -1 };
    conn.execute(
        "INSERT INTO ratings (profile_id, media_item_id, value) VALUES(?1, ?2, ?3)
         ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
             value = excluded.value, updated_at = datetime('now')",
        params![profile_id, media_id, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(Some(value))
}

/// Deletes one watch-history row for the active profile.
pub(crate) fn remove_history(conn: &Connection, session_id: i64) -> Result<bool, String> {
    let profile_id = crate::profiles::active_id(conn)?;
    let changed = conn
        .execute(
            "DELETE FROM watch_sessions WHERE id = ?1 AND profile_id = ?2",
            params![session_id, profile_id],
        )
        .map_err(|e| e.to_string())?;
    Ok(changed > 0)
}

#[tauri::command]
pub fn history_remove(
    state: tauri::State<'_, crate::storage::Database>,
    session_id: i64,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    remove_history(&conn, session_id)
}

#[tauri::command]
pub fn recap_get(state: tauri::State<'_, crate::storage::Database>) -> Result<Recap, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    recap(&conn)
}

#[tauri::command]
pub fn my_list_get(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<Vec<ListEntry>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    my_list(&conn)
}

#[tauri::command]
pub fn my_list_toggle(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    toggle_list(&conn, &path)
}

#[tauri::command]
pub fn rating_set(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
    value: i64,
) -> Result<Option<i64>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    set_rating(&conn, &path, value)
}

#[tauri::command]
pub fn library_folder_remove(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    remove_folder(&conn, &path)
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupReport {
    pub files: i64,
    pub items: i64,
}

#[tauri::command]
pub fn library_cleanup_missing(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<CleanupReport, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    let (files, items) = cleanup_missing(&conn)?;
    Ok(CleanupReport { files, items })
}

#[tauri::command]
pub fn history_list(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<Vec<HistoryEntry>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    history(&conn, 200)
}

#[tauri::command]
pub fn history_start(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<Option<i64>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    start_session(&conn, &path)
}

#[tauri::command]
pub fn history_end(
    state: tauri::State<'_, crate::storage::Database>,
    session_id: i64,
    position: i64,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    end_session(&conn, session_id, position)
}

#[tauri::command]
pub fn library_reparse(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<u64, String> {
    let mut conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    reparse_all(&mut conn)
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

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Bookmark {
    pub id: i64,
    pub position_ms: i64,
    pub note: String,
    pub created_at: String,
}

/// Bookmarks for the active profile on one library file, by position.
pub(crate) fn bookmarks(conn: &Connection, path: &str) -> Result<Vec<Bookmark>, String> {
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Ok(Vec::new());
    };
    let profile_id = crate::profiles::active_id(conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, position_ms, note, created_at FROM bookmarks
             WHERE profile_id = ?1 AND media_item_id = ?2
             ORDER BY position_ms ASC, id ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile_id, media_id], |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                position_ms: r.get(1)?,
                note: r.get(2)?,
                created_at: r.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Saves a moment in a library file. Adding again within the same second
/// updates the note instead of stacking duplicates.
pub(crate) fn add_bookmark(
    conn: &Connection,
    path: &str,
    position_ms: i64,
    note: &str,
) -> Result<Bookmark, String> {
    if position_ms < 0 {
        return Err("bookmark position cannot be negative".to_string());
    }
    let Some(media_id) = media_item_for_path(conn, path)? else {
        return Err("that file is not in the library".to_string());
    };
    let profile_id = crate::profiles::active_id(conn)?;
    let note = note.trim();
    let existing: Option<i64> = conn
        .query_row(
            "SELECT id FROM bookmarks
             WHERE profile_id = ?1 AND media_item_id = ?2 AND ABS(position_ms - ?3) < 1000
             ORDER BY id LIMIT 1",
            params![profile_id, media_id, position_ms],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let id = match existing {
        Some(id) => {
            conn.execute(
                "UPDATE bookmarks SET note = ?1, position_ms = ?2 WHERE id = ?3",
                params![note, position_ms, id],
            )
            .map_err(|e| e.to_string())?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO bookmarks (profile_id, media_item_id, position_ms, note)
                 VALUES(?1, ?2, ?3, ?4)",
                params![profile_id, media_id, position_ms, note],
            )
            .map_err(|e| e.to_string())?;
            conn.last_insert_rowid()
        }
    };
    conn.query_row(
        "SELECT id, position_ms, note, created_at FROM bookmarks WHERE id = ?1",
        params![id],
        |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                position_ms: r.get(1)?,
                note: r.get(2)?,
                created_at: r.get(3)?,
            })
        },
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn remove_bookmark(conn: &Connection, id: i64) -> Result<bool, String> {
    let profile_id = crate::profiles::active_id(conn)?;
    let changed = conn
        .execute(
            "DELETE FROM bookmarks WHERE id = ?1 AND profile_id = ?2",
            params![id, profile_id],
        )
        .map_err(|e| e.to_string())?;
    Ok(changed > 0)
}

#[tauri::command]
pub fn bookmarks_list(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<Vec<Bookmark>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    bookmarks(&conn, &path)
}

#[tauri::command]
pub fn bookmark_add(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
    position: i64,
    note: Option<String>,
) -> Result<Bookmark, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    add_bookmark(&conn, &path, position, note.as_deref().unwrap_or(""))
}

#[tauri::command]
pub fn bookmark_remove(
    state: tauri::State<'_, crate::storage::Database>,
    id: i64,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    remove_bookmark(&conn, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut path = std::env::temp_dir();
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            path.push(format!("moonfros_test_{tag}_{}_{n}_{t}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        moonfros_core::db::migrate(&mut conn).unwrap();
        conn
    }

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, b"not a real video").unwrap();
        path
    }

    #[test]
    fn series_identity_uses_the_show_folder() {
        let (key, title) = series_identity(
            r"D:\TV Shows",
            "Breaking Bad (2008)/Season 2/Breaking.Bad.S02E05.720p.mkv",
            "Breaking Bad",
        );
        assert_eq!(title, "Breaking Bad (2008)");
        assert_eq!(key, normalize_key_test("Breaking Bad (2008)"));
    }

    #[test]
    fn series_identity_skips_generic_and_season_folders() {
        let (key, title) = series_identity(
            r"D:\TV Shows",
            "Season 1/E01.mkv",
            "Attack on Titan",
        );
        assert_eq!(title, "Attack on Titan");
        assert_eq!(key, normalize_key_test("Attack on Titan"));
    }

    #[test]
    fn series_identity_falls_back_to_parsed_title() {
        let (key, title) = series_identity(
            r"D:\Movies",
            "Movie.Name.S01E02.mkv",
            "Movie Name",
        );
        assert_eq!(title, "Movie Name");
        assert_eq!(key, normalize_key_test("Movie Name"));
    }

    fn normalize_key_test(input: &str) -> String {
        moonfros_core::metadata::normalize_title(input)
    }

    #[test]
    fn clean_string_strips_drive_prefix() {
        assert_eq!(clean_string(r"\\?\C:\Media\Shows"), r"C:\Media\Shows");
    }

    #[test]
    fn clean_string_strips_unc_prefix() {
        assert_eq!(clean_string(r"\\?\UNC\server\share"), r"\\server\share");
    }

    #[test]
    fn clean_string_leaves_normal_paths() {
        assert_eq!(clean_string(r"C:\Media"), r"C:\Media");
    }

    #[test]
    fn scan_adds_videos_and_ignores_other_files() {
        let dir = TempDir::new("add");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        touch(dir.path(), "notes.txt");

        let mut conn = db();
        let report = scan(&mut conn, dir.path()).unwrap();
        assert_eq!(report.files_seen, 1);
        assert_eq!(report.added, 1);
        assert_eq!(report.updated, 0);
        assert!(report.errors.is_empty(), "{:?}", report.errors);

        let view = overview(&conn).unwrap();
        assert_eq!(view.files, 1);
        assert_eq!(view.movies, 1);
        assert_eq!(view.episodes, 0);
        assert_eq!(view.entries[0].title, "The Matrix");
        assert_eq!(view.entries[0].year, Some(1999));
        assert!(view.entries[0].tags.iter().any(|t| t == "1080p"));
    }

    #[test]
    fn rescan_updates_without_duplicating() {
        let dir = TempDir::new("rescan");
        touch(dir.path(), "Show.Name.1x07.HDTV.x264-LOL.mkv");

        let mut conn = db();
        let first = scan(&mut conn, dir.path()).unwrap();
        assert_eq!(first.added, 1);

        let second = scan(&mut conn, dir.path()).unwrap();
        assert_eq!(second.added, 0);
        assert_eq!(second.updated, 1);

        let view = overview(&conn).unwrap();
        assert_eq!(view.files, 1);
        assert_eq!(view.episodes, 1);
        assert_eq!(view.entries[0].season, Some(1));
        assert_eq!(view.entries[0].episode, Some(7));
    }

    #[test]
    fn two_files_become_two_entries() {
        let dir = TempDir::new("two");
        touch(dir.path(), "A.Movie.2020.1080p.mkv");
        touch(dir.path(), "A.Movie.2020.720p.mkv");

        let mut conn = db();
        let report = scan(&mut conn, dir.path()).unwrap();
        assert_eq!(report.added, 2);
        assert_eq!(overview(&conn).unwrap().files, 2);
    }

    #[test]
    fn scan_keeps_parsed_episode_fields() {
        let dir = TempDir::new("episode");
        touch(dir.path(), "Attack on Titan/Season 2/E01.mkv");

        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let view = overview(&conn).unwrap();
        assert_eq!(view.entries.len(), 1);
        let entry = &view.entries[0];
        assert_eq!(entry.title, "Attack on Titan");
        assert_eq!(entry.kind, "episode");
        assert_eq!(entry.season, Some(2));
        assert_eq!(entry.episode, Some(1));
    }

    #[test]
    fn removed_file_is_marked_missing_and_hidden() {
        let dir = TempDir::new("missing");
        let file = touch(dir.path(), "Breaking.Bad.S02E05.720p.HDTV.x264-KILLERS.mkv");

        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        fs::remove_file(&file).unwrap();

        let report = scan(&mut conn, dir.path()).unwrap();
        assert_eq!(report.files_seen, 0);
        assert_eq!(report.missing, 1);
        assert_eq!(overview(&conn).unwrap().files, 0);
    }

    #[test]
    fn rescan_clears_missing_when_file_returns() {
        let dir = TempDir::new("returns");
        let file = touch(dir.path(), "Movie.Name.2.0.2012.mkv");

        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        fs::remove_file(&file).unwrap();
        scan(&mut conn, dir.path()).unwrap();
        assert_eq!(overview(&conn).unwrap().files, 0);

        fs::write(&file, b"again").unwrap();
        let report = scan(&mut conn, dir.path()).unwrap();
        assert_eq!(report.missing, 0);
        assert_eq!(overview(&conn).unwrap().files, 1);
    }

    #[test]
    fn folder_path_has_no_verbatim_prefix() {
        let dir = TempDir::new("prefix");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();

        let view = overview(&conn).unwrap();
        assert_eq!(view.folders.len(), 1);
        assert!(!view.folders[0].path.starts_with(r"\\?\"));
        assert!(!view.folders[0].path.starts_with(r"\\?\UNC\"));
    }

    #[test]
    fn existing_verbatim_folder_rows_are_cleaned() {
        let dir = TempDir::new("clean-old");
        let mut conn = db();
        let clean = clean_path(&dir.path().canonicalize().unwrap());
        let verbatim = format!(r"\\?\{clean}");

        conn.execute(
            "INSERT INTO library_folders(path, kind) VALUES(?1, 'mixed')",
            params![verbatim],
        )
        .unwrap();

        scan(&mut conn, dir.path()).unwrap();
        let view = overview(&conn).unwrap();
        assert_eq!(view.folders.len(), 1);
        assert_eq!(view.folders[0].path, clean);
    }

    #[test]
    fn progress_is_saved_and_shown() {
        let dir = TempDir::new("progress");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        assert!(save_progress(&conn, &path, 42_000, 120_000).unwrap());
        let view = overview(&conn).unwrap();
        assert_eq!(view.entries[0].position_ms, 42_000);
        assert_eq!(view.entries[0].duration_ms, 120_000);
        assert!(!view.entries[0].watched);

        let progress = progress_for_path(&conn, &path).unwrap().unwrap();
        assert_eq!(progress.position_ms, 42_000);
    }

    #[test]
    fn nearly_finished_is_watched() {
        let dir = TempDir::new("watched");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        save_progress(&conn, &path, 119_000, 120_000).unwrap();
        let view = overview(&conn).unwrap();
        assert!(view.entries[0].watched);
    }

    #[test]
    fn progress_for_a_file_not_in_the_library_is_ignored() {
        let conn = db();
        assert!(!save_progress(&conn, r"C:\nowhere\Movie.mkv", 10, 100).unwrap());
        assert!(progress_for_path(&conn, r"C:\nowhere\Movie.mkv")
            .unwrap()
            .is_none());
    }

    #[test]
    fn zero_duration_is_not_saved() {
        let dir = TempDir::new("zero");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        assert!(!save_progress(&conn, &path, 5_000, 0).unwrap());
        assert_eq!(overview(&conn).unwrap().entries[0].position_ms, 0);
    }

    fn sample_metadata() -> ItemMetadata {
        ItemMetadata {
            provider: "anilist".to_string(),
            provider_id: "154587".to_string(),
            title: "Frieren: Beyond Journey's End".to_string(),
            year: Some(2023),
            overview: "An elf mage walks a long road.".to_string(),
            poster_url: Some(
                "https://s4.anilist.co/file/anilistcdn/media/anime/cover/medium/bx154587.jpg"
                    .to_string(),
            ),
            backdrop_url: None,
        }
    }

    #[test]
    fn metadata_links_a_show_and_appears_on_the_card() {
        let dir = TempDir::new("meta");
        touch(dir.path(), "[SubsPlease] Sousou no Frieren - 01 (1080p) [A1B2C3D4].mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        assert!(save_metadata(&conn, &path, &sample_metadata()).unwrap());
        let view = overview(&conn).unwrap();
        let entry = &view.entries[0];
        assert_eq!(entry.meta_title.as_deref(), Some("Frieren: Beyond Journey's End"));
        assert_eq!(entry.meta_year, Some(2023));
        assert_eq!(entry.meta_provider.as_deref(), Some("anilist"));
        assert!(entry
            .meta_poster
            .as_deref()
            .unwrap_or("")
            .contains("bx154587"));
        assert_eq!(entry.meta_overview.as_deref(), Some("An elf mage walks a long road."));
    }

    #[test]
    fn metadata_applies_to_the_whole_show_folder() {
        let dir = TempDir::new("series_meta");
        touch(dir.path(), "Show/Season 1/E01.mkv");
        touch(dir.path(), "Show/Season 1/E02.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        assert!(save_metadata(&conn, &path, &sample_metadata()).unwrap());
        let view = overview(&conn).unwrap();
        assert_eq!(view.entries.len(), 2);
        for entry in &view.entries {
            assert_eq!(entry.meta_title.as_deref(), Some("Frieren: Beyond Journey's End"));
            assert_eq!(entry.kind, "episode");
        }
    }

    #[test]
    fn saving_metadata_twice_updates_one_show() {
        let dir = TempDir::new("meta2");
        touch(dir.path(), "[SubsPlease] Sousou no Frieren - 01 (1080p) [A1B2C3D4].mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        save_metadata(&conn, &path, &sample_metadata()).unwrap();
        save_metadata(&conn, &path, &sample_metadata()).unwrap();
        let shows: i64 = conn
            .query_row("SELECT COUNT(*) FROM shows", [], |r| r.get(0))
            .unwrap();
        assert_eq!(shows, 1);
        assert_eq!(overview(&conn).unwrap().entries[0].meta_title.as_deref(), Some("Frieren: Beyond Journey's End"));
    }

    #[test]
    fn a_saved_local_poster_is_used_instead_of_the_web_address() {
        let dir = TempDir::new("meta_local");
        touch(dir.path(), "[SubsPlease] Sousou no Frieren - 01 (1080p) [A1B2C3D4].mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        save_metadata(&conn, &path, &sample_metadata()).unwrap();
        conn.execute(
            "UPDATE shows SET poster_local = 'C:\\MoonFros\\artwork\\abc.jpg'",
            [],
        )
        .unwrap();
        assert_eq!(
            overview(&conn).unwrap().entries[0].meta_poster.as_deref(),
            Some("C:\\MoonFros\\artwork\\abc.jpg")
        );

        // A different provider picture invalidates the old local file.
        let mut other = sample_metadata();
        other.poster_url = Some(
            "https://s4.anilist.co/file/anilistcdn/media/anime/cover/medium/bx9.jpg".to_string(),
        );
        save_metadata(&conn, &path, &other).unwrap();
        let poster = overview(&conn).unwrap().entries[0].meta_poster.clone().unwrap();
        assert!(poster.starts_with("https://"), "{poster}");
    }

    #[test]
    fn folders_report_online_state_and_missing_files() {
        let dir = TempDir::new("folder_state");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let folder = overview(&conn).unwrap().folders.remove(0);
        assert!(folder.online);
        assert_eq!(folder.files, 1);
        assert_eq!(folder.missing, 0);

        conn.execute("UPDATE file_identities SET missing = 1", [])
            .unwrap();
        let folder = overview(&conn).unwrap().folders.remove(0);
        assert_eq!(folder.files, 0);
        assert_eq!(folder.missing, 1);
    }

    #[test]
    fn removing_a_folder_removes_its_items() {
        let dir = TempDir::new("folder_remove");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = clean_string(&dir.path().display().to_string());

        assert!(remove_folder(&conn, &path).unwrap());
        assert!(!remove_folder(&conn, &path).unwrap());
        assert!(overview(&conn).unwrap().entries.is_empty());
        let items: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_items", [], |r| r.get(0))
            .unwrap();
        assert_eq!(items, 0);
    }

    #[test]
    fn cleanup_drops_missing_files_and_empty_items() {
        let dir = TempDir::new("cleanup");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        conn.execute("UPDATE file_identities SET missing = 1", [])
            .unwrap();

        let (files, items) = cleanup_missing(&conn).unwrap();
        assert_eq!(files, 1);
        assert_eq!(items, 1);
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM file_identities", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn my_list_adds_and_removes_one_item() {
        let dir = TempDir::new("list");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        assert!(toggle_list(&conn, &path).unwrap());
        let list = my_list(&conn).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "The Matrix");
        assert!(overview(&conn).unwrap().entries[0].in_list);

        assert!(!toggle_list(&conn, &path).unwrap());
        assert!(my_list(&conn).unwrap().is_empty());
    }

    #[test]
    fn ratings_belong_to_the_active_profile() {
        let dir = TempDir::new("rating");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        assert_eq!(set_rating(&conn, &path, 1).unwrap(), Some(1));
        assert_eq!(overview(&conn).unwrap().entries[0].rating, Some(1));

        let kid = crate::profiles::create(&conn, "Kid").unwrap();
        conn.execute(
            "INSERT INTO profile_folders (profile_id, folder_id) SELECT ?1, id FROM library_folders",
            params![kid.id],
        )
        .unwrap();
        assert_eq!(overview(&conn).unwrap().entries[0].rating, None);
        assert_eq!(set_rating(&conn, &path, -1).unwrap(), Some(-1));

        crate::profiles::set_active(&conn, 1).unwrap();
        assert_eq!(overview(&conn).unwrap().entries[0].rating, Some(1));
        crate::profiles::set_active(&conn, kid.id).unwrap();
        assert_eq!(overview(&conn).unwrap().entries[0].rating, Some(-1));

        assert_eq!(set_rating(&conn, &path, 0).unwrap(), None);
    }

    #[test]
    fn an_item_override_only_affects_that_file() {
        let dir = TempDir::new("item_override");
        touch(dir.path(), "Show/Season 1/E01.mkv");
        touch(dir.path(), "Show/Season 1/E02.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();
        conn.execute(
            "INSERT INTO item_metadata
                (media_item_id, title, year, overview, poster_path, standalone)
             VALUES ((SELECT media_item_id FROM file_identities WHERE absolute_path = ?1),
                     'Different Movie', 2020, 'A different film', NULL, 1)",
            params![path],
        )
        .unwrap();

        let view = overview(&conn).unwrap();
        let changed = view.entries.iter().find(|e| e.path == path).unwrap();
        let sibling = view.entries.iter().find(|e| e.path != path).unwrap();
        assert!(changed.standalone);
        assert!(changed.has_override);
        assert_eq!(changed.kind, "movie");
        assert_eq!(changed.meta_title.as_deref(), Some("Different Movie"));
        assert_eq!(sibling.kind, "episode");
        assert!(!sibling.has_override);
    }

    #[test]
    fn next_episode_follows_the_season_order() {
        let dir = TempDir::new("next_ep");
        touch(dir.path(), "[SubsPlease] Sousou no Frieren - 01 (1080p).mkv");
        touch(dir.path(), "[SubsPlease] Sousou no Frieren - 02 (1080p).mkv");
        touch(dir.path(), "[SubsPlease] Sousou no Frieren - 03 (1080p).mkv");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let entries = overview(&conn).unwrap().entries;
        let ep1 = entries.iter().find(|e| e.title.contains("Frieren") && e.episode == Some(1)).unwrap();
        let ep3 = entries.iter().find(|e| e.title.contains("Frieren") && e.episode == Some(3)).unwrap();
        let movie = entries.iter().find(|e| e.kind == "movie").unwrap();

        let next = next_episode(&conn, &ep1.path).unwrap().expect("a next episode");
        assert_eq!(next.episode, 2);
        assert!(next.path.contains("- 02"));
        assert!(next_episode(&conn, &ep3.path).unwrap().is_none());
        assert!(next_episode(&conn, &movie.path).unwrap().is_none());
    }

    #[test]
    fn quality_badges_read_size_and_tags() {
        let tags = vec!["1080p".to_string(), "HDR".to_string(), "Dual Audio".to_string()];
        assert_eq!(quality_badges(1920, 1080, &tags, 1), vec!["1080p", "HDR", "Dual Audio"]);
        assert_eq!(quality_badges(3840, 2160, &[], 2), vec!["4K", "Dual Audio"]);
        assert_eq!(quality_badges(1280, 720, &[], 1), vec!["720p"]);
        assert_eq!(
            quality_badges(0, 0, &["2160p".to_string()], 1),
            vec!["4K"]
        );
        assert!(quality_badges(0, 0, &[], 1).is_empty());
    }

    #[test]
    fn recap_groups_watch_time_by_month_and_year() {
        let dir = TempDir::new("recap");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let entry = overview(&conn).unwrap().entries[0].clone();

        let id = start_session(&conn, &entry.path).unwrap().unwrap();
        conn.execute(
            "UPDATE watch_sessions
             SET started_at = '2025-03-04 10:00:00', seconds_watched = 600
             WHERE id = ?1",
            params![id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO watch_sessions (media_item_id, started_at, seconds_watched)
             VALUES (?1, '2026-01-05 05:00:00', 120)",
            params![entry.id],
        )
        .unwrap();

        let r = recap(&conn).unwrap();
        assert_eq!(r.total_seconds, 720);
        assert_eq!(r.total_sessions, 2);
        assert_eq!(r.titles, 1);
        assert_eq!(
            r.months,
            vec![
                RecapBucket { label: "2026-01".into(), seconds: 120, sessions: 1 },
                RecapBucket { label: "2025-03".into(), seconds: 600, sessions: 1 },
            ]
        );
        assert_eq!(
            r.years,
            vec![
                RecapBucket { label: "2026".into(), seconds: 120, sessions: 1 },
                RecapBucket { label: "2025".into(), seconds: 600, sessions: 1 },
            ]
        );
    }

    #[test]
    fn history_rows_can_be_removed() {
        let dir = TempDir::new("history_remove");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        let id = start_session(&conn, &path).unwrap().unwrap();
        assert_eq!(history(&conn, 10).unwrap().len(), 1);
        assert!(remove_history(&conn, id).unwrap());
        assert!(history(&conn, 10).unwrap().is_empty());
        assert!(!remove_history(&conn, id).unwrap());
    }

    #[test]
    fn metadata_for_a_file_not_in_the_library_is_ignored() {
        let conn = db();
        assert!(!save_metadata(&conn, r"C:\nowhere\Movie.mkv", &sample_metadata()).unwrap());
        let shows: i64 = conn
            .query_row("SELECT COUNT(*) FROM shows", [], |r| r.get(0))
            .unwrap();
        assert_eq!(shows, 0);
    }

    #[test]
    fn bookmarks_are_ordered_deduped_and_per_profile() {
        let dir = TempDir::new("bookmarks");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let path = overview(&conn).unwrap().entries[0].path.clone();

        let b1 = add_bookmark(&conn, &path, 120_000, "second").unwrap();
        let b0 = add_bookmark(&conn, &path, 60_000, "first").unwrap();
        assert_eq!(b0.note, "first");
        assert_eq!(b1.position_ms, 120_000);
        let list = bookmarks(&conn, &path).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].position_ms, 60_000);
        assert_eq!(list[1].position_ms, 120_000);

        // Adding again in the same second updates the note, not the count.
        let again = add_bookmark(&conn, &path, 60_400, "updated").unwrap();
        assert_eq!(again.id, b0.id);
        assert_eq!(again.note, "updated");
        assert_eq!(bookmarks(&conn, &path).unwrap().len(), 2);

        // Another profile does not see or delete these.
        let kid = crate::profiles::create(&conn, "Kid").unwrap();
        conn.execute(
            "INSERT INTO profile_folders (profile_id, folder_id) SELECT ?1, id FROM library_folders",
            params![kid.id],
        )
        .unwrap();
        assert!(bookmarks(&conn, &path).unwrap().is_empty());
        assert!(!remove_bookmark(&conn, b0.id).unwrap());
        crate::profiles::set_active(&conn, 1).unwrap();
        assert!(remove_bookmark(&conn, b0.id).unwrap());
        assert_eq!(bookmarks(&conn, &path).unwrap().len(), 1);

        assert!(add_bookmark(&conn, &path, -5, "bad").is_err());
        assert!(add_bookmark(&conn, r"C:\nowhere\Movie.mkv", 1000, "").is_err());
        assert!(bookmarks(&conn, r"C:\nowhere\Movie.mkv").unwrap().is_empty());
    }

    #[test]
    fn recap_breaks_down_genres_people_titles_and_streaks() {
        let dir = TempDir::new("recap_extra");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        touch(dir.path(), "Shows/Severance/Season 1/Severance.S01E01.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let entries = overview(&conn).unwrap().entries;
        let movie = entries.iter().find(|e| e.kind == "movie").unwrap().clone();
        let episode = entries.iter().find(|e| e.kind == "episode").unwrap().clone();

        let movie_details = moonfros_core::TitleDetails {
            genres: vec!["Science Fiction".into(), "Action".into()],
            cast: vec!["Keanu Reeves".into()],
            directors: vec!["Lana Wachowski".into()],
            first_air_date: Some("1999-03-31".into()),
            ..Default::default()
        };
        let show_details = moonfros_core::TitleDetails {
            genres: vec!["Science Fiction".into(), "Drama".into()],
            cast: vec!["Adam Scott".into()],
            directors: vec!["Ben Stiller".into()],
            first_air_date: Some("2022-02-18".into()),
            ..Default::default()
        };
        let json = |d: &moonfros_core::TitleDetails| serde_json::to_string(d).unwrap();
        conn.execute(
            "INSERT INTO shows (title, year, provider, provider_id, details_json, enriched_at)
             VALUES ('The Matrix', 1999, 'tmdb', '603', ?1, datetime('now'))",
            params![json(&movie_details)],
        )
        .unwrap();
        let movie_show = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO shows (title, year, provider, provider_id, details_json, enriched_at)
             VALUES ('Severance', 2022, 'tmdb', '95396', ?1, datetime('now'))",
            params![json(&show_details)],
        )
        .unwrap();
        let series_show = conn.last_insert_rowid();
        conn.execute(
            "UPDATE media_items SET show_id = ?1 WHERE id = ?2",
            params![movie_show, movie.id],
        )
        .unwrap();
        conn.execute(
            "UPDATE media_items SET show_id = ?1 WHERE id = ?2",
            params![series_show, episode.id],
        )
        .unwrap();
        // Two sessions on consecutive days (Mon 5 Jan and Tue 6 Jan 2026).
        conn.execute(
            "INSERT INTO watch_sessions (profile_id, media_item_id, started_at, seconds_watched)
             VALUES (1, ?1, '2026-01-05 10:00:00', 1200), (1, ?2, '2026-01-06 11:00:00', 600),
                    (1, ?2, '2026-01-06 12:00:00', 300)",
            params![episode.id, movie.id],
        )
        .unwrap();

        let r = recap(&conn).unwrap();
        assert_eq!(r.episodes_seconds, 1200);
        assert_eq!(r.episodes_sessions, 1);
        assert_eq!(r.movies_seconds, 900);
        assert_eq!(r.movies_sessions, 2);
        assert_eq!(r.average_seconds, 700);
        assert_eq!(r.active_month.as_deref(), Some("January 2026"));
        assert_eq!(r.active_weekday.as_deref(), Some("Monday"));
        assert_eq!(r.longest_streak_days, 2);
        assert_eq!(r.top_genres[0].label, "Science Fiction");
        assert_eq!(r.top_genres[0].seconds, 2100);
        assert_eq!(r.top_cast[0].label, "Adam Scott");
        assert_eq!(r.top_directors[0].label, "Ben Stiller");
        assert_eq!(r.top_titles[0].title, "Severance");
        assert_eq!(r.top_titles[0].seconds, 1200);
        let personality = r
            .personality
            .iter()
            .map(|l| (l.label.as_str(), l.value.as_str()))
            .collect::<Vec<_>>();
        assert!(personality.contains(&("Favourite genre", "Science Fiction")));
        assert!(personality.contains(&("Most-watched category", "Episodes")));
        assert!(personality.contains(&("Favourite decade", "2020s")));
        assert!(personality.contains(&("Most-watched director", "Ben Stiller")));
        assert!(personality.contains(&("Preferred length", "Under 30 minutes")));
    }
}
