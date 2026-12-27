//! Parser tests. Target: at least 150 passing tests, covering every table entry
//! and the ten agreed named cases.

use super::*;
use crate::parser::{episode, tech, title, tokenize, year};

#[test]
fn leading_number_in_a_show_folder_is_an_episode() {
    let media = parse_path(r"D:\Shows\Wonder Egg Priority\01. The Domain of Children.mkv");
    assert_eq!(media.kind, MediaKind::Episode);
    assert_eq!(media.episode, Some(1));
    assert_eq!(media.absolute_episode, Some(1));

    let media = parse_path(r"D:\Shows\Alderamin on the Sky\02 - The Worst Captain.mkv");
    assert_eq!(media.kind, MediaKind::Episode);
    assert_eq!(media.episode, Some(2));
}

#[test]
fn s_number_ep_number_is_an_episode() {
    let media = parse_path(r"D:\Shows\Odd Taxi\S1EP01 - Odd Taxi.mkv");
    assert_eq!(media.kind, MediaKind::Episode);
    assert_eq!(media.season, Some(1));
    assert_eq!(media.episode, Some(1));
}

#[test]
fn a_leading_number_without_folder_context_is_not_an_episode() {
    let media = parse_name("01. The Domain of Children.mkv");
    assert_eq!(media.kind, MediaKind::Movie);
    assert_eq!(media.episode, None);
}

// ---------------------------------------------------------------------------
// Tech tag helpers
// ---------------------------------------------------------------------------

macro_rules! tag {
    ($name:ident, $input:expr, $pattern:pat) => {
        #[test]
        fn $name() {
            let got = tech::detect($input);
            assert!(
                matches!(got, Some($pattern)),
                "detect({:?}) = {:?}",
                $input,
                got
            );
        }
    };
}

macro_rules! res {
    ($name:ident, $input:expr, $expected:expr) => {
        #[test]
        fn $name() {
            assert_eq!(Resolution::from_token($input), Some($expected));
        }
    };
}

// --- Resolution tokens -----------------------------------------------------

res!(res_2160p_token, "2160p", Resolution::P2160);
res!(res_2160_token, "2160", Resolution::P2160);
res!(res_4k_token, "4k", Resolution::P2160);
res!(res_uhd_token, "uhd", Resolution::P2160);
res!(res_1440p_token, "1440p", Resolution::P1440);
res!(res_2k_token, "2k", Resolution::P1440);
res!(res_1080p_token, "1080p", Resolution::P1080);
res!(res_1080i_token, "1080i", Resolution::P1080);
res!(res_720p_token, "720p", Resolution::P720);
res!(res_576p_token, "576p", Resolution::P576);
res!(res_480p_token, "480p", Resolution::P480);
res!(res_360p_token, "360p", Resolution::P360);

#[test]
fn res_unknown_token() {
    assert_eq!(Resolution::from_token("999p"), None);
}

#[test]
fn res_display() {
    assert_eq!(Resolution::P1080.to_string(), "1080p");
}

// --- Resolution from height / dimensions ----------------------------------

#[test]
fn height_1080() {
    assert_eq!(Resolution::from_height(1080), Some(Resolution::P1080));
}

#[test]
fn height_2160() {
    assert_eq!(Resolution::from_height(2160), Some(Resolution::P2160));
}

#[test]
fn height_720() {
    assert_eq!(Resolution::from_height(720), Some(Resolution::P720));
}

#[test]
fn height_576() {
    assert_eq!(Resolution::from_height(576), Some(Resolution::P576));
}

#[test]
fn height_360() {
    assert_eq!(Resolution::from_height(360), Some(Resolution::P360));
}

#[test]
fn dim_1920x1080() {
    assert_eq!(
        Resolution::from_dimensions("1920x1080"),
        Some(Resolution::P1080)
    );
}

