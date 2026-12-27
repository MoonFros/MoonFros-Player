//! Playback: one libmpv instance bound to a native child window, plus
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
    /// Native top-level popup that hosts the picture behind the app window.
    surface: mpv::VideoSurface,
    path: String,
    /// Which video-output plan is in use. See `PLANS`.
    plan: usize,
    /// Logical rectangle of the video surface, kept so a plan change can
    /// reopen the file without the UI having to measure it again.
    rect: (f64, f64, f64, f64),
    /// Aspect mode chosen in the player: fit, fill, original or stretch.
    aspect: String,
}

fn apply_aspect(api: &MpvApi, mpv: mpv::MpvHandle, mode: &str) -> Result<(), String> {
    match mode {
        // Fill / Zoom: zoom until the video covers the window, cropping the overflow.
        "fill" | "zoom" => {
            api.set_option(mpv, "keepaspect", "yes")?;
            api.set_option(mpv, "video-unscaled", "no")?;
            api.set_option(mpv, "panscan", "1.0")?;
        }
        // Stretch: ignore the source aspect ratio and use the whole window.
        "stretch" => {
            api.set_option(mpv, "keepaspect", "no")?;
            api.set_option(mpv, "video-unscaled", "no")?;
            api.set_option(mpv, "panscan", "0")?;
        }
        // Original: native pixel size (1:1), never enlarged.
        "original" => {
            api.set_option(mpv, "keepaspect", "yes")?;
            api.set_option(mpv, "panscan", "0")?;
            api.set_option(mpv, "video-unscaled", "yes")?;
        }
        // Fit / Auto (default): keep the aspect ratio inside the window and
        // choose letterbox or pillarbox automatically for the window shape.
        _ => {
            api.set_option(mpv, "video-unscaled", "no")?;
            api.set_option(mpv, "panscan", "0")?;
            api.set_option(mpv, "keepaspect", "yes")?;
        }
    }
    Ok(())
}

fn valid_aspect(mode: &str) -> bool {
    matches!(mode, "fit" | "fill" | "original" | "stretch" | "auto" | "zoom")
}

/// Video-output plans, tried in order on every file. mpv's Windows docs warn
/// that `gpu-api=auto` / `gpu-context=auto` can pick ANGLE or Vulkan for an
/// embedded HWND and fail to present (audio still plays), and that D3D11
/// flip-model swapchains black out in child windows. Each plan pins both the
/// API and the context and disables flip-model presentation.
#[derive(Clone, Copy)]
struct VoPlan {
    label: &'static str,
    vo: &'static str,
    gpu_api: &'static str,
    gpu_context: &'static str,
    hwdec: &'static str,
}

const PLANS: [VoPlan; 6] = [
    VoPlan {
        label: "OpenGL / Win32",
        vo: "gpu",
        gpu_api: "opengl",
        gpu_context: "win32",
        hwdec: "no",
    },
    VoPlan {
        label: "Direct3D 11",
        vo: "gpu",
        gpu_api: "d3d11",
        gpu_context: "d3d11",
        hwdec: "no",
    },
    VoPlan {
        label: "Direct3D 11 VO",
        vo: "d3d11",
        gpu_api: "",
        gpu_context: "",
        hwdec: "no",
    },
    VoPlan {
        label: "gpu-next",
        vo: "gpu-next",
        gpu_api: "d3d11",
        gpu_context: "d3d11",
        hwdec: "no",
    },
    VoPlan {
        label: "Legacy Direct3D",
        vo: "direct3d",
        gpu_api: "",
        gpu_context: "",
        hwdec: "no",
    },
    VoPlan {
        label: "D3D11 hardware decode",
        vo: "gpu",
        gpu_api: "d3d11",
        gpu_context: "d3d11",
        hwdec: "auto-copy",
    },
];

