//! Discovery, recommendations and library health.
//!
//! Everything here reads the local library and cached metadata. No network
//! calls are made, so every row works offline.

use std::collections::{HashMap, HashSet};

use moonfros_core::metadata::normalize_title;
use moonfros_core::recommend::{rank, RecTitle};
use moonfros_core::TitleDetails;
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::library::{overview, LibEntry};

#[derive(Debug, Clone, Serialize)]
pub struct DiscoverItem {
    /// `s:<series_key>` for a series, `m:<media id>` for a movie.
    pub key: String,
    /// Series key for `openSeries`, or the movie path for playback.
    pub target: String,
    pub path: String,
    pub start_ms: i64,
    pub title: String,
    pub year: Option<i64>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub overview: Option<String>,
    pub kind: String,
    pub meta: String,
    pub reason: String,
    pub strength: String,
    pub progress: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiscoverRow {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub items: Vec<DiscoverItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Discovery {
    pub rows: Vec<DiscoverRow>,
    pub total_titles: i64,
    pub enriched_titles: i64,
}

struct Title {
    key: String,
    series_key: String,
    path: String,
    start_ms: i64,
    title: String,
    year: Option<i64>,
    poster: Option<String>,
    backdrop: Option<String>,
    overview: Option<String>,
    kind: String,
    anime: bool,
    meta: String,
    next_label: String,
    progress: f64,
    started: bool,
    finished: bool,
    last_watched: String,
    added_at: String,
    rating: Option<f64>,
    details: Option<TitleDetails>,
    rec: RecTitle,
}

fn resume_ms(e: &LibEntry) -> i64 {
    if e.watched || e.duration_ms <= 0 {
        return 0;
    }
    if e.position_ms < 1000 || e.position_ms > e.duration_ms - 1000 {
        return 0;
    }
    e.position_ms
}

fn percent(e: &LibEntry) -> f64 {
    if e.watched || e.duration_ms <= 0 {
        return 0.0;
    }
    ((e.position_ms as f64 / e.duration_ms as f64) * 100.0).clamp(0.0, 100.0)
}

fn ep_label(e: &LibEntry) -> String {
    if let (Some(s), Some(ep)) = (e.season, e.episode) {
        return format!("S{s:02}E{ep:02}");
    }
    if let Some(a) = e.absolute {
        return format!("Episode {a}");
    }
    e.title.clone()
}

fn build_titles(entries: &[LibEntry]) -> Vec<Title> {
    let mut out: Vec<Title> = Vec::new();

    // Series: episodes that share a series key.
    let mut groups: HashMap<String, Vec<&LibEntry>> = HashMap::new();
    for e in entries {
        if e.kind == "episode" {
            if !e.series_key.is_empty() {
                groups.entry(e.series_key.clone()).or_default().push(e);
            }
        }
    }
    let mut group_keys: Vec<&String> = groups.keys().collect();
    group_keys.sort();
    for key in group_keys {
        let mut list = groups[key].clone();
        list.sort_by_key(|e| (e.season.unwrap_or(0), e.episode.or(e.absolute).unwrap_or(0), e.id));
        let first = list[0];
        let details = list.iter().find_map(|e| e.details.clone());
        let meta_entry = list
            .iter()
            .find(|e| e.meta_title.is_some())
            .copied()
            .unwrap_or(first);
        let title = meta_entry
            .meta_title
            .clone()
            .or_else(|| {
                let t = first.series_title.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_string())
                }
            })
            .unwrap_or_else(|| first.title.clone());
        let year = list
            .iter()
            .find_map(|e| e.meta_year.or(e.year))
            .or(first.year);
        let poster = list.iter().find_map(|e| e.meta_poster.clone());
        let backdrop = list.iter().find_map(|e| e.meta_backdrop.clone());
        let overview = list.iter().find_map(|e| e.meta_overview.clone());
        let anime = details
            .as_ref()
            .and_then(|d| d.anime_format.clone())
            .is_some()
            || list
                .iter()
                .any(|e| e.tags.iter().any(|t| t.eq_ignore_ascii_case("anime")));
        let next = list
            .iter()
            .find(|e| resume_ms(e) > 0)
            .or_else(|| list.iter().find(|e| !e.watched))
            .copied()
            .unwrap_or(first);
        let started = list.iter().any(|e| e.watched || resume_ms(e) > 0);
        let finished = list.iter().all(|e| e.watched);
        let last_watched = list
            .iter()
            .filter_map(|e| e.watched_at.clone())
            .max()
            .unwrap_or_default();
        let added_at = list
            .iter()
            .map(|e| e.added_at.clone())
            .max()
            .unwrap_or_default();
        let rating = details.as_ref().and_then(|d| d.rating);
        let meta = format!(
            "{} · {} episodes{}",
            year.map(|y| y.to_string()).unwrap_or_else(|| "Series".to_string()),
            list.len(),
            if list.iter().any(|e| e.tags.iter().any(|t| t.eq_ignore_ascii_case("anime"))) {
                " · Anime"
            } else {
                ""
            }
        );
        let rec = RecTitle {
            key: format!("s:{key}"),
            year,
            details: details.clone().unwrap_or_default(),
            watched: finished,
        };
        out.push(Title {
            key: format!("s:{key}"),
            series_key: key.clone(),
            path: next.path.clone(),
            start_ms: resume_ms(next),
            title,
            year,
            poster,
            backdrop,
            overview,
            kind: "series".to_string(),
            anime,
            meta,
            next_label: ep_label(next),
            progress: percent(next),
            started,
            finished,
            last_watched,
            added_at,
            rating,
            details,
            rec,
        });
    }