#[test]
fn dim_3840x2160() {
    assert_eq!(
        Resolution::from_dimensions("3840x2160"),
        Some(Resolution::P2160)
    );
}

#[test]
fn dim_bad() {
    assert_eq!(Resolution::from_dimensions("10x10"), None);
}

// --- Video codecs ----------------------------------------------------------

tag!(video_x264, "x264", TechTag::Video(VideoCodec::H264));
tag!(video_h264, "h264", TechTag::Video(VideoCodec::H264));
tag!(video_avc, "avc", TechTag::Video(VideoCodec::H264));
tag!(video_x265, "x265", TechTag::Video(VideoCodec::H265));
tag!(video_hevc, "hevc", TechTag::Video(VideoCodec::H265));
tag!(video_av1, "av1", TechTag::Video(VideoCodec::Av1));
tag!(video_vp9, "vp9", TechTag::Video(VideoCodec::Vp9));
tag!(video_xvid, "xvid", TechTag::Video(VideoCodec::Xvid));
tag!(video_mpeg2, "mpeg2", TechTag::Video(VideoCodec::Mpeg2));

// --- Audio codecs ----------------------------------------------------------

tag!(audio_aac, "aac", TechTag::Audio(AudioCodec::Aac));
tag!(audio_ac3, "ac3", TechTag::Audio(AudioCodec::Ac3));
tag!(audio_eac3, "eac3", TechTag::Audio(AudioCodec::Eac3));
tag!(audio_dts, "dts", TechTag::Audio(AudioCodec::Dts));
tag!(audio_truehd, "truehd", TechTag::Audio(AudioCodec::TrueHd));
tag!(audio_flac, "flac", TechTag::Audio(AudioCodec::Flac));
tag!(audio_opus, "opus", TechTag::Audio(AudioCodec::Opus));
tag!(audio_mp3, "mp3", TechTag::Audio(AudioCodec::Mp3));
tag!(audio_pcm, "pcm", TechTag::Audio(AudioCodec::Pcm));
tag!(audio_atmos, "atmos", TechTag::Audio(AudioCodec::Atmos));
tag!(audio_ddp, "ddp", TechTag::Audio(AudioCodec::Eac3));
tag!(audio_dtshd, "dtshd", TechTag::Audio(AudioCodec::Dts));

// --- Sources ---------------------------------------------------------------

tag!(src_remux, "remux", TechTag::Source(Source::Remux));
tag!(src_bluray, "bluray", TechTag::Source(Source::BluRay));
tag!(src_bdrip, "bdrip", TechTag::Source(Source::BluRay));
tag!(src_webdl, "webdl", TechTag::Source(Source::WebDl));
tag!(src_web, "web", TechTag::Source(Source::WebDl));
tag!(src_webrip, "webrip", TechTag::Source(Source::WebRip));
tag!(src_hdtv, "hdtv", TechTag::Source(Source::Hdtv));
tag!(src_dvd, "dvd", TechTag::Source(Source::Dvd));
tag!(src_hdcam, "hdcam", TechTag::Source(Source::HdCam));
tag!(src_cam, "cam", TechTag::Source(Source::Cam));
tag!(src_telesync, "telesync", TechTag::Source(Source::Cam));
tag!(src_tvrip, "tvrip", TechTag::Source(Source::Tv));

// --- HDR -------------------------------------------------------------------

tag!(hdr10plus, "hdr10+", TechTag::Hdr(Hdr::Hdr10Plus));
tag!(hdr10, "hdr10", TechTag::Hdr(Hdr::Hdr10));
tag!(hdr_plain, "hdr", TechTag::Hdr(Hdr::Hdr10));
tag!(dv, "dv", TechTag::Hdr(Hdr::DolbyVision));
tag!(dovi, "dovi", TechTag::Hdr(Hdr::DolbyVision));
tag!(dolbyvision, "dolbyvision", TechTag::Hdr(Hdr::DolbyVision));
tag!(sdr, "sdr", TechTag::Hdr(Hdr::Sdr));

