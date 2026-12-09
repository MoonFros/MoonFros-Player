//! Recognition of release tags: resolution, source, codecs, HDR, editions,
//! audio layout and the handful of flags that change what a file is
//! (proper/repack, hardcoded subs, dual audio, extras).
//!
//! Everything here is table driven and pure; no filesystem, no network.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Resolution {
    P2160,
    P1440,
    P1080,
    P720,
    P576,
    P480,
    P360,
}

impl Resolution {
    pub fn as_str(self) -> &'static str {
        match self {
            Resolution::P2160 => "2160p",
            Resolution::P1440 => "1440p",
            Resolution::P1080 => "1080p",
            Resolution::P720 => "720p",
            Resolution::P576 => "576p",
            Resolution::P480 => "480p",
            Resolution::P360 => "360p",
        }
    }

    pub fn height(self) -> u32 {
        match self {
            Resolution::P2160 => 2160,
            Resolution::P1440 => 1440,
            Resolution::P1080 => 1080,
            Resolution::P720 => 720,
            Resolution::P576 => 576,
            Resolution::P480 => 480,
            Resolution::P360 => 360,
        }
    }

    pub fn from_height(height: u32) -> Option<Self> {
        match height {
            2160 | 2161..=2400 => Some(Resolution::P2160),
            1440 | 1441..=1600 => Some(Resolution::P1440),
            1080 | 1081..=1200 => Some(Resolution::P1080),
            720 | 721..=800 => Some(Resolution::P720),
            576 => Some(Resolution::P576),
            480 => Some(Resolution::P480),
            360 => Some(Resolution::P360),
            _ => None,
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "2160p" | "2160" | "4k" | "uhd" => Some(Resolution::P2160),
            "1440p" | "1440" | "qhd" | "2k" => Some(Resolution::P1440),
            "1080p" | "1080i" | "1080" | "fhd" | "fullhd" => Some(Resolution::P1080),
            "720p" | "720" | "hd720" => Some(Resolution::P720),
            "576p" | "576" => Some(Resolution::P576),
            "480p" | "480" => Some(Resolution::P480),
            "360p" | "360" => Some(Resolution::P360),
            _ => None,
        }
    }

    /// `1920x1080` style dimensions.
    pub fn from_dimensions(token: &str) -> Option<Self> {
        let (left, right) = token.split_once('x')?;
        let height: u32 = right.parse().ok()?;
        let width: u32 = left.parse().ok()?;
        if width < 100 || height < 100 {
            return None;
        }
        Self::from_height(height)
    }
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
    Vp9,
    Xvid,
    Mpeg2,
}

impl VideoCodec {
    pub fn as_str(self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::H265 => "H.265",
            VideoCodec::Av1 => "AV1",
            VideoCodec::Vp9 => "VP9",
            VideoCodec::Xvid => "XviD",
            VideoCodec::Mpeg2 => "MPEG-2",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    Aac,
    Ac3,
    Eac3,
    Dts,
    TrueHd,
    Flac,
    Opus,
    Mp3,
    Pcm,
    Atmos,
}

impl AudioCodec {
    pub fn as_str(self) -> &'static str {
        match self {
            AudioCodec::Aac => "AAC",
            AudioCodec::Ac3 => "AC-3",
            AudioCodec::Eac3 => "E-AC-3",
            AudioCodec::Dts => "DTS",
            AudioCodec::TrueHd => "TrueHD",
            AudioCodec::Flac => "FLAC",
            AudioCodec::Opus => "Opus",
            AudioCodec::Mp3 => "MP3",
            AudioCodec::Pcm => "PCM",
            AudioCodec::Atmos => "Atmos",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    Remux,
    BluRay,
    WebDl,
    WebRip,
    Hdtv,
    Dvd,
    HdCam,
    Cam,
    Tv,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Remux => "REMUX",
            Source::BluRay => "BluRay",
            Source::WebDl => "WEB-DL",
            Source::WebRip => "WEBRip",
            Source::Hdtv => "HDTV",
            Source::Dvd => "DVD",
            Source::HdCam => "HDCAM",
            Source::Cam => "CAM",
            Source::Tv => "TV",
        }
    }