    // Movies: standalone items.
    for e in entries.iter().filter(|e| e.kind == "movie") {
        let title = e.meta_title.clone().unwrap_or_else(|| e.title.clone());
        let year = e.meta_year.or(e.year);
        let details = e.details.clone();
        let rating = details.as_ref().and_then(|d| d.rating);
        let minutes = details
            .as_ref()
            .and_then(|d| d.runtime)
            .filter(|m| *m > 0)
            .or_else(|| {
                if e.duration_ms > 0 {
                    Some((e.duration_ms / 60_000).max(1))
                } else {
                    None
                }
            });
        let quality = e.quality.first().cloned().unwrap_or_default();
        let meta = [
            year.map(|y| y.to_string()).unwrap_or_default(),
            minutes.map(|m| format!("{m} min")).unwrap_or_default(),
            quality,
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let finished = e.watched;
        let rec = RecTitle {
            key: format!("m:{}", e.id),
            year,
            details: details.clone().unwrap_or_default(),
            watched: finished,
        };
        out.push(Title {
            key: format!("m:{}", e.id),
            series_key: String::new(),
            path: e.path.clone(),
            start_ms: resume_ms(e),
            title,
            year,
            poster: e.meta_poster.clone(),
            backdrop: e.meta_backdrop.clone(),
            overview: e.meta_overview.clone(),
            kind: "movie".to_string(),
            anime: false,
            meta,
            next_label: String::new(),
            progress: percent(e),
            started: finished || resume_ms(e) > 0,
            finished,
            last_watched: e.watched_at.clone().unwrap_or_default(),
            added_at: e.added_at.clone(),
            rating,
            details,
            rec,
        });
    }
    out
}

fn item_of(t: &Title, reason: String, strength: String) -> DiscoverItem {
    DiscoverItem {
        key: t.key.clone(),
        target: if t.kind == "series" {
            t.series_key.clone()
        } else {
            t.path.clone()
        },
        path: t.path.clone(),
        start_ms: t.start_ms,
        title: t.title.clone(),
        year: t.year,
        poster: t.poster.clone(),
        backdrop: t.backdrop.clone(),
        overview: t.overview.clone(),
        kind: t.kind.clone(),
        meta: t.meta.clone(),
        reason,
        strength,
        progress: t.progress,
    }
}

/// Builds every discovery row for the active profile.
pub(crate) fn discovery(conn: &Connection) -> Result<Discovery, String> {
    let view = overview(conn)?;
    let titles = build_titles(&view.entries);
    let recs: Vec<RecTitle> = titles.iter().map(|t| t.rec.clone()).collect();
    let by_key: HashMap<&str, &Title> = titles.iter().map(|t| (t.key.as_str(), t)).collect();
    let enriched_titles = crate::details::status_counts(conn)?.enriched;

    let mut rows: Vec<DiscoverRow> = Vec::new();

    // Seeds: started titles with details, in-progress first, then by recency.
    let mut seeds: Vec<&Title> = titles
        .iter()
        .filter(|t| t.started && !t.details.as_ref().map(|d| d.is_empty()).unwrap_or(true))
        .collect();
    seeds.sort_by(|a, b| {
        b.last_watched
            .cmp(&a.last_watched)
            .then_with(|| b.progress.partial_cmp(&a.progress).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.key.cmp(&b.key))
    });
    for seed in seeds.iter().take(2) {
        let ranked = rank(&seed.rec, &recs, 10, true);
        let items: Vec<DiscoverItem> = ranked
            .into_iter()
            .filter_map(|(key, explanation)| {
                let target = by_key.get(key.as_str())?;
                if explanation.score < 3.0 {
                    return None;
                }
                let reason = explanation
                    .reasons
                    .iter()
                    .take(2)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" · ");
                Some(item_of(target, reason, explanation.strength))
            })
            .take(10)
            .collect();
        if !items.is_empty() {
            rows.push(DiscoverRow {
                id: format!("because:{}", seed.key),
                title: format!("Because you watched {}", seed.title),
                subtitle: "Recommended from your library by shared genres, cast, crew and more".to_string(),
                items,
            });
        }
    }