// --- Editions --------------------------------------------------------------

tag!(ed_extended, "extended", TechTag::Edition(Edition::Extended));
tag!(
    ed_directorscut,
    "directorscut",
    TechTag::Edition(Edition::DirectorsCut)
);
tag!(
    ed_ultimatecut,
    "ultimatecut",
    TechTag::Edition(Edition::UltimateCut)
);
tag!(ed_finalcut, "finalcut", TechTag::Edition(Edition::FinalCut));
tag!(ed_unrated, "unrated", TechTag::Edition(Edition::Unrated));
tag!(
    ed_remastered,
    "remastered",
    TechTag::Edition(Edition::Remastered)
);
tag!(
    ed_theatrical,
    "theatrical",
    TechTag::Edition(Edition::Theatrical)
);
tag!(ed_imax, "imax", TechTag::Edition(Edition::Imax));
tag!(ed_criterion, "criterion", TechTag::Edition(Edition::Criterion));
tag!(
    ed_anniversary,
    "anniversary",
    TechTag::Edition(Edition::Anniversary)
);

// --- Flags -----------------------------------------------------------------

tag!(flag_proper, "proper", TechTag::Flag(Flag::Proper));
tag!(flag_repack, "repack", TechTag::Flag(Flag::Repack));
tag!(flag_rerip, "rerip", TechTag::Flag(Flag::Rerip));
tag!(flag_internal, "internal", TechTag::Flag(Flag::Internal));
tag!(flag_limited, "limited", TechTag::Flag(Flag::Limited));
tag!(flag_hardsub, "hardsub", TechTag::Flag(Flag::HardcodedSubs));
tag!(flag_hc, "hc", TechTag::Flag(Flag::HardcodedSubs));
tag!(flag_dualaudio, "dualaudio", TechTag::Flag(Flag::DualAudio));
tag!(flag_dual, "dual", TechTag::Flag(Flag::DualAudio));
tag!(flag_multisub, "multisub", TechTag::Flag(Flag::MultiSubs));
tag!(flag_3d, "3d", TechTag::Flag(Flag::ThreeD));
tag!(flag_dubbed, "dubbed", TechTag::Flag(Flag::Dubbed));
tag!(flag_subbed, "subbed", TechTag::Flag(Flag::Subbed));
tag!(flag_sub, "sub", TechTag::Flag(Flag::Subbed));

// --- Extras ----------------------------------------------------------------

tag!(extra_sample, "sample", TechTag::Extra);
tag!(extra_trailer, "trailer", TechTag::Extra);
tag!(extra_teaser, "teaser", TechTag::Extra);
tag!(extra_featurette, "featurette", TechTag::Extra);
tag!(extra_interview, "interview", TechTag::Extra);
tag!(extra_bloopers, "bloopers", TechTag::Extra);
tag!(extra_extras, "extras", TechTag::Extra);
tag!(extra_bonus, "bonus", TechTag::Extra);

// --- Ignore tags -----------------------------------------------------------

tag!(ignore_eng, "eng", TechTag::Ignore);
tag!(ignore_jpn, "jpn", TechTag::Ignore);
tag!(ignore_japanese, "japanese", TechTag::Ignore);
tag!(ignore_multi, "multi", TechTag::Ignore);
tag!(ignore_complete, "complete", TechTag::Ignore);
tag!(ignore_batch, "batch", TechTag::Ignore);

// --- Bit depth / channels --------------------------------------------------

tag!(depth_10, "10bit", TechTag::BitDepth(10));
tag!(depth_8, "8bit", TechTag::BitDepth(8));
tag!(depth_12, "12bit", TechTag::BitDepth(12));

#[test]
fn depth_bad() {
    assert_eq!(tech::detect("7bit"), None);
}

