//! Metadata providers: AniList and TMDB, with query cleanup and caching.
//!
//! AniList needs no key, so anime lookups work out of the box. TMDB needs the
//! user's API key, stored in the local `settings` table and never in the repo.
//! Provider responses are cached in `metadata_cache` for seven days.

use moonfros_core::details::TitleDetails;
use moonfros_core::metadata::{
    best_match, normalize_title, MetadataCandidate, MetadataProvider, MetadataQuery,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::HashSet;

pub struct AniList;

pub struct Tmdb {
    pub api_key: String,
}

const SETTING_TMDB_KEY: &str = "tmdb_api_key";

pub(crate) fn encode(input: &str) -> String {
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

/// Removes the parts of a release name that no metadata provider indexes:
/// episode numbers, fansub brackets, codec/resolution tags and years.
fn clean_query(input: &str) -> String {
    let mut text = input.trim().to_string();
    // [Group] and (Year) blocks carry no title information.
    let mut stripped = String::with_capacity(text.len());
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => stripped.push(c),
            _ => {}
        }
    }
    text = stripped;
    // S01E02, 1x02, E12, and bare episode numbers.
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let rest: String = chars[i..].iter().collect();
        let lower = rest.to_ascii_lowercase();
        let skip = if lower.starts_with("s") {
            let tail = &lower[1..];
            let seq: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            !seq.is_empty()
                && tail.chars().nth(seq.len()).map(|c| c == 'e').unwrap_or(false)
        } else {
            false
        } || {
            let digits: String = lower.chars().take_while(|c| c.is_ascii_digit()).collect();
            let tail = &lower[digits.len()..];
            !digits.is_empty()
                && tail.starts_with('x')
                && tail[1..].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
        };
        if skip {
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == ' ') {
                i += 1;
            }
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    let noise = [
        "2160p", "4k", "1080p", "720p", "480p", "10bit", "8bit", "hdr", "hdr10", "dv",
        "x264", "x265", "h264", "h265", "hevc", "av1", "bluray", "blueray", "webrip",
        "web", "webdl", "hdtv", "dvdrip", "remux", "aac", "dts", "ac3", "eac3", "truehd",
        "dual", "audio", "multi", "mkv", "mp4", "proper", "repack", "extended", "anime",
        "group", "ggroup",
    ];
    let mut words: Vec<String> = out
        .replace(['.', '_', '+'], " ")
        .split_whitespace()
        .filter(|w| {
            let lower = w.trim_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase();
            let parts: Vec<&str> = lower.split('-').collect();
            let is_noise = parts.iter().any(|p| noise.contains(p));
            !is_noise && !(lower.len() == 4 && lower.chars().all(|c| c.is_ascii_digit())
                && (lower.starts_with("19") || lower.starts_with("20")))
        })
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|w| !w.is_empty())
        .collect();
    // A zero-padded leading ordering number (`01 Silent Voice`) is never part
    // of a title. Numbers like `12 Angry Men` and `The 100` are kept.
    if words.len() > 1 {
        let first = &words[0];
        let zero_padded = first.len() == 2
            && first.starts_with('0')
            && first.chars().all(|c| c.is_ascii_digit());
        if zero_padded {
            words.remove(0);
        }
    }
    words.join(" ")
}

/// Search terms we try in order. The first useful result set wins; trying more
/// than one is what keeps `Show.Name.S02E04.1080p` from coming back empty.
fn query_variants(title: &str, year: Option<u16>) -> Vec<(String, Option<u16>)> {
    let original = title.trim();
    let cleaned = clean_query(original);
    fn add(variants: &mut Vec<(String, Option<u16>)>, text: &str, y: Option<u16>) {
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let key = format!(
            "{}|{}",
            normalize_title(&text),
            y.map(|v| v.to_string()).unwrap_or_default()
        );
        let duplicate = variants.iter().any(|(q, qy)| {
            format!("{}|{}", normalize_title(q), qy.map(|v| v.to_string()).unwrap_or_default()) == key
        });
        if !duplicate {
            variants.push((text, y));
        }
    }
    let mut variants: Vec<(String, Option<u16>)> = Vec::new();
    if !cleaned.is_empty() {
        add(&mut variants, &cleaned, None);
        if let Some(y) = year {
            add(&mut variants, &cleaned, Some(y));
        }
    }
    add(&mut variants, original, None);
    let lower = cleaned.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("the ") {
        add(&mut variants, rest, None);
    }
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() > 4 {
        add(&mut variants, &words[..4].join(" "), None);
    }
    variants.truncate(4);
    variants
}

