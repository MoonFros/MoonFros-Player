//! Richer title details parsed from provider JSON.
//!
//! Pure: no network and no database. The app crate fetches the JSON; this module
//! turns it into one small, storable shape used by discovery, recommendations,
//! advanced search and the title details page.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One cast or character card: the person, the role and an optional picture.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CastMember {
    pub name: String,
    pub character: Option<String>,
    pub photo: Option<String>,
}

/// One season of a series, from the provider's season list.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SeasonInfo {
    pub season_number: i64,
    pub name: String,
    pub episode_count: i64,
    pub air_date: Option<String>,
    pub poster_path: Option<String>,
    pub overview: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TitleDetails {
    pub genres: Vec<String>,
    pub keywords: Vec<String>,
    pub cast: Vec<String>,
    /// Cast cards with role names and provider photos, when the provider has them.
    pub cast_details: Vec<CastMember>,
    pub tagline: Option<String>,
    pub original_title: Option<String>,
    pub directors: Vec<String>,
    pub writers: Vec<String>,
    pub studios: Vec<String>,
    pub language: Option<String>,
    pub country: Option<String>,
    pub content_rating: Option<String>,
    pub status: Option<String>,
    pub network: Option<String>,
    pub runtime: Option<i64>,
    pub rating: Option<f64>,
    pub seasons: Option<i64>,
    pub episodes: Option<i64>,
    pub anime_format: Option<String>,
    pub first_air_date: Option<String>,
    /// Season-by-season episode counts and air dates for series.
    pub season_list: Vec<SeasonInfo>,
}

impl TitleDetails {
    /// True when nothing useful was stored, so the title still needs enrichment.
    pub fn is_empty(&self) -> bool {
        self.genres.is_empty()
            && self.keywords.is_empty()
            && self.cast.is_empty()
            && self.directors.is_empty()
            && self.writers.is_empty()
            && self.studios.is_empty()
            && self.rating.is_none()
            && self.runtime.is_none()
            && self.season_list.is_empty()
            && self.seasons.is_none()
            && self.episodes.is_none()
    }
}