tag!(chan_51, "5.1", TechTag::Channels(5, 1));
tag!(chan_71, "7.1", TechTag::Channels(7, 1));
tag!(chan_20, "2.0", TechTag::Channels(2, 0));
tag!(chan_10, "1.0", TechTag::Channels(1, 0));

// --- Compound audio spellings ---------------------------------------------

tag!(compound_ddp51, "ddp5.1", TechTag::Audio(AudioCodec::Eac3));
tag!(
    compound_truehd71,
    "truehd7.1",
    TechTag::Audio(AudioCodec::TrueHd)
);
tag!(compound_aac20, "aac2.0", TechTag::Audio(AudioCodec::Aac));

// --- Edition pairs ---------------------------------------------------------

#[test]
fn edpair_director() {
    let tokens = tokenize::tokenize("Director's Cut");
    assert_eq!(
        tech::edition_pair(&tokens, 0),
        Some((Edition::DirectorsCut, 2))
    );
}

#[test]
fn edpair_nocut() {
    let tokens = tokenize::tokenize("Extended Version");
    assert_eq!(tech::edition_pair(&tokens, 0), None);
}

// ---------------------------------------------------------------------------
// Tokenizer
// ---------------------------------------------------------------------------

#[test]
fn tok_splits_on_dots() {
    assert_eq!(
        tokenize::words("The.Matrix.1999"),
        vec!["The", "Matrix", "1999"]
    );
}

#[test]
fn tok_keeps_decimal_version() {
    assert_eq!(
        tokenize::words("Movie.Name.2.0.2012"),
        vec!["Movie", "Name", "2.0", "2012"]
    );
}

#[test]
fn tok_keeps_audio_layout() {
    assert_eq!(tokenize::words("DTS.5.1"), vec!["DTS", "5.1"]);
}

#[test]
fn tok_keeps_hyphenated_name() {
    assert_eq!(tokenize::words("Spider-Man"), vec!["Spider-Man"]);
}

#[test]
fn tok_keeps_web_dl() {
    assert_eq!(tokenize::words("WEB-DL"), vec!["WEB-DL"]);
}

#[test]
fn tok_splits_underscores() {
    assert_eq!(tokenize::words("One_Two"), vec!["One", "Two"]);
}

#[test]
fn tok_empty() {
    assert!(tokenize::tokenize("").is_empty());
}

#[test]
fn tok_whitespace_only() {
    assert!(tokenize::tokenize("   ").is_empty());
}

#[test]
fn tok_marks_bracketed() {
    let tokens = tokenize::tokenize("Title [Group]");
    assert!(tokens.iter().any(|t| t.text == "Group" && t.bracketed));
}

#[test]
fn tok_marks_leading() {
    let tokens = tokenize::tokenize("[SubsPlease] Title");
    assert!(tokens.iter().any(|t| t.text == "SubsPlease" && t.leading));
}

#[test]
fn tok_second_group_not_leading() {
    let tokens = tokenize::tokenize("Title [Group]");
    assert!(tokens.iter().any(|t| t.text == "Group" && !t.leading));
}

#[test]
fn tok_sets_dash_before() {
    let tokens = tokenize::tokenize("x264-GROUP");
    assert!(tokens.last().unwrap().dash_before);
}

#[test]
fn tok_no_dash_before() {
    let tokens = tokenize::tokenize("x264-GROUP");
    assert!(!tokens[0].dash_before);
}

#[test]
fn tok_keeps_apostrophe() {
    assert_eq!(tokenize::words("Ocean's.Eleven"), vec!["Ocean's", "Eleven"]);
}

#[test]
fn tok_hash_bracketed() {
    let tokens = tokenize::tokenize("[A1B2C3D4]");
    assert_eq!(tokens[0].text, "A1B2C3D4");
}

#[test]
fn tok_three_parts() {
    assert_eq!(tokenize::words("A.B.C"), vec!["A", "B", "C"]);
}