/// Runs all query variants through a provider and merges unique candidates.
fn collect_candidates(
    conn: &Connection,
    provider: &dyn MetadataProvider,
    title: &str,
    year: Option<u16>,
    refresh: bool,
) -> Result<Vec<MetadataCandidate>, String> {
    let mut out: Vec<MetadataCandidate> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut last_error: Option<String> = None;
    for (query, qyear) in query_variants(title, year) {
        let cache_key = format!(
            "search:{}:{}:{}",
            provider.name(),
            normalize_title(&query),
            qyear.map(|y| y.to_string()).unwrap_or_default()
        );
        // A refresh ignores the live cache and asks the provider again; the
        // stale cache is still kept as the offline fallback below.
        let cached = if refresh { None } else { read_cache(conn, &cache_key)? };
        let found = match cached {
            Some(cached) => cached,
            None => match provider.search(&MetadataQuery {
                title: query.clone(),
                year: qyear,
                is_anime: false,
            }) {
                Ok(candidates) => {
                    write_cache(conn, &cache_key, provider.name(), &candidates)?;
                    candidates
                }
                Err(e) => {
                    last_error = Some(e);
                    // Offline: an expired answer is better than no answer.
                    match read_cache_stale(conn, &cache_key)? {
                        Some(cached) => cached,
                        None => continue,
                    }
                }
            },
        };
        for candidate in found {
            if seen.insert(format!("{}:{}", candidate.provider, candidate.provider_id)) {
                out.push(candidate);
            }
        }
        if out.len() >= 20 {
            break;
        }
    }
    if out.is_empty() {
        if let Some(e) = last_error {
            return Err(e);
        }
    }
    Ok(out)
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
            "query": "query ($search: String) { Page(perPage: 8) { media(search: $search, type: ANIME, sort: SEARCH_MATCH) { id title { romaji english } seasonYear description(asHtml: false) coverImage { extraLarge large } bannerImage } } }",
            "variables": { "search": query.title }
        });
        let response = ureq::post("https://graphql.anilist.co")
            .timeout(std::time::Duration::from_secs(20))
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .set("User-Agent", "MoonFros/1.0 (Tentuitive Studios)")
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
                    .pointer("/coverImage/extraLarge")
                    .or_else(|| item.pointer("/coverImage/large"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                backdrop_url: item
                    .get("bannerImage")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                aliases,
                media_type: Some("anime".to_string()),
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
        // `multi` covers films and series in one call, so a TV episode does not
        // come back "not found" the way a movie-only search did.
        // v3 keys go in the query string; v4 read tokens are JWTs and must be
        // sent as a Bearer header instead.
        let bearer = self.api_key.starts_with("ey") && self.api_key.len() > 40;
        let key_param = if bearer {
            String::new()
        } else {
            format!("api_key={}&", encode(&self.api_key))
        };
        let mut url = format!(
            "https://api.themoviedb.org/3/search/multi?{}query={}&include_adult=false&language=en-US&page=1",
            key_param,
            encode(&query.title)
        );
        if let Some(year) = query.year {
            url.push_str(&format!("&year={year}"));
        }

        let mut request = ureq::get(&url)
            .timeout(std::time::Duration::from_secs(20))
            .set("Accept", "application/json")
            .set("User-Agent", "MoonFros/1.0 (Tentuitive Studios)");
        if bearer {
            request = request.set("Authorization", &format!("Bearer {}", self.api_key));
        }
        let response = match request.call() {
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
            // People are part of a multi search but carry no title to show.
            if item.get("media_type").and_then(|v| v.as_str()) == Some("person") {
                continue;
            }
            let title = item
                .get("title")
                .or_else(|| item.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if title.is_empty() {
                continue;
            }
            let year = item
                .get("release_date")
                .or_else(|| item.get("first_air_date"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.get(0..4))
                .and_then(|s| s.parse::<i64>().ok());
            let original = item
                .get("original_title")
                .or_else(|| item.get("original_name"))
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
                    .map(|p| format!("https://image.tmdb.org/t/p/w780{p}")),
                backdrop_url: item
                    .get("backdrop_path")
                    .and_then(|v| v.as_str())
                    .filter(|p| !p.is_empty())
                    .map(|p| format!("https://image.tmdb.org/t/p/original{p}")),
                aliases,
                media_type: item
                    .get("media_type")
                    .and_then(|v| v.as_str())
                    .filter(|t| *t == "movie" || *t == "tv")
                    .map(str::to_string),
            });
        }
        Ok(out)
    }
}

pub(crate) const DETAILS_OK: &str = "ok";
pub(crate) const DETAILS_PARTIAL: &str = "partial";
pub(crate) const DETAILS_UNAVAILABLE: &str = "unavailable";
pub(crate) const DETAILS_SKIPPED: &str = "skipped";

#[derive(Debug, Clone, Serialize)]
pub struct MetadataResult {
    pub provider: String,
    pub provider_id: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
    pub poster_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub score: f64,
    pub query: String,
    /// "movie", "tv" or "anime" when the provider told us.
    pub media_type: Option<String>,
    /// How the coordinated detail fetch went: ok, partial, unavailable or
    /// skipped (search suggestions are fetched before any details are asked for).
    pub details_status: String,
    pub details_error: Option<String>,
    /// Rating, cast and crew, studios and the series season list.
    pub details: Option<TitleDetails>,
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

/// The cached answer even after it expired. Used when the network is down, so
/// an offline app keeps the results it already knows instead of failing.
fn read_cache_stale(conn: &Connection, key: &str) -> Result<Option<Vec<MetadataCandidate>>, String> {
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM metadata_cache WHERE key = ?1",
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

/// Whether the path looks like an episode, used only as a hint when the
/// provider did not tell us if the title is a film or a series.
fn path_media_type(path: &str) -> &'static str {
    let parsed = moonfros_core::parse_path(path);
    if parsed.kind == moonfros_core::MediaKind::Episode
        || parsed.season.is_some()
        || parsed.episode.is_some()
    {
        "tv"
    } else {
        "movie"
    }
}

fn infer_media_type(
    conn: &Connection,
    provider: &str,
    provider_id: &str,
    hint: Option<&str>,
) -> String {
    if let Some(h) = hint.map(str::trim).filter(|h| !h.is_empty()) {
        return match h.to_ascii_lowercase().as_str() {
            "tv" | "series" => "tv".to_string(),
            "anime" => "anime".to_string(),
            _ => "movie".to_string(),
        };
    }
    if !provider.eq_ignore_ascii_case("tmdb") {
        return "anime".to_string();
    }
    if let Ok(Some(show_id)) = crate::details::show_id_for(conn, provider, provider_id) {
        if let Ok(has_episodes) = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM media_items WHERE show_id = ?1 AND kind = 'episode')",
            params![show_id],
            |r| r.get::<_, i64>(0),
        ) {
            if has_episodes != 0 {
                return "tv".to_string();
            }
        }
    }
    "movie".to_string()
}