fn configure_plan(api: &MpvApi, mpv: mpv::MpvHandle, plan: usize) -> Result<(), String> {
    let plan = PLANS[plan.min(PLANS.len() - 1)];
    api.set_option(mpv, "vo", plan.vo)?;
    api.set_option(mpv, "hwdec", plan.hwdec)?;
    if !plan.gpu_api.is_empty() {
        api.set_option(mpv, "gpu-api", plan.gpu_api)?;
    }
    if !plan.gpu_context.is_empty() {
        api.set_option(mpv, "gpu-context", plan.gpu_context)?;
    }
    // Both flip-model implementations are known to black out in child windows.
    let _ = api.set_option(mpv, "d3d11-flip", "no");
    let _ = api.set_option(mpv, "angle-flip", "no");
    if plan.gpu_api == "opengl" {
        let _ = api.set_option(mpv, "opengl-swapinterval", "0");
    }
    Ok(())
}

/// A VO can report "configured" while still painting nothing into an embedded
/// HWND. Capture the actual window contents and reject a blank result so the
/// caller tries the next output plan. The threshold is deliberately low: only
/// a completely black/empty image is treated as a failure.
fn picture_probe(api: &MpvApi, mpv: mpv::MpvHandle) -> bool {
    let path = std::env::temp_dir().join(format!(
        "moonfros-vo-probe-{}.png",
        std::process::id()
    ));
    let target = path.to_string_lossy().to_string();
    if api
        .run_command(mpv, &["screenshot-to-file", &target, "window"])
        .is_err()
    {
        return false;
    }
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let _ = std::fs::remove_file(&path);
    bytes > 4_000
}

/// A live picture needs a VO, a configured window and real frame metadata.
/// `vo-configured` alone is not enough when `force-window` is used.
fn video_output_active(api: &MpvApi, mpv: mpv::MpvHandle) -> bool {
    let vo = api.get_string(mpv, "current-vo").unwrap_or_default();
    if vo.is_empty() || vo == "no" || vo == "libmpv" {
        return false;
    }
    let configured = api
        .get_string(mpv, "vo-configured")
        .map(|v| v == "yes")
        .unwrap_or(false);
    configured
        && (api.get_string(mpv, "video-format").is_some()
            || api.get_i64(mpv, "video-params/w").unwrap_or(0) > 0)
}