    /// Roughly how good the source is, for tie-breaking in the matcher.
    pub fn rank(self) -> u8 {
        match self {
            Source::Remux => 8,
            Source::BluRay => 7,
            Source::WebDl => 6,
            Source::WebRip => 5,
            Source::Hdtv => 4,
            Source::Dvd => 3,
            Source::Tv => 2,
            Source::HdCam => 1,
            Source::Cam => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hdr {
    Hdr10,
    Hdr10Plus,
    DolbyVision,
    Sdr,
}

impl Hdr {
    pub fn as_str(self) -> &'static str {
        match self {
            Hdr::Hdr10 => "HDR10",
            Hdr::Hdr10Plus => "HDR10+",
            Hdr::DolbyVision => "Dolby Vision",
            Hdr::Sdr => "SDR",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edition {
    Extended,
    DirectorsCut,
    UltimateCut,
    FinalCut,
    Unrated,
    Remastered,
    Theatrical,
    Imax,
    Criterion,
    Anniversary,
}

impl Edition {
    pub fn as_str(self) -> &'static str {
        match self {
            Edition::Extended => "Extended",
            Edition::DirectorsCut => "Director's Cut",
            Edition::UltimateCut => "Ultimate Cut",
            Edition::FinalCut => "Final Cut",
            Edition::Unrated => "Unrated",
            Edition::Remastered => "Remastered",
            Edition::Theatrical => "Theatrical",
            Edition::Imax => "IMAX",
            Edition::Criterion => "Criterion",
            Edition::Anniversary => "Anniversary",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flag {
    Proper,
    Repack,
    Rerip,
    Internal,
    Limited,
    HardcodedSubs,
    DualAudio,
    MultiSubs,
    ThreeD,
    Dubbed,
    Subbed,
    Remastered,
}

impl Flag {
    pub fn as_str(self) -> &'static str {
        match self {
            Flag::Proper => "Proper",
            Flag::Repack => "Repack",
            Flag::Rerip => "Rerip",
            Flag::Internal => "Internal",
            Flag::Limited => "Limited",
            Flag::HardcodedSubs => "Hardcoded subs",
            Flag::DualAudio => "Dual audio",
            Flag::MultiSubs => "Multi subs",
            Flag::ThreeD => "3D",
            Flag::Dubbed => "Dubbed",
            Flag::Subbed => "Subbed",
            Flag::Remastered => "Remastered",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TechTag {
    Resolution(Resolution),
    Video(VideoCodec),
    Audio(AudioCodec),
    Source(Source),
    Hdr(Hdr),
    Edition(Edition),
    Flag(Flag),
    Channels(u8, u8),
    BitDepth(u8),
    /// `sample`, `trailer`, `featurette`... a file that is not the main feature.
    Extra,
    /// Recognised but carries no information worth storing (language tags,
    /// `sub`, `hardsub`, `repack` spellings we already handle elsewhere).
    Ignore,
}

const VIDEO_TAGS: &[(&str, VideoCodec)] = &[
    ("x264", VideoCodec::H264),
    ("h264", VideoCodec::H264),
    ("h.264", VideoCodec::H264),
    ("avc", VideoCodec::H264),
    ("x265", VideoCodec::H265),
    ("h265", VideoCodec::H265),
    ("h.265", VideoCodec::H265),
    ("hevc", VideoCodec::H265),
    ("av1", VideoCodec::Av1),
    ("vp9", VideoCodec::Vp9),
    ("xvid", VideoCodec::Xvid),
    ("divx", VideoCodec::Xvid),
    ("mpeg2", VideoCodec::Mpeg2),
    ("vc1", VideoCodec::Mpeg2),
];

const AUDIO_TAGS: &[(&str, AudioCodec)] = &[
    ("aac", AudioCodec::Aac),
    ("ac3", AudioCodec::Ac3),
    ("eac3", AudioCodec::Eac3),
    ("dts", AudioCodec::Dts),
    ("dtshd", AudioCodec::Dts),
    ("dtsma", AudioCodec::Dts),
    ("truehd", AudioCodec::TrueHd),
    ("flac", AudioCodec::Flac),
    ("opus", AudioCodec::Opus),
    ("mp3", AudioCodec::Mp3),
    ("pcm", AudioCodec::Pcm),
    ("lpcm", AudioCodec::Pcm),
    ("atmos", AudioCodec::Atmos),
    ("dd", AudioCodec::Ac3),
    ("ac3d", AudioCodec::Ac3),
];

const SOURCE_TAGS: &[(&str, Source)] = &[
    ("remux", Source::Remux),
    ("bluray", Source::BluRay),
    ("bdrip", Source::BluRay),
    ("brrip", Source::BluRay),
    ("bdremux", Source::Remux),
    ("webdl", Source::WebDl),
    ("web", Source::WebDl),
    ("webrip", Source::WebRip),
    ("hdtv", Source::Hdtv),
    ("pdtv", Source::Hdtv),
    ("dvdrip", Source::Dvd),
    ("dvd", Source::Dvd),
    ("dvdscr", Source::Dvd),
    ("hdcam", Source::HdCam),
    ("cam", Source::Cam),
    ("telesync", Source::Cam),
    ("tvrip", Source::Tv),
];

const HDR_TAGS: &[(&str, Hdr)] = &[
    ("hdr10+", Hdr::Hdr10Plus),
    ("hdr10plus", Hdr::Hdr10Plus),
    ("hdr10", Hdr::Hdr10),
    ("hdr", Hdr::Hdr10),
    ("dv", Hdr::DolbyVision),
    ("dovi", Hdr::DolbyVision),
    ("dolbyvision", Hdr::DolbyVision),
    ("sdr", Hdr::Sdr),
];

const EDITION_TAGS: &[(&str, Edition)] = &[
    ("extended", Edition::Extended),
    ("directorscut", Edition::DirectorsCut),
    ("ultimatecut", Edition::UltimateCut),
    ("finalcut", Edition::FinalCut),
    ("unrated", Edition::Unrated),
    ("remastered", Edition::Remastered),
    ("theatrical", Edition::Theatrical),
    ("imax", Edition::Imax),
    ("criterion", Edition::Criterion),
    ("anniversary", Edition::Anniversary),
];

const FLAG_TAGS: &[(&str, Flag)] = &[
    ("proper", Flag::Proper),
    ("repack", Flag::Repack),
    ("rerip", Flag::Rerip),
    ("internal", Flag::Internal),
    ("limited", Flag::Limited),
    ("hardsub", Flag::HardcodedSubs),
    ("hardsubs", Flag::HardcodedSubs),
    ("hc", Flag::HardcodedSubs),
    ("dualaudio", Flag::DualAudio),
    ("dual", Flag::DualAudio),
    ("multisub", Flag::MultiSubs),
    ("multisubs", Flag::MultiSubs),
    ("3d", Flag::ThreeD),
    ("dubbed", Flag::Dubbed),
    ("dub", Flag::Dubbed),
    ("subbed", Flag::Subbed),
    ("sub", Flag::Subbed),
];

const EXTRA_TAGS: &[&str] = &[
    "sample",
    "trailer",
    "teaser",
    "featurette",
    "featurettes",
    "interview",
    "behindthescenes",
    "deletedscenes",
    "deleted",
    "bloopers",
    "outtakes",
    "extras",
    "bonus",
];

const IGNORE_TAGS: &[&str] = &[
    "eng",
    "english",
    "jpn",
    "japanese",
    "jap",
    "kor",
    "korean",
    "fre",
    "french",
    "ger",
    "german",
    "spa",
    "spanish",
    "ita",
    "italian",
    "rus",
    "russian",
    "multi",
    "multilingual",
    "subs",
    "subtitle",
    "subtitles",
    "hardcoded",
    "complete",
    "batch",
    "repack2",
];

fn normalize(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    for c in token.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || c == '.' || c == '+' || c == 'x' {
            out.push(c);
        }
    }
    out
}

fn bit_depth(token: &str) -> Option<u8> {
    let digits = token.strip_suffix("bit")?;
    let value: u8 = digits.parse().ok()?;
    if matches!(value, 8 | 10 | 12 | 16) {
        Some(value)
    } else {
        None
    }
}

fn channels(token: &str) -> Option<(u8, u8)> {
    let (left, right) = token.split_once('.')?;
    if left.len() != 1 || right.len() != 1 {
        return None;
    }
    let l: u8 = left.parse().ok()?;
    let r: u8 = right.parse().ok()?;
    if l >= 1 && l <= 8 && r <= 8 {
        Some((l, r))
    } else {
        None
    }
}

/// Recognise one token. Returns `None` when the token is ordinary title text.
pub fn detect(token: &str) -> Option<TechTag> {
    let t = normalize(token);
    if t.is_empty() {
        return None;
    }

    if let Some(res) = Resolution::from_token(&t) {
        return Some(TechTag::Resolution(res));
    }
    if t.contains('x') {
        if let Some(res) = Resolution::from_dimensions(&t) {
            return Some(TechTag::Resolution(res));
        }
    }

    if let Some(depth) = bit_depth(&t) {
        return Some(TechTag::BitDepth(depth));
    }
    if let Some((a, b)) = channels(&t) {
        return Some(TechTag::Channels(a, b));
    }

    for (name, codec) in VIDEO_TAGS {
        if t == *name {
            return Some(TechTag::Video(*codec));
        }
    }
    for (name, codec) in AUDIO_TAGS {
        if t == *name {
            return Some(TechTag::Audio(*codec));
        }
    }
    for (name, source) in SOURCE_TAGS {
        if t == *name {
            return Some(TechTag::Source(*source));
        }
    }
    for (name, hdr) in HDR_TAGS {
        if t == *name {
            return Some(TechTag::Hdr(*hdr));
        }
    }
    for (name, edition) in EDITION_TAGS {
        if t == *name {
            return Some(TechTag::Edition(*edition));
        }
    }
    for (name, flag) in FLAG_TAGS {
        if t == *name {
            return Some(TechTag::Flag(*flag));
        }
    }
    if EXTRA_TAGS.contains(&t.as_str()) {
        return Some(TechTag::Extra);
    }
    if IGNORE_TAGS.contains(&t.as_str()) {
        return Some(TechTag::Ignore);
    }

    // Compound audio spellings: DDP5.1, DD+5.1, AAC2.0, DTS-HD.MA, TrueHD7.1.
    if t.starts_with("ddp") || t.starts_with("dd+") {
        return Some(TechTag::Audio(AudioCodec::Eac3));
    }
    if t.starts_with("dts") {
        return Some(TechTag::Audio(AudioCodec::Dts));
    }
    if t.starts_with("truehd") {
        return Some(TechTag::Audio(AudioCodec::TrueHd));
    }
    if t.starts_with("aac") {
        return Some(TechTag::Audio(AudioCodec::Aac));
    }
    if t.starts_with("eac3") {
        return Some(TechTag::Audio(AudioCodec::Eac3));
    }
    if t.starts_with("ac3") {
        return Some(TechTag::Audio(AudioCodec::Ac3));
    }
    if t.starts_with("mp3") {
        return Some(TechTag::Audio(AudioCodec::Mp3));
    }

    None
}

/// Two-token editions such as `Director's Cut` or `Ultimate Cut`.
pub fn edition_pair(tokens: &[crate::parser::tokenize::Token], index: usize) -> Option<(Edition, usize)> {
    let first = tokens.get(index)?.text.to_ascii_lowercase();
    let second = tokens.get(index + 1)?.text.to_ascii_lowercase();
    if second != "cut" {
        return None;
    }
    match first.as_str() {
        "directors" | "director's" | "director" => Some((Edition::DirectorsCut, 2)),
        "ultimate" => Some((Edition::UltimateCut, 2)),
        "final" => Some((Edition::FinalCut, 2)),
        "extended" => Some((Edition::Extended, 2)),
        _ => None,
    }
}
