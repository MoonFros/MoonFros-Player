//! Player commands for phones. The names and the data shapes match the desktop
//! player, so the React app talks to both the same way.
//!
//! Playback runs in the Kotlin `MediaPlugin` with Media3 / ExoPlayer. Each
//! command sends one `action` to the plugin and maps the answer into the shared
//! `PlayerStatus` shape. The plugin reports the file's display name; the title,
//! season and episode come from the same parser as the desktop scan.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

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
    pub muted: bool,
    pub speed: f64,
    pub width: i64,
    pub height: i64,
    pub video_codec: String,
    pub audio_codec: String,
    pub hwdec: String,
    pub dropped: i64,
    pub tags: Vec<String>,
    pub quality: Vec<String>,
    pub renderer: String,
    pub software_video: bool,
    pub output_label: String,
    pub chapters: Vec<Chapter>,
    pub intro: Option<TimeRange>,
    pub credits: Option<TimeRange>,
    pub audio: Vec<Track>,
    pub subtitle: Vec<Track>,
    pub video_live: bool,
    pub audio_live: bool,
    pub aspect: String,
    pub fps: f64,
    pub channels: i64,
    pub bitrate: i64,
    pub buffered: f64,
    /// Display orientation reported by Android: `portrait` or `landscape`.
    pub orientation: String,
    pub screen_locked: bool,
}

/// Screen orientation and rotation snapshot for the mobile player.
#[derive(Debug, Clone, Serialize)]
pub struct OrientationStatus {
    /// `portrait` or `landscape`.
    pub orientation: String,
    /// Surface rotation in degrees: 0, 90, 180 or 270.
    pub rotation: i64,
    /// Requested policy: auto, portrait, landscape or locked.
    pub mode: String,
}

/// Same shape as the desktop diagnosis, so the player's Details panel works
/// on both platforms. Nothing here leaves the device.
#[derive(Debug, Clone, Serialize)]
pub struct Diagnosis {
    pub engine: String,
    pub version: String,
    pub output: String,
    pub vo: String,
    pub gpu_api: String,
    pub gpu_context: String,
    pub plan: usize,
    pub hwdec: String,
    pub video_format: String,
    pub width: i64,
    pub height: i64,
    pub video_live: bool,
    pub audio_live: bool,
    pub audio_codec: String,
    pub dropped: i64,
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub aspect: String,
    pub software_video: bool,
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
            volume: 100.0,
            muted: false,
            speed: 1.0,
            width: 0,
            height: 0,
            video_codec: String::new(),
            audio_codec: String::new(),
            hwdec: String::new(),
            dropped: 0,
            tags: Vec::new(),
            quality: Vec::new(),
            renderer: String::new(),
            software_video: false,
            output_label: String::new(),
            chapters: Vec::new(),
            intro: None,
            credits: None,
            audio: Vec::new(),
            subtitle: Vec::new(),
            video_live: false,
            audio_live: false,
            aspect: "fit".to_string(),
            fps: 0.0,
            channels: 0,
            bitrate: 0,
            buffered: 0.0,
            orientation: "portrait".to_string(),
            screen_locked: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

/// Turns the status object from the Kotlin plugin into the shared shape.
fn status_from(value: &Value) -> PlayerStatus {
    let mut s = PlayerStatus::default();
    let open = value.get("open").and_then(Value::as_bool).unwrap_or(false);
    if !open {
        return s;
    }
    s.open = true;
    s.path = text(value, "path");

    // The plugin reports the display path inside the picked folder, e.g.
    // "Show/Season 1/S01E01.mkv". Parse it with '/' as the folder separator on
    // every platform.
    let name = text(value, "name");
    if !name.is_empty() {
        let path: std::path::PathBuf = name
            .split(['/', '\\'])
            .filter(|part| !part.is_empty())
            .collect();
        let parsed = moonfros_core::parse_path(&path);
        s.title = if parsed.title.is_empty() {
            parsed.file_name.clone()
        } else {
            parsed.title.clone()
        };
        s.kind = parsed.kind.as_str().to_string();
        s.year = parsed.year;
        s.season = parsed.season;
        s.episode = parsed.episode;
    }

    s.paused = flag(value, "paused");
    s.ended = flag(value, "ended");
    s.position = number(value, "position", 0.0);
    s.duration = number(value, "duration", 0.0);
    s.volume = number(value, "volume", 100.0);
    s.muted = flag(value, "muted");
    s.speed = number(value, "speed", 1.0);
    s.width = integer(value, "width");
    s.height = integer(value, "height");
    s.video_codec = text(value, "video_codec");
    s.audio_codec = text(value, "audio_codec");
    s.hwdec = text(value, "hwdec");
    s.renderer = text(value, "renderer");
    s.output_label = text(value, "output_label");
    s.software_video = flag(value, "software_video");
    s.dropped = integer(value, "dropped");
    s.fps = number(value, "fps", 0.0);
    s.channels = integer(value, "channels");
    s.bitrate = integer(value, "bitrate");
    s.buffered = number(value, "buffered", 0.0);
    let orientation = text(value, "orientation");
    if !orientation.is_empty() {
        s.orientation = orientation;
    }
    s.screen_locked = flag(value, "screen_locked");
    s.quality = crate::library::quality_badges(s.width, s.height, &[], 0);
    s.audio = tracks(value.get("audio"));
    s.subtitle = tracks(value.get("subtitle"));
    s.video_live = flag(value, "video_live");
    s.audio_live = !s.audio_codec.is_empty();
    let aspect = text(value, "aspect");
    if !aspect.is_empty() {
        s.aspect = aspect;
    }
    s
}

fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn number(value: &Value, key: &str, fallback: f64) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(fallback)
}