/// Waits until mpv has opened the file (a duration or a picture size).
fn wait_opened(api: &MpvApi, mpv: mpv::MpvHandle, millis: u64) -> bool {
    let steps = (millis / 100).max(1);
    for _ in 0..steps {
        api.pump_events(mpv);
        if api.get_f64(mpv, "duration").unwrap_or(0.0) > 0.05
            || api.get_i64(mpv, "width").unwrap_or(0) > 0
        {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// Waits for a video output to be live. A silent empty value here means the
/// picture could not be shown, which is the audio-only symptom.
fn wait_video_output(api: &MpvApi, mpv: mpv::MpvHandle, millis: u64) -> bool {
    let steps = (millis / 100).max(1);
    for _ in 0..steps {
        api.pump_events(mpv);
        if video_output_active(api, mpv) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    video_output_active(api, mpv)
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
    pub muted: bool,
    pub speed: f64,
    pub width: i64,
    pub height: i64,
    pub video_codec: String,
    pub audio_codec: String,
    pub hwdec: String,
    pub dropped: i64,
    /// Human-readable badges derived from the filename parser.
    pub tags: Vec<String>,
    /// 4K / 1080p / 720p / HDR / Dual Audio, from the video size, tracks and name.
    pub quality: Vec<String>,
    /// Active video output, for example `gpu-next`.
    pub renderer: String,
    /// True when the picture path is a fallback plan, not the first choice.
    pub software_video: bool,
    /// Friendly name of the active output plan, shown in the player.
    pub output_label: String,
    pub chapters: Vec<Chapter>,
    /// Intro and credits ranges found from chapter titles.
    pub intro: Option<TimeRange>,
    pub credits: Option<TimeRange>,
    pub audio: Vec<Track>,
    pub subtitle: Vec<Track>,
    /// True when a video output is configured and decoding real frames. The
    /// black-screen watchdog watches this while the clock keeps moving.
    pub video_live: bool,
    /// True when an audio track is being decoded (sound with no picture).
    pub audio_live: bool,
    /// Current aspect mode: fit, fill, original, stretch, auto or zoom.
    pub aspect: String,
    /// Frames per second and audio layout for the playback info panel.
    pub fps: f64,
    pub channels: i64,
    /// Combined video + audio bitrate in bits per second (0 when unknown).
    pub bitrate: i64,
    /// End of the buffered range in seconds, for the timeline cache bar.
    pub buffered: f64,
}

/// A fuller snapshot for the player's "Details" panel when the picture looks
/// wrong. Shown only on this device; nothing is sent anywhere.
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
            volume: 0.0,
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

/// The filename parser output, flattened for JSON.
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
    let surface = session.surface;
    let _ = mpv::on_main_thread(app, move || surface.destroy());
}

/// Re-parks the native video popup right behind the app window after the
/// window is re-activated or regains focus. Called from the UI thread's
/// window event handler; never blocks on the session lock.
pub(crate) fn surface_refresh() {
    let pair = match SESSION.try_lock() {
        Ok(guard) => guard
            .as_ref()
            .map(|session| (session.surface.hwnd(), session.surface.owner())),
        Err(_) => None,
    };
    if let Some((hwnd, owner)) = pair {
        unsafe { mpv::sync_video_surface(hwnd, owner) };
    }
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
        muted: api
            .get_string(mpv, "mute")
            .map(|v| v == "yes")
            .unwrap_or(false),
        speed: api.get_f64(mpv, "speed").unwrap_or(1.0),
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
        renderer: api.get_string(mpv, "current-vo").unwrap_or_default(),
        software_video: session.plan > 0,
        output_label: PLANS[session.plan.min(PLANS.len() - 1)].label.to_string(),
        chapters: Vec::new(),
        intro: None,
        credits: None,
        audio: Vec::new(),
        subtitle: Vec::new(),
        video_live: video_output_active(api, mpv),
        audio_live: !api.get_string(mpv, "audio-codec").unwrap_or_default().is_empty(),
        aspect: session.aspect.clone(),
        fps: api
            .get_f64(mpv, "estimated-vf-fps")
            .filter(|f| *f > 0.0)
            .or_else(|| api.get_f64(mpv, "container-fps"))
            .unwrap_or(0.0),
        channels: api.get_i64(mpv, "audio-params/channel-count").unwrap_or(0),
        bitrate: api.get_i64(mpv, "video-bitrate").unwrap_or(0)
            + api.get_i64(mpv, "audio-bitrate").unwrap_or(0),
        buffered: api
            .get_f64(mpv, "demuxer-cache-time")
            .unwrap_or(0.0)
            .max(api.get_f64(mpv, "time-pos").unwrap_or(0.0)),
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

/// Creates, initialises and loads one mpv instance with one output plan.
/// Returns the live handle only when a picture is confirmed (or the file has no
/// video track at all, in which case sound-only playback is expected).
fn start_plan(
    child: isize,
    path: &str,
    plan: usize,
) -> Result<(MpvApi, mpv::MpvHandle), String> {
    let api = load_api()?;
    let mpv = api.new_mpv();
    if mpv.is_null() {
        return Err("mpv_create returned null".to_string());
    }

    let setup = (|| -> Result<(), String> {
        api.set_option(mpv, "config", "no")?;
        api.set_option(mpv, "terminal", "no")?;
        // mpv manual: on Win32 `wid` must be a non-negative value cast from
        // the 32-bit HWND. A 64-bit sign-extended handle makes mpv create a
        // detached window instead of embedding the video.
        api.set_option_int(mpv, "wid", (child as u32) as i64)?;
        configure_plan(&api, mpv, plan)?;
        api.set_option(mpv, "volume", "70")?;
        api.set_option(mpv, "osc", "no")?;
        api.set_option(mpv, "osd-level", "0")?;
        api.set_option(mpv, "input-default-bindings", "no")?;
        api.set_option(mpv, "input-vo-keyboard", "no")?;
        // Let mpv hide the mouse pointer over the video window after a couple
        // of idle seconds, including outside full screen.
        let _ = api.set_option(mpv, "cursor-autohide", "2800");
        let _ = api.set_option(mpv, "cursor-autohide-fs-only", "no");
        api.set_option(mpv, "keep-open", "yes")?;
        api.set_option(mpv, "sub-auto", "fuzzy")?;
        api.set_option(mpv, "sid", "auto")?;
        api.set_option(mpv, "sub-visibility", "yes")?;
        api.set_option(mpv, "embeddedfonts", "yes")?;
        api.set_option(mpv, "audio-file-auto", "fuzzy")?;
        api.set_option(mpv, "autoload-files", "yes")?;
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

    if let Err(e) = api.run_command(mpv, &["loadfile", path, "replace"]) {
        api.terminate(mpv);
        return Err(format!("mpv could not load this file: {e}"));
    }
    if !wait_opened(&api, mpv, 8_000) {
        api.terminate(mpv);
        return Err("mpv could not open this file".to_string());
    }
    let has_video = api.get_i64(mpv, "width").unwrap_or(0) > 0
        || api.get_string(mpv, "video-format").is_some();
    if has_video {
        if !wait_video_output(&api, mpv, 3_000) {
            api.terminate(mpv);
            return Err("video output did not start".to_string());
        }
        // Give the VO a frame, then verify it actually presented one.
        std::thread::sleep(std::time::Duration::from_millis(350));
        api.pump_events(mpv);
        if !picture_probe(&api, mpv) {
            api.terminate(mpv);
            return Err("video output produced a blank picture".to_string());
        }
    }
    tracing::info!(
        plan = plan,
        vo = %api.get_string(mpv, "current-vo").unwrap_or_default(),
        "playback started"
    );
    Ok((api, mpv))
}

/// Opens `path` in the player, replacing anything already loaded. Every output
/// plan is tried automatically, so a GPU/driver that cannot present into the
/// embedded window never leaves the user with sound and a black picture.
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

    let top_level = window
        .hwnd()
        .map_err(|e| format!("could not get the native window handle: {e}"))?
        .0 as isize;
    // The picture lives in its own borderless top-level popup parked directly
    // behind the transparent app window. WebView2's transparent page reveals
    // whatever sits behind the app window in the desktop z-order, and that is
    // this popup, so the native video shows through everywhere the page paints
    // nothing while the page's controls stay on top.
    let scale = window.scale_factor().unwrap_or(1.0);
    let px = (x * scale).round() as i32;
    let py = (y * scale).round() as i32;
    let pw = ((w * scale).round() as i32).max(2);
    let ph = ((h * scale).round() as i32).max(2);

    let surface = mpv::on_main_thread(app, move || unsafe {
        mpv::create_video_surface(top_level, px, py, pw, ph)
    })??;
    let child = surface.hwnd();

    let mut last_error = "no video output could be started".to_string();
    let mut opened = None;
    for plan in 0..PLANS.len() {
        match start_plan(child, path, plan) {
            Ok((api, mpv)) => {
                opened = Some((api, mpv, plan));
                break;
            }
            Err(e) => {
                last_error = e;
                tracing::warn!(plan = plan, error = %last_error, "video output plan failed");
            }
        }
    }

    let Some((api, mpv, plan)) = opened else {
        let _ = mpv::on_main_thread(app, move || surface.destroy());
        return Err(last_error);
    };
    {
        let mut guard = SESSION
            .lock()
            .map_err(|_| "player lock was poisoned".to_string())?;
        *guard = Some(Session {
            api,
            mpv,
            surface,
            path: path.to_string(),
            plan,
            rect: (x, y, w, h),
            aspect: "fit".to_string(),
        });
    }
    Ok(player_status())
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
    let log_path = path.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        open(&app, &window, &path, x, y, w, h)
    })
    .await
    .map_err(|e| format!("player task failed: {e}"))?;
    if let Err(e) = &result {
        tracing::error!(path = %log_path, "player open failed: {e}");
    }
    result
}

/// Closes the player. When `path` is given, the close only happens if that
/// video is still the one loaded, so a late close from the previous screen
/// cannot kill a video that just started.
#[tauri::command]
pub async fn player_close(app: tauri::AppHandle, path: Option<String>) -> Result<(), String> {
    let Some(session) = take_session() else {
        return Ok(());
    };
    if let Some(expected) = path {
        if session.path != expected {
            if let Ok(mut guard) = SESSION.lock() {
                *guard = Some(session);
            }
            return Ok(());
        }
    }
    destroy(&app, session);
    Ok(())
}

/// The mouse pointer in screen pixels. The native video window covers the page,
/// so it can swallow mouse moves; the player polls this to wake its controls.
#[tauri::command]
pub fn cursor_position() -> Option<(f64, f64)> {
    #[cfg(windows)]
    {
        let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        let ok = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) };
        if ok != 0 {
            return Some((point.x as f64, point.y as f64));
        }
    }
    None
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

/// Seeks forward or back from the current position, in seconds.
#[tauri::command]
pub fn player_seek_relative(delta: f64) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    session.api.run_command(
        session.mpv,
        &["seek", &format!("{delta:.3}"), "relative", "exact"],
    )?;
    Ok(status_for(session))
}

#[tauri::command]
pub fn player_set_speed(speed: f64) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let value = speed.clamp(0.25, 4.0);
    session
        .api
        .set_property(session.mpv, "speed", &format!("{value:.2}"))?;
    Ok(status_for(session))
}