    // Next episode of series already started.
    let mut next_series: Vec<&Title> = titles
        .iter()
        .filter(|t| t.kind == "series" && t.started && !t.finished)
        .collect();
    next_series.sort_by(|a, b| b.last_watched.cmp(&a.last_watched).then_with(|| a.key.cmp(&b.key)));
    if !next_series.is_empty() {
        let items = next_series
            .into_iter()
            .take(14)
            .map(|t| {
                let reason = if t.progress > 0.0 && t.start_ms > 0 {
                    format!("Resume {} · {}", t.next_label, t.title)
                } else {
                    format!("Next: {} · {}", t.next_label, t.title)
                };
                item_of(t, reason, String::new())
            })
            .collect();
        rows.push(DiscoverRow {
            id: "next_episode".to_string(),
            title: "Your next episode".to_string(),
            subtitle: "The next unwatched episode of series you started".to_string(),
            items,
        });
    }

    // Hidden gems: unwatched, well rated.
    let mut gems: Vec<&Title> = titles
        .iter()
        .filter(|t| !t.started && t.rating.unwrap_or(0.0) >= 6.8)
        .collect();
    gems.sort_by(|a, b| {
        b.rating
            .unwrap_or(0.0)
            .partial_cmp(&a.rating.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.title.cmp(&b.title))
    });
    if !gems.is_empty() {
        let items = gems
            .into_iter()
            .take(12)
            .map(|t| {
                let r = t.rating.unwrap_or(0.0);
                item_of(t, format!("Rated {r:.1} · Not watched yet"), String::new())
            })
            .collect();
        rows.push(DiscoverRow {
            id: "hidden_gems".to_string(),
            title: "Hidden gems".to_string(),
            subtitle: "Unwatched titles with strong ratings".to_string(),
            items,
        });
    }

    // Top rated in the library.
    let mut rated: Vec<&Title> = titles.iter().filter(|t| t.rating.is_some()).collect();
    rated.sort_by(|a, b| {
        b.rating
            .unwrap_or(0.0)
            .partial_cmp(&a.rating.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.title.cmp(&b.title))
    });
    if rated.len() >= 3 {
        let items = rated
            .into_iter()
            .take(10)
            .map(|t| {
                let r = t.rating.unwrap_or(0.0);
                item_of(t, format!("Rated {r:.1} in your library"), String::new())
            })
            .collect();
        rows.push(DiscoverRow {
            id: "top_rated".to_string(),
            title: "Top rated in your library".to_string(),
            subtitle: "Your highest rated titles from TMDB and AniList".to_string(),
            items,
        });
    }