fn integer(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn tracks(value: Option<&Value>) -> Vec<Track> {
    value
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|t| Track {
                    id: t.get("id").and_then(Value::as_i64).unwrap_or(0),
                    lang: t
                        .get("lang")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    title: t
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    selected: t
                        .get("selected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn call(app: tauri::AppHandle, action: &'static str, args: Value) -> Result<Value, String> {
    crate::mobile_media::call(app, action, args).await
}

async fn status_call(
    app: tauri::AppHandle,
    action: &'static str,
    args: Value,
) -> Result<PlayerStatus, String> {
    Ok(status_from(&call(app, action, args).await?))
}

#[tauri::command]
pub async fn player_open(
    app: tauri::AppHandle,
    _window: tauri::WebviewWindow,
    path: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<PlayerStatus, String> {
    status_call(
        app,
        "open",
        json!({ "path": path, "x": x, "y": y, "w": w, "h": h }),
    )
    .await
}

#[tauri::command]
pub async fn player_close(app: tauri::AppHandle, path: Option<String>) -> Result<(), String> {
    // A late close from the previous file must never stop the one that just
    // started (the plugin's close action has no path filter of its own).
    if let Some(expected) = path.as_deref().filter(|p| !p.trim().is_empty()) {
        if let Ok(value) = call(app.clone(), "status", json!({})).await {
            let open = value.get("open").and_then(|v| v.as_bool()).unwrap_or(false);
            let current = value.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if open && !current.is_empty() && current != expected {
                return Ok(());
            }
        }
    }
    call(app, "close", json!({})).await?;
    Ok(())
}

#[tauri::command]
pub fn cursor_position() -> Option<(f64, f64)> {
    None
}

#[tauri::command]
pub async fn player_status(app: tauri::AppHandle) -> Result<PlayerStatus, String> {
    status_call(app, "status", json!({})).await
}

#[tauri::command]
pub async fn player_toggle_pause(app: tauri::AppHandle) -> Result<PlayerStatus, String> {
    status_call(app, "playPause", json!({})).await
}

#[tauri::command]
pub async fn player_seek(app: tauri::AppHandle, position: f64) -> Result<PlayerStatus, String> {
    status_call(app, "seek", json!({ "position": position })).await
}

#[tauri::command]
pub async fn player_set_volume(
    app: tauri::AppHandle,
    volume: f64,
) -> Result<PlayerStatus, String> {
    status_call(app, "volume", json!({ "volume": volume })).await
}

#[tauri::command]
pub async fn player_seek_relative(
    app: tauri::AppHandle,
    delta: f64,
) -> Result<PlayerStatus, String> {
    status_call(app, "seekBy", json!({ "delta": delta })).await
}

#[tauri::command]
pub async fn player_set_speed(app: tauri::AppHandle, speed: f64) -> Result<PlayerStatus, String> {
    status_call(app, "speed", json!({ "speed": speed })).await
}

#[tauri::command]
pub async fn player_set_mute(app: tauri::AppHandle, mute: bool) -> Result<PlayerStatus, String> {
    status_call(app, "mute", json!({ "mute": mute })).await
}

#[tauri::command]
pub async fn player_cycle_track(
    app: tauri::AppHandle,
    kind: String,
) -> Result<PlayerStatus, String> {
    status_call(app, "cycleTrack", json!({ "kind": kind })).await
}

#[tauri::command]
pub async fn player_screenshot(app: tauri::AppHandle) -> Result<String, String> {
    let value = call(app, "screenshot", json!({})).await?;
    Ok(value
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string())
}

/// Rebuilds the ExoPlayer pipeline for the same file at the same position.
#[tauri::command]
pub async fn player_fix_video(app: tauri::AppHandle) -> Result<PlayerStatus, String> {
    status_call(app, "fixVideo", json!({})).await
}

/// Accounts for the picture area: fit (default), fill (crop), original
/// (native pixel size, centred) or stretch.
#[tauri::command]
pub async fn player_set_aspect(
    app: tauri::AppHandle,
    mode: String,
) -> Result<PlayerStatus, String> {
    status_call(app, "setAspect", json!({ "mode": mode })).await
}

/// Screen brightness while the player is open (0–100), for the left-side
/// vertical swipe gesture. Restored to the system value when the player closes.
#[tauri::command]
pub async fn player_set_brightness(app: tauri::AppHandle, value: f64) -> Result<(), String> {
    call(app, "brightness", json!({ "value": value })).await?;
    Ok(())
}

/// Pipeline snapshot for the player's Details panel (stays on the device).
#[tauri::command]
pub async fn player_diagnose(app: tauri::AppHandle) -> Result<Diagnosis, String> {
    let s = status_call(app.clone(), "status", json!({})).await?;
    if !s.open {
        return Err("No video is open.".to_string());
    }
    Ok(Diagnosis {
        engine: "Media3 / ExoPlayer".to_string(),
        version: String::new(),
        output: "Android Media3".to_string(),
        vo: "exoplayer".to_string(),
        gpu_api: String::new(),
        gpu_context: String::new(),
        plan: 0,
        hwdec: "hardware (automatic)".to_string(),
        video_format: s.video_codec.clone(),
        width: s.width,
        height: s.height,
        video_live: s.video_live,
        audio_live: s.audio_live,
        audio_codec: s.audio_codec.clone(),
        dropped: s.dropped,
        position: s.position,
        duration: s.duration,
        paused: s.paused,
        aspect: s.aspect.clone(),
        software_video: s.software_video,
    })
}

#[tauri::command]
pub fn player_raise() -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub fn player_adjust(_kind: String, _delta: f64) -> Result<PlayerStatus, String> {
    Err("Picture adjustments are not available on Android.".to_string())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn player_subtitle_style(
    app: tauri::AppHandle,
    size: Option<f64>,
    position: Option<f64>,
    color: Option<String>,
    outline: Option<String>,
    background: Option<String>,
    bold: Option<bool>,
) -> Result<PlayerStatus, String> {
    status_call(
        app,
        "subtitleStyle",
        json!({
            "size": size,
            "position": position,
            "color": color,
            "outline": outline,
            "background": background,
            "bold": bold,
        }),
    )
    .await
}

#[tauri::command]
pub fn player_frame_step(_back: bool) -> Result<PlayerStatus, String> {
    Err("Frame stepping is not available on Android.".to_string())
}

#[tauri::command]
pub fn player_ab_loop() -> Result<String, String> {
    Err("A-B loop is not available on Android.".to_string())
}

#[tauri::command]
pub fn player_chapter(_delta: i64) -> Result<PlayerStatus, String> {
    Err("Chapters are not available on Android.".to_string())
}

#[tauri::command]
pub async fn player_toggle_subtitles(app: tauri::AppHandle) -> Result<PlayerStatus, String> {
    status_call(app, "toggleSubs", json!({})).await
}

#[tauri::command]
pub async fn player_add_subtitle(
    app: tauri::AppHandle,
    path: String,
) -> Result<PlayerStatus, String> {
    status_call(app, "addSubtitle", json!({ "path": path })).await
}

/// Opens the Android document picker for a subtitle file and returns its
/// content URI, or `None` when the picker is dismissed without a choice.
#[tauri::command]
pub async fn player_pick_subtitle(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let value = call(app, "pickSubtitle", json!({})).await?;
    Ok(value
        .get("uri")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string))
}

#[tauri::command]
pub async fn player_reload(app: tauri::AppHandle) -> Result<PlayerStatus, String> {
    status_call(app, "reload", json!({})).await
}

#[tauri::command]
pub async fn player_media_info(app: tauri::AppHandle) -> Result<String, String> {
    let value = call(app, "mediaInfo", json!({})).await?;
    Ok(value.as_str().unwrap_or("").to_string())
}

#[tauri::command]
pub async fn player_set_rect(
    app: tauri::AppHandle,
    _window: tauri::WebviewWindow,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    call(app, "rect", json!({ "x": x, "y": y, "w": w, "h": h })).await?;
    Ok(())
}

/// Shows or hides the Android system bars while the video is full screen.
#[tauri::command]
pub async fn player_fullscreen(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    call(app, "fullscreen", json!({ "on": on })).await?;
    Ok(())
}

/// Applies an orientation policy: `auto`, `portrait`, `landscape` or `locked`.
#[tauri::command]
pub async fn player_set_orientation(
    app: tauri::AppHandle,
    mode: String,
) -> Result<OrientationStatus, String> {
    let value = call(app, "orientation", json!({ "mode": mode })).await?;
    Ok(OrientationStatus {
        orientation: value
            .get("orientation")
            .and_then(|v| v.as_str())
            .unwrap_or("portrait")
            .to_string(),
        rotation: value.get("rotation").and_then(|v| v.as_i64()).unwrap_or(0),
        mode: value
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("auto")
            .to_string(),
    })
}

/// Reads the current orientation without changing the policy.
#[tauri::command]
pub async fn player_orientation(app: tauri::AppHandle) -> Result<OrientationStatus, String> {
    let value = call(app, "orientation", json!({})).await?;
    Ok(OrientationStatus {
        orientation: value
            .get("orientation")
            .and_then(|v| v.as_str())
            .unwrap_or("portrait")
            .to_string(),
        rotation: value.get("rotation").and_then(|v| v.as_i64()).unwrap_or(0),
        mode: value
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("auto")
            .to_string(),
    })
}

/// Keeps the screen on while the mobile player is open.
#[tauri::command]
pub async fn player_keep_awake(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    call(app, "keepAwake", json!({ "on": on })).await?;
    Ok(())
}

/// Toggles the in-player screen lock (blocks accidental touches only; the
/// system Back gesture still leaves or unlocks the player).
#[tauri::command]
pub async fn player_set_screen_lock(app: tauri::AppHandle, on: bool) -> Result<(), String> {
    call(app, "screenLock", json!({ "on": on })).await?;
    Ok(())
}

#[tauri::command]
pub async fn player_skip(app: tauri::AppHandle, kind: String) -> Result<PlayerStatus, String> {
    status_call(app, "skip", json!({ "kind": kind })).await
}

#[tauri::command]
pub async fn player_track_select(
    _state: tauri::State<'_, crate::storage::Database>,
    app: tauri::AppHandle,
    kind: String,
    id: i64,
) -> Result<PlayerStatus, String> {
    status_call(app, "trackSelect", json!({ "kind": kind, "id": id })).await
}

#[tauri::command]
pub async fn player_track_memory(
    _state: tauri::State<'_, crate::storage::Database>,
    app: tauri::AppHandle,
) -> Result<PlayerStatus, String> {
    status_call(app, "status", json!({})).await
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

#[tauri::command]
pub fn uitest_mode() -> Option<String> {
    None
}

#[tauri::command]
pub fn uitest_video_windows(_window: tauri::WebviewWindow) -> Result<u32, String> {
    Ok(0)
}

#[tauri::command]
pub fn uitest_tour_step(_step: String) {}

#[tauri::command]
pub fn ui_test_log(app: tauri::AppHandle, message: String) {
    println!("[uitest] {message}");
    if message == "DONE" || message.starts_with("FAIL") || message.starts_with("ERROR") {
        tauri::async_runtime::spawn(async move {
            app.exit(0);
        });
    }
}

#[tauri::command]
pub fn demo_media_path() -> Option<String> {
    None
}