#[tauri::command]
pub fn player_set_mute(mute: bool) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    session
        .api
        .set_property(session.mpv, "mute", if mute { "yes" } else { "no" })?;
    Ok(status_for(session))
}

/// Steps to the next audio track, or the next subtitle track (including off).
#[tauri::command]
pub fn player_cycle_track(kind: String) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let status = status_for(session);
    let tracks = if kind == "sub" {
        &status.subtitle
    } else {
        &status.audio
    };
    if tracks.is_empty() {
        return Ok(status);
    }
    let current = tracks
        .iter()
        .position(|t| t.selected)
        .map(|i| i + 1)
        .unwrap_or(0);
    let property = if kind == "sub" { "sid" } else { "aid" };
    // Subtitles cycle through off first; audio never goes silent by accident.
    if kind == "sub" && current >= tracks.len() {
        session.api.set_property(session.mpv, property, "no")?;
    } else {
        let track = &tracks[current % tracks.len()];
        session
            .api
            .set_property(session.mpv, property, &track.id.to_string())?;
    }
    Ok(status_for(session))
}

/// Moves to the next video-output plan and reloads the same file. This is the
/// manual counterpart of the automatic fallback used when a file opens.
/// Playback time, volume, speed and pause state carry over to the new output,
/// and the old output stays alive until the replacement is confirmed working.
#[tauri::command]
pub fn player_fix_video(app: tauri::AppHandle) -> Result<PlayerStatus, String> {
    let current = {
        let guard = SESSION
            .lock()
            .map_err(|_| "player lock was poisoned".to_string())?;
        let Some(session) = guard.as_ref() else {
            return Err("no video is open".to_string());
        };
        let time_pos = session.api.get_f64(session.mpv, "time-pos").unwrap_or(0.0);
        let volume = session.api.get_f64(session.mpv, "volume").unwrap_or(70.0);
        let speed = session.api.get_f64(session.mpv, "speed").unwrap_or(1.0);
        let paused = session
            .api
            .get_string(session.mpv, "pause")
            .map(|v| v == "yes" || v == "true")
            .unwrap_or(false);
        (
            session.surface.hwnd(),
            session.path.clone(),
            session.plan,
            session.rect,
            time_pos,
            volume,
            speed,
            paused,
            session.aspect.clone(),
        )
    };
    let (child, path, plan, rect, time_pos, volume, speed, paused, aspect) = current;
    let mut last_error = String::new();
    let mut next = None;
    for step in 1..=PLANS.len() {
        let candidate = (plan + step) % PLANS.len();
        match start_plan(child, &path, candidate) {
            Ok((api, mpv)) => {
                next = Some((api, mpv, candidate));
                break;
            }
            Err(e) => last_error = e,
        }
    }
    let Some((api, mpv, plan)) = next else {
        return Err(format!("no video output worked: {last_error}"));
    };
    // Carry the viewer's place and settings into the new output.
    let _ = api.set_property(mpv, "volume", &format!("{:.0}", volume.clamp(0.0, 100.0)));
    let _ = api.set_property(mpv, "speed", &format!("{:.2}", speed.clamp(0.25, 4.0)));
    if time_pos > 1.0 {
        let _ = api.run_command(mpv, &["seek", &format!("{time_pos:.2}"), "absolute"]);
    }
    if paused {
        let _ = api.set_property(mpv, "pause", "yes");
    }
    let _ = apply_aspect(&api, mpv, &aspect);
    // The old instance is only dropped once the replacement is live.
    let Some(old) = take_session() else {
        api.terminate(mpv);
        return Err("no video is open".to_string());
    };
    old.api.terminate(old.mpv);
    let surface = old.surface;
    let (surface_hwnd, owner) = (surface.hwnd(), surface.owner());
    mpv::on_main_thread(&app, move || unsafe {
        mpv::sync_video_surface(surface_hwnd, owner);
    })?;
    let mut guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    *guard = Some(Session {
        api,
        mpv,
        surface,
        path,
        plan,
        rect,
        aspect,
    });
    Ok(status_for(guard.as_ref().unwrap()))
}

