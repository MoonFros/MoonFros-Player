//! Top-level filename parser for MoonFros.
//!
//! Entry points: [`parse_name`] for a single file name and [`parse_path`] for
//! a path whose parent folders may carry extra hints (season folders, ...).
//! Everything is pure: no I/O, no network, no regex.

use std::path::Path;

use crate::models::MediaKind;

pub mod episode;
pub mod tech;
pub mod title;
pub mod tokenize;
pub mod year;

#[cfg(test)]
mod tests;

pub use tech::{AudioCodec, Edition, Flag, Hdr, Resolution, Source, TechTag, VideoCodec};

/// What a parsed file name resolves to.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedMedia {
    pub file_name: String,
    pub kind: MediaKind,
    pub title: String,
    pub year: Option<u16>,
    pub season: Option<u16>,
    pub episode: Option<u16>,
    pub episode_end: Option<u16>,
    pub absolute_episode: Option<u32>,
    pub release_group: Option<String>,
    pub resolution: Option<Resolution>,
    pub video_codec: Option<VideoCodec>,
    pub audio_codec: Option<AudioCodec>,
    pub source: Option<Source>,
    pub hdr: Option<Hdr>,
    pub edition: Option<Edition>,
    pub audio_channels: Option<(u8, u8)>,
    pub bit_depth: Option<u8>,
    pub is_anime: bool,
    pub is_ova: bool,
    pub is_extra: bool,
    pub flags: Vec<Flag>,
    pub confidence: f32,
}

impl Default for ParsedMedia {
    fn default() -> Self {
        Self {
            file_name: String::new(),
            kind: MediaKind::Unknown,
            title: String::new(),
            year: None,
            season: None,
            episode: None,
            episode_end: None,
            absolute_episode: None,
            release_group: None,
            resolution: None,
            video_codec: None,
            audio_codec: None,
            source: None,
            hdr: None,
            edition: None,
            audio_channels: None,
            bit_depth: None,
            is_anime: false,
            is_ova: false,
            is_extra: false,
            flags: Vec::new(),
            confidence: 0.0,
        }
    }
}

impl ParsedMedia {
    pub fn is_movie(&self) -> bool {
        self.kind == MediaKind::Movie
    }
    pub fn is_episode(&self) -> bool {
        self.kind == MediaKind::Episode
    }
    pub fn has_flag(&self, flag: Flag) -> bool {
        self.flags.contains(&flag)
    }
    pub fn label(&self) -> String {
        if self.title.is_empty() {
            self.file_name.clone()
        } else {
            self.title.clone()
        }
    }

    /// Display badges derived from the parsed tags, deduplicated in order.
    pub fn tags(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(r) = self.resolution {
            out.push(r.to_string());
        }
        if let Some(s) = self.source {
            out.push(s.as_str().to_string());
        }
        if let Some(v) = self.video_codec {
            out.push(v.as_str().to_string());
        }
        if let Some(a) = self.audio_codec {
            out.push(a.as_str().to_string());
        }
        if let Some(h) = self.hdr {
            out.push(h.as_str().to_string());
        }
        if let Some(e) = self.edition {
            out.push(e.as_str().to_string());
        }
        for f in &self.flags {
            out.push(f.as_str().to_string());
        }
        if let Some(g) = &self.release_group {
            out.push(g.clone());
        }
        if self.is_anime {
            out.push("anime".to_string());
        }
        if self.is_ova {
            out.push("OVA".to_string());
        }
        if self.is_extra {
            out.push("extra".to_string());
        }
        let mut seen = std::collections::HashSet::new();
        out.retain(|t| seen.insert(t.clone()));
        out
    }
}

// Strict scan whitelist: real video containers and elementary video streams
// only. Audio-only files (mp3, mp2, flac, ...), subtitles, images, archives,
// installers and executables are intentionally absent.
const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "flv", "webm", "mpg", "mpeg", "ts", "m2ts", "mts",
    "vob", "ogm", "ogv", "rmvb", "divx", "asf", "3gp", "3g2", "f4v", "rm", "ram",
    "nsv", "nuv", "m2v", "mpe", "mpv", "m2p", "m2t",
    "dvr-ms", "wtv", "xvid", "h264", "h265", "hevc", "vp8", "vp9", "av1",
];

pub fn strip_extension(name: &str) -> String {
    if let Some(dot) = name.rfind('.') {
        let ext = &name[dot + 1..];
        if VIDEO_EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
            return name[..dot].to_string();
        }
    }
    name.to_string()
}

/// True when the path has an extension the parser recognises as video.
pub fn is_video_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}

pub fn is_hash_like(token: &str) -> bool {
    token.len() >= 8
        && token.chars().all(|c| c.is_ascii_hexdigit())
        && token.chars().any(|c| c.is_ascii_alphabetic())
}