fn details_look_partial(d: &TitleDetails) -> bool {
    d.genres.is_empty()
        || d.rating.is_none()
        || (d.cast_details.is_empty() && d.directors.is_empty() && d.writers.is_empty())
}

/// The coordinated detail fetch. Called after a match is saved or chosen:
/// one provider request brings the basic fields, rating, cast and crew and -
/// for series - the season-by-season episode data. Results are merged over
/// what was stored, so an empty or partial answer never clears good metadata.
/// A plain lookup reuses stored details (works offline); `refresh` asks the
/// provider again and still falls back to the stored set when that fails.
pub(crate) fn attach_details(
    conn: &Connection,
    result: &mut MetadataResult,
    media_type_hint: Option<&str>,
    refresh: bool,
) {
    let provider = result.provider.to_ascii_lowercase();
    if provider != "anilist" && provider != "tmdb" {
        result.details = None;
        result.details_status = DETAILS_SKIPPED.to_string();
        result.details_error = None;
        return;
    }
    let existing = crate::details::show_id_for(conn, &result.provider, &result.provider_id)
        .ok()
        .flatten()
        .and_then(|id| crate::details::show_details(conn, id).ok())
        .filter(|d| !d.is_empty());
    if !refresh {
        if let Some(cached) = existing {
            result.details_status = if details_look_partial(&cached) {
                DETAILS_PARTIAL
            } else {
                DETAILS_OK
            }
            .to_string();
            result.details = Some(cached);
            result.details_error = None;
            return;
        }
    }
    let hint = media_type_hint.or(result.media_type.as_deref());
    let media_type = infer_media_type(conn, &result.provider, &result.provider_id, hint);
    let tmdb_key = crate::details::tmdb_key(conn).ok();
    match crate::details::fetch_details(
        &result.provider,
        &result.provider_id,
        &media_type,
        tmdb_key.as_deref(),
    ) {
        Ok(fresh) if !fresh.is_empty() => {
            let merged = match &existing {
                Some(old) => crate::details::merge_details(old, &fresh),
                None => fresh.clone(),
            };
            if let Ok(Some(show_id)) =
                crate::details::show_id_for(conn, &result.provider, &result.provider_id)
            {
                if let Err(e) = crate::details::store_details(conn, show_id, &fresh) {
                    tracing::warn!(error = %e, "title details were not stored");
                }
            }
            result.details_status = if details_look_partial(&merged) {
                DETAILS_PARTIAL
            } else {
                DETAILS_OK
            }
            .to_string();
            result.details_error = None;
            result.details = Some(merged);
        }
        // An empty answer is a failed detail fetch, not a reason to erase
        // anything that was already known.
        Ok(_) => {
            result.details = existing;
            result.details_status = if result.details.is_some() {
                DETAILS_PARTIAL
            } else {
                DETAILS_UNAVAILABLE
            }
            .to_string();
            result.details_error = Some("The provider returned no extra details.".to_string());
        }
        Err(e) => {
            result.details = existing;
            result.details_status = if result.details.is_some() {
                DETAILS_PARTIAL
            } else {
                DETAILS_UNAVAILABLE
            }
            .to_string();
            result.details_error = Some(e);
        }
    }
}