// ---------------------------------------------------------------------------
// Year
// ---------------------------------------------------------------------------

#[test]
fn year_1999() {
    assert_eq!(year::parse_year("1999"), Some(1999));
}

#[test]
fn year_1900() {
    assert_eq!(year::parse_year("1900"), Some(1900));
}

#[test]
fn year_2099() {
    assert_eq!(year::parse_year("2099"), Some(2099));
}

#[test]
fn year_1899_none() {
    assert_eq!(year::parse_year("1899"), None);
}

#[test]
fn year_2100_none() {
    assert_eq!(year::parse_year("2100"), None);
}

#[test]
fn year_alpha_none() {
    assert_eq!(year::parse_year("19x9"), None);
}

#[test]
fn year_short_none() {
    assert_eq!(year::parse_year("199"), None);
}

#[test]
fn year_last_wins() {
    let tokens = tokenize::tokenize("Blade.Runner.2049.2017");
    assert_eq!(year::find_year(&tokens), Some((3, 2017)));
}

#[test]
fn year_none() {
    let tokens = tokenize::tokenize("The.Matrix");
    assert_eq!(year::find_year(&tokens), None);
}

#[test]
fn year_skips_leading() {
    let tokens = tokenize::tokenize("[2020] Title");
    assert_eq!(year::find_year(&tokens), None);
}

// ---------------------------------------------------------------------------
// Title
// ---------------------------------------------------------------------------

#[test]
fn title_join() {
    assert_eq!(
        title::join(&["A".to_string(), "B".to_string()]),
        "A B"
    );
}

#[test]
fn title_join_skips_empty() {
    assert_eq!(
        title::join(&["A".to_string(), "".to_string(), "B".to_string()]),
        "A B"
    );
}

#[test]
fn title_cleanup_collapses() {
    assert_eq!(title::cleanup("  a   b  "), "a b");
}

#[test]
fn title_cleanup_trims() {
    assert_eq!(title::cleanup(" - Hello - "), "Hello");
}

#[test]
fn title_case_lower() {
    assert_eq!(title::maybe_title_case("the matrix"), "The Matrix");
}

#[test]
fn title_case_keeps_caps() {
    assert_eq!(title::maybe_title_case("The Matrix"), "The Matrix");
}

#[test]
fn title_case_small_words() {
    assert_eq!(
        title::maybe_title_case("the lord of the rings"),
        "The Lord of the Rings"
    );
}

#[test]
fn title_case_empty() {
    assert_eq!(title::maybe_title_case(""), "");
}

// ---------------------------------------------------------------------------
// Episode
// ---------------------------------------------------------------------------

#[test]
fn ep_s02e05() {
    assert_eq!(episode::parse_season_episode("s02e05"), Some((2, 5, None)));
}

#[test]
fn ep_s2e5() {
    assert_eq!(episode::parse_season_episode("s2e5"), Some((2, 5, None)));
}

#[test]
fn ep_multi() {
    assert_eq!(
        episode::parse_season_episode("s01e01e02"),
        Some((1, 1, Some(2)))
    );
}

#[test]
fn ep_s02_alone_none() {
    assert_eq!(episode::parse_season_episode("s02"), None);
}

#[test]
fn ep_cross_1x07() {
    assert_eq!(episode::parse_cross_season("1x07"), Some((1, 7)));
}

#[test]
fn ep_cross_01x05() {
    assert_eq!(episode::parse_cross_season("01x05"), Some((1, 5)));
}

#[test]
fn ep_cross_bad_none() {
    assert_eq!(episode::parse_cross_season("x07"), None);
}

#[test]
fn ep_detect_s02e05() {
    let (info, _) = episode::detect(&tokenize::tokenize("Breaking.Bad.S02E05"), false, false);
    assert_eq!(info.season, Some(2));
    assert_eq!(info.episode, Some(5));
}