/// Collect the leading `[Group]` bracket content, if any.
pub fn leading_group(tokens: &[tokenize::Token]) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for t in tokens {
        if t.leading {
            parts.push(t.text.clone());
        } else if !parts.is_empty() {
            break;
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParentHint {
    Season(u16),
    Skip,
}

pub fn parent_hint(folder: &str) -> Option<ParentHint> {
    let f = folder.trim();
    if f.is_empty() {
        return None;
    }
    let collapsed: String = f
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if let Some(rest) = collapsed.strip_prefix("season") {
        if let Ok(n) = rest.parse::<u16>() {
            if n <= 99 {
                return Some(ParentHint::Season(n));
            }
        }
    }
    if let Some(rest) = collapsed.strip_prefix('s') {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(n) = rest.parse::<u16>() {
                if n <= 99 {
                    return Some(ParentHint::Season(n));
                }
            }
        }
    }
    if tech::detect(f).is_some() {
        return Some(ParentHint::Skip);
    }
    None
}

/// Parse a single file name (no parent folders).
pub fn parse_name(name: &str) -> ParsedMedia {
    parse_with_parents(name, &[])
}

/// Parse a path, using parent folders for hints.
pub fn parse_path<P: AsRef<Path>>(path: P) -> ParsedMedia {
    let path = path.as_ref();
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let parents: Vec<String> = path
        .parent()
        .into_iter()
        .flat_map(|p| p.components())
        .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
        .collect();
    parse_with_parents(&file_name, &parents)
}

fn is_generic_parent(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.contains(':')
        || matches!(
            lower.as_str(),
            "movies" | "movie" | "films" | "tv" | "tv shows" | "shows" | "series"
                | "anime" | "video" | "videos" | "downloads" | "media" | "library"
        )
}

fn parse_with_parents(file_name: &str, parents: &[String]) -> ParsedMedia {
    let mut media = ParsedMedia {
        file_name: file_name.to_string(),
        ..Default::default()
    };

    let stem = strip_extension(file_name);

    // Anime context: only a leading fansub bracket. Parent folders are used for
    // season and title hints, never for absolute numbering: a scanned absolute
    // path always has parents, which would turn "Movie 2" into episode 2.
    let tokens = tokenize::tokenize(&stem);
    let lg = leading_group(&tokens);
    let anime_context = lg.is_some();
    // A non-generic parent folder is a show title. That is enough context to
    // read a leading `01. Episode title` as an episode number.
    let parent_title_context = parents.iter().any(|folder| {
        !is_generic_parent(folder)
            && parent_hint(folder).is_none()
            && tech::detect(folder).is_none()
    });

    // Release group from leading bracket.
    let mut used: std::collections::HashSet<usize> = std::collections::HashSet::new();
    if let Some(group) = &lg {
        if !is_hash_like(group) {
            media.release_group = Some(group.clone());
        }
        for (i, t) in tokens.iter().enumerate() {
            if t.leading {
                used.insert(i);
            }
        }
    }

    // Parent hints: season folders.
    for folder in parents {
        if let Some(ParentHint::Season(n)) = parent_hint(folder) {
            if media.season.is_none() {
                media.season = Some(n);
            }
        }
    }

    // Episode detection.
    let (ep, ep_used) = episode::detect(&tokens, anime_context, parent_title_context);
    for i in ep_used {
        used.insert(i);
    }
    media.season = media.season.or(ep.season);
    media.episode = ep.episode;
    media.episode_end = ep.episode_end;
    media.absolute_episode = ep.absolute;
    media.is_ova = ep.is_ova;
    if ep.is_special {
        media.is_extra = true;
    }

    // If absolute not set but anime context and episode present, set absolute.
    if media.absolute_episode.is_none()
        && anime_context
        && media.season.is_none()
        && media.episode.is_some()
    {
        media.absolute_episode = media.episode.map(u32::from);
    }

    // Year: last 4-digit 1900-2099 among unused tokens.
    let mut year_idx: Option<usize> = None;
    for (i, t) in tokens.iter().enumerate() {
        if used.contains(&i) || t.leading {
            continue;
        }
        if let Some(y) = year::parse_year(&t.text) {
            year_idx = Some(i);
            media.year = Some(y);
        }
    }
    if let Some(i) = year_idx {
        used.insert(i);
    }

    // Tag loop.
    let mut i = 0;
    while i < tokens.len() {
        if used.contains(&i) {
            i += 1;
            continue;
        }
        if let Some((ed, consumed)) = tech::edition_pair(&tokens, i) {
            media.edition = Some(ed);
            for k in 0..consumed {
                used.insert(i + k);
            }
            i += consumed;
            continue;
        }
        let tag = tech::detect(&tokens[i].text);
        let mut consume = tag.is_some();
        match tag {
            Some(TechTag::Resolution(r)) => {
                if media.resolution.is_none() {
                    media.resolution = Some(r);
                }
            }
            Some(TechTag::Video(c)) => {
                if media.video_codec.is_none() {
                    media.video_codec = Some(c);
                }
            }
            Some(TechTag::Audio(c)) => {
                if media.audio_codec.is_none() {
                    media.audio_codec = Some(c);
                }
            }
            Some(TechTag::Source(s)) => {
                if media.source.is_none() {
                    media.source = Some(s);
                }
            }
            Some(TechTag::Hdr(h)) => {
                if media.hdr.is_none() {
                    media.hdr = Some(h);
                }
            }
            Some(TechTag::Edition(e)) => {
                if media.edition.is_none() {
                    media.edition = Some(e);
                }
            }
            Some(TechTag::Flag(f)) => {
                if !media.flags.contains(&f) {
                    media.flags.push(f);
                }
            }
            Some(TechTag::Channels(a, b)) => {
                // `5.1`/`7.1` are strong channel tags. `2.0` is only a channel
                // layout when it sits next to an audio codec, otherwise it is
                // title text (`Movie.Name.2.0.2012`).
                let strong = (a == 5 && b == 1) || (a == 7 && b == 1);
                let adjacent_audio = i > 0
                    && matches!(tech::detect(&tokens[i - 1].text), Some(TechTag::Audio(_)));
                if (strong || adjacent_audio) && media.audio_channels.is_none() {
                    media.audio_channels = Some((a, b));
                } else {
                    consume = false;
                }
            }
            Some(TechTag::BitDepth(d)) => {
                if media.bit_depth.is_none() {
                    media.bit_depth = Some(d);
                }
            }
            Some(TechTag::Extra) => {
                media.is_extra = true;
            }
            Some(TechTag::Ignore) => {}
            None => {}
        }
        if consume {
            used.insert(i);
        }
        i += 1;
    }

    // Trailing release group: a dash-led token at the end that is not consumed.
    let mut trailing: Option<String> = None;
    for i in (0..tokens.len()).rev() {
        if used.contains(&i) {
            continue;
        }
        let t = &tokens[i];
        if t.dash_before
            && !is_hash_like(&t.text)
            && tech::detect(&t.text).is_none()
            && year::parse_year(&t.text).is_none()
        {
            let later_unused = (i + 1..tokens.len()).any(|j| !used.contains(&j));
            if !later_unused {
                trailing = Some(t.text.clone());
                used.insert(i);
            }
        }
        break;
    }
    if media.release_group.is_none() {
        media.release_group = trailing;
    }

    // is_anime
    media.is_anime = anime_context && (media.absolute_episode.is_some() || lg.is_some());

    // Title: unused tokens, excluding leading.
    let mut title_parts: Vec<String> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if used.contains(&i) {
            continue;
        }
        if t.leading {
            continue;
        }
        if is_hash_like(&t.text) {
            continue;
        }
        title_parts.push(t.text.clone());
    }
    let raw_title = title::join(&title_parts);
    let cleaned = title::cleanup(&raw_title);
    media.title = title::maybe_title_case(&cleaned);

    // If the file name had no title text (e.g. a season-folder layout like
    // `Attack on Titan/Season 2/E01.mkv`), fall back to the nearest folder name.
    if media.title.is_empty() && !parents.is_empty() {
        for folder in parents.iter().rev() {
            if matches!(parent_hint(folder), Some(ParentHint::Season(_)) | Some(ParentHint::Skip)) {
                continue;
            }
            let name = folder.trim();
            if name.is_empty() {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "movies" | "movie" | "tv" | "tv shows" | "shows" | "anime" | "video"
                    | "videos" | "downloads" | "media"
            ) {
                continue;
            }
            media.title = title::maybe_title_case(&title::cleanup(name));
            break;
        }
    }

    // Kind determination.
    if media.is_extra {
        media.kind = MediaKind::Extra;
    } else if media.episode.is_some() || media.season.is_some() || media.absolute_episode.is_some()
    {
        media.kind = MediaKind::Episode;
    } else {
        media.kind = MediaKind::Movie;
    }

    // Confidence.
    let mut conf: f32 = 0.4;
    if !media.title.is_empty() {
        conf += 0.2;
    }
    if media.year.is_some() {
        conf += 0.1;
    }
    if media.episode.is_some() || media.season.is_some() {
        conf += 0.1;
    }
    if media.resolution.is_some() || media.video_codec.is_some() {
        conf += 0.1;
    }
    if conf > 1.0 {
        conf = 1.0;
    }
    media.confidence = conf;

    media
}
