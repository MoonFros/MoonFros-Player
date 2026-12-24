//! Metadata enrichment: fetches genres, cast, crew, studios, keywords, ratings
//! and episode counts for titles that already have a provider id.
//!
//! Enrichment never changes a provider id, a title, a poster or any watch data.
//! Manual and automatic matches stay exactly as they are; only the extra
//! detail fields are filled in. Results are stored in `shows.details_json`, so
//! discovery, search and recommendations keep working offline afterwards.

use std::time::Duration;

use moonfros_core::details::{parse_anilist, parse_tmdb, TitleDetails};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct EnrichReport {
    pub processed: u32,
    pub succeeded: u32,
    pub failed: Vec<String>,
    pub remaining: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnrichStatus {
    pub total: i64,
    pub enriched: i64,
    pub pending: i64,
}

pub(crate) fn tmdb_key(conn: &Connection) -> Result<String, String> {
    crate::providers::get_setting(conn, "tmdb_api_key")?
        .filter(|k| !k.trim().is_empty())
        .ok_or_else(|| "TMDB API key is not set. Add it in Settings.".to_string())
}

fn tmdb_get(key: &str, url: &str) -> Result<serde_json::Value, String> {
    let bearer = key.starts_with("ey") && key.len() > 40;
    let full = if bearer {
        url.to_string()
    } else {
        let sep = if url.contains('?') { '&' } else { '?' };
        format!("{url}{sep}api_key={}", crate::providers::encode(key))
    };
    let mut request = ureq::get(&full)
        .timeout(Duration::from_secs(20))
        .set("Accept", "application/json");
    if bearer {
        request = request.set("Authorization", &format!("Bearer {key}"));
    }
    let response = request.call().map_err(|e| match e {
        ureq::Error::Status(401, _) => "TMDB rejected the API key".to_string(),
        ureq::Error::Status(code, _) => format!("TMDB returned status {code}"),
        other => format!("could not reach TMDB: {other}"),
    })?;
    response
        .into_json()
        .map_err(|e| format!("TMDB returned invalid JSON: {e}"))
}

fn fetch_tmdb_details(key: &str, provider_id: &str, media_type: &str) -> Result<TitleDetails, String> {
    let id = provider_id.trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("TMDB id is not a number".to_string());
    }
    let path = if media_type == "tv" { "tv" } else { "movie" };
    // One request brings the basics, rating, cast and crew, keywords, content
    // rating and (for series) the full season list.
    let url = format!(
        "https://api.themoviedb.org/3/{path}/{id}?append_to_response=credits,keywords,content_ratings&language=en-US"
    );
    let json = tmdb_get(key, &url)?;
    Ok(parse_tmdb(path, &json))
}

/// The single coordinated fetch used by match, apply and refresh. One request
/// per title returns basic fields, rating, cast and crew and - for series -
/// the season-by-season episode data. `media_type` is "tv" for series and
/// "movie" for films; TMDB film and series ids overlap, so if the requested
/// kind does not exist the other kind is tried once before giving up.
pub(crate) fn fetch_details(
    provider: &str,
    provider_id: &str,
    media_type: &str,
    tmdb_key: Option<&str>,
) -> Result<TitleDetails, String> {
    if provider.eq_ignore_ascii_case("anilist") {
        return fetch_anilist_details(provider_id);
    }
    let key = tmdb_key
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| "TMDB API key is not set. Add it in Settings.".to_string())?;
    let want_tv = media_type.eq_ignore_ascii_case("tv");
    match fetch_tmdb_details(key, provider_id, if want_tv { "tv" } else { "movie" }) {
        Ok(details) => Ok(details),
        Err(e) if e.contains("status 404") => {
            fetch_tmdb_details(key, provider_id, if want_tv { "movie" } else { "tv" })
        }
        Err(e) => Err(e),
    }
}