#[test]
fn ep_detect_cross() {
    let (info, _) = episode::detect(&tokenize::tokenize("Show.Name.1x07"), false, false);
    assert_eq!(info.season, Some(1));
    assert_eq!(info.episode, Some(7));
}

#[test]
fn ep_detect_season_words() {
    let (info, _) = episode::detect(&tokenize::tokenize("Season 2 Episode 5"), false, false);
    assert_eq!(info.season, Some(2));
    assert_eq!(info.episode, Some(5));
}

#[test]
fn ep_detect_split_season() {
    let (info, _) = episode::detect(&tokenize::tokenize("Show.S02.E05"), false, false);
    assert_eq!(info.season, Some(2));
    assert_eq!(info.episode, Some(5));
}

#[test]
fn ep_detect_ova() {
    let (info, _) = episode::detect(&tokenize::tokenize("Naruto Shippuden OVA 02"), false, false);
    assert!(info.is_ova);
    assert_eq!(info.episode, Some(2));
}

#[test]
fn ep_detect_special() {
    let (info, _) = episode::detect(&tokenize::tokenize("Show Special 3"), false, false);
    assert!(info.is_special);
    assert_eq!(info.episode, Some(3));
}

#[test]
fn ep_detect_e_prefix() {
    let (info, _) = episode::detect(&tokenize::tokenize("Show.E05"), false, false);
    assert_eq!(info.episode, Some(5));
}

#[test]
fn ep_detect_absolute_context() {
    let (info, _) = episode::detect(&tokenize::tokenize("One Piece 1015"), true, false);
    assert_eq!(info.episode, Some(1015));
    assert_eq!(info.absolute, Some(1015));
}

#[test]
fn ep_detect_absolute_no_context() {
    let (info, _) = episode::detect(&tokenize::tokenize("One Piece 1015"), false, false);
    assert_eq!(info.episode, None);
}

#[test]
fn ep_detect_absolute_dash() {
    let (info, _) = episode::detect(&tokenize::tokenize("One Piece - 1015"), false, false);
    assert_eq!(info.episode, Some(1015));
    assert_eq!(info.absolute, Some(1015));
}

#[test]
fn ep_detect_none_for_movie() {
    let (info, _) = episode::detect(&tokenize::tokenize("The.Matrix.1999"), false, false);
    assert_eq!(info.episode, None);
    assert_eq!(info.season, None);
}

#[test]
fn ep_detect_version_tag_consumed() {
    let (info, used) = episode::detect(&tokenize::tokenize("Show.S01E01.v2"), false, false);
    assert_eq!(info.episode, Some(1));
    assert!(used.contains(&2));
}

// ---------------------------------------------------------------------------
// The ten named cases
// ---------------------------------------------------------------------------