/// Parses `path`, asks the right provider, and returns the best match together
/// with its details. `refresh` bypasses the search cache and asks the provider
/// for the whole set again.
pub(crate) fn fetch_with(
    conn: &mut Connection,
    path: &str,
    refresh: bool,
) -> Result<MetadataResult, String> {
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

    let candidates = collect_candidates(conn, provider.as_ref(), &title, parsed.year, refresh)?;

    if candidates.is_empty() {
        return Err(format!(
            "{} found no match for {:?}. Open Info to edit the search words.",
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

    let mut result = MetadataResult {
        provider: best.provider.clone(),
        provider_id: best.provider_id.clone(),
        title: best.title.clone(),
        year: best.year,
        overview: best.overview.clone(),
        poster_url: best.poster_url.clone(),
        backdrop_url: best.backdrop_url.clone(),
        score,
        query: title,
        media_type: best.media_type.clone(),
        details_status: DETAILS_SKIPPED.to_string(),
        details_error: None,
        details: None,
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
            backdrop_url: result.backdrop_url.clone(),
        },
    );
    cache_poster(conn, &result);
    // The provider told us whether this is a film or a series; the path is
    // only a fallback when an older cache entry has no media type.
    let hint = result
        .media_type
        .clone()
        .unwrap_or_else(|| path_media_type(path).to_string());
    attach_details(conn, &mut result, Some(&hint), refresh);
    Ok(result)
}

/// Parses `path`, asks the right provider, and returns the best match.
pub fn fetch(conn: &mut Connection, path: &str) -> Result<MetadataResult, String> {
    fetch_with(conn, path, false)
}

fn provider_for(
    conn: &Connection,
    is_anime: bool,
    choice: Option<&str>,
) -> Result<Box<dyn MetadataProvider>, String> {
    match choice.unwrap_or(if is_anime { "anilist" } else { "tmdb" }) {
        "anilist" => Ok(Box::new(AniList)),
        _ => {
            let key = get_setting(conn, SETTING_TMDB_KEY)?
                .filter(|k| !k.trim().is_empty())
                .ok_or_else(|| {
                    "TMDB API key is not set. Add it in Settings, or choose AniList.".to_string()
                })?;
            Ok(Box::new(Tmdb { api_key: key }))
        }
    }
}

/// Searches with a title the user can edit, and returns every candidate, best
/// first. This is what the Info panel uses when the automatic match fails.
pub fn search(
    conn: &mut Connection,
    path: &str,
    query: &str,
    year: Option<i64>,
    choice: Option<&str>,
) -> Result<Vec<MetadataResult>, String> {
    search_with(conn, path, query, year, choice, false)
}

pub(crate) fn search_with(
    conn: &mut Connection,
    path: &str,
    query: &str,
    year: Option<i64>,
    choice: Option<&str>,
    refresh: bool,
) -> Result<Vec<MetadataResult>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err("type a title to search for".to_string());
    }
    let parsed = moonfros_core::parse_path(path);
    let is_anime = choice == Some("anilist") || (choice.is_none() && (parsed.is_anime || parsed.is_ova));
    let provider = provider_for(conn, is_anime, choice)?;
    let search_year = year.and_then(|y| u16::try_from(y).ok()).or(parsed.year);
    let candidates = collect_candidates(conn, provider.as_ref(), trimmed, search_year, refresh)?;
    let score_query = clean_query(trimmed);
    let score_query = if score_query.is_empty() {
        trimmed
    } else {
        &score_query
    };
    let mut scored: Vec<(f64, MetadataResult)> = candidates
        .into_iter()
        .map(|c| {
            let mut score = moonfros_core::metadata::candidate_score(score_query, &c);
            if let (Some(q), Some(cy)) = (search_year, c.year) {
                if i64::from(q) == cy {
                    score += 0.05;
                }
            }
            let result = MetadataResult {
                provider: c.provider,
                provider_id: c.provider_id,
                title: c.title,
                year: c.year,
                overview: c.overview,
                poster_url: c.poster_url,
                backdrop_url: c.backdrop_url,
                score,
                query: trimmed.to_string(),
                media_type: c.media_type,
                details_status: DETAILS_SKIPPED.to_string(),
                details_error: None,
                details: None,
            };
            (score, result)
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let out: Vec<MetadataResult> = scored.into_iter().map(|(_, r)| r).collect();
    if out.is_empty() {
        return Err(format!("{} found no results for {:?}", provider.name(), trimmed));
    }
    Ok(out)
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

/// Checks a TMDB key without writing metadata. Settings uses this to give a
/// clear answer instead of making the user discover a bad key via "not found".
#[tauri::command]
pub async fn metadata_test_key(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<String, String> {
    let key = {
        let conn = state
            .conn
            .lock()
            .map_err(|_| "database lock was poisoned".to_string())?;
        get_setting(&conn, SETTING_TMDB_KEY)?
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| "no TMDB key is saved yet".to_string())?
    };
    tauri::async_runtime::spawn_blocking(move || {
        let bearer = key.starts_with("ey") && key.len() > 40;
        let key_param = if bearer {
            String::new()
        } else {
            format!("api_key={}&", encode(&key))
        };
        let url = format!(
            "https://api.themoviedb.org/3/search/multi?{}query=test&page=1",
            key_param
        );
        let mut request = ureq::get(&url)
            .timeout(std::time::Duration::from_secs(15))
            .set("Accept", "application/json");
        if bearer {
            request = request.set("Authorization", &format!("Bearer {key}"));
        }
        match request.call() {
            Ok(_) => Ok("TMDB key works.".to_string()),
            Err(ureq::Error::Status(401, _)) => {
                Err("TMDB rejected this key. Paste a v3 API key from your TMDB account.".to_string())
            }
            Err(e) => Err(format!("could not reach TMDB: {e}")),
        }
    })
    .await
    .map_err(|e| format!("key check failed: {e}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn metadata_fetch(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
    query: Option<String>,
    year: Option<i64>,
    provider: Option<String>,
    refresh: Option<bool>,
) -> Result<MetadataResult, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = refresh.unwrap_or(false);
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        match query.filter(|q| !q.trim().is_empty()) {
            // A typed query means the user picked the title. Take the best
            // result and store it, instead of failing a strict match.
            Some(q) => {
                let mut found = search_with(&mut conn, &path, &q, year, provider.as_deref(), refresh)?;
                if found.is_empty() {
                    return Err("no results".to_string());
                }
                let mut best = found.remove(0);
                store(&mut conn, &path, &best)?;
                let hint = best
                    .media_type
                    .clone()
                    .unwrap_or_else(|| path_media_type(&path).to_string());
                attach_details(&conn, &mut best, Some(&hint), refresh);
                Ok(best)
            }
            None => match fetch_with(&mut conn, &path, refresh) {
                Ok(result) => Ok(result),
                // A refresh reports the failure instead of quietly showing the
                // old copy. A plain lookup falls back to saved metadata offline.
                Err(e) if refresh => Err(e),
                Err(e) => match stored(&conn, &path)? {
                    Some(mut saved) => {
                        saved.details = stored_details_for_path(&conn, &path);
                        saved.details_status = if saved.details.is_some() {
                            DETAILS_OK
                        } else {
                            DETAILS_UNAVAILABLE
                        }
                        .to_string();
                        saved.details_error = if saved.details.is_some() {
                            None
                        } else {
                            Some(e)
                        };
                        Ok(saved)
                    }
                    None => Err(e),
                },
            },
        }
    })
    .await
    .map_err(|e| format!("metadata task failed: {e}"))?
}

/// Details already stored for the show this file belongs to (offline answer).
fn stored_details_for_path(conn: &Connection, path: &str) -> Option<TitleDetails> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT sh.details_json
             FROM media_items mi
             JOIN file_identities fi ON fi.media_item_id = mi.id
             JOIN shows sh ON sh.id = mi.show_id
             WHERE fi.absolute_path = ?1",
            params![path],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    raw.as_deref()
        .filter(|r| !r.trim().is_empty())
        .and_then(|r| serde_json::from_str::<TitleDetails>(r).ok())
        .filter(|d| !d.is_empty())
}

/// Searches with an edited title and returns the choices without saving one.
#[tauri::command]
pub async fn metadata_search(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
    query: String,
    year: Option<i64>,
    provider: Option<String>,
) -> Result<Vec<MetadataResult>, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        search(&mut conn, &path, &query, year, provider.as_deref())
    })
    .await
    .map_err(|e| format!("metadata task failed: {e}"))?
}