/// Changes how the video fills the player: fit (default), fill (crop to
/// cover), original (native pixel size) or stretch (ignore aspect ratio).
#[tauri::command]
pub fn player_set_aspect(mode: String) -> Result<PlayerStatus, String> {
    let mode = mode.trim().to_ascii_lowercase();
    if !valid_aspect(&mode) {
        return Err(format!("unknown aspect mode: {mode}"));
    }
    let mut guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_mut() else {
        return Ok(PlayerStatus::default());
    };
    apply_aspect(&session.api, session.mpv, &mode)?;
    session.aspect = mode;
    Ok(status_for(session))
}

/// Collects the playback pipeline state for the player's "Details" panel.
/// Everything stays on this device; no private data is sent anywhere.
#[tauri::command]
pub fn player_diagnose() -> Result<Diagnosis, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Err("No video is open.".to_string());
    };
    let api = &session.api;
    let mpv = session.mpv;
    let get = |name: &str| api.get_string(mpv, name).unwrap_or_default();
    let plan = PLANS[session.plan.min(PLANS.len() - 1)];
    let video_live = video_output_active(api, mpv);
    let audio_codec = get("audio-codec");
    Ok(Diagnosis {
        engine: "libmpv".to_string(),
        version: get("mpv-version"),
        output: plan.label.to_string(),
        vo: get("current-vo"),
        gpu_api: get("gpu-api"),
        gpu_context: get("gpu-context"),
        plan: session.plan,
        hwdec: get("hwdec-current"),
        video_format: get("video-format"),
        width: api.get_i64(mpv, "width").unwrap_or(0),
        height: api.get_i64(mpv, "height").unwrap_or(0),
        video_live,
        audio_live: !audio_codec.is_empty(),
        audio_codec,
        dropped: api.get_i64(mpv, "frame-drop-count").unwrap_or(0),
        position: api.get_f64(mpv, "time-pos").unwrap_or(0.0),
        duration: api.get_f64(mpv, "duration").unwrap_or(0.0),
        paused: api.get_string(mpv, "pause").map(|v| v == "yes").unwrap_or(false),
        aspect: session.aspect.clone(),
        software_video: session.plan > 0,
    })
}

