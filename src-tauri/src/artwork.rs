//! Local artwork cache. Posters are downloaded once into the app data folder
//! and then read from disk, so cards and the Info panel still show their
//! pictures with no network connection.
//!
//! The database keeps the provider URL in `shows.poster_path` and the local
//! file in `shows.poster_local`. The library queries prefer the local file.

use std::io::Read;
use std::path::{Path, PathBuf};

use rusqlite::params;
use serde::Serialize;

/// Refuse anything this large; provider posters are a few hundred KB.
const MAX_BYTES: u64 = 12 * 1024 * 1024;

/// 64-bit FNV-1a, as 16 hex characters. Stable across runs and rebuilds, which
/// is what a cache file name needs.
fn hash(input: &str) -> String {
    let mut value: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in input.as_bytes() {
        value ^= *byte as u64;
        value = value.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{value:016x}")
}

fn extension(url: &str) -> &'static str {
    let lower = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if lower.ends_with(".png") {
        "png"
    } else if lower.ends_with(".webp") {
        "webp"
    } else if lower.ends_with(".gif") {
        "gif"
    } else {
        "jpg"
    }
}

/// Where the picture for `url` is (or would be) stored.
pub fn path_for(url: &str) -> PathBuf {
    crate::app_paths::artwork_dir().join(format!("{}.{}", hash(url), extension(url)))
}

fn is_remote(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// The local file for `url`, only when it is already on disk.
pub fn cached(url: &str) -> Option<String> {
    if !is_remote(url) {
        return None;
    }
    let path = path_for(url);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.len() > 0 => Some(path.display().to_string()),
        _ => None,
    }
}

/// True when the bytes look like a picture. Providers can answer an error page
/// with status 200, and a saved HTML page would show as a broken image forever.
fn is_image(bytes: &[u8]) -> bool {
    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF];
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G'];
    const GIF: &[u8] = b"GIF8";
    bytes.starts_with(JPEG)
        || bytes.starts_with(PNG)
        || bytes.starts_with(GIF)
        || (bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP")
}

/// Downloads `url` into the cache when it is missing. Returns the local path.
pub fn ensure(url: &str) -> Result<String, String> {
    if let Some(path) = cached(url) {
        return Ok(path);
    }
    if !is_remote(url) {
        return Err("that is not a web address".to_string());
    }
    let dir = crate::app_paths::artwork_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not create the artwork folder: {e}"))?;

    let response = ureq::get(url)
        .timeout(std::time::Duration::from_secs(20))
        .set("Accept", "image/*")
        .set("User-Agent", "MoonFros/1.0 (Tentuitive Studios)")
        .call()
        .map_err(|e| format!("artwork download failed: {e}"))?;

    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("artwork download failed: {e}"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("the artwork file is too large".to_string());
    }
    if !is_image(&bytes) {
        return Err("the server did not return a picture".to_string());
    }

    let target = path_for(url);
    let temp = target.with_extension("part");
    std::fs::write(&temp, &bytes).map_err(|e| format!("could not save the artwork: {e}"))?;
    std::fs::rename(&temp, &target).map_err(|e| format!("could not save the artwork: {e}"))?;
    Ok(target.display().to_string())
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtworkReport {
    pub shows: i64,
    pub downloaded: i64,
    pub cached: i64,
    pub failed: i64,
    pub bytes: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtworkStatus {
    pub shows: i64,
    pub saved: i64,
    pub missing: i64,
    pub bytes: i64,
}

fn folder_bytes(dir: &Path) -> i64 {
    std::fs::read_dir(dir)
        .map(|items| {
            items
                .filter_map(|item| item.ok())
                .filter_map(|item| item.metadata().ok())
                .filter(|meta| meta.is_file())
                .map(|meta| meta.len() as i64)
                .sum()
        })
        .unwrap_or(0)
}

/// Counts what is already on disk, so Settings can say how offline-ready the
/// library is without touching the network.
pub(crate) fn status(db_path: &Path) -> Result<ArtworkStatus, String> {
    let conn = moonfros_core::db::open(db_path).map_err(|e| e.to_string())?;
    let shows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM shows WHERE poster_path LIKE 'http%'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let saved: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM shows
             WHERE poster_path LIKE 'http%' AND poster_local IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(ArtworkStatus {
        shows,
        saved,
        missing: (shows - saved).max(0),
        bytes: folder_bytes(&crate::app_paths::artwork_dir()),
    })
}

/// Downloads every poster that is still remote and records where it went.
/// Sequential on purpose: provider image hosts rate limit.
pub(crate) fn cache_all(db_path: &Path) -> Result<ArtworkReport, String> {
    let conn = moonfros_core::db::open(db_path).map_err(|e| e.to_string())?;
    let rows: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare("SELECT id, poster_path FROM shows WHERE poster_path LIKE 'http%'")
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let mut report = ArtworkReport {
        shows: rows.len() as i64,
        downloaded: 0,
        cached: 0,
        failed: 0,
        bytes: 0,
    };
    for (id, url) in rows {
        match ensure(&url) {
            Ok(path) => {
                let had = cached(&url).is_some();
                let _ = conn.execute(
                    "UPDATE shows SET poster_local = ?1 WHERE id = ?2",
                    params![path, id],
                );
                if had {
                    report.cached += 1;
                } else {
                    report.downloaded += 1;
                }
            }
            Err(e) => {
                report.failed += 1;
                tracing::warn!(url = %url, error = %e, "artwork download failed");
            }
        }
    }
    report.bytes = folder_bytes(&crate::app_paths::artwork_dir());
    Ok(report)
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

/// Saves one picture, records it in the database, and returns its local path.
/// The UI calls this the first time a card shows a web poster, so the next
/// read of the library uses the file on disk.
#[tauri::command]
pub async fn artwork_fetch(
    state: tauri::State<'_, crate::storage::Database>,
    url: String,
) -> Result<String, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let path = ensure(&url)?;
        match moonfros_core::db::open(&db_path) {
            Ok(conn) => {
                let _ = conn.execute(
                    "UPDATE shows SET poster_local = ?1 WHERE poster_path = ?2",
                    params![path, url],
                );
            }
            Err(e) => tracing::warn!(error = %e, "could not record the saved poster"),
        }
        Ok(path)
    })
    .await
    .map_err(|e| format!("artwork task failed: {e}"))?
}

