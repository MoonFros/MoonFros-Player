//! Provider-neutral metadata types and title matching.
//!
//! Network clients live in the app crate; this module only defines the shape of
//! a provider result and the scoring used to pick the best candidate.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct MetadataQuery {
    pub title: String,
    pub year: Option<u16>,
    pub is_anime: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MetadataCandidate {
    pub provider: String,
    pub provider_id: String,
    pub title: String,
    pub year: Option<i64>,
    pub overview: String,
    pub poster_url: Option<String>,
    /// Wide landscape art for the hero. TMDB calls this a backdrop.
    #[serde(default)]
    pub backdrop_url: Option<String>,
    /// Other names the provider knows (romaji, original title, ...). Scored
    /// alongside `title` so an English display title does not hide a match.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// What the provider says the title is: "movie", "tv" or "anime". Used to
    /// ask for the right detail sheet (films have no seasons, series have no
    /// runtime until an episode exists).
    #[serde(default)]
    pub media_type: Option<String>,
}

/// A metadata source. Implementations may do network I/O; call them off the UI
/// thread.
pub trait MetadataProvider {
    fn name(&self) -> &'static str;
    fn search(&self, query: &MetadataQuery) -> Result<Vec<MetadataCandidate>, String>;
}

/// Lowercase, drop punctuation, and collapse whitespace.
pub fn normalize_title(input: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for c in input.chars() {
        if c.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.extend(c.to_lowercase());
        } else {
            pending_space = true;
        }
    }
    out.trim().to_string()
}

/// 0..=1 similarity between a query and a candidate title.
pub fn title_score(query: &str, candidate: &str) -> f64 {
    let a = normalize_title(query);
    let b = normalize_title(candidate);
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let mut score = strsim::jaro_winkler(&a, &b);
    if b.contains(&a) || a.contains(&b) {
        score = score.max(0.85);
    }
    // Word overlap saves matches where a translated or re-ordered title has a
    // low character similarity (for example `Frieren` vs `Sousou no Frieren`).
    let a_words: std::collections::HashSet<&str> = a.split_whitespace().collect();
    let b_words: std::collections::HashSet<&str> = b.split_whitespace().collect();
    let shared = a_words.intersection(&b_words).count();
    if shared > 0 {
        let jaccard = shared as f64 / a_words.union(&b_words).count() as f64;
        score = score.max(0.55 + jaccard * 0.42);
    }
    score
}

/// Best score across the candidate title and its aliases.
pub fn candidate_score(query: &str, candidate: &MetadataCandidate) -> f64 {
    let mut best = title_score(query, &candidate.title);
    for alias in &candidate.aliases {
        best = best.max(title_score(query, alias));
    }
    best
}

/// Picks the best candidate, with a small bonus when the year matches.
pub fn best_match<'a>(
    query: &str,
    year: Option<u16>,
    candidates: &'a [MetadataCandidate],
) -> Option<(&'a MetadataCandidate, f64)> {
    let mut best: Option<(&MetadataCandidate, f64)> = None;
    for candidate in candidates {
        let mut score = candidate_score(query, candidate);
        if let (Some(q), Some(c)) = (year, candidate.year) {
            if i64::from(q) == c {
                score += 0.05;
            }
        }
        let better = match best {
            Some((_, current)) => score > current,
            None => true,
        };
        if better {
            best = Some((candidate, score));
        }
    }
    // A modest threshold keeps translated/abbreviated titles matchable while
    // still rejecting unrelated results. The year bonus breaks most ties.
    best.filter(|(_, score)| *score >= 0.70)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(title: &str, year: Option<i64>) -> MetadataCandidate {
        MetadataCandidate {
            provider: "test".into(),
            provider_id: "1".into(),
            title: title.into(),
            year,
            overview: String::new(),
            poster_url: None,
            backdrop_url: None,
            aliases: Vec::new(),
            media_type: None,
        }
    }

    #[test]
    fn normalize_drops_punctuation_and_case() {
        assert_eq!(
            normalize_title("Spider-Man: Into the Spider-Verse"),
            "spider man into the spider verse"
        );
    }

    #[test]
    fn normalize_collapses_spaces() {
        assert_eq!(normalize_title("  The   Matrix  "), "the matrix");
    }

    #[test]
    fn exact_title_scores_one() {
        assert_eq!(title_score("The Matrix", "the matrix"), 1.0);
    }

    #[test]
    fn close_title_scores_high() {
        assert!(title_score("Sousou no Frieren", "Sousou no Frieren") == 1.0);
        assert!(title_score("Frieren", "Sousou no Frieren") > 0.6);
    }

    #[test]
    fn word_overlap_matches_reordered_titles() {
        assert!(title_score("Frieren", "Sousou no Frieren") >= 0.75);
        let list = vec![candidate("Sousou no Frieren", Some(2023))];
        assert!(best_match("Frieren", None, &list).is_some());
    }

    #[test]
    fn best_match_picks_the_right_candidate() {
        let list = vec![
            candidate("The Matrix Reloaded", Some(2003)),
            candidate("The Matrix", Some(1999)),
        ];
        let (best, score) = best_match("The Matrix 1999", None, &list).unwrap();
        assert_eq!(best.title, "The Matrix");
        assert!(score > 0.9);
    }

    #[test]
    fn year_breaks_a_tie() {
        let list = vec![
            candidate("Dune", Some(1984)),
            candidate("Dune", Some(2021)),
        ];
        let (best, _) = best_match("Dune", Some(2021), &list).unwrap();
        assert_eq!(best.year, Some(2021));
    }

    #[test]
    fn aliases_help_match_the_original_title() {
        let list = vec![
            MetadataCandidate {
                provider: "anilist".into(),
                provider_id: "2".into(),
                title: "Sousou no Frieren: Chibi".into(),
                year: Some(2023),
                overview: String::new(),
                poster_url: None,
                backdrop_url: None,
                aliases: Vec::new(),
                media_type: None,
            },
            MetadataCandidate {
                provider: "anilist".into(),
                provider_id: "1".into(),
                title: "Frieren: Beyond Journey's End".into(),
                year: Some(2023),
                overview: String::new(),
                poster_url: None,
                backdrop_url: None,
                aliases: vec!["Sousou no Frieren".into()],
                media_type: None,
            },
        ];
        let (best, score) = best_match("Sousou no Frieren", None, &list).unwrap();
        assert_eq!(best.provider_id, "1");
        assert!(score > 0.99);
    }

    #[test]
    fn unrelated_titles_are_rejected() {
        let list = vec![candidate("Breaking Bad", None)];
        assert!(best_match("The Matrix", None, &list).is_none());
    }

    #[test]
    fn empty_query_has_no_match() {
        let list = vec![candidate("The Matrix", None)];
        assert!(best_match("", None, &list).is_none());
    }
}
