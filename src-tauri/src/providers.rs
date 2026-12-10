//! Phase 4 metadata providers.
//!
//! AniList needs no key, so anime lookups work out of the box. TMDB needs the
//! user's API key, stored in the local `settings` table and never in the repo.
//! Provider responses are cached in `metadata_cache` for seven days.

use moonfros_core::metadata::{
    best_match, normalize_title, MetadataCandidate, MetadataProvider, MetadataQuery,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

pub struct AniList;

pub struct Tmdb {
    pub api_key: String,
}

const SETTING_TMDB_KEY: &str = "tmdb_api_key";

fn encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for c in input.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&amp;", "&")
}

impl MetadataProvider for AniList {
    fn name(&self) -> &'static str {
        "anilist"
    }

    fn search(&self, query: &MetadataQuery) -> Result<Vec<MetadataCandidate>, String> {
        let payload = serde_json::json!({
            "query": "query ($search: String) { Page(perPage: 8) { media(search: $search, type: ANIME, sort: SEARCH_MATCH) { id title { romaji english } seasonYear description(asHtml: false) coverImage { large } } } }",
            "variables": { "search": query.title }
        });
        let response = ureq::post("https://graphql.anilist.co")
            .timeout(std::time::Duration::from_secs(20))
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .set("User-Agent", "MoonFros/0.1 (Tentuitive Studios)")
            .send_json(payload)
            .map_err(|e| format!("AniList request failed: {e}"))?;
        let json: serde_json::Value = response
            .into_json()
            .map_err(|e| format!("AniList returned invalid JSON: {e}"))?;

        let media = json
            .pointer("/data/Page/media")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut out = Vec::new();
        for item in media {
            let romaji = item
                .pointer("/title/romaji")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let english = item
                .pointer("/title/english")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let title = if english.is_empty() {
                romaji.clone()
            } else {
                english.clone()
            };
            if title.is_empty() {
                continue;
            }
            let mut aliases = Vec::new();
            for alias in [romaji, english] {
                if !alias.is_empty() && alias != title && !aliases.contains(&alias) {
                    aliases.push(alias);
                }
            }
            out.push(MetadataCandidate {
                provider: "anilist".to_string(),
                provider_id: item
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                title,
                year: item.get("seasonYear").and_then(|v| v.as_i64()),
                overview: strip_html(
                    item.get("description")
                        .and_then(|v| v.as_str())
                        .unwrap_or(""),
                ),
                poster_url: item
                    .pointer("/coverImage/large")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                aliases,
            });
        }
        Ok(out)
    }
}