/// Adds a relative change to one of mpv's numeric properties. `kind` is one
/// of sub-delay, audio-delay, brightness, contrast, gamma, saturation, speed.
#[tauri::command]
pub fn player_adjust(kind: String, delta: f64) -> Result<PlayerStatus, String> {
    let allowed = [
        "sub-delay",
        "audio-delay",
        "brightness",
        "contrast",
        "gamma",
        "saturation",
        "speed",
    ];
    if !allowed.contains(&kind.as_str()) {
        return Err(format!("unsupported adjustment: {kind}"));
    }
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    session
        .api
        .run_command(session.mpv, &["add", &kind, &format!("{delta:.3}")])?;
    Ok(status_for(session))
}

/// Changes how subtitles look while playing: `size` is the font size and
/// `position` is the distance from the bottom edge (0 top .. 100 bottom).
/// Both are optional so one slider can change without the other.
fn mpv_color(value: &str) -> Option<String> {
    let hex = value.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            if hex.chars().all(|c| c.is_ascii_hexdigit()) {
                Some(format!("#FF{}", hex.to_ascii_uppercase()))
            } else {
                None
            }
        }
        8 => {
            if hex.chars().all(|c| c.is_ascii_hexdigit()) {
                Some(format!("#{}", hex.to_ascii_uppercase()))
            } else {
                None
            }
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn player_subtitle_style(
    size: Option<f64>,
    position: Option<f64>,
    color: Option<String>,
    outline: Option<String>,
    background: Option<String>,
    bold: Option<bool>,
) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    if let Some(size) = size {
        let size = size.clamp(20.0, 120.0).round();
        session
            .api
            .set_property(session.mpv, "sub-font-size", &format!("{size:.0}"))?;
    }
    if let Some(position) = position {
        let position = position.clamp(0.0, 100.0).round();
        session
            .api
            .set_property(session.mpv, "sub-pos", &format!("{position:.0}"))?;
    }
    if let Some(color) = color.as_deref().and_then(mpv_color) {
        session.api.set_property(session.mpv, "sub-color", &color)?;
    }
    if let Some(outline) = outline.as_deref().and_then(mpv_color) {
        session
            .api
            .set_property(session.mpv, "sub-border-color", &outline)?;
        session
            .api
            .set_property(session.mpv, "sub-outline-size", "2.5")?;
    }
    if let Some(background) = background.as_deref() {
        // mpv accepts #AARRGGBB; 6-digit colours are treated as opaque.
        let argb = mpv_color(background).unwrap_or_else(|| "#00000000".to_string());
        session
            .api
            .set_property(session.mpv, "sub-back-color", &argb)?;
    }
    if let Some(bold) = bold {
        session
            .api
            .set_property(session.mpv, "sub-bold", if bold { "yes" } else { "no" })?;
    }
    Ok(status_for(session))
}