fn store(conn: &mut Connection, path: &str, result: &MetadataResult) -> Result<(), String> {
    let saved = crate::library::save_metadata(
        conn,
        path,
        &crate::library::ItemMetadata {
            provider: result.provider.clone(),
            provider_id: result.provider_id.clone(),
            title: result.title.clone(),
            year: result.year,
            overview: result.overview.clone(),
            poster_url: result.poster_url.clone(),
            backdrop_url: result.backdrop_url.clone(),
        },
    )?;
    if !saved {
        return Err("that file is not in the library".to_string());
    }
    cache_poster(conn, result);
    Ok(())
}

/// Downloads the poster next to the app and records the file, so the card and
/// the Info panel still show a picture with no connection. A failed download is
/// not an error: the provider URL stays as the fallback.
pub(crate) fn cache_poster(conn: &Connection, result: &MetadataResult) {
    let Some(url) = result.poster_url.as_deref().filter(|u| !u.trim().is_empty()) else {
        return;
    };
    match crate::artwork::ensure(url) {
        Ok(path) => {
            let _ = conn.execute(
                "UPDATE shows SET poster_local = ?1 WHERE provider = ?2 AND provider_id = ?3",
                params![path, result.provider, result.provider_id],
            );
        }
        Err(e) => tracing::warn!(url = %url, error = %e, "poster was not cached"),
    }
    if let Some(backdrop) = result.backdrop_url.as_deref().filter(|u| !u.trim().is_empty()) {
        match crate::artwork::ensure(backdrop) {
            Ok(path) => {
                let _ = conn.execute(
                    "UPDATE shows SET backdrop_path = ?1 WHERE provider = ?2 AND provider_id = ?3",
                    params![path, result.provider, result.provider_id],
                );
            }
            Err(e) => tracing::warn!(url = %backdrop, error = %e, "backdrop was not cached"),
        }
    }
}

/// Metadata already saved for this file, used when the network is unreachable.
pub(crate) fn stored(conn: &Connection, path: &str) -> Result<Option<MetadataResult>, String> {
    conn.query_row(
        "SELECT COALESCE(im.provider, sh.provider), COALESCE(im.provider_id, sh.provider_id),
                COALESCE(im.title, sh.title), COALESCE(im.year, sh.year),
                COALESCE(im.overview, sh.overview),
                COALESCE(im.poster_local, im.poster_path, sh.poster_local, sh.poster_path),
                sh.backdrop_path
         FROM media_items mi
         JOIN file_identities fi ON fi.media_item_id = mi.id
         LEFT JOIN shows sh ON sh.id = mi.show_id
         LEFT JOIN item_metadata im ON im.media_item_id = mi.id
         WHERE fi.absolute_path = ?1
           AND (im.media_item_id IS NOT NULL OR sh.provider_id IS NOT NULL)",
        params![path],
        |r| {
            Ok(MetadataResult {
                provider: r.get(0)?,
                provider_id: r.get(1)?,
                title: r.get(2)?,
                year: r.get(3)?,
                overview: r.get(4)?,
                poster_url: r.get(5)?,
                backdrop_url: r.get(6)?,
                score: 1.0,
                query: String::new(),
                media_type: None,
                details_status: DETAILS_SKIPPED.to_string(),
                details_error: None,
                details: None,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Saves a search result the user picked from the list, then fetches the full
/// detail set (rating, cast and crew, seasons) for it in the same call.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn metadata_apply(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
    provider: String,
    provider_id: String,
    title: String,
    year: Option<i64>,
    overview: String,
    poster_url: Option<String>,
    media_type: Option<String>,
    refresh: Option<bool>,
) -> Result<MetadataResult, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = refresh.unwrap_or(false);
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        let mut result = MetadataResult {
            provider,
            provider_id,
            title,
            year,
            overview,
            poster_url,
            backdrop_url: None,
            score: 1.0,
            query: String::new(),
            media_type,
            details_status: DETAILS_SKIPPED.to_string(),
            details_error: None,
            details: None,
        };
        store(&mut conn, &path, &result)?;
        let hint = result
            .media_type
            .clone()
            .unwrap_or_else(|| path_media_type(&path).to_string());
        attach_details(&conn, &mut result, Some(&hint), refresh);
        Ok(result)
    })
    .await
    .map_err(|e| format!("metadata task failed: {e}"))?
}

#[derive(Debug, Clone, Serialize)]
pub struct OfflineReport {
    /// Library files that had no metadata when the download started.
    pub items: i64,
    pub matched: i64,
    pub failed: i64,
    pub message: Option<String>,
    pub artwork: crate::artwork::ArtworkReport,
}

/// Fetches metadata for every item that has none, then downloads every poster.
/// This is the "download the library for offline use" action in Settings.
pub(crate) fn cache_offline(db_path: &std::path::Path) -> Result<OfflineReport, String> {
    let mut conn = moonfros_core::db::open(db_path).map_err(|e| e.to_string())?;
    let paths: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT fi.absolute_path
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id AND fi.missing = 0
                 WHERE mi.show_id IS NULL
                 ORDER BY fi.absolute_path",
            )
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let mut report = OfflineReport {
        items: paths.len() as i64,
        matched: 0,
        failed: 0,
        message: None,
        artwork: crate::artwork::ArtworkReport {
            shows: 0,
            downloaded: 0,
            cached: 0,
            failed: 0,
            bytes: 0,
        },
    };
    for path in paths {
        match fetch(&mut conn, &path) {
            Ok(_) => report.matched += 1,
            Err(e) => {
                report.failed += 1;
                report.message = Some(e);
            }
        }
    }
    report.artwork = crate::artwork::cache_all(db_path)?;
    Ok(report)
}