fn fetch_anilist_details(provider_id: &str) -> Result<TitleDetails, String> {
    let id: i64 = provider_id
        .trim()
        .parse()
        .map_err(|_| "AniList id is not a number".to_string())?;
    let query = "query ($id: Int) { Media(id: $id, type: ANIME) { id genres tags { name isGeneralSpoiler isMediaSpoiler } averageScore duration format status episodes seasonYear countryOfOrigin startDate { year month day } studios { edges { isMain node { name } } } characters(sort: [RELEVANCE, ID], perPage: 12) { edges { role node { name { full native } image { large } } } } staff(sort: [RELEVANCE, ID], perPage: 12) { edges { role node { name { full } } } } } }";
    let payload = serde_json::json!({ "query": query, "variables": { "id": id } });
    let response = ureq::post("https://graphql.anilist.co")
        .timeout(Duration::from_secs(20))
        .set("Content-Type", "application/json")
        .set("Accept", "application/json")
        .set("User-Agent", "MoonFros/1.0 (Tentuitive Studios)")
        .send_json(payload)
        .map_err(|e| format!("AniList request failed: {e}"))?;
    let json: serde_json::Value = response
        .into_json()
        .map_err(|e| format!("AniList returned invalid JSON: {e}"))?;
    if let Some(errors) = json.get("errors") {
        return Err(format!("AniList returned an error: {errors}"));
    }
    let media = json
        .pointer("/data/Media")
        .ok_or_else(|| "AniList returned no title".to_string())?;
    Ok(parse_anilist(media))
}