    // Anime corner.
    let mut anime: Vec<&Title> = titles.iter().filter(|t| t.anime && !t.started).collect();
    anime.sort_by(|a, b| {
        b.rating
            .unwrap_or(0.0)
            .partial_cmp(&a.rating.unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.title.cmp(&b.title))
    });
    if !anime.is_empty() {
        let items = anime
            .into_iter()
            .take(12)
            .map(|t| {
                let fmt = t
                    .details
                    .as_ref()
                    .and_then(|d| d.anime_format.clone())
                    .unwrap_or_default();
                let reason = match (t.rating, fmt.is_empty()) {
                    (Some(r), false) => format!("Anime · {fmt} · Rated {r:.1}"),
                    (Some(r), true) => format!("Anime · Rated {r:.1}"),
                    (None, false) => format!("Anime · {fmt}"),
                    (None, true) => "Anime in your library".to_string(),
                };
                item_of(t, reason, String::new())
            })
            .collect();
        rows.push(DiscoverRow {
            id: "anime".to_string(),
            title: "Anime corner".to_string(),
            subtitle: "Anime from your library you have not started".to_string(),
            items,
        });
    }

    // Watch again: finished titles.
    let mut again: Vec<&Title> = titles.iter().filter(|t| t.finished).collect();
    again.sort_by(|a, b| b.last_watched.cmp(&a.last_watched).then_with(|| a.title.cmp(&b.title)));
    if !again.is_empty() {
        let items = again
            .into_iter()
            .take(12)
            .map(|t| item_of(t, "You finished this · Watch again".to_string(), String::new()))
            .collect();
        rows.push(DiscoverRow {
            id: "watch_again".to_string(),
            title: "Watch again".to_string(),
            subtitle: "Titles you have finished".to_string(),
            items,
        });
    }

    // Recently added, newest first, to catch anything the other rows skipped.
    let mut fresh: Vec<&Title> = titles.iter().collect();
    fresh.sort_by(|a, b| b.added_at.cmp(&a.added_at).then_with(|| a.title.cmp(&b.title)));
    let fresh_items: Vec<DiscoverItem> = fresh
        .iter()
        .take(14)
        .map(|t| item_of(t, "Recently added to your library".to_string(), String::new()))
        .collect();
    if !fresh_items.is_empty() {
        rows.push(DiscoverRow {
            id: "recent".to_string(),
            title: "Recently added".to_string(),
            subtitle: "Newest files found by the last scans".to_string(),
            items: fresh_items,
        });
    }

    Ok(Discovery {
        rows,
        total_titles: titles.len() as i64,
        enriched_titles,
    })
}

