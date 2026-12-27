//! Library: scan folders with walkdir, parse each file with the
//! parser, store it in SQLite, and read it back for the browse screen.
//!
//! One media item is kept per file for now. Grouping files of the same episode
//! and metadata matching are later phases.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;
use walkdir::WalkDir;

/// Folder states shown in the Library. A disconnected drive is never treated
/// as deleted content, so these are kept apart on purpose.
pub const FOLDER_AVAILABLE: &str = "available";
pub const FOLDER_DRIVE_DISCONNECTED: &str = "drive_disconnected";
pub const FOLDER_MISSING: &str = "folder_missing";
/// The folder exists but cannot be read (permission denied, revoked Android
/// grant, or an access error from the scanner).
pub const FOLDER_INACCESSIBLE: &str = "inaccessible";

#[derive(Debug, Clone, Serialize)]
pub struct ScanReport {
    pub folder: String,
    pub files_seen: u64,
    pub added: u64,
    pub updated: u64,
    pub moved: u64,
    /// New videos held for review by a change scan (never set by a full scan).
    pub discovered: u64,
    pub missing: u64,
    pub errors: Vec<String>,
    /// Non-fatal notice from the scan (for example, Android folder access was
    /// revoked and shared storage was used instead).
    pub warning: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FolderInfo {
    pub id: i64,
    pub path: String,
    pub files: i64,
    pub missing: i64,
    pub online: bool,
    /// `available`, `drive_disconnected` or `folder_missing`.
    pub status: String,
    pub last_checked_at: Option<String>,
}

/// One folder's result from a change scan.
#[derive(Debug, Clone, Serialize)]
pub struct FolderScanResult {
    pub folder_id: i64,
    pub path: String,
    pub status: String,
    pub files_seen: u64,
    pub added: u64,
    pub updated: u64,
    pub moved: u64,
    pub discovered: u64,
    pub missing: u64,
    pub errors: Vec<String>,
    pub message: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReconcileReport {
    pub folders: Vec<FolderScanResult>,
    pub scanned: u64,
    pub skipped_offline: u64,
    pub added: u64,
    pub moved: u64,
    pub discovered: u64,
    pub missing: u64,
    pub duration_ms: u64,
}

/// A new file found by a change scan, waiting for the user to add it.
#[derive(Debug, Clone, Serialize)]
pub struct PendingFile {
    pub id: i64,
    pub folder_id: i64,
    pub folder: String,
    pub path: String,
    pub relative_path: String,
    pub title: String,
    pub size_bytes: i64,
    pub discovered_at: String,
}

/// A registered file that is not on disk while its folder is available.
#[derive(Debug, Clone, Serialize)]
pub struct MissingFile {
    pub file_id: i64,
    pub media_item_id: i64,
    pub folder_id: i64,
    pub folder: String,
    pub folder_status: String,
    pub title: String,
    pub path: String,
    pub relative_path: String,
    pub size_bytes: i64,
    pub last_seen_at: String,
    pub ignored: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MaintenanceInfo {
    pub pending: Vec<PendingFile>,
    pub missing: Vec<MissingFile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckResult {
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AcceptReport {
    pub added: u64,
    pub pending: i64,
}

/// One video file reported by the Android folder scan. `uri` is the content
/// URI the player opens and `relative` is the display path inside the picked
/// folder.
#[cfg(mobile)]
#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct MobileFile {
    pub uri: String,
    pub relative: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub mtime: i64,
}

/// Result of the Android folder scan: the merged, de-duplicated video files
/// plus an optional notice when the SAF grant was revoked or restricted.
#[cfg(mobile)]
#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct AndroidScan {
    #[serde(default)]
    pub files: Vec<MobileFile>,
    #[serde(default)]
    pub warning: Option<String>,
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

pub(crate) fn series_identity(folder: &str, relative: &str, parsed_title: &str) -> (String, String) {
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

/// The drive or share root a folder path lives on (`C:\` or `\\server\share\`).
pub fn folder_root(path: &str) -> Option<String> {
    let norm = path.replace('/', "\\");
    if let Some(rest) = norm.strip_prefix(r"\\") {
        let mut parts = rest.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        if server.is_empty() || share.is_empty() {
            return None;
        }
        return Some(format!(r"\\{}\{}\", server, share));
    }
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && (bytes[0] as char).is_ascii_alphabetic() {
        return Some(format!("{}:\\", &norm[..1]));
    }
    None
}

/// Classifies a library folder without touching the database. A phone folder
/// (content URI) is always reachable while it is registered; the folder scan
/// itself reports a revoked permission.
pub fn classify_folder(path: &str) -> &'static str {
    if path.starts_with("content://") {
        return FOLDER_AVAILABLE;
    }
    let p = Path::new(path);
    if p.is_dir() {
        return FOLDER_AVAILABLE;
    }
    if let Some(root) = folder_root(path) {
        if !Path::new(&root).exists() {
            return FOLDER_DRIVE_DISCONNECTED;
        }
    }
    FOLDER_MISSING
}

pub fn status_message(status: &str, path: &str) -> String {
    match status {
        FOLDER_DRIVE_DISCONNECTED => format!(
            "Drive Disconnected: the drive for {path} is not connected. Its files stay in your library."
        ),
        FOLDER_MISSING => format!(
            "Folder Missing: {path} cannot be found. Its files stay in your library."
        ),
        FOLDER_INACCESSIBLE => format!(
            "Folder Inaccessible: access to {path} was denied. Pick the folder again to restore access. Its files stay in your library."
        ),
        _ => String::new(),
    }
}

fn update_folder_status(conn: &Connection, path: &str, status: &str) -> Result<(), String> {
    let trimmed = path.trim_end_matches(['\\', '/']);
    conn.execute(
        "UPDATE library_folders SET last_status = ?1, last_checked_at = datetime('now')
         WHERE path = ?2 OR path = ?3",
        params![status, path, trimmed],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn touch_volume(tx: &Transaction, folder_id: i64, path: &str) -> Result<(), String> {
    let Some(mount) = folder_root(path) else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO volumes(mount_path, last_seen_at) VALUES(?1, datetime('now'))
         ON CONFLICT(mount_path) DO UPDATE SET last_seen_at = datetime('now')",
        params![mount],
    )
    .map_err(|e| e.to_string())?;
    let volume_id: i64 = tx
        .query_row(
            "SELECT id FROM volumes WHERE mount_path = ?1",
            params![mount],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE library_folders SET volume_id = ?1 WHERE id = ?2",
        params![volume_id, folder_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// One physical video file as seen on disk (or through a phone content URI).
#[derive(Debug, Clone)]
struct SeenFile {
    absolute: String,
    relative: String,
    size: i64,
    mtime: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanMode {
    /// Add every new video straight away (adding/rescanning a folder).
    Full,
    /// Stage new videos in `pending_files` for review; move matching files and
    /// flag missing ones.
    Review,
    /// Only refresh the folder status; never walk the folder or change files.
    StatusOnly,
}

#[derive(Debug, Default)]
struct ScanCounts {
    files_seen: u64,
    added: u64,
    updated: u64,
    moved: u64,
    discovered: u64,
    missing: u64,
}

struct ExistingFile {
    file_id: i64,
    media_id: i64,
    absolute: String,
    relative: String,
    size: i64,
    mtime: i64,
    missing: bool,
}

fn file_name_of(relative: &str) -> &str {
    relative.rsplit(['/', '\\']).next().unwrap_or(relative)
}

fn title_for_relative(relative: &str) -> String {
    let path: std::path::PathBuf = relative
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let parsed = moonfros_core::parse_path(&path);
    if parsed.title.is_empty() {
        parsed.file_name.clone()
    } else {
        parsed.title.clone()
    }
}

/// Writes the parser result for a relinked or updated file.
fn touch_media(tx: &Connection, media_id: i64, relative: &str) -> Result<(), String> {
    let path: std::path::PathBuf = relative
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let parsed = moonfros_core::parse_path(&path);
    let title = if parsed.title.is_empty() {
        parsed.file_name.clone()
    } else {
        parsed.title.clone()
    };
    tx.execute(
        "UPDATE media_items
         SET kind = ?1, parsed_title = ?2, parsed_year = ?3, season = ?4,
             episode = ?5, absolute_number = ?6, title = ?7,
             updated_at = datetime('now')
         WHERE id = ?8",
        params![
            parsed.kind.as_str(),
            title,
            parsed.year.map(i64::from),
            parsed.season.map(i64::from),
            parsed.episode.map(i64::from),
            parsed.absolute_episode.map(i64::from),
            title,
            media_id
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// True when a path, relative display path or content URI names a video file.
pub(crate) fn is_video_file(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    // Prefer the relative/display path when a content URI hides the file name.
    if moonfros_core::parser::is_video_path(Path::new(trimmed)) {
        return true;
    }
    if let Some((_, relative)) = trimmed.split_once("/document/") {
        let decoded = relative.replace("%3A", ":").replace("%2F", "/");
        return moonfros_core::parser::is_video_path(Path::new(&decoded));
    }
    false
}

/// Removes non-video rows that older builds let into the library through
/// pending acceptance, relocation or scans. Media files are never touched.
pub(crate) fn purge_non_video(conn: &Connection) -> Result<u64, String> {
    let mut removed = 0u64;
    let pending: Vec<(i64, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, absolute_path, relative_path FROM pending_files")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    for (id, absolute, relative) in pending {
        if !is_video_file(&relative) && !is_video_file(&absolute) {
            removed += conn
                .execute("DELETE FROM pending_files WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())? as u64;
        }
    }
    let items: Vec<(i64, String, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT mi.id, fi.absolute_path, fi.relative_path
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    for (id, absolute, relative) in items {
        if !is_video_file(&relative) && !is_video_file(&absolute) {
            removed += conn
                .execute("DELETE FROM media_items WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())? as u64;
        }
    }
    if removed > 0 {
        let _ = conn.execute(
            "DELETE FROM shows WHERE id NOT IN (SELECT show_id FROM media_items WHERE show_id IS NOT NULL)",
            [],
        );
    }
    Ok(removed)
}

/// Refreshes persisted status for filesystem folders (never content URIs,
/// whose access is only known by actually scanning them). Returns the number
/// of folders whose status changed.
pub(crate) fn refresh_folder_statuses(conn: &Connection) -> Result<u64, String> {
    let folders: Vec<(i64, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, path, last_status FROM library_folders")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let mut changed = 0u64;
    for (id, path, previous) in folders {
        if path.starts_with("content://") {
            continue;
        }
        let current = classify_folder(&path);
        if current != previous {
            conn.execute(
                "UPDATE library_folders
                 SET last_status = ?1, last_checked_at = datetime('now')
                 WHERE id = ?2",
                params![current, id],
            )
            .map_err(|e| e.to_string())?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Clears the persisted alert baseline for a freshly scanned or relocated
/// folder so the next real transition is announced instead of the scan itself.
fn mark_folder_checked(conn: &Connection, folder_id: i64, status: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE library_folders
         SET last_status = ?1, notified_status = ?1, last_checked_at = datetime('now')
         WHERE id = ?2",
        params![status, folder_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A one-time library announcement for a real folder state transition.
#[derive(Debug, Clone, Serialize)]
pub struct LibraryNotice {
    pub folder_id: i64,
    pub path: String,
    pub previous: Option<String>,
    pub status: String,
    /// `offline`, `online` or `missing`.
    pub kind: String,
    pub message: String,
}

/// Persists the observed status of a folder and returns a notice exactly once
/// per real transition. The first observation only sets the baseline, and
/// `notified_status` survives restarts so the same issue is never announced
/// again.
pub(crate) fn set_folder_status(
    conn: &Connection,
    folder_id: i64,
    status: &str,
) -> Result<Option<LibraryNotice>, String> {
    let row: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT path, last_status, notified_status FROM library_folders WHERE id = ?1",
            params![folder_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((path, _last, notified)) = row else {
        return Ok(None);
    };
    conn.execute(
        "UPDATE library_folders
         SET last_status = ?1, last_checked_at = datetime('now')
         WHERE id = ?2",
        params![status, folder_id],
    )
    .map_err(|e| e.to_string())?;
    match notified {
        None => {
            conn.execute(
                "UPDATE library_folders SET notified_status = ?1 WHERE id = ?2",
                params![status, folder_id],
            )
            .map_err(|e| e.to_string())?;
            Ok(None)
        }
        Some(previous) if previous == status => Ok(None),
        Some(previous) => {
            conn.execute(
                "UPDATE library_folders SET notified_status = ?1 WHERE id = ?2",
                params![status, folder_id],
            )
            .map_err(|e| e.to_string())?;
            let online = status == FOLDER_AVAILABLE;
            let kind = if online { "online" } else { "offline" };
            let message = if online {
                format!("Folder is available again: {path}")
            } else {
                status_message(status, &path)
            };
            Ok(Some(LibraryNotice {
                folder_id,
                path,
                previous: Some(previous),
                status: status.to_string(),
                kind: kind.to_string(),
                message,
            }))
        }
    }
}

/// Announces newly missing files once per transition and resets once every
/// file is back.
fn refresh_missing_notice(
    conn: &Connection,
    folder_id: i64,
    path: &str,
) -> Result<Option<LibraryNotice>, String> {
    let missing = missing_count(conn, folder_id)?;
    let previous: i64 = conn
        .query_row(
            "SELECT notified_missing FROM library_folders WHERE id = ?1",
            params![folder_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    if missing > 0 && previous == 0 {
        conn.execute(
            "UPDATE library_folders SET notified_missing = 1 WHERE id = ?1",
            params![folder_id],
        )
        .map_err(|e| e.to_string())?;
        return Ok(Some(LibraryNotice {
            folder_id,
            path: path.to_string(),
            previous: Some(FOLDER_AVAILABLE.to_string()),
            status: FOLDER_MISSING.to_string(),
            kind: "missing".to_string(),
            message: format!(
                "Files Missing: {missing} registered file(s) in {path} could not be found. Use Library maintenance to review them."
            ),
        }));
    }
    if missing == 0 && previous != 0 {
        conn.execute(
            "UPDATE library_folders SET notified_missing = 0 WHERE id = ?1",
            params![folder_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(None)
}

pub(crate) fn emit_library_notice(app: Option<&tauri::AppHandle>, notice: Option<LibraryNotice>) {
    if let (Some(app), Some(notice)) = (app, notice) {
        use tauri::Emitter;
        let _ = app.emit("library-notice", &notice);
    }
}

/// Older rows stored the Windows verbatim prefix (`\\?\C:\...`). Clean them so
/// a moved or renamed file still matches its old row. Collisions are left alone.
fn clean_file_paths(tx: &Transaction) -> Result<(), String> {
    let rows: Vec<(i64, String)> = {
        let mut stmt = tx
            .prepare("SELECT id, absolute_path FROM file_identities")
            .map_err(|e| e.to_string())?;
        let iter = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        iter.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    for (id, existing) in rows {
        let cleaned = clean_string(&existing);
        if cleaned != existing {
            tx.execute(
                "UPDATE OR IGNORE file_identities SET absolute_path = ?1 WHERE id = ?2",
                params![cleaned, id],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// The heart of scanning: compares what is on disk (`seen`) with the rows of a
/// folder. Present files are refreshed, moved/renamed files keep their item
/// (so metadata, progress, ratings and bookmarks survive), new files are either
/// added or held for review, and vanished files are only marked missing.
fn reconcile_seen(
    tx: &Transaction,
    folder_id: i64,
    seen: &[SeenFile],
    mode: ScanMode,
) -> Result<ScanCounts, String> {
    clean_file_paths(tx)?;
    let mut counts = ScanCounts::default();
    let mut seen_map: HashMap<&str, &SeenFile> = HashMap::new();
    for file in seen {
        // Never let a non-video file into the library through any path.
        if !is_video_file(&file.relative) && !is_video_file(&file.absolute) {
            continue;
        }
        seen_map.entry(file.absolute.as_str()).or_insert(file);
    }
    counts.files_seen = seen_map.len() as u64;

    // Files the user relinked to a location outside this folder are checked
    // individually (Check Again) and never judged by this folder's walk.
    let folder_root_path: Option<String> = tx
        .query_row(
            "SELECT path FROM library_folders WHERE id = ?1",
            params![folder_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let scope = folder_root_path.as_deref().and_then(|p| {
        if p.starts_with("content://") {
            None
        } else {
            let base = clean_string(p);
            let trimmed = base.trim_end_matches(['\\', '/']).to_string();
            Some(format!("{}{}", trimmed.to_lowercase(), std::path::MAIN_SEPARATOR))
        }
    });
    let in_scope = |abs: &str| match &scope {
        Some(prefix) => abs.to_lowercase().starts_with(prefix.as_str()),
        None => true,
    };

    let existing: Vec<ExistingFile> = {
        let mut stmt = tx
            .prepare(
                "SELECT fi.id, fi.media_item_id, fi.absolute_path, fi.relative_path,
                        fi.size_bytes, fi.mtime_unix, fi.missing
                 FROM file_identities fi
                 JOIN media_items mi ON mi.id = fi.media_item_id
                 WHERE mi.library_folder_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![folder_id], |r| {
                Ok(ExistingFile {
                    file_id: r.get(0)?,
                    media_id: r.get(1)?,
                    absolute: r.get(2)?,
                    relative: r.get(3)?,
                    size: r.get(4)?,
                    mtime: r.get(5)?,
                    missing: r.get::<_, i64>(6)? != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        let all: Vec<ExistingFile> = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        all.into_iter().filter(|row| in_scope(&row.absolute)).collect()
    };
    let existing_by_abs: HashMap<&str, usize> = existing
        .iter()
        .enumerate()
        .map(|(i, row)| (row.absolute.as_str(), i))
        .collect();

    // 1. Files that are still there: refresh changed rows (or every row on a full scan).
    for row in &existing {
        let Some(s) = seen_map.get(row.absolute.as_str()) else {
            continue;
        };
        let changed =
            row.missing || row.size != s.size || row.mtime != s.mtime || row.relative != s.relative;
        if mode == ScanMode::Full || changed {
            touch_media(tx, row.media_id, &s.relative)?;
            tx.execute(
                "UPDATE file_identities
                 SET relative_path = ?1, size_bytes = ?2, mtime_unix = ?3,
                     missing = 0, missing_ignored = 0, last_seen_at = datetime('now')
                 WHERE id = ?4",
                params![s.relative, s.size, s.mtime, row.file_id],
            )
            .map_err(|e| e.to_string())?;
            counts.updated += 1;
        }
    }

    // 2. New paths: first try to match a vanished row of the same size (a move
    //    or rename), otherwise add the file or stage it for review.
    let stale: Vec<usize> = existing
        .iter()
        .enumerate()
        .filter(|(_, row)| !seen_map.contains_key(row.absolute.as_str()))
        .map(|(i, _)| i)
        .collect();
    let mut reassigned: HashSet<usize> = HashSet::new();
    for s in seen_map.values() {
        if existing_by_abs.contains_key(s.absolute.as_str()) {
            continue;
        }
        let mut best: Option<(usize, i32)> = None;
        for &idx in &stale {
            if reassigned.contains(&idx) {
                continue;
            }
            let row = &existing[idx];
            if row.size != s.size || row.size <= 0 {
                continue;
            }
            let same_name = file_name_of(&row.relative).eq_ignore_ascii_case(file_name_of(&s.relative));
            let dt = (row.mtime - s.mtime).abs();
            let score = if same_name { 2 } else { 0 }
                + if dt == 0 {
                    2
                } else if dt <= 2 {
                    1
                } else {
                    0
                };
            if score < 2 {
                continue;
            }
            if best.map(|(_, b)| score > b).unwrap_or(true) {
                best = Some((idx, score));
            }
        }
        if let Some((idx, _)) = best {
            let row = &existing[idx];
            let moved = tx.execute(
                "UPDATE file_identities
                 SET absolute_path = ?1, relative_path = ?2, size_bytes = ?3, mtime_unix = ?4,
                     missing = 0, missing_ignored = 0, last_seen_at = datetime('now')
                 WHERE id = ?5",
                params![s.absolute, s.relative, s.size, s.mtime, row.file_id],
            );
            match moved {
                Ok(_) => {
                    touch_media(tx, row.media_id, &s.relative)?;
                    reassigned.insert(idx);
                    counts.moved += 1;
                    continue;
                }
                Err(e) => {
                    // Path already taken by another row: treat as a new file.
                    tracing::debug!(error = %e, "move match could not be relinked");
                }
            }
        }
        match mode {
            ScanMode::Review => {
                let inserted = tx
                    .execute(
                        "INSERT OR IGNORE INTO pending_files
                            (folder_id, absolute_path, relative_path, size_bytes, mtime_unix)
                         VALUES(?1, ?2, ?3, ?4, ?5)",
                        params![folder_id, s.absolute, s.relative, s.size, s.mtime],
                    )
                    .map_err(|e| e.to_string())?;
                if inserted > 0 {
                    counts.discovered += 1;
                }
            }
            ScanMode::Full => {
                if upsert_file(tx, folder_id, &s.absolute, &s.relative, s.size, s.mtime)? {
                    counts.added += 1;
                } else {
                    counts.updated += 1;
                }
            }
            ScanMode::StatusOnly => unreachable!("status-only checks never reconcile files"),
        }
    }

    // 3. Rows that are no longer on disk are marked missing, never deleted. A
    //    drive or folder that is offline never reaches this function.
    for &idx in &stale {
        if reassigned.contains(&idx) {
            continue;
        }
        let row = &existing[idx];
        if !row.missing {
            tx.execute(
                "UPDATE file_identities SET missing = 1, missing_ignored = 0 WHERE id = ?1",
                params![row.file_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }

    // 4. Pending rows that vanished, or already joined the library, are dropped.
    let pending: Vec<(i64, String, String)> = {
        let mut stmt = tx
            .prepare("SELECT id, absolute_path, relative_path FROM pending_files WHERE folder_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![folder_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    for (id, absolute, relative) in pending {
        let still_new = seen_map.contains_key(absolute.as_str());
        let in_library: Option<i64> = tx
            .query_row(
                "SELECT id FROM file_identities WHERE absolute_path = ?1",
                params![absolute],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let video = is_video_file(&relative) || is_video_file(&absolute);
        if !still_new || in_library.is_some() || !video {
            tx.execute("DELETE FROM pending_files WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())?;
        }
    }

    counts.missing = missing_count(tx, folder_id)?;
    Ok(counts)
}

/// Walks `root`, parses every video file, and upserts it into the database.
pub(crate) fn scan(conn: &mut Connection, root: &Path) -> Result<ScanReport, String> {
    let started = Instant::now();
    let input_path = clean_string(&root.display().to_string());
    let status = classify_folder(&input_path);
    if status != FOLDER_AVAILABLE {
        let _ = update_folder_status(conn, &input_path, status);
        return Err(status_message(status, &input_path));
    }
    let canonical = root
        .canonicalize()
        .map_err(|e| format!("could not resolve {}: {e}", root.display()))?;
    let folder_path = clean_path(&canonical);
    let resolved = classify_folder(&folder_path);
    if resolved != FOLDER_AVAILABLE {
        let _ = update_folder_status(conn, &folder_path, resolved);
        return Err(status_message(resolved, &folder_path));
    }

    let mut errors: Vec<String> = Vec::new();
    let seen = collect_seen(Path::new(&folder_path), &mut errors)?;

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
    touch_volume(&tx, folder_id, &folder_path)?;
    tx.execute(
        "UPDATE library_folders SET last_scan_at = datetime('now') WHERE id = ?1",
        params![folder_id],
    )
    .map_err(|e| e.to_string())?;

    let counts = reconcile_seen(&tx, folder_id, &seen, ScanMode::Full)?;
    tx.commit().map_err(|e| e.to_string())?;
    mark_folder_checked(conn, folder_id, FOLDER_AVAILABLE)?;

    Ok(ScanReport {
        folder: folder_path,
        files_seen: counts.files_seen,
        added: counts.added,
        updated: counts.updated,
        moved: counts.moved,
        discovered: 0,
        missing: counts.missing,
        errors,
        warning: None,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// Directory names never walked while scanning for videos: Recycle Bin,
/// Windows/system folders, application data, caches and temp/work folders.
fn is_ignored_dir_name(name: &std::ffi::OsStr) -> bool {
    let lower = name.to_string_lossy().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "$recycle.bin"
            | "recycler"
            | "system volume information"
            | "$windows.~bt"
            | "$windows.~ws"
            | "windows"
            | "windowsapps"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "appdata"
            | "temp"
            | "tmp"
            | "node_modules"
            | ".git"
    )
}

/// Lists the video files under `root`. An unreadable root is an error, never an
/// empty folder, so files are not marked missing when a share is unreachable.
fn collect_seen(root: &Path, errors: &mut Vec<String>) -> Result<Vec<SeenFile>, String> {
    std::fs::read_dir(root).map_err(|e| format!("could not open {}: {e}", root.display()))?;
    let mut seen = Vec::new();
    let walker = WalkDir::new(root).follow_links(false).into_iter().filter_entry(|entry| {
        entry.depth() == 0
            || !entry.file_type().is_dir()
            || !is_ignored_dir_name(entry.file_name())
    });
    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                if errors.len() < 20 {
                    errors.push(e.to_string());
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
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(e) => {
                if errors.len() < 20 {
                    errors.push(format!("{}: {e}", path.display()));
                }
                continue;
            }
        };
        let relative = path
            .strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string();
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        seen.push(SeenFile {
            absolute: clean_string(&path.display().to_string()),
            relative,
            size: meta.len() as i64,
            mtime,
        });
    }
    Ok(seen)
}

/// Incremental check of one registered folder. Never touches files when the
/// drive or folder is offline; new videos are only staged for review.
pub(crate) fn reconcile_folder(
    conn: &mut Connection,
    folder_id: i64,
    path: &str,
    mode: ScanMode,
    app: Option<&tauri::AppHandle>,
) -> Result<FolderScanResult, String> {
    let started = Instant::now();
    let status = classify_folder(path);
    if mode == ScanMode::StatusOnly || status != FOLDER_AVAILABLE {
        if status == FOLDER_AVAILABLE {
            // StatusOnly on an available folder refreshes the timestamp without
            // announcing anything (baseline stays as it was).
            conn.execute(
                "UPDATE library_folders
                 SET last_status = ?1, last_checked_at = datetime('now')
                 WHERE id = ?2",
                params![status, folder_id],
            )
            .map_err(|e| e.to_string())?;
        } else {
            emit_library_notice(app, set_folder_status(conn, folder_id, status)?);
        }
        return Ok(FolderScanResult {
            folder_id,
            path: path.to_string(),
            status: status.to_string(),
            files_seen: 0,
            added: 0,
            updated: 0,
            moved: 0,
            discovered: 0,
            missing: if status == FOLDER_AVAILABLE {
                missing_count(conn, folder_id)?
            } else {
                0
            },
            errors: Vec::new(),
            message: if status == FOLDER_AVAILABLE {
                None
            } else {
                Some(status_message(status, path))
            },
            duration_ms: started.elapsed().as_millis() as u64,
        });
    }

    let mut errors: Vec<String> = Vec::new();
    // Only the Android scan path below ever sets a notice.
    #[cfg_attr(not(mobile), allow(unused_mut))]
    let mut notice: Option<String> = None;
    let seen: Vec<SeenFile>;

    if path.starts_with("content://") {
        #[cfg(mobile)]
        {
            let _ = app;
            match android_seen(app_or_err(app)?, path) {
                Ok((files, warning)) => {
                    seen = files;
                    notice = warning;
                }
                Err(e) => {
                    emit_library_notice(
                        app,
                        set_folder_status(conn, folder_id, FOLDER_INACCESSIBLE)?,
                    );
                    return Ok(FolderScanResult {
                        folder_id,
                        path: path.to_string(),
                        status: FOLDER_INACCESSIBLE.to_string(),
                        files_seen: 0,
                        added: 0,
                        updated: 0,
                        moved: 0,
                        discovered: 0,
                        missing: 0,
                        errors: Vec::new(),
                        message: Some(format!(
                            "Folder access is not available ({e}). Pick the folder again or add a different folder."
                        )),
                        duration_ms: started.elapsed().as_millis() as u64,
                    });
                }
            }
        }
        #[cfg(not(mobile))]
        {
            let _ = app;
            return Err("Android folders can only be scanned on a phone.".to_string());
        }
    } else {
        let _ = app;
        match collect_seen(Path::new(path), &mut errors) {
            Ok(files) => seen = files,
            Err(e) => {
                // Keep the files registered: an unreadable folder is not a deletion.
                // The folder itself exists, so this is an access problem rather
                // than a missing folder; either way the files stay untouched.
                let unreadable_status = if Path::new(path).exists() {
                    FOLDER_INACCESSIBLE
                } else {
                    FOLDER_MISSING
                };
                emit_library_notice(app, set_folder_status(conn, folder_id, unreadable_status)?);
                return Ok(FolderScanResult {
                    folder_id,
                    path: path.to_string(),
                    status: unreadable_status.to_string(),
                    files_seen: 0,
                    added: 0,
                    updated: 0,
                    moved: 0,
                    discovered: 0,
                    missing: 0,
                    errors: Vec::new(),
                    message: Some(format!("{e}. Files were left untouched.")),
                    duration_ms: started.elapsed().as_millis() as u64,
                });
            }
        }
    }

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    touch_volume(&tx, folder_id, path)?;
    tx.execute(
        "UPDATE library_folders
         SET last_scan_at = CASE WHEN ?1 = 'full' THEN datetime('now') ELSE last_scan_at END
         WHERE id = ?2",
        params![
            if mode == ScanMode::Full { "full" } else { "review" },
            folder_id
        ],
    )
    .map_err(|e| e.to_string())?;
    let counts = reconcile_seen(&tx, folder_id, &seen, mode)?;
    tx.commit().map_err(|e| e.to_string())?;
    emit_library_notice(app, set_folder_status(conn, folder_id, FOLDER_AVAILABLE)?);
    emit_library_notice(app, refresh_missing_notice(conn, folder_id, path)?);

    Ok(FolderScanResult {
        folder_id,
        path: path.to_string(),
        status: FOLDER_AVAILABLE.to_string(),
        files_seen: counts.files_seen,
        added: counts.added,
        updated: counts.updated,
        moved: counts.moved,
        discovered: counts.discovered,
        missing: counts.missing,
        errors,
        message: notice,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

#[cfg(mobile)]
fn app_or_err(app: Option<&tauri::AppHandle>) -> Result<&tauri::AppHandle, String> {
    app.ok_or_else(|| "no app handle for the folder scan".to_string())
}

#[cfg(mobile)]
fn android_seen(
    app: &tauri::AppHandle,
    tree_uri: &str,
) -> Result<(Vec<SeenFile>, Option<String>), String> {
    let scan = scan_android_files(app, tree_uri)?;
    Ok((
        scan.files
            .into_iter()
            .filter(|f| is_video_file(&f.relative) || is_video_file(&f.uri))
            .map(|f| SeenFile {
                absolute: f.uri,
                relative: f.relative.replace('\\', "/"),
                size: f.size,
                mtime: f.mtime,
            })
            .collect(),
        scan.warning,
    ))
}

fn reconcile_folders(
    conn: &mut Connection,
    targets: &[(i64, String)],
    mode: ScanMode,
    app: Option<&tauri::AppHandle>,
) -> ReconcileReport {
    let started = Instant::now();
    let mut folders = Vec::new();
    let mut report = ReconcileReport {
        folders: Vec::new(),
        scanned: 0,
        skipped_offline: 0,
        added: 0,
        moved: 0,
        discovered: 0,
        missing: 0,
        duration_ms: 0,
    };
    for (folder_id, path) in targets {
        let result = match reconcile_folder(conn, *folder_id, path, mode, app) {
            Ok(r) => r,
            Err(e) => FolderScanResult {
                folder_id: *folder_id,
                path: path.clone(),
                status: classify_folder(path).to_string(),
                files_seen: 0,
                added: 0,
                updated: 0,
                moved: 0,
                discovered: 0,
                missing: 0,
                errors: Vec::new(),
                message: Some(e),
                duration_ms: 0,
            },
        };
        if result.status == FOLDER_AVAILABLE && result.message.is_none() {
            report.scanned += 1;
        } else {
            report.skipped_offline += 1;
        }
        report.added += result.added;
        report.moved += result.moved;
        report.discovered += result.discovered;
        report.missing += result.missing;
        folders.push(result);
    }
    report.folders = folders;
    report.duration_ms = started.elapsed().as_millis() as u64;
    report
}

fn profile_folder_targets(conn: &Connection, profile_id: i64) -> Result<Vec<(i64, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT lf.id, lf.path FROM library_folders lf
             JOIN profile_folders pf ON pf.folder_id = lf.id AND pf.profile_id = ?1
             ORDER BY lf.path COLLATE NOCASE",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![profile_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
}

/// Background folder monitor. Cheap status checks run every 45 seconds; a full
/// incremental pass runs at startup, every 10 minutes, and immediately when a
/// folder comes back online. It only uses its own database connection, so it
/// never blocks the UI or playback, and it announces changes with an event.
pub(crate) fn start_monitor(app: tauri::AppHandle) {
    use tauri::Emitter;

    let spawned = std::thread::Builder::new()
        .name("moonfros-library-monitor".to_string())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(6));
            let mut last_deep: Option<Instant> = None;
            loop {
                let db_path = crate::app_paths::database_path();
                let outcome = (|| -> Result<(), String> {
                    let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
                    let targets: Vec<(i64, String)> = {
                        let mut stmt = conn
                            .prepare("SELECT id, path FROM library_folders ORDER BY id")
                            .map_err(|e| e.to_string())?;
                        let rows = stmt
                            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                            .map_err(|e| e.to_string())?;
                        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
                    };
                    if targets.is_empty() {
                        return Ok(());
                    }
                    // 1. Cheap status check: did a drive/folder go away or come back?
                    //    Android folders are content URIs whose access can only be
                    //    judged by the scanner, so leave their status to step 2.
                    //    Transitions are persisted (notified_status) so each real
                    //    change is announced once, even across restarts.
                    let mut status_changed = false;
                    let mut came_online = false;
                    for (id, path) in &targets {
                        if path.starts_with("content://") {
                            continue;
                        }
                        let status = classify_folder(path);
                        if let Some(notice) = set_folder_status(&conn, *id, status)? {
                            let _ = app.emit("library-notice", &notice);
                            status_changed = true;
                            if status == FOLDER_AVAILABLE {
                                came_online = true;
                            }
                        }
                    }
                    // 2. Incremental pass: startup, every 10 minutes, or right
                    //    after a folder came back online (so its files refresh).
                    let due = last_deep
                        .map(|t| t.elapsed() >= Duration::from_secs(600))
                        .unwrap_or(true)
                        || came_online;
                    if due {
                        last_deep = Some(Instant::now());
                        let report =
                            reconcile_folders(&mut conn, &targets, ScanMode::Review, Some(&app));
                        let _ = app.emit("library-changed", &report);
                    } else if status_changed {
                        let _ = app.emit("library-changed", ());
                    }
                    Ok(())
                })();
                if let Err(e) = outcome {
                    tracing::debug!(error = %e, "library monitor pass skipped");
                }
                std::thread::sleep(Duration::from_secs(45));
            }
        });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "could not start the library monitor");
    }
}

fn missing_count(conn: &Connection, folder_id: i64) -> Result<u64, String> {
    let count = conn
        .query_row(
            "SELECT COUNT(*) FROM file_identities fi
             JOIN media_items mi ON mi.id = fi.media_item_id
             WHERE mi.library_folder_id = ?1 AND fi.missing = 1 AND fi.missing_ignored = 0",
            params![folder_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0);
    Ok(count as u64)
}

/// Android scan: `tree_uri` is the folder the user picked with the system
/// picker and each file carries its content URI, display path, size and
/// modified time from the plugin. The rows go into the same tables as a
/// desktop scan, so the rest of the app does not know the difference.
#[cfg(mobile)]
fn scan_android(
    conn: &mut Connection,
    tree_uri: &str,
    files: &[MobileFile],
    warning: Option<String>,
) -> Result<ScanReport, String> {
    let started = Instant::now();
    let folder_path = tree_uri.to_string();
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
    let profile = crate::profiles::active_id(&tx)?;
    tx.execute(
        "INSERT OR IGNORE INTO profile_folders (profile_id, folder_id) VALUES (?1, ?2)",
        params![profile, folder_id],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE library_folders SET last_scan_at = datetime('now') WHERE id = ?1",
        params![folder_id],
    )
    .map_err(|e| e.to_string())?;

    let seen: Vec<SeenFile> = files
        .iter()
        .filter(|f| is_video_file(&f.relative) || is_video_file(&f.uri))
        .map(|f| SeenFile {
            absolute: f.uri.clone(),
            relative: f.relative.replace('\\', "/"),
            size: f.size,
            mtime: f.mtime,
        })
        .collect();
    let counts = reconcile_seen(&tx, folder_id, &seen, ScanMode::Full)?;
    tx.commit().map_err(|e| e.to_string())?;
    let _ = set_folder_status(conn, folder_id, FOLDER_AVAILABLE);
    let _ = refresh_missing_notice(conn, folder_id, &folder_path);
    Ok(ScanReport {
        folder: folder_path,
        files_seen: counts.files_seen,
        added: counts.added,
        updated: counts.updated,
        moved: counts.moved,
        discovered: 0,
        missing: counts.missing,
        errors: Vec::new(),
        warning,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// Runs the plugin's folder scan for a content URI on a worker thread.
#[cfg(mobile)]
fn scan_android_files(app: &tauri::AppHandle, tree_uri: &str) -> Result<AndroidScan, String> {
    let value = crate::mobile_media::call_blocking(
        app,
        "scanFolder",
        serde_json::json!({ "uri": tree_uri }),
    )?;
    serde_json::from_value(value).map_err(|e| format!("bad folder scan result: {e}"))
}

/// Returns `true` when the file was new. `relative` is the display path with
/// '/' between folders on every platform.
fn upsert_file(
    tx: &Transaction,
    folder_id: i64,
    absolute: &str,
    relative: &str,
    size: i64,
    mtime: i64,
) -> Result<bool, String> {
    if !is_video_file(relative) && !is_video_file(absolute) {
        return Err(format!("Not a video file: {relative}"));
    }
    let path: std::path::PathBuf = relative
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let parsed = moonfros_core::parse_path(&path);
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
                     missing = 0, missing_ignored = 0, last_seen_at = datetime('now')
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
    let _ = purge_non_video(conn);
    let _ = refresh_folder_statuses(conn);
    let active_profile = crate::profiles::active_id(conn)?;
    let mut folders = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT lf.id, lf.path,
                        COUNT(CASE WHEN fi.missing = 0 THEN 1 END),
                        COUNT(CASE WHEN fi.missing = 1 AND fi.missing_ignored = 0 THEN 1 END),
                        lf.last_checked_at, lf.last_status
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
                let status: String = r.get(5)?;
                Ok(FolderInfo {
                    id: r.get(0)?,
                    online: status == FOLDER_AVAILABLE,
                    status,
                    path,
                    files: r.get(2)?,
                    missing: r.get(3)?,
                    last_checked_at: r.get(4)?,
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

// ---------------------------------------------------------------------------
// Missing content, new content review and folder recovery
// ---------------------------------------------------------------------------

fn pending_title(relative: &str) -> String {
    let title = title_for_relative(relative);
    if title.is_empty() {
        file_name_of(relative).to_string()
    } else {
        title
    }
}

/// Lists new content waiting for review and registered files that are missing
/// while their folder is available. Offline folders are reported at folder
/// level only, so a disconnected drive never produces thousands of warnings.
pub(crate) fn maintenance(conn: &Connection) -> Result<MaintenanceInfo, String> {
    let _ = purge_non_video(conn);
    let active_profile = crate::profiles::active_id(conn)?;
    let mut pending = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT pf.id, pf.folder_id, lf.path, pf.absolute_path, pf.relative_path,
                        pf.size_bytes, pf.discovered_at
                 FROM pending_files pf
                 JOIN library_folders lf ON lf.id = pf.folder_id
                 JOIN profile_folders pfo ON pfo.folder_id = lf.id AND pfo.profile_id = ?1
                 WHERE pf.dismissed = 0
                 ORDER BY pf.discovered_at DESC, pf.relative_path COLLATE NOCASE
                 LIMIT 1000",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![active_profile], |r| {
                let relative: String = r.get(4)?;
                Ok(PendingFile {
                    title: pending_title(&relative),
                    id: r.get(0)?,
                    folder_id: r.get(1)?,
                    folder: r.get(2)?,
                    path: r.get(3)?,
                    relative_path: relative,
                    size_bytes: r.get(5)?,
                    discovered_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            pending.push(row.map_err(|e| e.to_string())?);
        }
    }

    let mut missing = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT fi.id, fi.media_item_id, lf.id, lf.path, fi.absolute_path,
                        fi.relative_path, fi.size_bytes, fi.last_seen_at, fi.missing_ignored,
                        COALESCE(im.title, sh.title, mi.title, mi.parsed_title, fi.relative_path),
                        lf.last_status
                 FROM file_identities fi
                 JOIN media_items mi ON mi.id = fi.media_item_id
                 JOIN library_folders lf ON lf.id = mi.library_folder_id
                 JOIN profile_folders pfo ON pfo.folder_id = lf.id AND pfo.profile_id = ?1
                 LEFT JOIN item_metadata im ON im.media_item_id = mi.id
                 LEFT JOIN shows sh ON sh.id = mi.show_id
                 WHERE fi.missing = 1 AND fi.missing_ignored = 0
                   AND lf.last_status = 'available'
                 ORDER BY lf.path COLLATE NOCASE, fi.relative_path COLLATE NOCASE
                 LIMIT 2000",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![active_profile], |r| {
                Ok(MissingFile {
                    file_id: r.get(0)?,
                    media_item_id: r.get(1)?,
                    folder_id: r.get(2)?,
                    folder: r.get(3)?,
                    path: r.get(4)?,
                    relative_path: r.get(5)?,
                    size_bytes: r.get(6)?,
                    last_seen_at: r.get(7)?,
                    ignored: r.get::<_, i64>(8)? != 0,
                    title: r.get(9)?,
                    folder_status: r.get(10)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            missing.push(row.map_err(|e| e.to_string())?);
        }
    }

    Ok(MaintenanceInfo { pending, missing })
}

/// Adds pending files to the library. Empty `ids` means every pending file in
/// `folder_id` (or every folder when that is None).
fn accept_pending(
    conn: &mut Connection,
    ids: &[i64],
    folder_id: Option<i64>,
) -> Result<AcceptReport, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let rows: Vec<(i64, i64, String, String, i64, i64)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, folder_id, absolute_path, relative_path, size_bytes, mtime_unix
                 FROM pending_files WHERE dismissed = 0 ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let iter = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        iter.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };
    let want: HashSet<i64> = ids.iter().copied().collect();
    let mut added = 0u64;
    for (id, fid, absolute, relative, size, mtime) in rows {
        if !want.is_empty() && !want.contains(&id) {
            continue;
        }
        if let Some(only) = folder_id {
            if only != fid {
                continue;
            }
        }
        if !is_video_file(&relative) && !is_video_file(&absolute) {
            tx.execute("DELETE FROM pending_files WHERE id = ?1", params![id])
                .map_err(|e| e.to_string())?;
            continue;
        }
        upsert_file(&tx, fid, &absolute, &relative, size, mtime)?;
        tx.execute("DELETE FROM pending_files WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        added += 1;
    }
    let pending: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM pending_files WHERE dismissed = 0",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(AcceptReport { added, pending })
}

/// Dismisses new content without adding it. The file stays out of the library
/// and is not offered again, even after future change scans.
fn dismiss_pending(conn: &Connection, ids: &[i64]) -> Result<u64, String> {
    let mut changed = 0u64;
    for id in ids {
        changed += conn
            .execute(
                "UPDATE pending_files SET dismissed = 1 WHERE id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())? as u64;
    }
    Ok(changed)
}

/// Removes a title from the library database only. Files on disk are untouched.
fn remove_item(conn: &Connection, media_item_id: i64) -> Result<bool, String> {
    let changed = conn
        .execute(
            "DELETE FROM media_items WHERE id = ?1",
            params![media_item_id],
        )
        .map_err(|e| e.to_string())?;
    Ok(changed > 0)
}

#[derive(Debug, Clone, Serialize)]
pub struct TitleRemoveReport {
    /// `movie` or `series`.
    pub kind: String,
    pub title: String,
    pub removed_items: u64,
}

fn title_identity(conn: &Connection, media_item_id: i64) -> Result<(String, String, String, String), String> {
    conn.query_row(
        "SELECT mi.kind, lf.path, fi.relative_path,
                COALESCE(im.title, sh.title, mi.title, mi.parsed_title, fi.relative_path)
         FROM media_items mi
         JOIN file_identities fi ON fi.media_item_id = mi.id
         JOIN library_folders lf ON lf.id = mi.library_folder_id
         LEFT JOIN item_metadata im ON im.media_item_id = mi.id
         LEFT JOIN shows sh ON sh.id = mi.show_id
         WHERE mi.id = ?1
         LIMIT 1",
        params![media_item_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "This title is no longer in the library.".to_string())
}

/// Every media item that shares the series identity of `media_item_id`.
/// Overrides (`item_metadata`) do not exclude an item: removing a series
/// removes every registered episode of that series.
fn series_member_ids(
    conn: &Connection,
    media_item_id: i64,
) -> Result<(Vec<i64>, String, String), String> {
    let (kind, folder, relative, display) = title_identity(conn, media_item_id)?;
    let parsed_title: String = conn
        .query_row(
            "SELECT COALESCE(mi.parsed_title, '') FROM media_items mi WHERE mi.id = ?1",
            params![media_item_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let (target_key, series_title) = series_identity(&folder, &relative, &parsed_title);
    let rows: Vec<(i64, String, String, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT mi.id, lf.path, fi.relative_path, COALESCE(mi.parsed_title, '')
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id
                 JOIN library_folders lf ON lf.id = mi.library_folder_id",
            )
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|e| e.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let mut ids = Vec::new();
    for (id, row_folder, row_relative, row_title) in rows {
        let (key, _) = series_identity(&row_folder, &row_relative, &row_title);
        if key == target_key {
            ids.push(id);
        }
    }
    let title = if series_title.is_empty() || series_title == "Unknown" {
        display
    } else {
        series_title
    };
    Ok((ids, title, kind))
}

fn delete_media_items_orphan_shows(conn: &Connection, ids: &[i64]) -> Result<u64, String> {
    let mut removed = 0u64;
    for id in ids {
        removed += conn
            .execute("DELETE FROM media_items WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())? as u64;
    }
    conn.execute(
        "DELETE FROM shows WHERE id NOT IN (SELECT show_id FROM media_items WHERE show_id IS NOT NULL)",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(removed)
}

/// Removes one movie or every episode of one series from the library database.
/// Files on disk are never touched. This is deliberately separate from the
/// single-item Remove from Library action so a whole show can be dropped in one
/// confirmed step.
pub(crate) fn remove_title(
    conn: &mut Connection,
    media_item_id: i64,
) -> Result<TitleRemoveReport, String> {
    let (kind, folder, relative, display) = title_identity(conn, media_item_id)?;
    if kind == "movie" {
        let changed = remove_item(conn, media_item_id)?;
        if !changed {
            return Err("This title is no longer in the library.".to_string());
        }
        let _ = conn.execute(
            "DELETE FROM shows WHERE id NOT IN (SELECT show_id FROM media_items WHERE show_id IS NOT NULL)",
            [],
        );
        return Ok(TitleRemoveReport {
            kind: "movie".to_string(),
            title: display,
            removed_items: 1,
        });
    }
    let (ids, title, _) = series_member_ids(conn, media_item_id)?;
    if ids.is_empty() {
        return Err("This title is no longer in the library.".to_string());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let removed = delete_media_items_orphan_shows(&tx, &ids)?;
    let (key, _) = series_identity(&folder, &relative, "");
    let _ = tx.execute(
        "DELETE FROM autofind_state WHERE series_key = ?1",
        params![key],
    );
    tx.commit().map_err(|e| e.to_string())?;
    Ok(TitleRemoveReport {
        kind: "series".to_string(),
        title,
        removed_items: removed,
    })
}

/// Removes every library item sharing the series identity of the given item,
/// even when the item itself is a movie. Files on disk are untouched.
pub(crate) fn remove_series(
    conn: &mut Connection,
    media_item_id: i64,
) -> Result<TitleRemoveReport, String> {
    let (ids, title, _) = series_member_ids(conn, media_item_id)?;
    if ids.is_empty() {
        return Err("This title is no longer in the library.".to_string());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let removed = delete_media_items_orphan_shows(&tx, &ids)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(TitleRemoveReport {
        kind: "series".to_string(),
        title,
        removed_items: removed,
    })
}

fn set_item_ignored(conn: &Connection, media_item_id: i64, ignored: bool) -> Result<bool, String> {
    let changed = conn
        .execute(
            "UPDATE file_identities SET missing_ignored = ?1
             WHERE media_item_id = ?2 AND missing = 1",
            params![ignored as i64, media_item_id],
        )
        .map_err(|e| e.to_string())?;
    Ok(changed > 0)
}

fn item_folder_and_path(conn: &Connection, media_item_id: i64) -> Result<Option<(String, String)>, String> {
    conn.query_row(
        "SELECT lf.path, fi.absolute_path
         FROM file_identities fi
         JOIN media_items mi ON mi.id = fi.media_item_id
         JOIN library_folders lf ON lf.id = mi.library_folder_id
         WHERE fi.media_item_id = ?1
         LIMIT 1",
        params![media_item_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn check_item(conn: &Connection, media_item_id: i64) -> Result<CheckResult, String> {
    let Some((folder, absolute)) = item_folder_and_path(conn, media_item_id)? else {
        return Err("This title is no longer in the library.".to_string());
    };
    let folder_id: Option<i64> = conn
        .query_row(
            "SELECT library_folder_id FROM media_items WHERE id = ?1",
            params![media_item_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let folder_status = classify_folder(&folder);
    if folder_status != FOLDER_AVAILABLE {
        if let Some(fid) = folder_id {
            let _ = set_folder_status(conn, fid, folder_status);
        }
        return Ok(CheckResult {
            status: folder_status.to_string(),
            message: status_message(folder_status, &folder),
        });
    }
    let exists = absolute.starts_with("content://") || Path::new(&absolute).is_file();
    if exists {
        if let Some(fid) = folder_id {
            let _ = set_folder_status(conn, fid, FOLDER_AVAILABLE);
        }
        conn.execute(
            "UPDATE file_identities
             SET missing = 0, missing_ignored = 0, last_seen_at = datetime('now')
             WHERE media_item_id = ?1",
            params![media_item_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(CheckResult {
            status: FOLDER_AVAILABLE.to_string(),
            message: format!("File is available: {absolute}"),
        })
    } else {
        conn.execute(
            "UPDATE file_identities SET missing = 1 WHERE media_item_id = ?1",
            params![media_item_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(CheckResult {
            status: FOLDER_MISSING.to_string(),
            message: format!(
                "File Missing: {absolute} is not at its registered path. Use Locate file to point to it, or Remove from Library."
            ),
        })
    }
}

fn relative_for_file(folder: &str, file: &str) -> String {
    let folder_path = Path::new(folder);
    if let Ok(rel) = Path::new(file).strip_prefix(folder_path) {
        let text = rel.display().to_string();
        if !text.is_empty() {
            return text.replace('\\', "/");
        }
    }
    Path::new(file)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| file.to_string())
}

fn locate_item(conn: &Connection, media_item_id: i64, new_path: &str) -> Result<CheckResult, String> {
    let raw = new_path.trim();
    if raw.is_empty() {
        return Err("Choose the file first.".to_string());
    }
    let canonical = Path::new(raw)
        .canonicalize()
        .map_err(|e| format!("could not find {raw}: {e}"))?;
    if !canonical.is_file() {
        return Err(format!("Not a file: {raw}"));
    }
    let clean = clean_string(&canonical.display().to_string());
    if !is_video_file(&clean) {
        return Err(format!("Not a video file: {raw}"));
    }
    let meta = std::fs::metadata(&canonical).map_err(|e| e.to_string())?;
    let size = meta.len() as i64;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let Some((folder, old_abs)) = item_folder_and_path(conn, media_item_id)? else {
        return Err("This title is no longer in the library.".to_string());
    };
    let owner: Option<i64> = conn
        .query_row(
            "SELECT media_item_id FROM file_identities WHERE absolute_path = ?1",
            params![clean],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(other) = owner {
        if other != media_item_id {
            return Err("That file is already linked to another library title.".to_string());
        }
    }
    if clean == old_abs {
        conn.execute(
            "UPDATE file_identities
             SET missing = 0, missing_ignored = 0, last_seen_at = datetime('now')
             WHERE media_item_id = ?1",
            params![media_item_id],
        )
        .map_err(|e| e.to_string())?;
    } else {
        let relative = relative_for_file(&folder, &clean);
        conn.execute(
            "UPDATE file_identities
             SET absolute_path = ?1, relative_path = ?2, size_bytes = ?3, mtime_unix = ?4,
                 missing = 0, missing_ignored = 0, last_seen_at = datetime('now')
             WHERE media_item_id = ?5",
            params![clean, relative, size, mtime, media_item_id],
        )
        .map_err(|e| e.to_string())?;
        touch_media(conn, media_item_id, &relative)?;
    }
    Ok(CheckResult {
        status: FOLDER_AVAILABLE.to_string(),
        message: format!("File linked: {clean}"),
    })
}

fn folder_path_by_id(conn: &Connection, folder_id: i64) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT path FROM library_folders WHERE id = ?1",
        params![folder_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn relocate_folder(
    conn: &mut Connection,
    folder_id: i64,
    new_path: &str,
    app: Option<&tauri::AppHandle>,
) -> Result<FolderScanResult, String> {
    let Some(old_path) = folder_path_by_id(conn, folder_id)? else {
        return Err("This folder is no longer in the library.".to_string());
    };
    let raw = new_path.trim();
    if raw.is_empty() {
        return Err("Choose the folder first.".to_string());
    }
    let new_clean: String = if raw.starts_with("content://") {
        #[cfg(mobile)]
        {
            // A re-picked Android folder (SAF tree URI): make sure the new
            // grant actually gives access before changing the library.
            scan_android_files(app_or_err(app)?, raw)?;
            raw.to_string()
        }
        #[cfg(not(mobile))]
        {
            return Err("Android folders can only be scanned on a phone.".to_string());
        }
    } else {
        let canonical = Path::new(raw)
            .canonicalize()
            .map_err(|e| format!("could not resolve {raw}: {e}"))?;
        if !canonical.is_dir() {
            return Err(format!("Not a folder: {raw}"));
        }
        clean_path(&canonical)
    };
    if new_clean == old_path {
        return reconcile_folder(conn, folder_id, &old_path, ScanMode::Full, app);
    }
    let clash: Option<i64> = conn
        .query_row(
            "SELECT id FROM library_folders WHERE path = ?1 AND id <> ?2",
            params![new_clean, folder_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if clash.is_some() {
        return Err("That folder is already in your library.".to_string());
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE library_folders SET path = ?1 WHERE id = ?2",
        params![new_clean, folder_id],
    )
    .map_err(|e| e.to_string())?;
    let files: Vec<(i64, String)> = {
        let mut stmt = tx
            .prepare(
                "SELECT fi.id, fi.relative_path
                 FROM file_identities fi
                 JOIN media_items mi ON mi.id = fi.media_item_id
                 WHERE mi.library_folder_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![folder_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };
    if !new_clean.starts_with("content://") {
        for (file_id, relative) in files {
            let candidate = Path::new(&new_clean).join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
            let candidate_clean = clean_string(&candidate.display().to_string());
            tx.execute(
                "UPDATE OR IGNORE file_identities SET absolute_path = ?1 WHERE id = ?2",
                params![candidate_clean, file_id],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    reconcile_folder(conn, folder_id, &new_clean, ScanMode::Full, app)
}

// ---------------------------------------------------------------------------
// Commands for monitoring and missing content
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn library_reconcile(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::storage::Database>,
    folder_id: Option<i64>,
) -> Result<ReconcileReport, String> {
    let db_path = state.path.clone();
    let targets: Vec<(i64, String)> = {
        let conn = state
            .conn
            .lock()
            .map_err(|_| "database lock was poisoned".to_string())?;
        match folder_id {
            Some(id) => folder_path_by_id(&conn, id)?
                .map(|path| vec![(id, path)])
                .unwrap_or_default(),
            None => {
                let profile = crate::profiles::active_id(&conn)?;
                profile_folder_targets(&conn, profile)?
            }
        }
    };
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
            Ok(reconcile_folders(
                &mut conn,
                &targets,
                ScanMode::Full,
                Some(&app),
            ))
    })
    .await
    .map_err(|e| format!("reconcile task failed: {e}"))?
}

#[tauri::command]
pub fn library_maintenance(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<MaintenanceInfo, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    maintenance(&conn)
}

#[tauri::command]
pub async fn library_pending_accept(
    state: tauri::State<'_, crate::storage::Database>,
    ids: Vec<i64>,
    folder_id: Option<i64>,
) -> Result<AcceptReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        accept_pending(&mut conn, &ids, folder_id)
    })
    .await
    .map_err(|e| format!("accept task failed: {e}"))?
}

#[tauri::command]
pub fn library_pending_dismiss(
    state: tauri::State<'_, crate::storage::Database>,
    ids: Vec<i64>,
) -> Result<u64, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    dismiss_pending(&conn, &ids)
}

#[tauri::command]
pub fn library_item_remove(
    state: tauri::State<'_, crate::storage::Database>,
    media_item_id: i64,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    remove_item(&conn, media_item_id)
}

#[tauri::command]
pub fn library_title_remove(
    state: tauri::State<'_, crate::storage::Database>,
    media_item_id: i64,
) -> Result<TitleRemoveReport, String> {
    let mut conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    remove_title(&mut conn, media_item_id)
}

#[tauri::command]
pub fn library_series_remove(
    state: tauri::State<'_, crate::storage::Database>,
    media_item_id: i64,
) -> Result<TitleRemoveReport, String> {
    let mut conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    remove_series(&mut conn, media_item_id)
}

#[tauri::command]
pub fn library_item_ignore(
    state: tauri::State<'_, crate::storage::Database>,
    media_item_id: i64,
    ignored: bool,
) -> Result<bool, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    set_item_ignored(&conn, media_item_id, ignored)
}

#[tauri::command]
pub fn library_item_check(
    state: tauri::State<'_, crate::storage::Database>,
    media_item_id: i64,
) -> Result<CheckResult, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    check_item(&conn, media_item_id)
}

#[tauri::command]
pub fn library_item_locate(
    state: tauri::State<'_, crate::storage::Database>,
    media_item_id: i64,
    path: String,
) -> Result<CheckResult, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    locate_item(&conn, media_item_id, &path)
}

#[tauri::command]
pub async fn library_folder_check(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::storage::Database>,
    folder_id: i64,
) -> Result<FolderScanResult, String> {
    let db_path = state.path.clone();
    let path = {
        let conn = state
            .conn
            .lock()
            .map_err(|_| "database lock was poisoned".to_string())?;
        folder_path_by_id(&conn, folder_id)?.ok_or_else(|| "This folder is no longer in the library.".to_string())?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        reconcile_folder(&mut conn, folder_id, &path, ScanMode::Review, Some(&app))
    })
    .await
    .map_err(|e| format!("folder check task failed: {e}"))?
}

#[tauri::command]
pub async fn library_folder_relocate(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::storage::Database>,
    folder_id: i64,
    path: String,
) -> Result<FolderScanResult, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        relocate_folder(&mut conn, folder_id, &path, Some(&app))
    })
    .await
    .map_err(|e| format!("relocate task failed: {e}"))?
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
             -- An empty answer never replaces a good stored value.
             title = CASE WHEN excluded.title IS NULL OR trim(excluded.title) = '' THEN shows.title ELSE excluded.title END,
             year = COALESCE(excluded.year, shows.year),
             overview = CASE WHEN excluded.overview IS NULL OR trim(excluded.overview) = '' THEN shows.overview ELSE excluded.overview END,
             -- A new non-empty poster URL means the old local file no longer applies.
             poster_local = CASE
                 WHEN excluded.poster_path IS NULL OR trim(excluded.poster_path) = '' THEN shows.poster_local
                 WHEN shows.poster_path IS excluded.poster_path THEN shows.poster_local
                 ELSE NULL
             END,
             poster_path = CASE WHEN excluded.poster_path IS NULL OR trim(excluded.poster_path) = '' THEN shows.poster_path ELSE excluded.poster_path END,
             backdrop_path = CASE WHEN excluded.backdrop_path IS NULL OR trim(excluded.backdrop_path) = '' THEN shows.backdrop_path ELSE excluded.backdrop_path END,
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
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<ScanReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        if path.starts_with("content://") {
            #[cfg(mobile)]
            {
                let scan = scan_android_files(&app, &path)?;
                return scan_android(&mut conn, &path, &scan.files, scan.warning);
            }
            #[cfg(not(mobile))]
            {
                let _ = &app;
                return Err("Android folders can only be scanned on a phone.".to_string());
            }
        }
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

/// Deletes file rows marked missing whose folder is currently reachable, then
/// any item left without a file. Files in a disconnected drive or a missing
/// folder are never cleaned up: they might come back. Returns (files removed,
/// items removed).
pub(crate) fn cleanup_missing(conn: &Connection) -> Result<(i64, i64), String> {
    let rows: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT fi.id, lf.path FROM file_identities fi
                 JOIN media_items mi ON mi.id = fi.media_item_id
                 JOIN library_folders lf ON lf.id = mi.library_folder_id
                 WHERE fi.missing = 1",
            )
            .map_err(|e| e.to_string())?;
        let iter = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        iter.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let mut statuses: HashMap<String, bool> = HashMap::new();
    let mut files = 0i64;
    for (file_id, folder) in rows {
        let online = *statuses
            .entry(folder.clone())
            .or_insert_with(|| classify_folder(&folder) == FOLDER_AVAILABLE);
        if online {
            files += conn
                .execute("DELETE FROM file_identities WHERE id = ?1", params![file_id])
                .map_err(|e| e.to_string())? as i64;
        }
    }
    let items = if files > 0 {
        conn.execute(
            "DELETE FROM media_items
             WHERE NOT EXISTS (SELECT 1 FROM file_identities fi WHERE fi.media_item_id = media_items.id)",
            [],
        )
        .map_err(|e| e.to_string())? as i64
    } else {
        0
    };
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
    fn scan_uses_strict_video_whitelist_and_skips_system_temp_dirs() {
        let dir = TempDir::new("whitelist");
        touch(dir.path(), "Real.Movie.2020.1080p.mkv");
        touch(dir.path(), "Extras/Upper.Case.MOV");
        // Audio, subtitles, images, installers, libraries, archives and data.
        for name in [
            "song.mp3",
            "track.flac",
            "audio.m4a",
            "audio.mp2",
            "subtitles.srt",
            "subs.ass",
            "poster.jpg",
            "cover.png",
            "setup.exe",
            "lib.dll",
            "archive.zip",
            "archive.7z",
            "readme.txt",
            "data.dat",
            "paper.ps",
        ] {
            touch(dir.path(), name);
        }
        // Folders that must never be walked, matched case-insensitively.
        touch(dir.path(), "$RECYCLE.BIN/Deleted.Movie.2019.mkv");
        touch(dir.path(), "System Volume Information/System.Movie.2018.mkv");
        touch(dir.path(), "Temp/Inside.Temp.2021.mkv");
        touch(dir.path(), "AppData/Cached.Movie.2017.mkv");
        touch(dir.path(), "node_modules/pkg/Node.Movie.2016.mkv");

        let mut conn = db();
        let report = scan(&mut conn, dir.path()).unwrap();
        assert_eq!(report.files_seen, 2);
        assert_eq!(report.added, 2);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let view = overview(&conn).unwrap();
        assert_eq!(view.files, 2);
        let titles: Vec<&str> = view.entries.iter().map(|e| e.title.as_str()).collect();
        assert!(titles.contains(&"Real Movie"), "{titles:?}");
        assert!(titles.contains(&"Upper Case"), "{titles:?}");
        assert!(!titles.iter().any(|t| t.contains("Deleted") || t.contains("Temp")));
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

    // -----------------------------------------------------------------------
    // Library monitoring: folder health, incremental scans, new and missing content
    // -----------------------------------------------------------------------

    fn folder_of(conn: &Connection, path: &Path) -> (i64, String) {
        let clean = clean_path(&path.canonicalize().unwrap());
        let id: i64 = conn
            .query_row(
                "SELECT id FROM library_folders WHERE path = ?1",
                params![clean],
                |r| r.get(0),
            )
            .unwrap();
        (id, clean)
    }

    #[test]
    fn folder_health_separates_missing_folder_from_disconnected_drive() {
        let dir = TempDir::new("health");
        let path = dir.path().canonicalize().unwrap();
        let clean = clean_path(&path);
        assert_eq!(classify_folder(&clean), FOLDER_AVAILABLE);

        fs::remove_dir_all(dir.path()).unwrap();
        assert_eq!(classify_folder(&clean), FOLDER_MISSING);

        // A drive that is not mounted reports "Drive Disconnected", not a
        // missing folder, whatever letters exist on the test machine.
        let missing_drive = ('Q'..='Z')
            .map(|c| format!("{c}:\\"))
            .find(|root| !Path::new(root).exists())
            .unwrap_or_else(|| "Q:\\".to_string());
        if !Path::new(&missing_drive).exists() {
            let probe = format!("{missing_drive}Movies");
            assert_eq!(classify_folder(&probe), FOLDER_DRIVE_DISCONNECTED);
            let message = status_message(FOLDER_DRIVE_DISCONNECTED, &probe);
            assert!(message.starts_with("Drive Disconnected"));
        }
        assert_eq!(folder_root(r"D:\Movies\Shows"), Some(r"D:\".to_string()));
        assert_eq!(
            folder_root(r"\\nas\media\Movies"),
            Some(r"\\nas\media\".to_string())
        );
        assert_eq!(folder_root("content://com.android.externalstorage.documents/tree/primary%3AMovies"), None);
    }

    #[test]
    fn change_scan_stages_new_content_until_reviewed() {
        let dir = TempDir::new("review");
        touch(dir.path(), "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let (folder_id, folder_path) = folder_of(&conn, dir.path());

        touch(dir.path(), "Arrival.2016.1080p.BluRay.x264-GROUP.mkv");
        let result = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::Review, None).unwrap();
        assert_eq!(result.status, FOLDER_AVAILABLE);
        assert_eq!(result.discovered, 1);
        assert_eq!(result.added, 0);
        // Nothing joins the library until the user adds it.
        assert_eq!(overview(&conn).unwrap().files, 1);

        let pending = maintenance(&conn).unwrap().pending;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].title, "Arrival");
        assert_eq!(pending[0].folder_id, folder_id);

        let accepted = accept_pending(&mut conn, &[pending[0].id], None).unwrap();
        assert_eq!(accepted.added, 1);
        assert_eq!(accepted.pending, 0);
        assert_eq!(overview(&conn).unwrap().files, 2);
        assert!(maintenance(&conn).unwrap().pending.is_empty());
    }

    #[test]
    fn dismissed_new_content_is_not_offered_again() {
        let dir = TempDir::new("dismiss");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let (folder_id, folder_path) = folder_of(&conn, dir.path());

        touch(dir.path(), "Dune.2021.1080p.mkv");
        let first = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::Review, None).unwrap();
        assert_eq!(first.discovered, 1);
        let pending = maintenance(&conn).unwrap().pending;
        assert_eq!(dismiss_pending(&conn, &[pending[0].id]).unwrap(), 1);
        assert!(maintenance(&conn).unwrap().pending.is_empty());

        let again = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::Review, None).unwrap();
        assert_eq!(again.discovered, 0);
        assert!(maintenance(&conn).unwrap().pending.is_empty());
        assert_eq!(overview(&conn).unwrap().files, 0);

        // Accepting everything later never brings a dismissed file back.
        let empty = accept_pending(&mut conn, &[], None).unwrap();
        assert_eq!(empty.added, 0);
        assert_eq!(overview(&conn).unwrap().files, 0);
    }

    #[test]
    fn moved_or_renamed_files_keep_progress_and_metadata() {
        let dir = TempDir::new("move");
        let old_file = touch(dir.path(), "Breaking.Bad.S02E05.720p.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let (folder_id, folder_path) = folder_of(&conn, dir.path());
        let entry = overview(&conn).unwrap().entries[0].clone();
        assert!(save_progress(&conn, &entry.path, 60_000, 300_000).unwrap());
        assert!(save_metadata(&conn, &entry.path, &sample_metadata()).unwrap());
        let before_id = entry.id;

        // Rename in place.
        let renamed = dir.path().join("Breaking.Bad.S02E05.REPACK.720p.mkv");
        fs::rename(&old_file, &renamed).unwrap();
        let result = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::Review, None).unwrap();
        assert_eq!(result.moved, 1);
        assert_eq!(result.discovered, 0);
        assert_eq!(result.missing, 0);

        let view = overview(&conn).unwrap();
        assert_eq!(view.files, 1);
        assert_eq!(view.entries[0].id, before_id);
        assert_eq!(view.entries[0].position_ms, 60_000);
        assert_eq!(view.entries[0].meta_title.as_deref(), Some("Frieren: Beyond Journey's End"));
        assert!(view.entries[0].path.ends_with("REPACK.720p.mkv"));

        // Move into a subfolder.
        let moved = dir.path().join("Season 2/Breaking.Bad.S02E05.REPACK.720p.mkv");
        fs::create_dir_all(moved.parent().unwrap()).unwrap();
        fs::rename(&renamed, &moved).unwrap();
        let result = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::Review, None).unwrap();
        assert_eq!(result.moved, 1);
        assert_eq!(overview(&conn).unwrap().entries[0].id, before_id);
        assert_eq!(overview(&conn).unwrap().entries[0].position_ms, 60_000);
        assert_eq!(overview(&conn).unwrap().files, 1);
    }

    #[test]
    fn missing_files_are_reported_ignored_or_relinked() {
        let dir = TempDir::new("missing_ops");
        let file = touch(dir.path(), "Interstellar.2014.1080p.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let (folder_id, folder_path) = folder_of(&conn, dir.path());
        let path = overview(&conn).unwrap().entries[0].path.clone();
        save_progress(&conn, &path, 12_000, 600_000).unwrap();

        fs::remove_file(&file).unwrap();
        let result = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::Review, None).unwrap();
        assert_eq!(result.missing, 1);
        assert_eq!(overview(&conn).unwrap().files, 0);

        let info = maintenance(&conn).unwrap();
        assert_eq!(info.missing.len(), 1);
        let missing = info.missing[0].clone();
        assert_eq!(missing.title, "Interstellar");
        assert_eq!(missing.folder_status, FOLDER_AVAILABLE);
        let entry_id: i64 = conn
            .query_row("SELECT id FROM media_items LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(missing.media_item_id, entry_id);

        // Ignore keeps the file registered and hides the warning.
        assert!(set_item_ignored(&conn, entry_id, true).unwrap());
        assert!(maintenance(&conn).unwrap().missing.is_empty());
        assert_eq!(overview(&conn).unwrap().folders[0].missing, 0);

        // Check again while the file is still gone does not un-ignore it.
        let check = check_item(&conn, entry_id).unwrap();
        assert!(check.message.starts_with("File Missing"));
        assert!(maintenance(&conn).unwrap().missing.is_empty());

        // Put the file somewhere else and locate it.
        let elsewhere = TempDir::new("missing_elsewhere");
        let new_file = elsewhere.path().join("Interstellar.2014.1080p.mkv");
        fs::write(&new_file, b"not a real video").unwrap();
        let located = locate_item(&conn, entry_id, &new_file.display().to_string()).unwrap();
        assert!(located.message.starts_with("File linked"));
        let view = overview(&conn).unwrap();
        assert_eq!(view.files, 1);
        assert_eq!(view.entries[0].position_ms, 12_000);
        assert_eq!(view.entries[0].path, clean_string(&new_file.canonicalize().unwrap().display().to_string()));
        assert!(maintenance(&conn).unwrap().missing.is_empty());

        // Check again now finds the file.
        let ok = check_item(&conn, entry_id).unwrap();
        assert!(ok.message.starts_with("File is available"));
    }

    #[test]
    fn offline_folder_keeps_its_files_and_skips_file_level_missing() {
        let dir = TempDir::new("offline");
        touch(dir.path(), "Heat.1995.1080p.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let (folder_id, folder_path) = folder_of(&conn, dir.path());
        let entry = overview(&conn).unwrap().entries[0].clone();
        let moved_root = PathBuf::from(format!("{}-gone", folder_path));
        fs::rename(dir.path(), &moved_root).unwrap();

        // A check while the folder is gone reports the folder, never files missing.
        let result = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::Review, None).unwrap();
        assert_eq!(result.status, FOLDER_MISSING);
        assert_eq!(result.missing, 0);
        let view = overview(&conn).unwrap();
        assert_eq!(view.folders[0].status, FOLDER_MISSING);
        assert!(!view.folders[0].online);
        assert_eq!(view.files, 1);
        assert_eq!(conn.query_row("SELECT missing FROM file_identities", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(maintenance(&conn).unwrap().missing.is_empty());

        // Cleanup never removes files from an offline folder.
        conn.execute("UPDATE file_identities SET missing = 1", []).unwrap();
        let (files, items) = cleanup_missing(&conn).unwrap();
        assert_eq!((files, items), (0, 0));
        conn.execute("UPDATE file_identities SET missing = 0", []).unwrap();

        // The folder comes back at a new location: relocate it.
        let restored = TempDir::new("offline_restored");
        let restored_file = restored.path().join("Heat.1995.1080p.mkv");
        fs::write(&restored_file, b"not a real video").unwrap();
        let relocated = relocate_folder(&mut conn, folder_id, &restored.path().display().to_string(), None).unwrap();
        assert_eq!(relocated.status, FOLDER_AVAILABLE);
        assert_eq!(relocated.files_seen, 1);
        let view = overview(&conn).unwrap();
        assert_eq!(view.folders[0].status, FOLDER_AVAILABLE);
        assert_eq!(view.folders[0].path, clean_path(&restored.path().canonicalize().unwrap()));
        assert_eq!(view.files, 1);
        assert_eq!(view.entries[0].id, entry.id);
        assert!(view.entries[0].path.ends_with("Heat.1995.1080p.mkv"));

        // After the move the old folder can simply be scanned if it comes back;
        // restoring the original location leaves nothing duplicated.
        fs::rename(&moved_root, dir.path()).ok();
    }

    #[test]
    fn removing_an_item_only_touches_the_database() {
        let dir = TempDir::new("item_remove");
        let file = touch(dir.path(), "Heat.1995.1080p.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let entry = overview(&conn).unwrap().entries[0].clone();

        assert!(remove_item(&conn, entry.id).unwrap());
        assert!(overview(&conn).unwrap().entries.is_empty());
        assert!(file.exists(), "the file on disk must be untouched");
        let files: i64 = conn
            .query_row("SELECT COUNT(*) FROM file_identities", [], |r| r.get(0))
            .unwrap();
        assert_eq!(files, 0);
    }

    #[test]
    fn status_only_check_never_walks_the_folder() {
        let dir = TempDir::new("status_only");
        touch(dir.path(), "Heat.1995.1080p.mkv");
        let mut conn = db();
        scan(&mut conn, dir.path()).unwrap();
        let (folder_id, folder_path) = folder_of(&conn, dir.path());
        touch(dir.path(), "New.Movie.2024.mkv");
        let result = reconcile_folder(&mut conn, folder_id, &folder_path, ScanMode::StatusOnly, None).unwrap();
        assert_eq!(result.status, FOLDER_AVAILABLE);
        assert_eq!(result.files_seen, 0);
        assert!(maintenance(&conn).unwrap().pending.is_empty());
        assert_eq!(overview(&conn).unwrap().files, 1);
    }
}