#[tauri::command]
pub async fn artwork_status(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<ArtworkStatus, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || status(&db_path))
        .await
        .map_err(|e| format!("artwork task failed: {e}"))?
}

#[tauri::command]
pub async fn artwork_cache_all(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<ArtworkReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || cache_all(&db_path))
        .await
        .map_err(|e| format!("artwork task failed: {e}"))?
}

#[derive(Debug, Clone, Serialize)]
pub struct ArtworkClearReport {
    pub removed: i64,
    pub bytes: i64,
}

/// Deletes the cached pictures and forgets where they were, so the next
/// online pass downloads them again. Metadata and watch data are untouched.
pub(crate) fn clear(
    dir: &Path,
    conn: Option<&rusqlite::Connection>,
) -> ArtworkClearReport {
    let mut removed = 0i64;
    let mut bytes = 0i64;
    if let Ok(items) = std::fs::read_dir(dir) {
        for item in items.filter_map(|i| i.ok()) {
            if let Ok(meta) = item.metadata() {
                if meta.is_file() && std::fs::remove_file(item.path()).is_ok() {
                    removed += 1;
                    bytes += meta.len() as i64;
                }
            }
        }
    }
    if let Some(conn) = conn {
        let _ = conn.execute(
            "UPDATE shows SET poster_local = NULL WHERE poster_local IS NOT NULL",
            [],
        );
        let _ = conn.execute(
            "UPDATE shows SET backdrop_path = NULL WHERE backdrop_path IS NOT NULL AND backdrop_path NOT LIKE 'http%'",
            [],
        );
    }
    ArtworkClearReport { removed, bytes }
}

#[tauri::command]
pub async fn artwork_clear(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<ArtworkClearReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = moonfros_core::db::open(&db_path).ok();
        Ok(clear(&crate::app_paths::artwork_dir(), conn.as_ref()))
    })
    .await
    .map_err(|e| format!("artwork task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_url_always_maps_to_one_file() {
        let url = "https://image.tmdb.org/t/p/w500/abc.jpg";
        assert_eq!(path_for(url), path_for(url));
        assert_ne!(path_for(url), path_for("https://image.tmdb.org/t/p/w500/def.jpg"));
        assert!(path_for(url).extension().unwrap() == "jpg");
        assert!(path_for("https://x/y.png").extension().unwrap() == "png");
    }

    #[test]
    fn only_picture_bytes_are_accepted() {
        assert!(is_image(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00]));
        assert!(is_image(&[0x89, b'P', b'N', b'G', 0x0D]));
        assert!(is_image(b"RIFF\0\0\0\0WEBPVP8 "));
        assert!(!is_image(b"<!doctype html><html>"));
        assert!(!is_image(b""));
    }

    #[test]
    fn remote_urls_only() {
        assert!(cached("C:\\artwork\\a.jpg").is_none());
        assert!(cached("https://example.com/a.jpg").is_none());
    }

    #[test]
    fn clearing_removes_cache_files_and_forgets_local_paths() {
        let dir = std::env::temp_dir().join(format!("moonfros_art_clear_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.jpg"), b"12345").unwrap();
        std::fs::write(dir.join("b.png"), b"123").unwrap();
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        moonfros_core::db::migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO shows (title, provider, provider_id, poster_path, poster_local, backdrop_path)
             VALUES ('A', 'tmdb', '1', 'https://x/a.jpg', ?1, ?2), ('B', 'tmdb', '2', 'https://x/b.jpg', NULL, 'https://x/back.jpg')",
            rusqlite::params![dir.join("a.jpg").display().to_string(), dir.join("b.png").display().to_string()],
        )
        .unwrap();
        let report = clear(&dir, Some(&conn));
        assert_eq!(report.removed, 2);
        assert_eq!(report.bytes, 8);
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
        let poster_local: Option<String> = conn
            .query_row("SELECT poster_local FROM shows WHERE provider_id = '1'", [], |r| r.get(0))
            .unwrap();
        let backdrop: Option<String> = conn
            .query_row("SELECT backdrop_path FROM shows WHERE provider_id = '1'", [], |r| r.get(0))
            .unwrap();
        let remote_backdrop: Option<String> = conn
            .query_row("SELECT backdrop_path FROM shows WHERE provider_id = '2'", [], |r| r.get(0))
            .unwrap();
        assert!(poster_local.is_none());
        assert!(backdrop.is_none());
        assert_eq!(remote_backdrop.as_deref(), Some("https://x/back.jpg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