/// Titles similar to one seed, with reasons. `key` is `s:<series_key>` or
/// `m:<media id>` as returned by discovery.
pub(crate) fn similar_for(
    conn: &Connection,
    key: &str,
    limit: usize,
) -> Result<Vec<DiscoverItem>, String> {
    let view = overview(conn)?;
    let titles = build_titles(&view.entries);
    let recs: Vec<RecTitle> = titles.iter().map(|t| t.rec.clone()).collect();
    let by_key: HashMap<&str, &Title> = titles.iter().map(|t| (t.key.as_str(), t)).collect();
    let Some(seed) = titles.iter().find(|t| t.key == key) else {
        return Ok(Vec::new());
    };
    let ranked = rank(&seed.rec, &recs, limit.clamp(1, 20), false);
    Ok(ranked
        .into_iter()
        .filter_map(|(k, explanation)| {
            let target = by_key.get(k.as_str())?;
            let reason = explanation.reasons.iter().take(2).cloned().collect::<Vec<_>>().join(" · ");
            Some(item_of(target, reason, explanation.strength))
        })
        .collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthMissing {
    pub path: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthDuplicate {
    pub label: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthUnmatched {
    pub title: String,
    pub kind: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthReport {
    pub total_files: i64,
    pub titles: i64,
    pub missing: Vec<HealthMissing>,
    pub missing_count: i64,
    pub duplicates: Vec<HealthDuplicate>,
    pub duplicate_groups: i64,
    pub unmatched: Vec<HealthUnmatched>,
    pub unmatched_count: i64,
    pub enriched_titles: i64,
    pub pending_enrichment: i64,
}

/// Library health: missing files, duplicate episodes or movies, unmatched
/// titles and metadata enrichment progress. Read-only.
pub(crate) fn health_report(conn: &Connection) -> Result<HealthReport, String> {
    let view = overview(conn)?;
    let entries = &view.entries;

    let mut missing: Vec<HealthMissing> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT fi.absolute_path,
                        COALESCE(im.title, sh.title, mi.title, mi.parsed_title, fi.relative_path)
                 FROM file_identities fi
                 JOIN media_items mi ON mi.id = fi.media_item_id
                 LEFT JOIN shows sh ON sh.id = mi.show_id
                 LEFT JOIN item_metadata im ON im.media_item_id = mi.id
                 WHERE fi.missing = 1
                 ORDER BY fi.absolute_path COLLATE NOCASE
                 LIMIT 200",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(HealthMissing {
                    path: r.get(0)?,
                    title: r.get(1)?,
                })
            })
            .map_err(|e| e.to_string())?;
        for row in rows {
            missing.push(row.map_err(|e| e.to_string())?);
        }
    }
    let missing_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM file_identities WHERE missing = 1", [], |r| r.get(0))
        .unwrap_or(0);

    // Duplicates: two files for the same episode of a series, or two files for
    // the same movie title and year.
    let mut episode_groups: HashMap<(String, i64, i64), Vec<&LibEntry>> = HashMap::new();
    for e in entries.iter().filter(|e| e.kind == "episode") {
        let num = e.episode.or(e.absolute).unwrap_or(0);
        if num == 0 || e.series_key.is_empty() {
            continue;
        }
        episode_groups
            .entry((e.series_key.clone(), e.season.unwrap_or(0), num))
            .or_default()
            .push(e);
    }
    let mut duplicates: Vec<HealthDuplicate> = Vec::new();
    for ((_, season, episode), list) in episode_groups.iter().filter(|(_, v)| v.len() > 1) {
        let title = list[0]
            .meta_title
            .clone()
            .or_else(|| Some(list[0].series_title.clone()))
            .unwrap_or_else(|| list[0].title.clone());
        duplicates.push(HealthDuplicate {
            label: format!("{title} S{season:02}E{episode:02}"),
            paths: list.iter().map(|e| e.path.clone()).collect(),
        });
    }
    let mut movie_groups: HashMap<(String, Option<i64>), Vec<&LibEntry>> = HashMap::new();
    for e in entries.iter().filter(|e| e.kind == "movie") {
        let title = e.meta_title.clone().unwrap_or_else(|| e.title.clone());
        movie_groups
            .entry((normalize_title(&title), e.meta_year.or(e.year)))
            .or_default()
            .push(e);
    }
    for ((_, year), list) in movie_groups.iter().filter(|(_, v)| v.len() > 1) {
        let title = list[0].meta_title.clone().unwrap_or_else(|| list[0].title.clone());
        duplicates.push(HealthDuplicate {
            label: match year {
                Some(y) => format!("{title} ({y})"),
                None => title,
            },
            paths: list.iter().map(|e| e.path.clone()).collect(),
        });
    }
    duplicates.sort_by(|a, b| a.label.cmp(&b.label));
    let duplicate_groups = duplicates.len() as i64;
    duplicates.truncate(60);

    // Unmatched titles: no saved metadata at all.
    let mut unmatched: Vec<HealthUnmatched> = Vec::new();
    let mut seen_series: HashSet<String> = HashSet::new();
    for e in entries {
        if e.kind == "episode" && e.meta_title.is_none() && !e.series_key.is_empty() {
            if seen_series.insert(e.series_key.clone()) {
                unmatched.push(HealthUnmatched {
                    title: e.series_title.clone(),
                    kind: "series".to_string(),
                    path: e.path.clone(),
                });
            }
        }
    }
    for e in entries.iter().filter(|e| e.kind == "movie") {
        if e.meta_title.is_none() && !e.has_override {
            unmatched.push(HealthUnmatched {
                title: e.title.clone(),
                kind: "movie".to_string(),
                path: e.path.clone(),
            });
        }
    }
    unmatched.sort_by(|a, b| a.title.cmp(&b.title));
    let unmatched_count = unmatched.len() as i64;
    unmatched.truncate(200);

    let enrich = crate::details::status_counts(conn)?;

    Ok(HealthReport {
        total_files: entries.len() as i64,
        titles: build_titles(entries).len() as i64,
        missing,
        missing_count,
        duplicates,
        duplicate_groups,
        unmatched,
        unmatched_count,
        enriched_titles: enrich.enriched,
        pending_enrichment: enrich.pending,
    })
}