/// Steps one frame forward or backward, like mpv's `.` and `,` keys.
#[tauri::command]
pub fn player_frame_step(back: bool) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let command = if back { "frame-back-step" } else { "frame-step" };
    session.api.run_command(session.mpv, &[command])?;
    Ok(status_for(session))
}

/// Marks or clears an A-B loop point, like mpv's `l` key.
#[tauri::command]
pub fn player_ab_loop() -> Result<String, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Err("no video is open".to_string());
    };
    session.api.run_command(session.mpv, &["ab-loop"])?;
    let a = session.api.get_f64(session.mpv, "ab-loop-a").unwrap_or(-1.0);
    let b = session.api.get_f64(session.mpv, "ab-loop-b").unwrap_or(-1.0);
    Ok(if a < 0.0 {
        "A-B loop cleared".to_string()
    } else if b < 0.0 {
        format!("A point set at {}", clock_short(a))
    } else {
        format!("A-B loop {}-{}", clock_short(a), clock_short(b))
    })
}

fn clock_short(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

/// Jumps between chapter markers, like mpv's PgUp/PgDn keys.
#[tauri::command]
pub fn player_chapter(delta: i64) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let delta = if delta < 0 { "-1" } else { "1" };
    session.api.run_command(session.mpv, &["add", "chapter", delta])?;
    Ok(status_for(session))
}

#[tauri::command]
pub fn player_toggle_subtitles() -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    session
        .api
        .run_command(session.mpv, &["cycle", "sub-visibility"])?;
    Ok(status_for(session))
}

/// Loads an external subtitle file while the video is open.
#[tauri::command]
pub fn player_add_subtitle(path: String) -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Err("no video is open".to_string());
    };
    session.api.run_command(session.mpv, &["sub-add", &path, "select"])?;
    Ok(status_for(session))
}

/// Reloads the current file, for example after adding sidecar subtitles.
#[tauri::command]
pub fn player_reload() -> Result<PlayerStatus, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Ok(PlayerStatus::default());
    };
    let position = session.api.get_f64(session.mpv, "time-pos").unwrap_or(0.0);
    session
        .api
        .run_command(session.mpv, &["loadfile", &session.path, "replace"])?;
    if position > 1.0 {
        let _ = session
            .api
            .run_command(session.mpv, &["seek", &format!("{position:.3}"), "absolute"]);
    }
    Ok(status_for(session))
}