impl MetadataProvider for Tmdb {
    fn name(&self) -> &'static str {
        "tmdb"
    }

    fn search(&self, query: &MetadataQuery) -> Result<Vec<MetadataCandidate>, String> {
        let mut url = format!(
            "https://api.themoviedb.org/3/search/movie?api_key={}&query={}&include_adult=false&language=en-US",
            encode(&self.api_key),
            encode(&query.title)
        );
        if let Some(year) = query.year {
            url.push_str(&format!("&year={year}"));
        }

        let response = match ureq::get(&url)
            .timeout(std::time::Duration::from_secs(20))
            .set("Accept", "application/json")
            .set("User-Agent", "MoonFros/0.1 (Tentuitive Studios)")
            .call()
        {
            Ok(r) => r,
            Err(ureq::Error::Status(401, _)) => {
                return Err("TMDB rejected the API key. Check it in settings.".to_string())
            }
            Err(e) => return Err(format!("TMDB request failed: {e}")),
        };

        let json: serde_json::Value = response
            .into_json()
            .map_err(|e| format!("TMDB returned invalid JSON: {e}"))?;
        let results = json
            .get("results")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        let mut out = Vec::new();
        for item in results {
            let title = item
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if title.is_empty() {
                continue;
            }
            let year = item
                .get("release_date")
                .and_then(|v| v.as_str())
                .and_then(|s| s.get(0..4))
                .and_then(|s| s.parse::<i64>().ok());
            let original = item
                .get("original_title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let mut aliases = Vec::new();
            if !original.is_empty() && original != title {
                aliases.push(original);
            }
            out.push(MetadataCandidate {
                provider: "tmdb".to_string(),
                provider_id: item
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                title,
                year,
                overview: item
                    .get("overview")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                poster_url: item
                    .get("poster_path")
                    .and_then(|v| v.as_str())
                    .map(|p| format!("https://image.tmdb.org/t/p/w500{p}")),
                aliases,
            });
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct MetadataResult {
    pub provider: String,
    pub provider_id: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
    pub poster_url: Option<String>,
    pub score: f64,
    pub query: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MetadataStatus {
    pub tmdb_key_set: bool,
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = datetime('now')",
        params![key, value],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn read_cache(conn: &Connection, key: &str) -> Result<Option<Vec<MetadataCandidate>>, String> {
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM metadata_cache
             WHERE key = ?1 AND (expires_at IS NULL OR expires_at > datetime('now'))",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(payload.and_then(|p| serde_json::from_str(&p).ok()))
}

fn write_cache(
    conn: &Connection,
    key: &str,
    provider: &str,
    candidates: &[MetadataCandidate],
) -> Result<(), String> {
    let payload = serde_json::to_string(candidates).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO metadata_cache(key, provider, payload, fetched_at, expires_at)
         VALUES(?1, ?2, ?3, datetime('now'), datetime('now', '+7 days'))
         ON CONFLICT(key) DO UPDATE SET
             payload = excluded.payload,
             provider = excluded.provider,
             fetched_at = datetime('now'),
             expires_at = excluded.expires_at",
        params![key, provider, payload],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Parses `path`, asks the right provider, and returns the best match.
pub fn fetch(conn: &mut Connection, path: &str) -> Result<MetadataResult, String> {
    let parsed = moonfros_core::parse_path(path);
    let title = if parsed.title.is_empty() {
        parsed.file_name.clone()
    } else {
        parsed.title.clone()
    };
    let is_anime = parsed.is_anime || parsed.is_ova;

    let provider: Box<dyn MetadataProvider> = if is_anime {
        Box::new(AniList)
    } else {
        let key = get_setting(conn, SETTING_TMDB_KEY)?
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| {
                "TMDB API key is not set. Add it in the library settings.".to_string()
            })?;
        Box::new(Tmdb { api_key: key })
    };

    let query = MetadataQuery {
        title: title.clone(),
        year: parsed.year,
        is_anime,
    };
    let cache_key = format!(
        "{}:{}:{}",
        provider.name(),
        normalize_title(&title),
        parsed.year.map(|y| y.to_string()).unwrap_or_default()
    );

    let candidates = match read_cache(conn, &cache_key)? {
        Some(cached) => cached,
        None => {
            let found = provider.search(&query)?;
            write_cache(conn, &cache_key, provider.name(), &found)?;
            found
        }
    };

    if candidates.is_empty() {
        return Err(format!(
            "{} found no match for {:?}",
            provider.name(),
            title
        ));
    }
    let (best, score) = best_match(&title, parsed.year, &candidates).ok_or_else(|| {
        format!(
            "{} returned results but none matched {:?}",
            provider.name(),
            title
        )
    })?;

    let result = MetadataResult {
        provider: best.provider.clone(),
        provider_id: best.provider_id.clone(),
        title: best.title.clone(),
        year: best.year,
        overview: best.overview.clone(),
        poster_url: best.poster_url.clone(),
        score,
        query: title,
    };
    let _ = crate::library::save_metadata(
        conn,
        path,
        &crate::library::ItemMetadata {
            provider: result.provider.clone(),
            provider_id: result.provider_id.clone(),
            title: result.title.clone(),
            year: result.year,
            overview: result.overview.clone(),
            poster_url: result.poster_url.clone(),
        },
    );
    Ok(result)
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn metadata_status(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<MetadataStatus, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    let tmdb_key_set = get_setting(&conn, SETTING_TMDB_KEY)?
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    Ok(MetadataStatus { tmdb_key_set })
}

#[tauri::command]
pub fn set_tmdb_key(
    state: tauri::State<'_, crate::storage::Database>,
    key: String,
) -> Result<(), String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err("the TMDB key is empty".to_string());
    }
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    set_setting(&conn, SETTING_TMDB_KEY, trimmed)
}

#[tauri::command]
pub async fn metadata_fetch(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<MetadataResult, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        fetch(&mut conn, &path)
    })
    .await
    .map_err(|e| format!("metadata task failed: {e}"))?
}