/// Debug-only helper for on-screen tests: gives every unmatched media item a
/// show with sample details, without using the network. Release builds refuse.
#[tauri::command]
pub fn uitest_seed_details(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<u32, String> {
    if !cfg!(debug_assertions) {
        return Err("test hook is disabled in release builds".to_string());
    }
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    let items: Vec<(i64, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, COALESCE(NULLIF(parsed_title, ''), NULLIF(title, ''), 'Untitled')
                 FROM media_items WHERE show_id IS NULL ORDER BY id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let sample = |lower: &str| -> TitleDetails {
        let value = if lower.contains("matrix") {
            let mut v = serde_json::json!({
                "genres": ["Action", "Science Fiction"],
                "keywords": ["dystopia", "artificial reality"],
                "cast": ["Keanu Reeves", "Laurence Fishburne"],
                "cast_details": [
                    {"name": "Keanu Reeves", "character": "Neo", "photo": null},
                    {"name": "Laurence Fishburne", "character": "Morpheus", "photo": null}
                ],
                "tagline": "Freedom is what you do with what's been done to you.",
                "directors": ["Lana Wachowski"],
                "studios": ["Warner Bros."],
                "language": "en", "country": "US", "content_rating": "R",
                "status": "Released", "runtime": 136, "rating": 8.2,
                "first_air_date": "1999-03-31"
            });
            if lower.contains("reloaded") {
                v["first_air_date"] = serde_json::json!("2003-05-15");
            }
            v
        } else if lower.contains("frieren") {
            serde_json::json!({
                "genres": ["Fantasy", "Adventure"],
                "keywords": ["magic", "journey"],
                "cast": ["Atsumi Tanezaki"],
                "directors": ["Keiichiro Saito"],
                "studios": ["Madhouse"],
                "language": "ja", "country": "JP", "status": "Finished",
                "runtime": 24, "rating": 8.9, "episodes": 28,
                "anime_format": "TV", "first_air_date": "2023-09-29"
            })
        } else {
            serde_json::json!({
                "genres": ["Drama", "Crime"],
                "keywords": ["family"],
                "cast": ["Bryan Cranston"],
                "directors": ["Vince Gilligan"],
                "studios": ["Sony Pictures Television"],
                "language": "en", "country": "US", "status": "Returning Series",
                "runtime": 45, "rating": 8.5, "first_air_date": "2010-01-20"
            })
        };
        serde_json::from_value(value).unwrap_or_default()
    };
    let mut seeded = 0u32;
    for (id, title) in items {
        let details = sample(&title.to_lowercase());
        let json = serde_json::to_string(&details).map_err(|e| e.to_string())?;
        let genres = serde_json::to_string(&details.genres).map_err(|e| e.to_string())?;
        let year = details
            .first_air_date
            .as_deref()
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse::<i64>().ok());
        conn.execute(
            "INSERT INTO shows (title, year, provider, provider_id, details_json, genres, enriched_at)
             VALUES (?1, ?2, 'tmdb', ?3, ?4, ?5, datetime('now'))",
            params![title, year, format!("uitest-{id}"), json, genres],
        )
        .map_err(|e| e.to_string())?;
        let show_id = conn.last_insert_rowid();
        conn.execute(
            "UPDATE media_items SET show_id = ?1 WHERE id = ?2",
            params![show_id, id],
        )
        .map_err(|e| e.to_string())?;
        seeded += 1;
    }
    Ok(seeded)
}

#[tauri::command]
pub fn discover_get(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<Discovery, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    discovery(&conn)
}

#[tauri::command]
pub fn similar_titles(
    state: tauri::State<'_, crate::storage::Database>,
    key: String,
    limit: Option<u32>,
) -> Result<Vec<DiscoverItem>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    similar_for(&conn, &key, limit.unwrap_or(10) as usize)
}