pub(crate) fn status_counts(conn: &Connection) -> Result<EnrichStatus, String> {
    let (total, enriched, pending): (i64, i64, i64) = conn
        .query_row(
            "SELECT
                COUNT(*),
                COUNT(enriched_at),
                COUNT(CASE WHEN enriched_at IS NULL AND enrich_attempts < 5 THEN 1 END)
             FROM shows WHERE provider_id IS NOT NULL AND trim(provider_id) <> ''",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|e| e.to_string())?;
    Ok(EnrichStatus {
        total,
        enriched,
        pending,
    })
}

fn pick_text(fresh: &Option<String>, old: &Option<String>) -> Option<String> {
    match fresh {
        Some(s) if !s.trim().is_empty() => Some(s.clone()),
        _ => old.clone(),
    }
}

fn pick_vec<T: Clone>(fresh: &[T], old: &[T]) -> Vec<T> {
    if fresh.is_empty() {
        old.to_vec()
    } else {
        fresh.to_vec()
    }
}

fn pick_num<T: Copy>(fresh: Option<T>, old: Option<T>) -> Option<T> {
    fresh.or(old)
}

/// Combines newly fetched details with what is already stored. A good stored
/// value is never replaced by an empty list, an empty string or a missing
/// number, so a partial or empty provider answer cannot wipe saved metadata.
pub(crate) fn merge_details(old: &TitleDetails, fresh: &TitleDetails) -> TitleDetails {
    TitleDetails {
        genres: pick_vec(&fresh.genres, &old.genres),
        keywords: pick_vec(&fresh.keywords, &old.keywords),
        cast: pick_vec(&fresh.cast, &old.cast),
        cast_details: pick_vec(&fresh.cast_details, &old.cast_details),
        tagline: pick_text(&fresh.tagline, &old.tagline),
        original_title: pick_text(&fresh.original_title, &old.original_title),
        directors: pick_vec(&fresh.directors, &old.directors),
        writers: pick_vec(&fresh.writers, &old.writers),
        studios: pick_vec(&fresh.studios, &old.studios),
        language: pick_text(&fresh.language, &old.language),
        country: pick_text(&fresh.country, &old.country),
        content_rating: pick_text(&fresh.content_rating, &old.content_rating),
        status: pick_text(&fresh.status, &old.status),
        network: pick_text(&fresh.network, &old.network),
        runtime: pick_num(fresh.runtime, old.runtime),
        rating: pick_num(fresh.rating, old.rating),
        seasons: pick_num(fresh.seasons, old.seasons),
        episodes: pick_num(fresh.episodes, old.episodes),
        anime_format: pick_text(&fresh.anime_format, &old.anime_format),
        first_air_date: pick_text(&fresh.first_air_date, &old.first_air_date),
        season_list: pick_vec(&fresh.season_list, &old.season_list),
    }
}

/// The id of the show row that owns a provider match, when it exists.
pub(crate) fn show_id_for(conn: &Connection, provider: &str, provider_id: &str) -> Result<Option<i64>, String> {
    conn.query_row(
        "SELECT id FROM shows WHERE provider = ?1 AND provider_id = ?2",
        params![provider, provider_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Stored details for a show row, parsed leniently (older rows have no season list).
pub(crate) fn show_details(conn: &Connection, show_id: i64) -> Result<TitleDetails, String> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT details_json FROM shows WHERE id = ?1",
            params![show_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();
    Ok(raw
        .as_deref()
        .filter(|r| !r.trim().is_empty())
        .and_then(|r| serde_json::from_str::<TitleDetails>(r).ok())
        .unwrap_or_default())
}

/// Stores parsed details for one show, merged over what was already saved.
/// Keeps every other column untouched.
pub(crate) fn store_details(conn: &Connection, show_id: i64, details: &TitleDetails) -> Result<(), String> {
    let existing = show_details(conn, show_id)?;
    let merged = merge_details(&existing, details);
    let json = serde_json::to_string(&merged).map_err(|e| e.to_string())?;
    let genres = serde_json::to_string(&merged.genres).map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE shows
         SET details_json = ?1, genres = ?2, enriched_at = datetime('now'),
             enrich_attempts = enrich_attempts + 1
         WHERE id = ?3",
        params![json, genres, show_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Records a failed attempt so one broken title cannot be retried forever.
fn note_failure(conn: &Connection, show_id: i64) {
    let _ = conn.execute(
        "UPDATE shows SET enrich_attempts = enrich_attempts + 1 WHERE id = ?1",
        params![show_id],
    );
}

/// Makes every title pending again so the next pass refreshes all of them.
/// Existing details stay in place until a newer answer replaces them, so the
/// app keeps its cached metadata offline and during a failed refresh.
pub(crate) fn reset_enriched(conn: &Connection) -> Result<i64, String> {
    conn.execute(
        "UPDATE shows SET enriched_at = NULL, enrich_attempts = 0
         WHERE provider_id IS NOT NULL AND trim(provider_id) <> ''",
        [],
    )
    .map(|n| n as i64)
    .map_err(|e| e.to_string())
}

/// Fetches details for up to `limit` shows that are missing them.
/// Network calls are sequential and a single failure never stops the batch.
pub(crate) fn enrich_batch(conn: &Connection, limit: usize) -> Result<EnrichReport, String> {
    let limit = limit.clamp(1, 25) as i64;
    let rows: Vec<(i64, String, String, String, i64)> = {
        let sql = "SELECT sh.id, sh.provider, sh.provider_id, COALESCE(sh.title, 'Untitled'),
                    EXISTS(SELECT 1 FROM media_items mi WHERE mi.show_id = sh.id AND mi.kind = 'episode')
             FROM shows sh
             WHERE sh.provider_id IS NOT NULL AND trim(sh.provider_id) <> ''
               AND sh.enriched_at IS NULL AND sh.enrich_attempts < 5
             ORDER BY sh.id ASC
             LIMIT ?1";
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map(params![limit], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .map_err(|e| e.to_string())?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let tmdb = tmdb_key(conn).ok();
    let mut processed = 0u32;
    let mut succeeded = 0u32;
    let mut failed: Vec<String> = Vec::new();
    let mut anilist_calls = 0u32;

    for (show_id, provider, provider_id, title, is_tv) in rows {
        if anilist_calls > 0 && provider.eq_ignore_ascii_case("anilist") {
            // AniList allows 90 requests a minute; be polite between calls.
            std::thread::sleep(Duration::from_millis(700));
        }
        let fetched = match provider.to_ascii_lowercase().as_str() {
            "anilist" => {
                anilist_calls += 1;
                fetch_anilist_details(&provider_id)
            }
            _ => fetch_details(
                "tmdb",
                &provider_id,
                if is_tv != 0 { "tv" } else { "movie" },
                tmdb.as_deref(),
            ),
        };
        match fetched {
            // An answer with nothing in it must not count as success and must
            // never replace stored details; the merged store keeps them anyway.
            Ok(details) if details.is_empty() => {
                processed += 1;
                note_failure(conn, show_id);
                if failed.len() < 10 {
                    failed.push(format!("{title}: the provider returned no details"));
                }
            }
            Ok(details) => {
                store_details(conn, show_id, &details)?;
                processed += 1;
                succeeded += 1;
            }
            Err(e) => {
                processed += 1;
                note_failure(conn, show_id);
                if failed.len() < 10 {
                    failed.push(format!("{title}: {e}"));
                }
            }
        }
    }

    let after = status_counts(conn)?;
    Ok(EnrichReport {
        processed,
        succeeded,
        failed,
        remaining: after.pending,
        total: after.total,
    })
}

#[tauri::command]
pub async fn metadata_enrich_batch(
    state: tauri::State<'_, crate::storage::Database>,
    limit: Option<u32>,
) -> Result<EnrichReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        enrich_batch(&conn, limit.unwrap_or(8) as usize)
    })
    .await
    .map_err(|e| format!("metadata task failed: {e}"))?
}

#[tauri::command]
pub fn metadata_enrich_reset(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<i64, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    reset_enriched(&conn)
}

#[tauri::command]
pub fn metadata_enrich_status(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<EnrichStatus, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    status_counts(&conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use moonfros_core::db::migrate;

    fn db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        migrate(&mut conn).unwrap();
        conn
    }

    fn seed_show(conn: &Connection, provider: &str, provider_id: &str) {
        conn.execute(
            "INSERT INTO shows (title, provider, provider_id) VALUES ('Test Show', ?1, ?2)",
            params![provider, provider_id],
        )
        .unwrap();
    }

    #[test]
    fn storing_details_keeps_identity_and_sets_genres() {
        let conn = db();
        seed_show(&conn, "tmdb", "603");
        let show_id: i64 = conn
            .query_row("SELECT id FROM shows WHERE provider_id = '603'", [], |r| r.get(0))
            .unwrap();
        let details = TitleDetails {
            genres: vec!["Action".to_string(), "Science Fiction".to_string()],
            cast: vec!["Keanu Reeves".to_string()],
            directors: vec!["Lana Wachowski".to_string()],
            rating: Some(8.2),
            runtime: Some(136),
            ..Default::default()
        };
        store_details(&conn, show_id, &details).unwrap();
        let (provider, provider_id, title, details_json, genres, enriched): (
            String,
            String,
            String,
            String,
            String,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT provider, provider_id, title, details_json, genres, enriched_at FROM shows WHERE id = ?1",
                params![show_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .unwrap();
        assert_eq!(provider, "tmdb");
        assert_eq!(provider_id, "603");
        assert_eq!(title, "Test Show");
        assert!(enriched.is_some());
        let parsed: TitleDetails = serde_json::from_str(&details_json).unwrap();
        assert_eq!(parsed.cast, vec!["Keanu Reeves"]);
        assert_eq!(parsed.rating, Some(8.2));
        let genre_list: Vec<String> = serde_json::from_str(&genres).unwrap();
        assert_eq!(genre_list, vec!["Action", "Science Fiction"]);
    }

    #[test]
    fn status_counts_pending_and_enriched() {
        let conn = db();
        seed_show(&conn, "tmdb", "1");
        seed_show(&conn, "tmdb", "2");
        seed_show(&conn, "anilist", "3");
        let before = status_counts(&conn).unwrap();
        assert_eq!((before.total, before.enriched, before.pending), (3, 0, 3));
        let id: i64 = conn
            .query_row("SELECT id FROM shows WHERE provider_id = '1'", [], |r| r.get(0))
            .unwrap();
        store_details(&conn, id, &TitleDetails { genres: vec!["Drama".into()], ..Default::default() }).unwrap();
        let after = status_counts(&conn).unwrap();
        assert_eq!((after.total, after.enriched, after.pending), (3, 1, 2));
    }

    #[test]
    fn five_failed_attempts_stop_a_title_from_being_pending() {
        let conn = db();
        seed_show(&conn, "tmdb", "9");
        let id: i64 = conn
            .query_row("SELECT id FROM shows WHERE provider_id = '9'", [], |r| r.get(0))
            .unwrap();
        for _ in 0..5 {
            note_failure(&conn, id);
        }
        let status = status_counts(&conn).unwrap();
        assert_eq!(status.pending, 0);
        assert_eq!(status.enriched, 0);
    }

    #[test]
    fn empty_fresh_details_never_clear_stored_values() {
        let old = TitleDetails {
            genres: vec!["Drama".into()],
            cast: vec!["Someone".into()],
            rating: Some(8.5),
            runtime: Some(100),
            season_list: vec![moonfros_core::details::SeasonInfo {
                season_number: 1,
                name: "Season 1".into(),
                episode_count: 8,
                ..Default::default()
            }],
            ..Default::default()
        };
        let merged = merge_details(&old, &TitleDetails::default());
        assert_eq!(merged.genres, vec!["Drama"]);
        assert_eq!(merged.rating, Some(8.5));
        assert_eq!(merged.season_list.len(), 1);
        // Partial fresh data fills gaps without erasing the rest.
        let fresh = TitleDetails {
            rating: Some(9.0),
            keywords: vec!["magic".into()],
            ..Default::default()
        };
        let merged = merge_details(&old, &fresh);
        assert_eq!(merged.rating, Some(9.0));
        assert_eq!(merged.keywords, vec!["magic"]);
        assert_eq!(merged.cast, vec!["Someone"]);
        assert_eq!(merged.season_list.len(), 1);
    }

    #[test]
    fn storing_empty_details_keeps_the_good_row() {
        let conn = db();
        seed_show(&conn, "tmdb", "77");
        let id: i64 = conn
            .query_row("SELECT id FROM shows WHERE provider_id = '77'", [], |r| r.get(0))
            .unwrap();
        store_details(
            &conn,
            id,
            &TitleDetails {
                genres: vec!["Comedy".into()],
                rating: Some(7.1),
                cast: vec!["A".into()],
                ..Default::default()
            },
        )
        .unwrap();
        store_details(&conn, id, &TitleDetails::default()).unwrap();
        let stored = show_details(&conn, id).unwrap();
        assert_eq!(stored.genres, vec!["Comedy"]);
        assert_eq!(stored.rating, Some(7.1));
        assert_eq!(stored.cast, vec!["A"]);
    }

    #[test]
    fn batch_without_network_keys_reports_clear_failure_and_keeps_rows() {
        let conn = db();
        seed_show(&conn, "tmdb", "603");
        let report = enrich_batch(&conn, 5).unwrap();
        assert_eq!(report.processed, 1);
        assert_eq!(report.succeeded, 0);
        assert!(report.failed.iter().any(|f| f.contains("TMDB API key is not set")));
        let details: Option<String> = conn
            .query_row("SELECT details_json FROM shows WHERE provider_id = '603'", [], |r| r.get(0))
            .unwrap();
        assert!(details.is_none());
    }
}