#[derive(Debug, Clone, Serialize)]
pub struct AutoFindItem {
    pub title: String,
    pub series_key: String,
    pub ok: bool,
    pub provider: Option<String>,
    pub matched_title: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutoFindReport {
    /// Titles with no metadata still left in the library after this run.
    pub remaining: i64,
    pub attempted: i64,
    pub matched: i64,
    pub failed: i64,
    pub skipped: i64,
    pub message: Option<String>,
    pub results: Vec<AutoFindItem>,
}

/// Every distinct series/movie identity that still has no metadata.
fn unmatched_groups(conn: &Connection) -> Result<Vec<(String, String, String)>, String> {
    let rows: Vec<(String, String, String, String)> = {
        let mut stmt = conn
            .prepare(
                "SELECT fi.absolute_path, lf.path, fi.relative_path,
                        COALESCE(mi.title, mi.parsed_title, fi.relative_path)
                 FROM media_items mi
                 JOIN file_identities fi ON fi.media_item_id = mi.id AND fi.missing = 0
                 JOIN library_folders lf ON lf.id = mi.library_folder_id
                 LEFT JOIN item_metadata im ON im.media_item_id = mi.id
                 WHERE mi.show_id IS NULL AND im.media_item_id IS NULL
                 ORDER BY lf.path COLLATE NOCASE, fi.relative_path COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map_err(|e| e.to_string())?;
        mapped.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?
    };
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    for (path, folder, relative, title) in rows {
        let (key, series_title) = crate::library::series_identity(&folder, &relative, &title);
        if seen.insert(key.clone()) {
            groups.push((key, series_title, path));
        }
    }
    Ok(groups)
}

/// A failed automatic match is retried after six hours (or immediately when
/// the user runs Auto-find on demand).
const AUTOFIND_RETRY_SQL: &str = "-6 hours";

fn autofind_recently_failed(conn: &Connection, series_key: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM autofind_state
         WHERE series_key = ?1 AND status = 'failed'
           AND last_attempt_at > datetime('now', ?2)
         LIMIT 1",
        params![series_key, AUTOFIND_RETRY_SQL],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

fn record_autofind(conn: &Connection, series_key: &str, status: &str, message: Option<&str>) {
    let _ = conn.execute(
        "INSERT INTO autofind_state (series_key, last_attempt_at, status, message)
         VALUES (?1, datetime('now'), ?2, ?3)
         ON CONFLICT(series_key) DO UPDATE SET
             last_attempt_at = datetime('now'),
             status = excluded.status,
             message = excluded.message",
        params![series_key, status, message],
    );
}

/// Automatic matching for every movie/series without metadata. Groups are
/// attempted once each, failures are remembered so background runs do not
/// hammer the providers, and `force` retries failures immediately (the
/// on-demand Auto-find action). Existing anime matching needs no key; other
/// titles use the saved TMDB key. Files and already saved metadata are never
/// modified on failure.
pub(crate) fn autofind_metadata(
    conn: &mut Connection,
    limit: usize,
    force: bool,
    on_progress: &mut dyn FnMut(&AutoFindItem, usize, usize),
) -> Result<AutoFindReport, String> {
    let tmdb_key_set = get_setting(conn, SETTING_TMDB_KEY)?
        .map(|k| !k.trim().is_empty())
        .unwrap_or(false);
    let groups = unmatched_groups(conn)?;
    let total_unmatched = groups.len();
    let mut candidates: Vec<(String, String, String, bool)> = Vec::new();
    let mut skipped = 0i64;
    let mut needs_key = false;
    for (key, series_title, path) in groups {
        let parsed = moonfros_core::parse_path(&path);
        let is_anime = parsed.is_anime || parsed.is_ova;
        if !is_anime && !tmdb_key_set {
            skipped += 1;
            needs_key = true;
            continue;
        }
        if !force && autofind_recently_failed(conn, &key) {
            skipped += 1;
            continue;
        }
        candidates.push((key, series_title, path, is_anime));
    }
    let planned = candidates.len().min(limit);
    let mut report = AutoFindReport {
        remaining: 0,
        attempted: 0,
        matched: 0,
        failed: 0,
        skipped,
        message: None,
        results: Vec::new(),
    };
    for (index, (key, series_title, path, _is_anime)) in candidates.into_iter().take(limit).enumerate() {
        let outcome = fetch(conn, &path);
        let item = match outcome {
            Ok(result) => {
                report.matched += 1;
                record_autofind(conn, &key, "matched", None);
                AutoFindItem {
                    title: series_title,
                    series_key: key,
                    ok: true,
                    provider: Some(result.provider.clone()),
                    matched_title: Some(result.title.clone()),
                    message: None,
                }
            }
            Err(e) => {
                report.failed += 1;
                record_autofind(conn, &key, "failed", Some(&e));
                AutoFindItem {
                    title: series_title,
                    series_key: key,
                    ok: false,
                    provider: None,
                    matched_title: None,
                    message: Some(e),
                }
            }
        };
        report.attempted += 1;
        on_progress(&item, index + 1, planned);
        report.results.push(item);
    }
    report.remaining = unmatched_groups(conn)?.len() as i64;
    if report.attempted == 0 {
        report.message = Some(if total_unmatched == 0 && !needs_key {
            "Every title already has metadata.".to_string()
        } else if needs_key {
            "Add a TMDB API key in Settings to match movies and live-action series automatically. Anime still matches with AniList.".to_string()
        } else {
            "No titles are ready to match right now. Use Auto-find on demand to retry recent failures.".to_string()
        });
    } else if needs_key {
        report.message = Some(
            "Some titles were skipped: add a TMDB API key in Settings for movies and live-action series."
                .to_string(),
        );
    }
    Ok(report)
}

/// Matches movies and series that have no metadata yet. The app calls this in
/// small background batches, and the Auto-find button calls it with `force`.
#[tauri::command]
pub async fn metadata_autofind(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::storage::Database>,
    limit: Option<u32>,
    force: Option<bool>,
) -> Result<AutoFindReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Emitter;
        let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        let mut on_progress = |item: &AutoFindItem, done: usize, total: usize| {
            let _ = app.emit(
                "autofind-progress",
                serde_json::json!({
                    "title": item.title,
                    "done": done,
                    "total": total,
                    "ok": item.ok,
                    "message": item.message,
                }),
            );
        };
        let report = autofind_metadata(
            &mut conn,
            limit.unwrap_or(12).clamp(1, 100) as usize,
            force.unwrap_or(false),
            &mut on_progress,
        )?;
        if report.matched > 0 {
            let _ = app.emit("library-changed", ());
        }
        Ok(report)
    })
    .await
    .map_err(|e| format!("auto-find task failed: {e}"))?
}