#[test]
fn named_matrix() {
    let m = parse_name("The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
    assert!(m.is_movie());
    assert_eq!(m.title, "The Matrix");
    assert_eq!(m.year, Some(1999));
    assert_eq!(m.resolution, Some(Resolution::P1080));
    assert_eq!(m.source, Some(Source::BluRay));
    assert_eq!(m.video_codec, Some(VideoCodec::H264));
    assert_eq!(m.release_group.as_deref(), Some("GROUP"));
}

#[test]
fn named_spiderverse() {
    let m = parse_name("Spider-Man.Into.the.Spider-Verse.2018.2160p.UHD.BluRay.x265-TERMINAL.mkv");
    assert!(m.is_movie());
    assert_eq!(m.title, "Spider-Man Into the Spider-Verse");
    assert_eq!(m.year, Some(2018));
    assert_eq!(m.resolution, Some(Resolution::P2160));
    assert_eq!(m.video_codec, Some(VideoCodec::H265));
    assert_eq!(m.release_group.as_deref(), Some("TERMINAL"));
}

#[test]
fn named_frieren() {
    let m = parse_name("[SubsPlease] Sousou no Frieren - 01 (1080p) [A1B2C3D4].mkv");
    assert!(m.is_episode());
    assert_eq!(m.title, "Sousou no Frieren");
    assert_eq!(m.episode, Some(1));
    assert_eq!(m.absolute_episode, Some(1));
    assert!(m.is_anime);
    assert_eq!(m.release_group.as_deref(), Some("SubsPlease"));
}

#[test]
fn named_breaking_bad() {
    let m = parse_name("Breaking.Bad.S02E05.720p.HDTV.x264-KILLERS.mkv");
    assert!(m.is_episode());
    assert_eq!(m.title, "Breaking Bad");
    assert_eq!(m.season, Some(2));
    assert_eq!(m.episode, Some(5));
    assert_eq!(m.resolution, Some(Resolution::P720));
    assert_eq!(m.source, Some(Source::Hdtv));
    assert_eq!(m.release_group.as_deref(), Some("KILLERS"));
}

#[test]
fn named_attack_on_titan_path() {
    let m = parse_path("Attack on Titan/Season 2/E01.mkv");
    assert!(m.is_episode());
    assert_eq!(m.title, "Attack on Titan");
    assert_eq!(m.season, Some(2));
    assert_eq!(m.episode, Some(1));
}

#[test]
fn named_one_piece() {
    let m = parse_name("[SubsPlease] One Piece - 1015 (1080p).mkv");
    assert!(m.is_episode());
    assert_eq!(m.episode, Some(1015));
    assert_eq!(m.absolute_episode, Some(1015));
    assert!(m.is_anime);
}

#[test]
fn named_naruto_ova() {
    let m = parse_name("Naruto Shippuden OVA 02.mkv");
    assert!(m.is_ova);
    assert_eq!(m.episode, Some(2));
    assert_eq!(m.title, "Naruto Shippuden");
}

#[test]
fn named_show_1x07() {
    let m = parse_name("Show.Name.1x07.HDTV.x264-LOL.mkv");
    assert!(m.is_episode());
    assert_eq!(m.season, Some(1));
    assert_eq!(m.episode, Some(7));
    assert_eq!(m.title, "Show Name");
    assert_eq!(m.release_group.as_deref(), Some("LOL"));
}

#[test]
fn named_movie_2_0() {
    let m = parse_name("Movie.Name.2.0.2012.mkv");
    assert!(m.is_movie());
    assert_eq!(m.title, "Movie Name 2.0");
    assert_eq!(m.year, Some(2012));
}

#[test]
fn named_blade_runner() {
    let m = parse_name("Blade.Runner.2049.2017.1080p.BluRay.x265-GRP.mkv");
    assert_eq!(m.title, "Blade Runner 2049");
    assert_eq!(m.year, Some(2017));
}

// ---------------------------------------------------------------------------
// Integration helpers
// ---------------------------------------------------------------------------

#[test]
fn integration_strip_extension_mkv() {
    assert_eq!(strip_extension("a.mkv"), "a");
}

#[test]
fn integration_strip_extension_unknown() {
    assert_eq!(strip_extension("a.txt"), "a.txt");
}

#[test]
fn integration_strip_extension_no_ext() {
    assert_eq!(strip_extension("noext"), "noext");
}

#[test]
fn integration_hash_like_true() {
    assert!(is_hash_like("A1B2C3D4"));
}

#[test]
fn integration_hash_like_false_letters() {
    assert!(!is_hash_like("hello"));
}

#[test]
fn integration_hash_like_digits() {
    assert!(!is_hash_like("12345678"));
}

#[test]
fn integration_leading_group_some() {
    let tokens = tokenize::tokenize("[SubsPlease] X");
    assert_eq!(leading_group(&tokens).as_deref(), Some("SubsPlease"));
}

#[test]
fn integration_leading_group_none() {
    let tokens = tokenize::tokenize("Title X");
    assert_eq!(leading_group(&tokens), None);
}

#[test]
fn integration_parent_hint_season_word() {
    assert_eq!(parent_hint("Season 3"), Some(ParentHint::Season(3)));
}

#[test]
fn integration_parent_hint_s_code() {
    assert_eq!(parent_hint("S02"), Some(ParentHint::Season(2)));
}

#[test]
fn integration_parent_hint_generic_none() {
    assert_eq!(parent_hint("Movies"), None);
}

#[test]
fn integration_parent_hint_tech_skip() {
    assert_eq!(parent_hint("1080p"), Some(ParentHint::Skip));
}

#[test]
fn integration_confidence_in_range() {
    let m = parse_name("The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
    assert!(m.confidence > 0.0 && m.confidence <= 1.0);
}

#[test]
fn integration_label_uses_title() {
    let m = parse_name("The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
    assert_eq!(m.label(), "The Matrix");
}

#[test]
fn integration_has_flag_proper() {
    let m = parse_name("Movie.2020.PROPER.1080p.mkv");
    assert!(m.has_flag(Flag::Proper));
}

#[test]
fn integration_edition_extended() {
    let m = parse_name("Movie.2020.Extended.1080p.mkv");
    assert_eq!(m.edition, Some(Edition::Extended));
}

#[test]
fn integration_hdr_hdr10() {
    let m = parse_name("Movie.2020.2160p.HDR.mkv");
    assert_eq!(m.hdr, Some(Hdr::Hdr10));
}

#[test]
fn integration_channels_adjacent() {
    let m = parse_name("Movie.2020.1080p.BluRay.x264.DTS.5.1.mkv");
    assert_eq!(m.audio_channels, Some((5, 1)));
}

#[test]
fn integration_extra_sample() {
    let m = parse_name("Movie.2020.sample.mkv");
    assert!(m.is_extra);
    assert_eq!(m.kind, crate::models::MediaKind::Extra);
}

#[test]
fn integration_path_season_folder_title() {
    let m = parse_path("Show Name/S02/E05.mkv");
    assert_eq!(m.title, "Show Name");
    assert_eq!(m.season, Some(2));
    assert_eq!(m.episode, Some(5));
}

#[test]
fn integration_title_case_lowercase_file() {
    let m = parse_name("the.matrix.1999.mkv");
    assert_eq!(m.title, "The Matrix");
}

#[test]
fn tags_include_resolution_and_source() {
    let m = parse_name("The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv");
    let tags = m.tags();
    assert!(tags.contains(&"1080p".to_string()));
    assert!(tags.contains(&"BluRay".to_string()));
    assert!(tags.contains(&"H.264".to_string()));
    assert!(tags.contains(&"GROUP".to_string()));
}

#[test]
fn is_video_path_accepts_mkv() {
    assert!(is_video_path(std::path::Path::new("a/b.MKV")));
}

#[test]
fn is_video_path_rejects_text() {
    assert!(!is_video_path(std::path::Path::new("a/b.txt")));
}

#[test]
fn is_video_path_is_a_strict_video_whitelist() {
    for good in [
        "Film.MKV", "film.mp4", "clip.webm", "show.m2ts", "movie.avi",
        "raw.h265", "stream.vp9", "capture.wtv",
    ] {
        assert!(is_video_path(std::path::Path::new(good)), "{good}");
    }
    for bad in [
        "song.mp3", "song.flac", "song.mp2", "song.m4a", "subs.srt", "subs.ass",
        "poster.jpg", "cover.png", "app.exe", "lib.dll", "bundle.zip",
        "bundle.rar", "bundle.7z", "data.dat", "script.ps", "notes.txt",
    ] {
        assert!(!is_video_path(std::path::Path::new(bad)), "{bad}");
    }
}

#[test]
fn path_parent_alone_does_not_make_an_episode() {
    let m = parse_path("Movies/Movie 2.mkv");
    assert!(m.is_movie());
    assert_eq!(m.episode, None);
}