#[tauri::command]
pub fn library_health(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<HealthReport, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    health_report(&conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut path = std::env::temp_dir();
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            path.push(format!("moonfros_discover_{tag}_{}_{n}", std::process::id()));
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

    fn set_details(conn: &Connection, series_folder: &str, details: &TitleDetails) {
        let json = serde_json::to_string(details).unwrap();
        conn.execute(
            "UPDATE shows SET details_json = ?1, genres = ?2, enriched_at = datetime('now')
             WHERE title = ?3",
            params![
                json,
                serde_json::to_string(&details.genres).unwrap(),
                series_folder
            ],
        )
        .unwrap();
    }

    /// Scanned paths carry the Windows verbatim prefix, so tests match files by
    /// their name and use the stored path.
    fn stored_path(conn: &Connection, file: &Path) -> String {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        overview(conn)
            .unwrap()
            .entries
            .into_iter()
            .find(|e| e.path.ends_with(&name))
            .map(|e| e.path)
            .unwrap_or_else(|| panic!("no stored entry for {name}"))
    }

    fn attach_show(conn: &Connection, file: &Path, show_title: &str) {
        conn.execute(
            "INSERT INTO shows (title, year, provider, provider_id, overview)
             VALUES (?1, 2020, 'tmdb', ?2, 'Overview')",
            params![show_title, show_title],
        )
        .unwrap();
        let show_id = conn.last_insert_rowid();
        let path = stored_path(conn, file);
        conn.execute(
            "UPDATE media_items SET show_id = ?1, title = ?2
             WHERE id = (SELECT media_item_id FROM file_identities WHERE absolute_path = ?3)",
            params![show_id, show_title, path],
        )
        .unwrap();
    }

    fn watch(conn: &Connection, file: &Path, position_ms: i64, duration_ms: i64, watched: bool) {
        let path = stored_path(conn, file);
        let media_id: i64 = conn
            .query_row(
                "SELECT media_item_id FROM file_identities WHERE absolute_path = ?1",
                params![path],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO playback_progress (profile_id, media_item_id, position_ms, duration_ms, watched, updated_at)
             VALUES (1, ?1, ?2, ?3, ?4, datetime('now'))
             ON CONFLICT(profile_id, media_item_id) DO UPDATE SET
                 position_ms = excluded.position_ms, duration_ms = excluded.duration_ms, watched = excluded.watched",
            params![media_id, position_ms, duration_ms, watched as i64],
        )
        .unwrap();
    }

    #[test]
    fn discovery_explains_why_a_title_is_recommended() {
        let dir = TempDir::new("recs");
        let space = touch(dir.path(), "Sci-Fi/Cosmos.2020.mkv");
        let action = touch(dir.path(), "Sci-Fi/Stars.2021.mkv");
        let doc = touch(dir.path(), "Sci-Fi/Ocean.Doc.2019.mkv");
        let mut conn = db();
        crate::library::scan(&mut conn, dir.path()).unwrap();

        let base = TitleDetails {
            genres: vec!["Science Fiction".to_string(), "Adventure".to_string()],
            cast: vec!["Actor One".to_string()],
            keywords: vec!["space".to_string()],
            language: Some("en".to_string()),
            country: Some("US".to_string()),
            rating: Some(8.0),
            ..Default::default()
        };
        let doc_details = TitleDetails {
            genres: vec!["Documentary".to_string()],
            cast: vec!["Someone Else".to_string()],
            language: Some("en".to_string()),
            country: Some("US".to_string()),
            ..Default::default()
        };
        attach_show(&conn, &space, "Cosmos");
        attach_show(&conn, &action, "Stars");
        attach_show(&conn, &doc, "Ocean Doc");
        set_details(&conn, "Cosmos", &base);
        set_details(&conn, "Stars", &base);
        set_details(&conn, "Ocean Doc", &doc_details);
        watch(&conn, &space, 120_000, 600_000, false);

        let d = discovery(&conn).unwrap();
        let row = d
            .rows
            .iter()
            .find(|r| r.id.starts_with("because:"))
            .expect("a because-you-watched row");
        assert!(row.title.contains("Cosmos"));
        assert!(row.items.iter().any(|i| i.title == "Stars"));
        assert!(!row.items.iter().any(|i| i.title == "Ocean Doc"));
        let stars = row.items.iter().find(|i| i.title == "Stars").unwrap();
        assert_eq!(stars.kind, "movie");
        assert!(stars.reason.contains("Science Fiction"), "reason: {}", stars.reason);
        assert!(matches!(stars.strength.as_str(), "Good match" | "Strong match" | "Similar"));
    }

    #[test]
    fn similar_titles_returns_reasons_and_skips_the_seed() {
        let dir = TempDir::new("similar");
        let a = touch(dir.path(), "Shows/Alpha.Show/Season 1/Alpha.Show.S01E01.mkv");
        let b = touch(dir.path(), "Shows/Beta.Show/Season 1/Beta.Show.S01E01.mkv");
        let c = touch(dir.path(), "Shows/Gamma.Show/Season 1/Gamma.Show.S01E01.mkv");
        let mut conn = db();
        crate::library::scan(&mut conn, dir.path()).unwrap();
        let details = TitleDetails {
            genres: vec!["Drama".to_string(), "Crime".to_string()],
            ..Default::default()
        };
        let other = TitleDetails {
            genres: vec!["Comedy".to_string()],
            ..Default::default()
        };
        attach_show(&conn, &a, "Alpha Show");
        attach_show(&conn, &b, "Beta Show");
        attach_show(&conn, &c, "Gamma Show");
        set_details(&conn, "Alpha Show", &details);
        set_details(&conn, "Beta Show", &details);
        set_details(&conn, "Gamma Show", &other);
        let stored_a = stored_path(&conn, &a);
        let view = overview(&conn).unwrap();
        let alpha_key = view
            .entries
            .iter()
            .find(|e| e.path == stored_a)
            .unwrap()
            .series_key
            .clone();
        let similar = similar_for(&conn, &format!("s:{alpha_key}"), 10).unwrap();
        assert!(similar.iter().any(|i| i.title == "Beta Show"));
        assert!(!similar.iter().any(|i| i.title == "Alpha Show"));
        let beta = similar.iter().find(|i| i.title == "Beta Show").unwrap();
        assert!(beta.reason.contains("Drama"));
        assert_eq!(beta.kind, "series");
        assert!(!beta.target.is_empty());
    }

    #[test]
    fn health_finds_duplicates_missing_and_unmatched() {
        let dir = TempDir::new("health");
        let ep1 = touch(dir.path(), "Shows/My Show/Season 1/My.Show.S01E01.720p.mkv");
        let ep1_dup = touch(dir.path(), "Shows/My Show/Season 1/My.Show.S01E01.1080p.mkv");
        let ep2 = touch(dir.path(), "Shows/My Show/Season 1/My.Show.S01E02.mkv");
        let _film = touch(dir.path(), "Films/Some.Film.2020.mkv");
        let mut conn = db();
        crate::library::scan(&mut conn, dir.path()).unwrap();
        // Metadata on the series only, so the movie stays unmatched.
        attach_show(&conn, &ep1, "My Show");
        let ep1_path = stored_path(&conn, &ep1);
        let ep1_dup_path = stored_path(&conn, &ep1_dup);
        let ep2_path = stored_path(&conn, &ep2);
        let show_id: i64 = conn
            .query_row("SELECT id FROM shows WHERE title = 'My Show'", [], |r| r.get(0))
            .unwrap();
        conn.execute(
            "UPDATE shows SET provider_id = '1' WHERE id = ?1",
            params![show_id],
        )
        .unwrap();
        for path in [&ep2_path, &ep1_dup_path] {
            conn.execute(
                "UPDATE media_items SET show_id = ?1 WHERE id = (SELECT media_item_id FROM file_identities WHERE absolute_path = ?2)",
                params![show_id, path],
            )
            .unwrap();
        }
        // Remove one episode file and rescan to mark it missing.
        fs::remove_file(&ep2).unwrap();
        crate::library::scan(&mut conn, dir.path()).unwrap();
        let report = health_report(&conn).unwrap();
        assert_eq!(report.total_files, 3);
        assert_eq!(report.missing_count, 1);
        assert!(report.missing.iter().any(|m| m.path == ep2_path));
        assert_eq!(report.duplicate_groups, 1);
        assert!(report.duplicates[0].label.contains("S01E01"));
        assert_eq!(report.duplicates[0].paths.len(), 2);
        assert!(report.duplicates[0].paths.iter().any(|p| p == &ep1_path));
        assert!(report.duplicates[0].paths.iter().any(|p| p == &ep1_dup_path));
        assert_eq!(report.unmatched_count, 1);
        assert_eq!(report.unmatched[0].title, "Some Film");
        assert_eq!(report.pending_enrichment, 1);
    }
}
