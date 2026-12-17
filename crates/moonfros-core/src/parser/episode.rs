//! Season / episode extraction.
//!
//! Handled spellings:
//!
//! * `S02E05`, `S02.E05`, `S02 E05`, `s2e5`, `S01E01E02`
//! * `1x07`, `01x07`
//! * `Season 2` + `Episode 5` / `E05`
//! * `Episode 5`, `EP5`, `E05`
//! * `OVA 02`, `Special 3`, `SP01`
//! * anime absolute numbering: `Title - 1015`, `Title - 01v2`, `Title 07`
//!
//! Only the tokens it actually uses are reported as consumed, so the caller can
//! treat everything else as title text or release tags.

use crate::parser::tokenize::Token;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EpInfo {
    pub season: Option<u16>,
    pub episode: Option<u16>,
    pub episode_end: Option<u16>,
    pub absolute: Option<u32>,
    pub is_ova: bool,
    pub is_special: bool,
}

fn digits(value: &str) -> Option<u32> {
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn prefixed_number(token: &str, prefixes: &[&str]) -> Option<u32> {
    for prefix in prefixes {
        if let Some(rest) = token.strip_prefix(prefix) {
            if let Some(n) = digits(rest) {
                return Some(n);
            }
        }
    }
    None
}

/// `s02e05`, `s2e5`, `s01e01e02`
pub fn parse_season_episode(token: &str) -> Option<(u16, u16, Option<u16>)> {
    if !token.starts_with('s') {
        return None;
    }
    let rest = &token[1..];
    // Both `S01E02` and `S1EP02` are common in anime release names.
    let (season_part, episode_part) = match rest.split_once("ep") {
        Some(parts) => parts,
        None => rest.split_once('e')?,
    };
    let season = digits(season_part)?;
    if season > 99 {
        return None;
    }
    if let Some((first, second)) = episode_part.split_once('e') {
        let episode = digits(first)?;
        let end = digits(second)?;
        return Some((season as u16, episode as u16, Some(end as u16)));
    }
    let episode = digits(episode_part)?;
    if episode > 9999 {
        return None;
    }
    Some((season as u16, episode as u16, None))
}

/// `1x07`
pub fn parse_cross_season(token: &str) -> Option<(u16, u16)> {
    let (left, right) = token.split_once('x')?;
    if left.is_empty() || left.len() > 2 || right.is_empty() || right.len() > 3 {
        return None;
    }
    let season = digits(left)?;
    let episode = digits(right)?;
    Some((season as u16, episode as u16))
}

fn is_version_tag(token: &str) -> bool {
    token
        .strip_prefix('v')
        .and_then(digits)
        .map(|v| v <= 99)
        .unwrap_or(false)
}

/// Extract episode information from `tokens`. `anime_context` allows bare
/// absolute numbers (`One Piece 1015`) to be read as episodes.
pub fn detect(
    tokens: &[Token],
    anime_context: bool,
    parent_title_context: bool,
) -> (EpInfo, Vec<usize>) {
    let mut info = EpInfo::default();
    let mut used: Vec<usize> = Vec::new();
    let lower: Vec<String> = tokens.iter().map(|t| t.text.to_ascii_lowercase()).collect();

    let mut i = 0;
    while i < lower.len() {
        let token = lower[i].as_str();

        if let Some((season, episode, end)) = parse_season_episode(token) {
            info.season = Some(season);
            info.episode = Some(episode);
            if let Some(end) = end {
                info.episode_end = Some(end);
            }
            used.push(i);
            i += 1;
            continue;
        }

        if let Some((season, episode)) = parse_cross_season(token) {
            info.season = Some(season);
            info.episode = Some(episode);
            used.push(i);
            i += 1;
            continue;
        }

        // `S02` followed by `E05` (dot and space forms are tokenised apart).
        if let Some(season) = prefixed_number(token, &["s"]) {
            if season <= 99 {
                if let Some(next) = lower.get(i + 1).and_then(|n| prefixed_number(n, &["e", "ep"])) {
                    if next <= 9999 {
                        info.season = Some(season as u16);
                        info.episode = Some(next as u16);
                        used.push(i);
                        used.push(i + 1);
                        i += 2;
                        continue;
                    }
                }
                if info.season.is_none() {
                    info.season = Some(season as u16);
                    used.push(i);
                    i += 1;
                    continue;
                }
            }
        }

        if matches!(token, "season" | "series" | "saison") {
            if let Some(number) = lower.get(i + 1).and_then(|n| digits(n)) {
                if number <= 99 {
                    info.season = Some(number as u16);
                    used.push(i);
                    used.push(i + 1);
                    i += 2;
                    continue;
                }
            }
        }

        if matches!(token, "episode" | "ep" | "e") {
            if let Some(number) = lower.get(i + 1).and_then(|n| digits(n)) {
                if !matches!(number, 1900..=2099) {
                    info.episode = Some(number as u16);
                    used.push(i);
                    used.push(i + 1);
                    i += 2;
                    continue;
                }
            }
        }

        if let Some(number) = prefixed_number(token, &["episode", "ep", "e"]) {
            if number <= 9999 && info.episode.is_none() {
                info.episode = Some(number as u16);
                used.push(i);
                i += 1;
                continue;
            }
        }

        if matches!(token, "ova" | "ovas" | "oad" | "oav") {
            info.is_ova = true;
            used.push(i);
            if let Some(number) = lower.get(i + 1).and_then(|n| digits(n)) {
                info.episode = Some(number as u16);
                used.push(i + 1);
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if matches!(token, "special" | "specials" | "sp" | "spec") {
            info.is_special = true;
            used.push(i);
            if let Some(number) = lower.get(i + 1).and_then(|n| digits(n)) {
                info.episode = Some(number as u16);
                used.push(i + 1);
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }

        if is_version_tag(token) && info.episode.is_some() {
            used.push(i);
            i += 1;
            continue;
        }

        i += 1;
    }

    if info.episode.is_none() {
        for index in 0..lower.len() {
            if used.contains(&index) {
                continue;
            }
            let Some(number) = digits(&lower[index]) else {
                continue;
            };
            if number > 4000 || (1900..=2099).contains(&number) {
                continue;
            }
            let dash = tokens[index].dash_before;
            // A leading number is an episode when a show folder gives us
            // context (`01. Title.mkv` inside `Wonder Egg Priority`).
            let allowed = anime_context || parent_title_context || dash;
            if !allowed {
                continue;
            }
            if index == 0 && !(anime_context || parent_title_context) {
                continue;
            }
            info.episode = Some(number as u16);
            info.absolute = Some(number);
            used.push(index);

            if let Some(next) = lower.get(index + 1).and_then(|n| digits(n)) {
                if tokens[index + 1].dash_before && next == number + 1 {
                    info.episode_end = Some(next as u16);
                    used.push(index + 1);
                }
            }
            break;
        }
    } else if info.absolute.is_none() && info.season.is_none() && anime_context {
        info.absolute = info.episode.map(u32::from);
    }

    (info, used)
}