/// A compact media-info panel, like mpv's `i` key.
#[tauri::command]
pub fn player_media_info() -> Result<String, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Err("no video is open".to_string());
    };
    let api = &session.api;
    let mpv = session.mpv;
    let get = |name: &str| api.get_string(mpv, name).unwrap_or_else(|| "-".to_string());
    Ok(format!(
        "File: {}\nContainer: {}\nVideo: {} ({}x{})\nAudio: {}\nOutput: {} / hwdec {}\nDropped frames: {}",
        std::path::Path::new(&session.path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&session.path),
        get("file-format"),
        get("video-codec"),
        api.get_i64(mpv, "width").unwrap_or(0),
        api.get_i64(mpv, "height").unwrap_or(0),
        get("audio-codec"),
        get("current-vo"),
        get("hwdec-current"),
        api.get_i64(mpv, "frame-drop-count").unwrap_or(0),
    ))
}

/// Re-parks the native video popup right behind the app window after it was
/// hidden, recreated or brought back to the front.
#[tauri::command]
pub fn player_raise() -> Result<(), String> {
    let pair = {
        let guard = SESSION
            .lock()
            .map_err(|_| "player lock was poisoned".to_string())?;
        guard
            .as_ref()
            .map(|session| (session.surface.hwnd(), session.surface.owner()))
    };
    if let Some((hwnd, owner)) = pair {
        unsafe { mpv::sync_video_surface(hwnd, owner) };
    }
    Ok(())
}

/// Saves a frame to Pictures\\MoonFros and returns the file path.
#[tauri::command]
pub fn player_screenshot() -> Result<String, String> {
    let guard = SESSION
        .lock()
        .map_err(|_| "player lock was poisoned".to_string())?;
    let Some(session) = guard.as_ref() else {
        return Err("no video is open".to_string());
    };
    let base = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map_err(|_| "could not find the Pictures folder".to_string())?;
    let dir = std::path::PathBuf::from(base).join("Pictures").join("MoonFros");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let position = session.api.get_f64(session.mpv, "time-pos").unwrap_or(0.0);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file = dir.join(format!("frame-{stamp}-{position:.0}s.png"));
    let target = file.display().to_string();
    session
        .api
        .run_command(session.mpv, &["screenshot-to-file", &target, "video"])?;
    Ok(target)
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
    let (surface, owner) = {
        let mut guard = SESSION
            .lock()
            .map_err(|_| "player lock was poisoned".to_string())?;
        match guard.as_mut() {
            Some(session) => {
                session.rect = (x, y, w, h);
                (session.surface.hwnd(), session.surface.owner())
            }
            None => return Ok(()),
        }
    };
    let _ = (&window, x, y, w, h);
    // The picture popup always covers the app window's client area (the
    // player surface is `inset: 0`), so a sync is all a new rectangle needs.
    // It runs right away instead of waiting for the watcher's next tick.
    mpv::on_main_thread(&app, move || unsafe {
        mpv::sync_video_surface(surface, owner);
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

/// Debug-only: the on-screen test mode this launch was started with.
/// Release builds always answer `None`.
#[tauri::command]
pub fn uitest_mode() -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var("MOONFROS_UITEST")
            .ok()
            .filter(|m| !m.is_empty())
    } else {
        None
    }
}

/// Debug-only: number of native video windows still open under the app window.
/// The on-screen test uses it to prove closing the player leaves no dark
/// rectangle over the page.
#[tauri::command]
pub fn uitest_video_windows(window: tauri::WebviewWindow) -> Result<u32, String> {
    let top = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    Ok(unsafe { mpv::count_video_children(top) })
}

/// Debug-only: records the screen name the visual tour test is showing, so an
/// outside script can take a screenshot at that moment.
#[tauri::command]
pub fn uitest_tour_step(step: String) {
    if cfg!(debug_assertions) {
        let path = std::env::temp_dir().join("mf_tour_step.txt");
        let _ = std::fs::write(path, step);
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