fn text(v: &Value, pointer: &str) -> Option<String> {
    v.pointer(pointer)
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn int(v: &Value, pointer: &str) -> Option<i64> {
    v.pointer(pointer).and_then(|x| x.as_i64()).filter(|n| *n > 0)
}

fn float(v: &Value, pointer: &str) -> Option<f64> {
    v.pointer(pointer).and_then(|x| x.as_f64()).filter(|n| *n > 0.0)
}

fn clean_list(items: Vec<String>, limit: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let t = item.trim();
        if t.is_empty() {
            continue;
        }
        if out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            continue;
        }
        out.push(t.to_string());
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn names(v: &Value, pointer: &str) -> Vec<String> {
    v.pointer(pointer)
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Parses a TMDB details response fetched with
/// `append_to_response=credits,keywords,content_ratings`.
pub fn parse_tmdb(media_type: &str, json: &Value) -> TitleDetails {
    let is_tv = media_type.eq_ignore_ascii_case("tv");
    let genres = clean_list(names(json, "/genres"), 8);
    let kw_pointer = if is_tv {
        "/keywords/results"
    } else {
        "/keywords/keywords"
    };
    let keywords = clean_list(names(json, kw_pointer), 12);

    let mut people: Vec<(i64, CastMember)> = json
        .pointer("/credits/cast")
        .and_then(|c| c.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let name = p.get("name").and_then(|n| n.as_str())?.trim().to_string();
                    if name.is_empty() {
                        return None;
                    }
                    let order = p.get("order").and_then(|o| o.as_i64()).unwrap_or(999);
                    let character = p
                        .get("character")
                        .and_then(|c| c.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let photo = p
                        .get("profile_path")
                        .and_then(|x| x.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|path| format!("https://image.tmdb.org/t/p/w185{path}"));
                    Some((order, CastMember { name, character, photo }))
                })
                .collect()
        })
        .unwrap_or_default();
    people.sort_by_key(|(order, _)| *order);
    let people: Vec<CastMember> = people.into_iter().map(|(_, m)| m).collect();
    let cast: Vec<String> = people.iter().map(|m| m.name.clone()).collect();
    let mut cast_details: Vec<CastMember> = Vec::new();
    for member in people {
        if cast_details.iter().any(|x| x.name.eq_ignore_ascii_case(&member.name)) {
            continue;
        }
        cast_details.push(member);
        if cast_details.len() >= 12 {
            break;
        }
    }

    let mut directors: Vec<String> = Vec::new();
    let mut writers: Vec<String> = Vec::new();
    if let Some(crew) = json.pointer("/credits/crew").and_then(|c| c.as_array()) {
        for person in crew {
            let Some(name) = person.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let job = person.get("job").and_then(|j| j.as_str()).unwrap_or("");
            let dept = person.get("department").and_then(|d| d.as_str()).unwrap_or("");
            if job.eq_ignore_ascii_case("Director") || job.eq_ignore_ascii_case("Series Director") {
                directors.push(name.to_string());
            }
            if dept.eq_ignore_ascii_case("Writing")
                || matches!(
                    job,
                    "Writer" | "Screenplay" | "Story" | "Teleplay" | "Novel" | "Comic Book" | "Characters"
                )
            {
                writers.push(name.to_string());
            }
        }
    }

    let mut studios = names(json, "/production_companies");
    if is_tv {
        studios.extend(names(json, "/networks"));
    }
    let network = {
        let list = clean_list(names(json, "/networks"), 4);
        if list.is_empty() {
            None
        } else {
            Some(list.join(", "))
        }
    };

    let content_rating = json
        .pointer("/content_ratings/results")
        .and_then(|r| r.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|x| x.get("iso_3166_1").and_then(|c| c.as_str()) == Some("US"))
                .or_else(|| arr.first())
                .and_then(|x| x.get("rating").and_then(|r| r.as_str()))
                .map(str::to_string)
        })
        .filter(|s| !s.trim().is_empty());

    let runtime = if is_tv {
        int(json, "/episode_run_time/0").or_else(|| int(json, "/last_episode_to_air/runtime"))
    } else {
        int(json, "/runtime")
    };
    let country = text(json, "/origin_country/0")
        .or_else(|| text(json, "/production_countries/0/iso_3166_1"));
    let first_air_date = if is_tv {
        text(json, "/first_air_date")
    } else {
        text(json, "/release_date")
    };
    // TMDB returns the season list with the main series response, so the same
    // call that brings rating, cast and crew also brings episode counts.
    let season_list: Vec<SeasonInfo> = if is_tv {
        json.get("seasons")
            .and_then(|s| s.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|s| {
                        let season_number = s.get("season_number").and_then(|n| n.as_i64())?;
                        let name = s
                            .get("name")
                            .and_then(|n| n.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        let episode_count = s
                            .get("episode_count")
                            .and_then(|n| n.as_i64())
                            .unwrap_or(0)
                            .max(0);
                        let air_date = s
                            .get("air_date")
                            .and_then(|n| n.as_str())
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(str::to_string);
                        let poster_path = s
                            .get("poster_path")
                            .and_then(|n| n.as_str())
                            .filter(|v| !v.is_empty())
                            .map(|p| format!("https://image.tmdb.org/t/p/w342{p}"));
                        let overview = s
                            .get("overview")
                            .and_then(|n| n.as_str())
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(str::to_string);
                        Some(SeasonInfo {
                            season_number,
                            name,
                            episode_count,
                            air_date,
                            poster_path,
                            overview,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    TitleDetails {
        genres,
        keywords,
        cast: clean_list(cast, 10),
        cast_details,
        tagline: text(json, "/tagline"),
        original_title: text(json, "/original_title"),
        directors: clean_list(directors, 4),
        writers: clean_list(writers, 6),
        studios: clean_list(studios, 6),
        language: text(json, "/original_language"),
        country,
        content_rating,
        status: text(json, "/status"),
        network,
        runtime,
        rating: float(json, "/vote_average"),
        seasons: if is_tv { int(json, "/number_of_seasons") } else { None },
        episodes: if is_tv { int(json, "/number_of_episodes") } else { None },
        anime_format: None,
        first_air_date,
        season_list,
    }
}

/// Parses one AniList `Media` object fetched with characters, staff and studios.
pub fn parse_anilist(media: &Value) -> TitleDetails {
    let genres = clean_list(
        media
            .get("genres")
            .and_then(|g| g.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        8,
    );
    let keywords = clean_list(
        media
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter(|t| {
                        !t.get("isGeneralSpoiler").and_then(|b| b.as_bool()).unwrap_or(false)
                            && !t.get("isMediaSpoiler").and_then(|b| b.as_bool()).unwrap_or(false)
                    })
                    .filter_map(|t| t.get("name").and_then(|n| n.as_str()).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        12,
    );
    let mut cast_details: Vec<CastMember> = Vec::new();
    if let Some(edges) = media.pointer("/characters/edges").and_then(|e| e.as_array()) {
        for edge in edges {
            let Some(n) = edge.pointer("/node/name") else {
                continue;
            };
            let Some(full) = n
                .get("full")
                .and_then(|x| x.as_str())
                .filter(|s| !s.trim().is_empty())
                .or_else(|| n.get("native").and_then(|x| x.as_str()))
            else {
                continue;
            };
            if cast_details.iter().any(|x| x.name.eq_ignore_ascii_case(full)) {
                continue;
            }
            let character = edge
                .get("role")
                .and_then(|r| r.as_str())
                .map(|r| match r.to_ascii_uppercase().as_str() {
                    "MAIN" => "Main".to_string(),
                    "SUPPORTING" => "Supporting".to_string(),
                    other => {
                        let lower = other.to_lowercase();
                        let mut chars = lower.chars();
                        match chars.next() {
                            Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                            None => String::new(),
                        }
                    }
                });
            let photo = edge
                .pointer("/node/image/large")
                .and_then(|x| x.as_str())
                .map(str::to_string);
            cast_details.push(CastMember {
                name: full.to_string(),
                character,
                photo,
            });
            if cast_details.len() >= 12 {
                break;
            }
        }
    }
    let cast = clean_list(
        cast_details.iter().map(|m| m.name.clone()).collect(),
        10,
    );

    let mut directors: Vec<String> = Vec::new();
    let mut writers: Vec<String> = Vec::new();
    if let Some(edges) = media.pointer("/staff/edges").and_then(|e| e.as_array()) {
        for edge in edges {
            let Some(name) = edge.pointer("/node/name/full").and_then(|x| x.as_str()) else {
                continue;
            };
            let role = edge
                .get("role")
                .and_then(|r| r.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if role.contains("director") {
                directors.push(name.to_string());
            }
            if role.contains("script")
                || role.contains("series composition")
                || role.contains("original creator")
                || role.contains("writer")
                || role.contains("story")
            {
                writers.push(name.to_string());
            }
        }
    }

    let mut studios: Vec<String> = Vec::new();
    if let Some(edges) = media.pointer("/studios/edges").and_then(|e| e.as_array()) {
        for edge in edges {
            if let Some(name) = edge.pointer("/node/name").and_then(|x| x.as_str()) {
                if edge.get("isMain").and_then(|b| b.as_bool()).unwrap_or(true) {
                    studios.push(name.to_string());
                }
            }
        }
    }

    let rating = media
        .get("averageScore")
        .and_then(|x| x.as_f64())
        .map(|s| s / 10.0)
        .filter(|r| *r > 0.0);
    let first_air_date = media.pointer("/startDate").and_then(|d| {
        let y = d.get("year").and_then(|x| x.as_i64())?;
        let m = d.get("month").and_then(|x| x.as_i64()).unwrap_or(1);
        let day = d.get("day").and_then(|x| x.as_i64()).unwrap_or(1);
        Some(format!("{y:04}-{m:02}-{day:02}"))
    });
    let status = media.get("status").and_then(|x| x.as_str()).map(|s| {
        let lower = s.to_ascii_lowercase();
        let mut chars = lower.chars();
        match chars.next() {
            Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
            None => String::new(),
        }
    });

    TitleDetails {
        genres,
        keywords,
        cast,
        cast_details,
        tagline: None,
        original_title: None,
        directors: clean_list(directors, 4),
        writers: clean_list(writers, 6),
        studios: clean_list(studios, 6),
        language: Some("ja".to_string()),
        country: media
            .get("countryOfOrigin")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        content_rating: None,
        status,
        network: None,
        runtime: media.get("duration").and_then(|x| x.as_i64()).filter(|n| *n > 0),
        rating,
        seasons: None,
        episodes: media.get("episodes").and_then(|x| x.as_i64()).filter(|n| *n > 0),
        anime_format: media.get("format").and_then(|x| x.as_str()).map(str::to_string),
        first_air_date,
        season_list: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tmdb_movie_details_are_parsed() {
        let json = json!({
            "genres": [{"name": "Action"}, {"name": "Science Fiction"}],
            "keywords": {"keywords": [{"name": "future"}, {"name": "artificial intelligence"}]},
            "tagline": "Welcome to the real world.",
            "original_title": "Original Name",
            "credits": {
                "cast": [
                    {"name": "Second Actor", "order": 1, "character": "Sidekick", "profile_path": "/two.jpg"},
                    {"name": "First Actor", "order": 0, "character": "Hero", "profile_path": "/one.jpg"}
                ],
                "crew": [
                    {"name": "A Director", "job": "Director", "department": "Directing"},
                    {"name": "A Writer", "job": "Screenplay", "department": "Writing"},
                    {"name": "A Producer", "job": "Producer", "department": "Production"}
                ]
            },
            "production_companies": [{"name": "Studio One"}],
            "original_language": "en",
            "origin_country": ["US"],
            "release_date": "1999-03-31",
            "runtime": 136,
            "vote_average": 8.2,
            "status": "Released",
            "content_ratings": {"results": [{"iso_3166_1": "US", "rating": "R"}]}
        });
        let d = parse_tmdb("movie", &json);
        assert_eq!(d.genres, vec!["Action", "Science Fiction"]);
        assert_eq!(d.keywords, vec!["future", "artificial intelligence"]);
        assert_eq!(d.cast, vec!["First Actor", "Second Actor"]);
        assert_eq!(d.cast_details.len(), 2);
        assert_eq!(d.cast_details[0].name, "First Actor");
        assert_eq!(d.cast_details[0].character.as_deref(), Some("Hero"));
        assert_eq!(d.cast_details[0].photo.as_deref(), Some("https://image.tmdb.org/t/p/w185/one.jpg"));
        assert_eq!(d.tagline.as_deref(), Some("Welcome to the real world."));
        assert_eq!(d.original_title.as_deref(), Some("Original Name"));
        assert_eq!(d.directors, vec!["A Director"]);
        assert_eq!(d.writers, vec!["A Writer"]);
        assert_eq!(d.studios, vec!["Studio One"]);
        assert_eq!(d.language.as_deref(), Some("en"));
        assert_eq!(d.country.as_deref(), Some("US"));
        assert_eq!(d.content_rating.as_deref(), Some("R"));
        assert_eq!(d.runtime, Some(136));
        assert_eq!(d.rating, Some(8.2));
        assert_eq!(d.first_air_date.as_deref(), Some("1999-03-31"));
        assert!(!d.is_empty());
    }

    #[test]
    fn tmdb_tv_details_use_tv_keyword_shape_and_networks() {
        let json = json!({
            "genres": [{"name": "Drama"}],
            "keywords": {"results": [{"name": "crime"}]},
            "credits": {"cast": [], "crew": []},
            "production_companies": [{"name": "Prod Co"}],
            "networks": [{"name": "HBO"}],
            "episode_run_time": [55],
            "number_of_seasons": 5,
            "number_of_episodes": 62,
            "first_air_date": "2008-01-20",
            "vote_average": 8.9,
            "seasons": [
                {"season_number": 1, "name": "Season 1", "episode_count": 7, "air_date": "2008-01-20", "poster_path": "/s1.jpg", "overview": "First run."},
                {"season_number": 0, "name": "Specials", "episode_count": 3, "air_date": null, "poster_path": null},
                {"name": "No number"}
            ]
        });
        let d = parse_tmdb("tv", &json);
        assert_eq!(d.keywords, vec!["crime"]);
        assert_eq!(d.network.as_deref(), Some("HBO"));
        assert!(d.studios.contains(&"HBO".to_string()));
        assert_eq!(d.runtime, Some(55));
        assert_eq!(d.seasons, Some(5));
        assert_eq!(d.episodes, Some(62));
        assert_eq!(d.first_air_date.as_deref(), Some("2008-01-20"));
        assert_eq!(d.season_list.len(), 2);
        assert_eq!(d.season_list[0].season_number, 1);
        assert_eq!(d.season_list[0].episode_count, 7);
        assert_eq!(d.season_list[0].air_date.as_deref(), Some("2008-01-20"));
        assert_eq!(d.season_list[0].poster_path.as_deref(), Some("https://image.tmdb.org/t/p/w342/s1.jpg"));
        assert_eq!(d.season_list[1].season_number, 0);
        assert_eq!(d.season_list[1].name, "Specials");
        assert!(d.season_list[1].air_date.is_none());
    }

    #[test]
    fn movies_have_no_season_list() {
        let json = json!({
            "title": "A Film",
            "seasons": [{"season_number": 1, "name": "Should be ignored", "episode_count": 3}]
        });
        let d = parse_tmdb("movie", &json);
        assert!(d.season_list.is_empty());
    }

    #[test]
    fn anilist_details_are_parsed() {
        let media = json!({
            "genres": ["Fantasy", "Adventure"],
            "tags": [
                {"name": "Magic", "isGeneralSpoiler": false, "isMediaSpoiler": false},
                {"name": "Hidden Twist", "isGeneralSpoiler": false, "isMediaSpoiler": true}
            ],
            "characters": {"edges": [
                {"role": "MAIN", "node": {"name": {"full": "Hero"}, "image": {"large": "https://img/hero.jpg"}}},
                {"role": "SUPPORTING", "node": {"name": {"full": "Mage"}}}
            ]},
            "staff": {"edges": [
                {"role": "Director", "node": {"name": {"full": "A Director"}}},
                {"role": "Series Composition", "node": {"name": {"full": "A Writer"}}}
            ]},
            "studios": {"edges": [
                {"isMain": true, "node": {"name": "Studio One"}},
                {"isMain": false, "node": {"name": "Side Studio"}}
            ]},
            "averageScore": 87,
            "duration": 24,
            "format": "TV",
            "status": "FINISHED",
            "episodes": 28,
            "countryOfOrigin": "JP",
            "startDate": {"year": 2023, "month": 9, "day": 29}
        });
        let d = parse_anilist(&media);
        assert_eq!(d.genres, vec!["Fantasy", "Adventure"]);
        assert_eq!(d.keywords, vec!["Magic"]);
        assert_eq!(d.cast, vec!["Hero", "Mage"]);
        assert_eq!(d.cast_details[0].name, "Hero");
        assert_eq!(d.cast_details[0].character.as_deref(), Some("Main"));
        assert_eq!(d.cast_details[0].photo.as_deref(), Some("https://img/hero.jpg"));
        assert_eq!(d.cast_details[1].name, "Mage");
        assert_eq!(d.directors, vec!["A Director"]);
        assert_eq!(d.writers, vec!["A Writer"]);
        assert_eq!(d.studios, vec!["Studio One"]);
        assert_eq!(d.rating, Some(8.7));
        assert_eq!(d.runtime, Some(24));
        assert_eq!(d.anime_format.as_deref(), Some("TV"));
        assert_eq!(d.status.as_deref(), Some("Finished"));
        assert_eq!(d.episodes, Some(28));
        assert_eq!(d.country.as_deref(), Some("JP"));
        assert_eq!(d.first_air_date.as_deref(), Some("2023-09-29"));
    }

    #[test]
    fn empty_provider_json_gives_empty_details() {
        let d = parse_tmdb("movie", &json!({}));
        assert!(d.is_empty());
        let a = parse_anilist(&json!({}));
        assert!(a.is_empty());
    }
}
