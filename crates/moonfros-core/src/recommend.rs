//! Explainable recommendations from locally stored metadata.
//!
//! Pure and offline: the caller loads titles and their stored details, this
//! module scores them and says why. Weights follow the product brief and are
//! genre-first: genres 35, themes 20, cast 15, director/writer 10, release
//! period 8, studio 5, language/country 5. A rating never adds score: a
//! well-rated title is not a recommendation for a different genre.

use crate::details::TitleDetails;

#[derive(Debug, Clone, Default)]
pub struct RecTitle {
    pub key: String,
    pub year: Option<i64>,
    pub details: TitleDetails,
    pub watched: bool,
}

#[derive(Debug, Clone)]
pub struct Explanation {
    /// 0..100. Zero means "not a recommendation".
    pub score: f64,
    pub strength: String,
    pub reasons: Vec<String>,
}

fn shared(a: &[String], b: &[String], limit: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in a {
        let x = x.trim();
        if x.is_empty() {
            continue;
        }
        if b.iter().any(|y| y.eq_ignore_ascii_case(x))
            && !out.iter().any(|y| y.eq_ignore_ascii_case(x))
        {
            out.push(x.to_string());
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

fn jaccard(a: &[String], b: &[String]) -> f64 {
    let mut union: Vec<String> = Vec::new();
    for x in a.iter().chain(b.iter()) {
        let x = x.trim();
        if x.is_empty() {
            continue;
        }
        if !union.iter().any(|y| y.eq_ignore_ascii_case(x)) {
            union.push(x.to_string());
        }
    }
    if union.is_empty() {
        return 0.0;
    }
    shared(a, b, usize::MAX).len() as f64 / union.len() as f64
}

/// How much of the shorter top-N list is shared. Keeps one shared lead actor
/// meaningful even when both casts have ten names.
fn coverage(a: &[String], b: &[String], top: usize) -> f64 {
    let a: Vec<String> = a.iter().take(top).cloned().collect();
    let b: Vec<String> = b.iter().take(top).cloned().collect();
    let denom = a.len().min(b.len());
    if denom == 0 {
        return 0.0;
    }
    (shared(&a, &b, usize::MAX).len() as f64 / denom as f64).min(1.0)
}

/// Scores one candidate against a seed title and explains the score.
/// A candidate with no shared genre, theme, person or studio scores zero, even
/// when both titles share a language: that alone is not a recommendation.
pub fn explain(seed: &RecTitle, cand: &RecTitle) -> Explanation {
    let s = &seed.details;
    let c = &cand.details;
    let mut score = 0.0;
    let mut reasons: Vec<String> = Vec::new();
    let mut content_match = false;

    let genres = shared(&s.genres, &c.genres, 3);
    if !genres.is_empty() {
        content_match = true;
        score += 35.0 * jaccard(&s.genres, &c.genres);
        reasons.push(format!("Shared genres: {}", genres.join(", ")));
    }
    let themes = shared(&s.keywords, &c.keywords, 3);
    if !themes.is_empty() {
        content_match = true;
        score += 20.0 * jaccard(&s.keywords, &c.keywords);
        reasons.push(format!("Shared themes: {}", themes.join(", ")));
    }
    let cast = shared(&s.cast, &c.cast, 2);
    if !cast.is_empty() {
        content_match = true;
        score += 15.0 * coverage(&s.cast, &c.cast, 5);
        reasons.push(format!("Same cast: {}", cast.join(", ")));
    }
    let crew_seed: Vec<String> = s.directors.iter().chain(s.writers.iter()).cloned().collect();
    let crew_cand: Vec<String> = c.directors.iter().chain(c.writers.iter()).cloned().collect();
    let crew = shared(&crew_seed, &crew_cand, 2);
    if !crew.is_empty() {
        content_match = true;
        score += 10.0 * coverage(&crew_seed, &crew_cand, 4);
        let is_director = crew
            .iter()
            .any(|n| s.directors.iter().any(|d| d.eq_ignore_ascii_case(n)));
        let label = if is_director { "Same director" } else { "Same writer" };
        reasons.push(format!("{label}: {}", crew.join(", ")));
    }
    if let (Some(a), Some(b)) = (seed.year, cand.year) {
        let gap = (a - b).abs();
        let era = if gap <= 3 {
            1.0
        } else if gap <= 8 {
            0.6
        } else if gap <= 15 {
            0.3
        } else {
            0.0
        };
        if era > 0.0 {
            score += 8.0 * era;
            reasons.push(format!("Similar release period ({a} and {b})"));
        }
    }
    let studios = shared(&s.studios, &c.studios, 2);
    if !studios.is_empty() {
        content_match = true;
        score += 5.0;
        reasons.push(format!("Same studio: {}", studios.join(", ")));
    }
    let same_place = (s.language.is_some() && s.language == c.language)
        || (s.country.is_some() && s.country == c.country);
    if same_place {
        score += 5.0;
        reasons.push("Same language or country".to_string());
    }

    if !content_match {
        return Explanation {
            score: 0.0,
            strength: "None".to_string(),
            reasons: Vec::new(),
        };
    }
    let score = (score * 10.0).round() / 10.0;
    let strength = if score >= 55.0 {
        "Strong match"
    } else if score >= 30.0 {
        "Good match"
    } else {
        "Similar"
    };
    Explanation {
        score,
        strength: strength.to_string(),
        reasons,
    }
}

/// Best candidates for one seed, highest score first. Ties on score break by
/// the candidate's own rating (a better-matching well-regarded title comes
/// first), then by key so the order is stable between runs.
pub fn rank(
    seed: &RecTitle,
    candidates: &[RecTitle],
    limit: usize,
    exclude_watched: bool,
) -> Vec<(String, Explanation)> {
    let mut out: Vec<(String, Explanation, f64)> = candidates
        .iter()
        .filter(|c| c.key != seed.key && !(exclude_watched && c.watched))
        .map(|c| (c.key.clone(), explain(seed, c), c.details.rating.unwrap_or(0.0)))
        .filter(|(_, e, _)| e.score > 0.0 && !e.reasons.is_empty())
        .collect();
    out.sort_by(|a, b| {
        b.1.score
            .partial_cmp(&a.1.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.0.cmp(&b.0))
    });
    out.truncate(limit);
    out.into_iter().map(|(k, e, _)| (k, e)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(key: &str, year: i64, genres: &[&str], cast: &[&str]) -> RecTitle {
        RecTitle {
            key: key.to_string(),
            year: Some(year),
            details: TitleDetails {
                genres: genres.iter().map(|s| s.to_string()).collect(),
                cast: cast.iter().map(|s| s.to_string()).collect(),
                language: Some("en".to_string()),
                ..Default::default()
            },
            watched: false,
        }
    }

    #[test]
    fn shared_genre_and_actor_beat_an_unrelated_title() {
        let seed = title("Breaking Bad", 2008, &["Crime", "Drama"], &["Bryan Cranston"]);
        let related = title("Better Call Saul", 2015, &["Crime", "Drama"], &["Bob Odenkirk"]);
        let unrelated = title("Planet Earth", 2006, &["Documentary"], &["David Attenborough"]);
        let ranked = rank(&seed, &[unrelated.clone(), related.clone()], 10, false);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].0, "Better Call Saul");
        assert!(ranked[0].1.score > 0.0);
        assert!(ranked[0].1.reasons.iter().any(|r| r.contains("Crime")));
        assert!(explain(&seed, &unrelated).score == 0.0);
    }

    #[test]
    fn same_actor_is_explained() {
        let seed = title("Movie A", 2010, &["Action"], &["Keanu Reeves"]);
        let mut other = title("Movie B", 2014, &["Thriller"], &["Keanu Reeves"]);
        other.details.language = Some("fr".to_string());
        let e = explain(&seed, &other);
        assert!(e.reasons.iter().any(|r| r.starts_with("Same cast: Keanu Reeves")));
        assert!(e.score >= 15.0);
    }

    #[test]
    fn same_director_and_studio_are_explained() {
        let mut seed = title("Film One", 2001, &["Drama"], &[]);
        seed.details.directors = vec!["Director X".to_string()];
        seed.details.studios = vec!["Studio Y".to_string()];
        let mut other = title("Film Two", 2003, &["Drama"], &[]);
        other.details.directors = vec!["Director X".to_string()];
        other.details.studios = vec!["Studio Y".to_string()];
        let e = explain(&seed, &other);
        assert!(e.reasons.iter().any(|r| r.contains("Same director: Director X")));
        assert!(e.reasons.iter().any(|r| r.contains("Same studio: Studio Y")));
        assert!(e.reasons.iter().any(|r| r.contains("Similar release period")));
    }

#[test]
fn shared_language_alone_is_not_a_recommendation() {
    let seed = title("A", 2000, &["Comedy"], &["Actor One"]);
    let other = title("B", 2020, &["Horror"], &["Actor Two"]);
    let e = explain(&seed, &other);
    assert_eq!(e.score, 0.0);
    assert!(e.reasons.is_empty());
}

#[test]
fn rating_alone_is_not_a_recommendation() {
    let mut seed = title("Seed", 2010, &["Drama"], &["Actor A"]);
    seed.details.rating = Some(9.0);
    let mut other = title("Other", 2019, &["Horror"], &["Actor Z"]);
    other.details.rating = Some(9.5);
    other.details.language = Some("fr".to_string());
    let e = explain(&seed, &other);
    assert_eq!(e.score, 0.0);
    assert!(e.reasons.is_empty());
}

#[test]
fn genre_match_ranks_above_theme_and_cast_alone() {
    let mut seed = title("Seed", 2010, &["Sci-Fi", "Thriller"], &["Lead"]);
    seed.details.keywords = vec!["space".to_string()];
    let genre_match = title("Genre", 2011, &["Sci-Fi", "Thriller"], &["Other"]);
    let mut theme_only = title("Theme", 2010, &["Romance"], &["Other Actor"]);
    theme_only.details.keywords = vec!["space".to_string()];
    let cast_only = title("Cast", 2010, &["Romance"], &["Lead"]);

    let ranked = rank(&seed, &[cast_only, theme_only, genre_match.clone()], 10, false);
    let order: Vec<&str> = ranked.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(order[0], "Genre");
    let genre = ranked[0].1.score;
    let theme = ranked
        .iter()
        .find(|(k, _)| k == "Theme")
        .map(|(_, e)| e.score)
        .unwrap();
    let cast = ranked
        .iter()
        .find(|(k, _)| k == "Cast")
        .map(|(_, e)| e.score)
        .unwrap();
    assert!(genre > theme && genre > cast);
}

    #[test]
    fn watched_titles_can_be_excluded() {
        let seed = title("Seed", 2010, &["Drama"], &[]);
        let mut seen = title("Seen", 2011, &["Drama"], &[]);
        seen.watched = true;
        let fresh = title("Fresh", 2012, &["Drama"], &[]);
        let ranked = rank(&seed, &[seen, fresh], 10, true);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].0, "Fresh");
    }

    #[test]
    fn stronger_overlap_ranks_first_and_strength_labels_are_set() {
        let seed = title("Seed", 2010, &["Action", "Sci-Fi"], &["Actor A"]);
        let weak = title("Weak", 2010, &["Action"], &[]);
        let strong = title("Strong", 2011, &["Action", "Sci-Fi"], &["Actor A"]);
        let ranked = rank(&seed, &[weak, strong], 10, false);
        assert_eq!(ranked[0].0, "Strong");
        assert!(ranked[0].1.score > ranked[1].1.score);
        assert!(matches!(ranked[0].1.strength.as_str(), "Strong match" | "Good match"));
    }
}