#[tauri::command]
pub async fn offline_cache_all(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<OfflineReport, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || cache_offline(&db_path))
        .await
        .map_err(|e| format!("offline download failed: {e}"))?
}

/// Applies metadata to one file only. A choice made for a file inside a show
/// folder does not touch its siblings: that file becomes an independent item.
/// Like `metadata_apply`, it returns the full detail set for the choice.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn metadata_apply_item(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
    provider: String,
    provider_id: String,
    title: String,
    year: Option<i64>,
    overview: String,
    poster_url: Option<String>,
    media_type: Option<String>,
    refresh: Option<bool>,
) -> Result<MetadataResult, String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let refresh = refresh.unwrap_or(false);
        let conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        let media_id = crate::library::media_item_for_path(&conn, &path)?
            .ok_or_else(|| "that file is not in the library".to_string())?;
        let local = poster_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .and_then(|u| crate::artwork::ensure(u).ok());
        conn.execute(
            "INSERT INTO item_metadata
                (media_item_id, title, year, overview, poster_path, poster_local,
                 provider, provider_id, standalone)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)
             ON CONFLICT(media_item_id) DO UPDATE SET
                title = excluded.title,
                year = excluded.year,
                overview = excluded.overview,
                poster_path = excluded.poster_path,
                poster_local = excluded.poster_local,
                provider = excluded.provider,
                provider_id = excluded.provider_id,
                standalone = 1,
                updated_at = datetime('now')",
            params![
                media_id,
                title,
                year,
                overview,
                poster_url,
                local,
                provider,
                provider_id
            ],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE media_items
             SET title = ?1, metadata_provider = ?2, metadata_provider_id = ?3,
                 updated_at = datetime('now')
             WHERE id = ?4",
            params![title, provider, provider_id, media_id],
        )
        .map_err(|e| e.to_string())?;
        let mut result = MetadataResult {
            provider,
            provider_id,
            title,
            year,
            overview,
            poster_url,
            backdrop_url: None,
            score: 1.0,
            query: String::new(),
            media_type,
            details_status: DETAILS_SKIPPED.to_string(),
            details_error: None,
            details: None,
        };
        let hint = result
            .media_type
            .clone()
            .unwrap_or_else(|| path_media_type(&path).to_string());
        attach_details(&conn, &mut result, Some(&hint), refresh);
        Ok(result)
    })
    .await
    .map_err(|e| format!("metadata task failed: {e}"))?
}

