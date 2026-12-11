//! Phase 2 playback: one libmpv instance bound to a native child window, plus
//! the commands the React player screen uses to open, control and inspect it.
//!
//! The session is a single global because one window plays one file at a time.
//! Handles are only touched while the session lock is held.

use std::sync::Mutex;

use serde::Serialize;

use crate::mpv::{self, MpvApi};

struct Session {
    api: MpvApi,
    mpv: mpv::MpvHandle,
    child: isize,
    path: String,
}

// The raw mpv handle is not `Send` by itself, but every use is serialised by
// the session mutex and mpv's own API is thread-safe for commands/queries.
unsafe impl Send for Session {}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
pub struct PlayerStatus {
    pub open: bool,
    pub path: String,
    pub title: String,
    pub kind: String,
    pub year: Option<u16>,
    pub season: Option<u16>,
    pub episode: Option<u16>,
    pub paused: bool,
    pub ended: bool,
    pub position: f64,
    pub duration: f64,
    pub volume: f64,
    pub width: i64,
    pub height: i64,
    pub video_codec: String,
    pub audio_codec: String,
    pub hwdec: String,
    pub dropped: i64,
    /// Human-readable badges derived from the Phase 1 filename parser.
    pub tags: Vec<String>,
    /// 4K / 1080p / 720p / HDR / Dual Audio, from the video size, tracks and name.
    pub quality: Vec<String>,
    pub chapters: Vec<Chapter>,
    /// Intro and credits ranges found from chapter titles.
    pub intro: Option<TimeRange>,
    pub credits: Option<TimeRange>,
    pub audio: Vec<Track>,
    pub subtitle: Vec<Track>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Chapter {
    pub index: i64,
    pub title: String,
    pub start: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TimeRange {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Track {
    pub id: i64,
    pub lang: String,
    pub title: String,
    pub selected: bool,
}

impl Default for PlayerStatus {
    fn default() -> Self {
        Self {
            open: false,
            path: String::new(),
            title: String::new(),
            kind: "unknown".to_string(),
            year: None,
            season: None,
            episode: None,
            paused: false,
            ended: false,
            position: 0.0,
            duration: 0.0,
            volume: 0.0,
            width: 0,
            height: 0,
            video_codec: String::new(),
            audio_codec: String::new(),
            hwdec: String::new(),
            dropped: 0,
            tags: Vec::new(),
            quality: Vec::new(),
            chapters: Vec::new(),
            intro: None,
            credits: None,
            audio: Vec::new(),
            subtitle: Vec::new(),
        }
    }
}

fn all_chapters(api: &MpvApi, mpv: mpv::MpvHandle) -> Vec<Chapter> {
    let count = api.get_i64(mpv, "chapter-list/count").unwrap_or(0);
    let mut out = Vec::new();
    for index in 0..count {
        let Some(start) = api.get_f64(mpv, &format!("chapter-list/{index}/time")) else {
            continue;
        };
        out.push(Chapter {
            index,
            title: api
                .get_string(mpv, &format!("chapter-list/{index}/title"))
                .unwrap_or_default(),
            start,
        });
    }
    out
}

fn tracks_of(api: &MpvApi, mpv: mpv::MpvHandle, kind: &str) -> Vec<Track> {
    let count = api.get_i64(mpv, "track-list/count").unwrap_or(0);
    let mut out = Vec::new();
    for index in 0..count {
        if api
            .get_string(mpv, &format!("track-list/{index}/type"))
            .as_deref()
            != Some(kind)
        {
            continue;
        }
        out.push(Track {
            id: api
                .get_i64(mpv, &format!("track-list/{index}/id"))
                .unwrap_or(0),
            lang: api
                .get_string(mpv, &format!("track-list/{index}/lang"))
                .unwrap_or_default(),
            title: api
                .get_string(mpv, &format!("track-list/{index}/title"))
                .unwrap_or_default(),
            selected: api
                .get_string(mpv, &format!("track-list/{index}/selected"))
                .map(|v| v == "yes")
                .unwrap_or(false),
        });
    }
    out
}

fn title_matches(title: &str, words: &[&str]) -> bool {
    let lower = title.to_lowercase();
    words.iter().any(|w| lower.trim().starts_with(w))
}

/// Finds the intro and credits chapters and turns them into skip ranges.
fn find_ranges(chapters: &[Chapter], duration: f64) -> (Option<TimeRange>, Option<TimeRange>) {
    let end_of = |i: usize| -> f64 {
        chapters
            .get(i + 1)
            .map(|c| c.start)
            .unwrap_or(duration)
            .max(chapters[i].start + 1.0)
    };
    let mut intro = None;
    let mut credits = None;
    for (i, c) in chapters.iter().enumerate() {
        if intro.is_none() && title_matches(&c.title, &["intro", "opening", "op", "opening"]) {
            intro = Some(TimeRange { start: c.start, end: end_of(i) });
        }
        if credits.is_none()
            && title_matches(&c.title, &["credits", "ending", "outro", "ed "])
        {
            credits = Some(TimeRange { start: c.start, end: duration.max(c.start) });
        }
    }
    (intro, credits)
}

/// The Phase 1 parser output, flattened for JSON.
#[derive(Debug, Clone, Serialize)]
pub struct ParsedInfo {
    pub file_name: String,
    pub title: String,
    pub kind: String,
    pub year: Option<u16>,
    pub season: Option<u16>,
    pub episode: Option<u16>,
    pub episode_end: Option<u16>,
    pub absolute_episode: Option<u32>,
    pub release_group: Option<String>,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub source: Option<String>,
    pub hdr: Option<String>,
    pub edition: Option<String>,
    pub is_anime: bool,
    pub is_ova: bool,
    pub is_extra: bool,
    pub flags: Vec<String>,
    pub confidence: f32,
}

fn load_api() -> Result<MpvApi, String> {
    let mut last = String::from("libmpv-2.dll was not found next to the exe or in src-tauri/lib");
    for candidate in mpv::dll_candidates() {
        if !candidate.is_file() {
            continue;
        }
        match MpvApi::load(&candidate) {
            Ok(api) => {
                tracing::info!(path = %candidate.display(), "libmpv loaded");
                return Ok(api);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn take_session() -> Option<Session> {
    SESSION.lock().ok().and_then(|mut guard| guard.take())
}

fn destroy(app: &tauri::AppHandle, session: Session) {
    session.api.terminate(session.mpv);
    let child = session.child;
    let _ = mpv::on_main_thread(app, move || unsafe { mpv::destroy_video_child(child) });
}

fn tags_for(path: &str) -> Vec<String> {
    moonfros_core::parse_path(path).tags()
}

fn status_for(session: &Session) -> PlayerStatus {
    let api = &session.api;
    let mpv = session.mpv;
    api.pump_events(mpv);
    let parsed = moonfros_core::parse_path(&session.path);
    let title = if parsed.title.is_empty() {
        parsed.file_name.clone()
    } else {
        parsed.title.clone()
    };

    let mut status = PlayerStatus {
        open: true,
        path: session.path.clone(),
        title,
        kind: parsed.kind.as_str().to_string(),
        year: parsed.year,
        season: parsed.season,
        episode: parsed.episode,
        paused: api
            .get_string(mpv, "pause")
            .map(|v| v == "yes")
            .unwrap_or(false),
        ended: api
            .get_string(mpv, "eof-reached")
            .map(|v| v == "yes")
            .unwrap_or(false),
        position: api.get_f64(mpv, "time-pos").unwrap_or(0.0),
        duration: api.get_f64(mpv, "duration").unwrap_or(0.0),
        volume: api.get_f64(mpv, "volume").unwrap_or(0.0),
        width: api.get_i64(mpv, "width").unwrap_or(0),
        height: api.get_i64(mpv, "height").unwrap_or(0),
        video_codec: api.get_string(mpv, "video-codec").unwrap_or_default(),
        audio_codec: api.get_string(mpv, "audio-codec").unwrap_or_default(),
        hwdec: api.get_string(mpv, "hwdec-current").unwrap_or_default(),
        dropped: api.get_i64(mpv, "frame-drop-count").unwrap_or(0),
        tags: {
            let tags = tags_for(&session.path);
            tags
        },
        quality: Vec::new(),
        chapters: Vec::new(),
        intro: None,
        credits: None,
        audio: Vec::new(),
        subtitle: Vec::new(),
    };
    let tags = tags_for(&session.path);
    let audio = tracks_of(api, mpv, "audio");
    let subtitle = tracks_of(api, mpv, "sub");
    let chapters = all_chapters(api, mpv);
    let (intro, credits) = find_ranges(&chapters, status.duration);
    status.quality = crate::library::quality_badges(
        status.width,
        status.height,
        &tags,
        audio.len(),
    );
    status.tags = tags;
    status.chapters = chapters;
    status.intro = intro;
    status.credits = credits;
    status.audio = audio;
    status.subtitle = subtitle;
    status
}

/// Opens `path` in the player, replacing anything already loaded.
pub(crate) fn open(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
    path: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<PlayerStatus, String> {
    if let Some(old) = take_session() {
        destroy(app, old);
    }

    let parent = window
        .hwnd()
        .map_err(|e| format!("could not get the native window handle: {e}"))?
        .0 as isize;
    let scale = window.scale_factor().unwrap_or(1.0);
    let px = (x * scale).round() as i32;
    let py = (y * scale).round() as i32;
    let pw = ((w * scale).round() as i32).max(2);
    let ph = ((h * scale).round() as i32).max(2);

    let child = mpv::on_main_thread(app, move || unsafe {
        mpv::create_video_child_rect(parent, px, py, pw, ph)
    })??;

    let result = (|| -> Result<PlayerStatus, String> {
        let api = load_api()?;
        let mpv = api.new_mpv();
        if mpv.is_null() {
            return Err("mpv_create returned null".to_string());
        }

        let setup = (|| -> Result<(), String> {
            api.set_option(mpv, "config", "no")?;
            api.set_option(mpv, "terminal", "no")?;
            api.set_option(mpv, "wid", &(child as usize).to_string())?;
            api.set_option(mpv, "hwdec", "d3d11va")?;
            api.set_option(mpv, "volume", "70")?;
            api.set_option(mpv, "osc", "no")?;
            api.set_option(mpv, "osd-level", "0")?;
            api.set_option(mpv, "input-default-bindings", "no")?;
            api.set_option(mpv, "input-vo-keyboard", "no")?;
            api.set_option(mpv, "keep-open", "yes")?;
            Ok(())
        })();
        if let Err(e) = setup {
            api.terminate(mpv);
            return Err(e);
        }

        let rc = api.init(mpv);
        if rc < 0 {
            let message = format!("mpv_initialize failed: {}", api.error_text(rc));
            api.terminate(mpv);
            return Err(message);
        }

        api.run_command(mpv, &["loadfile", path, "replace"])?;

        {
            let mut guard = SESSION
                .lock()
                .map_err(|_| "player lock was poisoned".to_string())?;
            *guard = Some(Session {
                api,
                mpv,
                child,
                path: path.to_string(),
            });
        }

        Ok(player_status())
    })();

    if result.is_err() {
        let _ = mpv::on_main_thread(app, move || unsafe { mpv::destroy_video_child(child) });
    }
    result
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn player_open(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    path: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<PlayerStatus, String> {
    open(&app, &window, &path, x, y, w, h)
}

#[tauri::command]
pub async fn player_close(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(session) = take_session() {
        destroy(&app, session);
    }
    Ok(())
}

#[tauri::command]
pub fn player_status() -> PlayerStatus {
    match SESSION.lock() {
        Ok(guard) => match guard.as_ref() {
            Some(session) => status_for(session),
            None => PlayerStatus::default(),
        },
        Err(_) => PlayerStatus::default(),
    }
}

#[tauri::command]
pub fn player_toggle_pause() -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let paused = session
        .api
        .get_string(session.mpv, "pause")
        .map(|v| v == "yes")
        .unwrap_or(false);
    session
        .api
        .set_property(session.mpv, "pause", if paused { "no" } else { "yes" })?;
    Ok(status_for(session))
}

#[tauri::command]
pub fn player_seek(position: f64) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    session
        .api
        .run_command(session.mpv, &["seek", &format!("{position:.3}"), "absolute"])?;
    Ok(status_for(session))
}

#[tauri::command]
pub fn player_set_volume(volume: f64) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let value = volume.clamp(0.0, 130.0);
    session
        .api
        .set_property(session.mpv, "volume", &format!("{value:.0}"))?;
    Ok(status_for(session))
}

const TRACK_MEMORY_PREFIX: &str = "track_memory:";

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct TrackMemory {
    audio: Option<String>,
    sub: Option<String>,
}

fn show_key(path: &str) -> String {
    let parsed = moonfros_core::parse_path(path);
    if parsed.title.is_empty() {
        parsed.file_name
    } else {
        parsed.title
    }
}

/// Seeks past the intro or the credits chapter.
#[tauri::command]
pub fn player_skip(kind: String) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let status = status_for(session);
    let range = if kind == "credits" {
        status.credits.clone()
    } else {
        status.intro.clone()
    };
    let Some(range) = range else {
        return Err(format!("this file has no {kind} chapter"));
    };
    session
        .api
        .run_command(session.mpv, &["seek", &format!("{:.3}", range.end), "absolute"])?;
    Ok(status_for(session))
}

/// Switches the audio or subtitle track and remembers the language for this show.
#[tauri::command]
pub fn player_track_select(
    state: tauri::State<'_, crate::storage::Database>,
    kind: String,
    id: i64,
) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let property = if kind == "sub" { "sid" } else { "aid" };
    let value = if id <= 0 { "no".to_string() } else { id.to_string() };
    session.api.set_property(session.mpv, property, &value)?;
    let status = status_for(session);
    if id <= 0 {
        return Ok(status);
    }

    let tracks = if kind == "sub" {
        &status.subtitle
    } else {
        &status.audio
    };
    let Some(lang) = tracks.iter().find(|t| t.id == id).map(|t| t.lang.clone()) else {
        return Ok(status);
    };
    if lang.is_empty() {
        return Ok(status);
    }
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    let setting = format!("{TRACK_MEMORY_PREFIX}{}", show_key(&session.path));
    let mut memory: TrackMemory = crate::providers::get_setting(&conn, &setting)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    if kind == "sub" {
        memory.sub = Some(lang);
    } else {
        memory.audio = Some(lang);
    }
    let json = serde_json::to_string(&memory).map_err(|e| e.to_string())?;
    crate::providers::set_setting(&conn, &setting, &json)?;
    Ok(status)
}

/// Applies the remembered audio and subtitle languages after a file opens.
#[tauri::command]
pub fn player_track_memory(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    let setting = format!("{TRACK_MEMORY_PREFIX}{}", show_key(&session.path));
    let memory: TrackMemory = crate::providers::get_setting(&conn, &setting)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default();
    let status = status_for(session);
    if let Some(lang) = memory.audio {
        if let Some(t) = status.audio.iter().find(|t| t.lang == lang) {
            session
                .api
                .set_property(session.mpv, "aid", &t.id.to_string())?;
        }
    }
    if let Some(lang) = memory.sub {
        if let Some(t) = status.subtitle.iter().find(|t| t.lang == lang) {
            session
                .api
                .set_property(session.mpv, "sid", &t.id.to_string())?;
        }
    }
    Ok(status_for(session))
}

#[tauri::command]
pub async fn player_set_rect(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    let child = {
        let guard = SESSION
            .lock()
            .map_err(|_| "player lock was poisoned".to_string())?;
        match guard.as_ref() {
            Some(session) => session.child,
            None => return Ok(()),
        }
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let px = (x * scale).round() as i32;
    let py = (y * scale).round() as i32;
    let pw = ((w * scale).round() as i32).max(2);
    let ph = ((h * scale).round() as i32).max(2);
    mpv::on_main_thread(&app, move || unsafe {
        mpv::resize_video_child(child, px, py, pw, ph);
    })
}

#[tauri::command]
pub fn parse_media(path: String) -> ParsedInfo {
    let m = moonfros_core::parse_path(&path);
    ParsedInfo {
        file_name: m.file_name,
        title: m.title,
        kind: m.kind.as_str().to_string(),
        year: m.year,
        season: m.season,
        episode: m.episode,
        episode_end: m.episode_end,
        absolute_episode: m.absolute_episode,
        release_group: m.release_group,
        resolution: m.resolution.map(|r| r.to_string()),
        video_codec: m.video_codec.map(|v| v.as_str().to_string()),
        audio_codec: m.audio_codec.map(|v| v.as_str().to_string()),
        source: m.source.map(|v| v.as_str().to_string()),
        hdr: m.hdr.map(|v| v.as_str().to_string()),
        edition: m.edition.map(|v| v.as_str().to_string()),
        is_anime: m.is_anime,
        is_ova: m.is_ova,
        is_extra: m.is_extra,
        flags: m.flags.iter().map(|f| f.as_str().to_string()).collect(),
        confidence: m.confidence,
    }
}

/// Debug-only reporting channel for the automated on-screen control test.
#[tauri::command]
pub fn ui_test_log(app: tauri::AppHandle, message: String) {
    println!("[uitest] {message}");
    let exit_code = if message == "DONE" {
        Some(0)
    } else if message.starts_with("FAIL") || message.starts_with("ERROR") {
        Some(1)
    } else {
        None
    };
    if let Some(code) = exit_code {
        tauri::async_runtime::spawn(async move {
            std::thread::sleep(std::time::Duration::from_millis(300));
            app.exit(code);
        });
    }
}

/// Absolute path of the bundled sample clip, when it exists locally.
#[tauri::command]
pub fn demo_media_path() -> Option<String> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("samples")
        .join("spike_sample.mkv");
    if path.is_file() {
        Some(path.display().to_string())
    } else {
        None
    }
}