/// Removes a per-file override so the item rejoins its folder's series.
#[tauri::command]
pub async fn metadata_clear_item(
    state: tauri::State<'_, crate::storage::Database>,
    path: String,
) -> Result<(), String> {
    let db_path = state.path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
        let Some(media_id) = crate::library::media_item_for_path(&conn, &path)? else {
            return Ok(());
        };
        conn.execute(
            "DELETE FROM item_metadata WHERE media_item_id = ?1",
            params![media_id],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE media_items
             SET title = parsed_title, metadata_provider = NULL, metadata_provider_id = NULL,
                 updated_at = datetime('now')
             WHERE id = ?1",
            params![media_id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| format!("metadata task failed: {e}"))?
}

/// Moves existing libraries to larger artwork: TMDB posters to w780, TMDB
/// backdrops to original and AniList covers to extraLarge. Old local poster
/// files are forgotten so the next load saves the larger picture.
pub(crate) fn upgrade_artwork_urls(conn: &Connection) -> Result<usize, String> {
    let mut changed = 0usize;
    for size in ["w342", "w500"] {
        let from = format!("/t/p/{size}/");
        let to = "/t/p/w780/";
        let like = format!("%/t/p/{size}/%");
        for sql in [
            "UPDATE shows SET poster_path = REPLACE(poster_path, ?1, ?2), poster_local = NULL WHERE poster_path LIKE ?3",
            "UPDATE item_metadata SET poster_path = REPLACE(poster_path, ?1, ?2), poster_local = NULL WHERE poster_path LIKE ?3",
        ] {
            changed += conn
                .execute(sql, params![from, to, like])
                .map_err(|e| e.to_string())?;
        }
    }
    for size in ["w500", "w780", "w1280"] {
        let from = format!("/t/p/{size}/");
        let to = "/t/p/original/";
        let like = format!("http%/t/p/{size}/%");
        changed += conn
            .execute(
                "UPDATE shows SET backdrop_path = REPLACE(backdrop_path, ?1, ?2) WHERE backdrop_path LIKE ?3",
                params![from, to, like],
            )
            .map_err(|e| e.to_string())?;
    }
    for table in ["shows", "item_metadata"] {
        let sql = format!(
            "UPDATE {table} SET poster_path = REPLACE(poster_path, '/cover/large/', '/cover/extraLarge/'), poster_local = NULL
             WHERE provider = 'anilist' AND poster_path LIKE '%/cover/large/%'"
        );
        changed += conn.execute(&sql, []).map_err(|e| e.to_string())?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_artwork_links_are_upgraded_once() {
        let mut conn = Connection::open_in_memory().unwrap();
        moonfros_core::db::migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO shows (title, provider, provider_id, poster_path, poster_local, backdrop_path)
             VALUES ('A', 'tmdb', '1', 'https://image.tmdb.org/t/p/w500/a.jpg', 'C:/old/a.jpg', 'https://image.tmdb.org/t/p/w1280/b.jpg'),
                    ('B', 'anilist', '2', 'https://s4.anilist.co/file/anilistcdn/media/anime/cover/large/bx2.jpg', NULL, NULL)",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO library_folders (id, path) VALUES (1, 'C:/Lib')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO media_items (id, library_folder_id, kind, title) VALUES (1, 1, 'movie', 'A')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO item_metadata (media_item_id, title, poster_path, poster_local, provider, provider_id)
             VALUES (1, 'A', 'https://image.tmdb.org/t/p/w500/c.jpg', 'C:/old/c.jpg', 'tmdb', '1')",
            [],
        )
        .unwrap();
        let changed = upgrade_artwork_urls(&conn).unwrap();
        assert!(changed >= 3, "changed {changed}");
        let poster: String = conn
            .query_row("SELECT poster_path FROM shows WHERE provider_id = '1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(poster, "https://image.tmdb.org/t/p/w780/a.jpg");
        let local: Option<String> = conn
            .query_row("SELECT poster_local FROM shows WHERE provider_id = '1'", [], |r| r.get(0))
            .unwrap();
        assert!(local.is_none());
        let backdrop: String = conn
            .query_row("SELECT backdrop_path FROM shows WHERE provider_id = '1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(backdrop, "https://image.tmdb.org/t/p/original/b.jpg");
        let anime: String = conn
            .query_row("SELECT poster_path FROM shows WHERE provider_id = '2'", [], |r| r.get(0))
            .unwrap();
        assert!(anime.contains("/cover/extraLarge/"), "{anime}");
        let item_poster: String = conn
            .query_row("SELECT poster_path FROM item_metadata WHERE media_item_id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(item_poster, "https://image.tmdb.org/t/p/w780/c.jpg");
        assert_eq!(upgrade_artwork_urls(&conn).unwrap(), 0);
    }

    #[test]
    fn clean_query_removes_release_noise() {
        assert_eq!(
            clean_query("Breaking.Bad.S02E04.1080p.x264-GROUP"),
            "Breaking Bad"
        );
        assert_eq!(
            clean_query("[SubsPlease] Sousou no Frieren - 12 (1080p) [ABCD1234]"),
            "Sousou no Frieren 12"
        );
    }

    #[test]
    fn leading_order_number_is_removed_without_hurting_real_numbers() {
        assert_eq!(clean_query("01 Silent Voice"), "Silent Voice");
        assert_eq!(clean_query("02 Breaking Bad"), "Breaking Bad");
        assert_eq!(clean_query("01. Silent Voice (1080p)"), "Silent Voice");
        assert_eq!(clean_query("The 100"), "The 100");
        assert_eq!(clean_query("12 Angry Men"), "12 Angry Men");
        assert_eq!(clean_query("01"), "01");
        // A bare year is dropped by clean_query, but the original title is
        // still searched as a fallback variant.
        let variants = query_variants("1917", Some(2019));
        assert!(variants.iter().any(|(q, _)| q == "1917"));
    }

    #[test]
    fn query_variants_include_a_cleaned_term_and_a_year() {
        let variants = query_variants("The Matrix 1x03 1999 1080p", Some(1999));
        let texts: Vec<&str> = variants.iter().map(|(q, _)| q.as_str()).collect();
        assert!(texts.contains(&"The Matrix"), "{texts:?}");
        assert!(variants.iter().any(|(q, y)| q == "The Matrix" && *y == Some(1999)));
        assert!(texts.iter().any(|t| t.starts_with("matrix")), "{texts:?}");
    }
}
