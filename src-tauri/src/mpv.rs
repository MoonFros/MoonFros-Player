//! libmpv host.
//!
//! libmpv host: load the DLL at runtime and render a
//! real file into a native child window owned by our Tauri window. Everything
//! platform-specific lives in this module so the rest of the app stays portable
//! (see DECISIONS.md, D2).

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use libloading::{Library, Symbol};
use serde::Serialize;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumChildWindows, GetClassNameW, GetParent,
    ShowWindow,
    GetClientRect, LoadCursorW, MoveWindow, RegisterClassW, SetWindowPos, CS_OWNDC, HWND_BOTTOM,
    IDC_ARROW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, WS_CHILD, WS_CLIPSIBLINGS,
    SW_HIDE, WS_VISIBLE, WNDCLASSW,
};
use windows_sys::Win32::Graphics::Gdi::{
    RedrawWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

// ---------------------------------------------------------------------------
// mpv C API subset
// ---------------------------------------------------------------------------

pub(crate) type MpvHandle = *mut c_void;

const MPV_FORMAT_INT64: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;

const MPV_EVENT_LOG_MESSAGE: c_int = 2;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_END_FILE: c_int = 7;

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

pub(crate) struct MpvApi {
    // Holding the library keeps the function pointers below valid.
    _lib: Library,
    create: unsafe extern "C" fn() -> MpvHandle,
    initialize: unsafe extern "C" fn(MpvHandle) -> c_int,
    set_option_string: unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int,
    set_option_i64: unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *const c_void) -> c_int,
    set_property_string: unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(MpvHandle, *const *const c_char) -> c_int,
    get_property: unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
    get_property_string: unsafe extern "C" fn(MpvHandle, *const c_char) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_void),
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    wait_event: unsafe extern "C" fn(MpvHandle, f64) -> *mut MpvEvent,
    request_log_messages: unsafe extern "C" fn(MpvHandle, *const c_char) -> c_int,
    terminate_destroy: unsafe extern "C" fn(MpvHandle),
    client_api_version: unsafe extern "C" fn() -> u64,
}

macro_rules! load_symbol {
    ($lib:expr, $ty:ty, $name:literal) => {{
        let symbol: Symbol<$ty> = $lib
            .get($name.as_bytes())
            .map_err(|e| format!("libmpv is missing the symbol `{}`: {e}", $name))?;
        *symbol
    }};
}

impl MpvApi {
    pub(crate) fn load(path: &std::path::Path) -> Result<Self, String> {
        // SAFETY: loading a DLL runs its DllMain. This is the same trust level as
        // any other dependency we ship; the file comes from the app's own folder.
        unsafe {
            let lib = Library::new(path)
                .map_err(|e| format!("could not load libmpv from {}: {e}", path.display()))?;
            Ok(Self {
                create: load_symbol!(lib, unsafe extern "C" fn() -> MpvHandle, "mpv_create"),
                initialize: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle) -> c_int,
                    "mpv_initialize"
                ),
                set_option_string: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int,
                    "mpv_set_option_string"
                ),
                set_option_i64: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *const c_void) -> c_int,
                    "mpv_set_option"
                ),
                set_property_string: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int,
                    "mpv_set_property_string"
                ),
                command: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, *const *const c_char) -> c_int,
                    "mpv_command"
                ),
                get_property: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, *const c_char, c_int, *mut c_void) -> c_int,
                    "mpv_get_property"
                ),
                get_property_string: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, *const c_char) -> *mut c_char,
                    "mpv_get_property_string"
                ),
                free: load_symbol!(lib, unsafe extern "C" fn(*mut c_void), "mpv_free"),
                error_string: load_symbol!(
                    lib,
                    unsafe extern "C" fn(c_int) -> *const c_char,
                    "mpv_error_string"
                ),
                wait_event: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, f64) -> *mut MpvEvent,
                    "mpv_wait_event"
                ),
                request_log_messages: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle, *const c_char) -> c_int,
                    "mpv_request_log_messages"
                ),
                terminate_destroy: load_symbol!(
                    lib,
                    unsafe extern "C" fn(MpvHandle),
                    "mpv_terminate_destroy"
                ),
                client_api_version: load_symbol!(
                    lib,
                    unsafe extern "C" fn() -> u64,
                    "mpv_client_api_version"
                ),
                _lib: lib,
            })
        }
    }

    pub(crate) fn error_text(&self, code: c_int) -> String {
        unsafe {
            let p = (self.error_string)(code);
            if p.is_null() {
                format!("error {code}")
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
    }

    pub(crate) fn set_option(&self, mpv: MpvHandle, key: &str, value: &str) -> Result<(), String> {
        let k = to_cstring(key);
        let v = to_cstring(value);
        let rc = unsafe { (self.set_option_string)(mpv, k.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            return Err(format!(
                "libmpv rejected option {key}={value}: {}",
                self.error_text(rc)
            ));
        }
        Ok(())
    }

    /// Sets an integer option with the correct mpv format. Windows HWNDs must
    /// be passed as unsigned 32-bit values to `wid`; mpv rejects negative ids
    /// and silently creates a detached window for them.
    pub(crate) fn set_option_int(&self, mpv: MpvHandle, key: &str, value: i64) -> Result<(), String> {
        let k = to_cstring(key);
        let rc = unsafe { (self.set_option_i64)(mpv, k.as_ptr(), MPV_FORMAT_INT64, &value as *const i64 as *const c_void) };
        if rc < 0 {
            return Err(format!(
                "libmpv rejected option {key}={value}: {}",
                self.error_text(rc)
            ));
        }
        Ok(())
    }

    pub(crate) fn set_property(&self, mpv: MpvHandle, name: &str, value: &str) -> Result<(), String> {
        let k = to_cstring(name);
        let v = to_cstring(value);
        let rc = unsafe { (self.set_property_string)(mpv, k.as_ptr(), v.as_ptr()) };
        if rc < 0 {
            return Err(format!(
                "libmpv rejected property {name}={value}: {}",
                self.error_text(rc)
            ));
        }
        Ok(())
    }

    pub(crate) fn run_command(&self, mpv: MpvHandle, args: &[&str]) -> Result<(), String> {
        let owned: Vec<CString> = args.iter().map(|a| to_cstring(a)).collect();
        let mut ptrs: Vec<*const c_char> = owned.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (self.command)(mpv, ptrs.as_ptr()) };
        if rc < 0 {
            return Err(format!(
                "libmpv command {:?} failed: {}",
                args,
                self.error_text(rc)
            ));
        }
        Ok(())
    }

    pub(crate) fn get_string(&self, mpv: MpvHandle, name: &str) -> Option<String> {
        let c = to_cstring(name);
        unsafe {
            let p = (self.get_property_string)(mpv, c.as_ptr());
            if p.is_null() {
                return None;
            }
            let value = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.free)(p as *mut c_void);
            Some(value)
        }
    }

    pub(crate) fn get_f64(&self, mpv: MpvHandle, name: &str) -> Option<f64> {
        let c = to_cstring(name);
        let mut value: f64 = 0.0;
        let rc = unsafe {
            (self.get_property)(
                mpv,
                c.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut value as *mut f64 as *mut c_void,
            )
        };
        if rc < 0 {
            None
        } else {
            Some(value)
        }
    }

    pub(crate) fn get_i64(&self, mpv: MpvHandle, name: &str) -> Option<i64> {
        self.get_f64(mpv, name).map(|v| v as i64)
    }

    pub(crate) fn new_mpv(&self) -> MpvHandle {
        unsafe { (self.create)() }
    }

    pub(crate) fn init(&self, mpv: MpvHandle) -> c_int {
        unsafe { (self.initialize)(mpv) }
    }

    pub(crate) fn terminate(&self, mpv: MpvHandle) {
        unsafe { (self.terminate_destroy)(mpv) }
    }

    /// Drains queued client events. libmpv expects the host to keep calling
    /// `mpv_wait_event`; a bounded drain during status polls does that without
    /// a dedicated event thread.
    pub(crate) fn pump_events(&self, mpv: MpvHandle) {
        for _ in 0..64 {
            let event = unsafe { (self.wait_event)(mpv, 0.0) };
            if event.is_null() {
                break;
            }
            let id = unsafe { (*event).event_id };
            if id == 0 {
                // MPV_EVENT_NONE: queue is empty.
                break;
            }
        }
    }
}

fn to_cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Native child window
// ---------------------------------------------------------------------------

const VIDEO_CLASS: &str = "MoonFrosVideoSurface\0";

/// Finds the WebView2 host window inside the Tauri window. The webview renders
/// through DirectComposition, which composites above sibling HWNDs; the video
/// must be a child of this host to appear above the page.
pub(crate) unsafe fn webview_host(top: isize) -> isize {
    unsafe extern "system" fn find_webview(hwnd: HWND, lparam: isize) -> i32 {
        let mut name = [0u16; 64];
        let len = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        if len > 0 {
            let class = String::from_utf16_lossy(&name[..len as usize]);
            if class.eq_ignore_ascii_case("WRY_WEBVIEW") {
                *(lparam as *mut isize) = hwnd as isize;
                return 0;
            }
        }
        1
    }
    let mut found: isize = 0;
    EnumChildWindows(
        top as HWND,
        Some(find_webview),
        &mut found as *mut isize as isize,
    );
    if found == 0 { top } else { found }
}

/// Creates a child window inside `parent` that libmpv can render into.
/// Must run on the UI thread (it is created via `run_on_main_thread`).
pub(crate) unsafe fn create_video_child(parent: isize, inset: i32) -> Result<isize, String> {
    let mut client = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if GetClientRect(parent as HWND, &mut client) == 0 {
        return Err(format!(
            "GetClientRect failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    let x = inset;
    let y = inset;
    let width = ((client.right - client.left) - inset * 2).max(320);
    let height = ((client.bottom - client.top) - inset * 2).max(180);
    create_video_child_rect(parent, x, y, width, height)
}

/// Creates a child window inside `parent` at a physical-pixel rectangle.
pub(crate) unsafe fn create_video_child_rect(
    parent: isize,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<isize, String> {
    if parent == 0 {
        return Err("the Tauri window has no native handle yet".into());
    }

    let instance = GetModuleHandleW(std::ptr::null());
    if instance.is_null() {
        return Err(format!(
            "GetModuleHandleW failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let hwnd = parent as HWND;

    let class_name: Vec<u16> = VIDEO_CLASS.encode_utf16().collect();
    let wc = WNDCLASSW {
        style: CS_OWNDC,
        lpfnWndProc: Some(DefWindowProcW),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: std::ptr::null_mut(),
        // Arrow cursor over the video; a null background brush means Windows
        // never paints behind libmpv, so there is no white flash on resize.
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    // A zero return means "failed", except when our class already exists, which
    // is what happens on the second spike run. CreateWindowExW below is the real
    // check.
    RegisterClassW(&wc);

    let child = CreateWindowExW(
        0,
        class_name.as_ptr(),
        class_name.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
        x,
        y,
        width,
        height,
        hwnd,
        std::ptr::null_mut(),
        instance,
        std::ptr::null(),
    );

    if child.is_null() {
        return Err(format!(
            "CreateWindowExW failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    // WebView2 is another child of the same window and hosts the React
    // controls. Park the video surface at the bottom of the z-order so the
    // transparent webview draws the controls above the picture.
    raise_video_child(child as isize);

    Ok(child as isize)
}

/// Puts the video surface at the bottom of the window's z-order without
/// activating it. The Tauri window is transparent (`tauri.conf.json`), so the
/// WebView2 child above it stays see-through wherever the page paints nothing
/// and the native picture remains visible.
pub(crate) unsafe fn raise_video_child(child: isize) {
    if child == 0 {
        return;
    }
    SetWindowPos(
        child as HWND,
        HWND_BOTTOM,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
}

pub(crate) unsafe fn resize_video_child(child: isize, x: i32, y: i32, width: i32, height: i32) {
    MoveWindow(child as HWND, x, y, width.max(1), height.max(1), 1);
    raise_video_child(child);
}

/// Forces Windows to paint `hwnd` and all of its children again right now, so
/// no leftover video pixels stay on screen after the surface is removed.
unsafe fn repaint_tree(hwnd: HWND) {
    RedrawWindow(
        hwnd,
        std::ptr::null(),
        std::ptr::null_mut(),
        RDW_INVALIDATE | RDW_ERASE | RDW_UPDATENOW | RDW_ALLCHILDREN,
    );
}

/// Counts the native video surfaces under `top`. Used by the on-screen test
/// to prove that closing the player leaves no window behind.
pub(crate) unsafe fn count_video_children(top: isize) -> u32 {
    unsafe extern "system" fn count(hwnd: HWND, lparam: isize) -> i32 {
        let mut name = [0u16; 64];
        let len = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        if len > 0 {
            let class = String::from_utf16_lossy(&name[..len as usize]);
            if class.eq_ignore_ascii_case("MoonFrosVideoSurface") {
                *(lparam as *mut u32) += 1;
            }
        }
        1
    }
    let mut found: u32 = 0;
    EnumChildWindows(top as HWND, Some(count), &mut found as *mut u32 as isize);
    found
}

pub(crate) unsafe fn destroy_video_child(child: isize) {
    if child == 0 {
        return;
    }
    let hwnd = child as HWND;
    let parent = GetParent(hwnd);
    ShowWindow(hwnd, SW_HIDE);
    DestroyWindow(hwnd);
    if !parent.is_null() {
        repaint_tree(parent);
        let top = GetParent(parent);
        if !top.is_null() {
            repaint_tree(top);
        }
    }
}

// ---------------------------------------------------------------------------
// Spike
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct SpikeReport {
    pub ok: bool,
    pub summary: String,
    pub lines: Vec<String>,
}

pub(crate) fn dll_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join("libmpv-2.dll"));
        }
    }
    out.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("lib")
            .join("libmpv-2.dll"),
    );
    out
}

fn sample_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("samples")
        .join("spike_sample.mkv")
}

#[tauri::command]
pub async fn spike_play(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<SpikeReport, String> {
    let parent = window
        .hwnd()
        .map_err(|e| format!("could not get the native window handle: {e}"))?
        .0 as isize;

    let child = on_main_thread(&app, move || unsafe {
        create_video_child(parent, 24)
    })??;

    let playback = tauri::async_runtime::spawn_blocking(move || run_spike(child))
        .await
        .map_err(|e| format!("playback task panicked: {e}"))?;

    let _ = on_main_thread(&app, move || unsafe {
        DestroyWindow(child as HWND);
    });

    playback
}

/// Runs `task` on the Tauri UI thread and waits for its result.
pub(crate) fn on_main_thread<T, F>(app: &tauri::AppHandle, task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(task());
    })
    .map_err(|e| format!("could not reach the UI thread: {e}"))?;
    rx.recv()
        .map_err(|_| "the UI thread dropped the playback window".to_string())
}

fn run_spike(child: isize) -> Result<SpikeReport, String> {
    let mut lines: Vec<String> = Vec::new();
    let mut note = |line: String| lines.push(line);

    // ---- locate libmpv -----------------------------------------------------
    let mut last_err = String::from("libmpv-2.dll was not found next to the exe or in src-tauri/lib");
    let mut api = None;
    for candidate in dll_candidates() {
        if !candidate.is_file() {
            continue;
        }
        match MpvApi::load(&candidate) {
            Ok(loaded) => {
                note(format!("libmpv loaded from {}", candidate.display()));
                api = Some(loaded);
                break;
            }
            Err(e) => last_err = e,
        }
    }
    let api = api.ok_or(last_err)?;

    let api_version = unsafe { (api.client_api_version)() };
    note(format!(
        "mpv client API {}.{}",
        api_version >> 16,
        api_version & 0xFFFF
    ));
    note(format!("video surface hwnd = 0x{child:x}"));

    // ---- create + configure ------------------------------------------------
    let mpv = unsafe { (api.create)() };
    if mpv.is_null() {
        return Err("mpv_create returned null".into());
    }

    let setup = (|| -> Result<(), String> {
        // Never read the user's own mpv.conf: the app must behave the same on
        // every machine.
        api.set_option(mpv, "config", "no")?;
        api.set_option(mpv, "terminal", "yes")?;
        api.set_option(mpv, "msg-level", "all=info")?;
        // mpv wants the HWND as a number, which is what `wid` parses on Windows.
        api.set_option(mpv, "wid", &(child as usize).to_string())?;
        api.set_option(mpv, "hwdec", "d3d11va")?;
        api.set_option(mpv, "volume", "40")?;
        api.set_option(mpv, "osc", "no")?;
        api.set_option(mpv, "osd-level", "0")?;
        api.set_option(mpv, "input-default-bindings", "no")?;
        api.set_option(mpv, "input-vo-keyboard", "no")?;
        Ok(())
    })();

    if let Err(e) = setup {
        unsafe { (api.terminate_destroy)(mpv) };
        return Err(e);
    }

    let rc = unsafe { (api.initialize)(mpv) };
    if rc < 0 {
        unsafe { (api.terminate_destroy)(mpv) };
        return Err(format!("mpv_initialize failed: {}", api.error_text(rc)));
    }

    let mpv_version = api
        .get_string(mpv, "mpv-version")
        .unwrap_or_else(|| "unknown".to_string());
    note(format!("engine: {mpv_version}"));

    let log_level = to_cstring("info");
    unsafe { (api.request_log_messages)(mpv, log_level.as_ptr()) };

    // ---- load the file -----------------------------------------------------
    let file = sample_path();
    let file_display = file.display().to_string();
    if !file.is_file() {
        unsafe { (api.terminate_destroy)(mpv) };
        return Err(format!("sample file is missing: {file_display}"));
    }
    note(format!("file: {file_display}"));

    let load_started = Instant::now();
    if let Err(e) = api.run_command(mpv, &["loadfile", &file_display, "replace"]) {
        unsafe { (api.terminate_destroy)(mpv) };
        return Err(e);
    }

    // ---- watch it play -----------------------------------------------------
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut loaded_after: Option<f64> = None;
    let mut duration = 0.0f64;
    let mut width = 0i64;
    let mut height = 0i64;
    let mut video_codec = String::new();
    let mut audio_codec = String::new();
    let mut container = String::new();
    let mut hwdec = String::new();
    let mut max_position = 0.0f64;
    let mut finished = false;
    let mut next_sample = Instant::now();
    let mut mpv_log_seen = 0usize;

    while Instant::now() < deadline {
        let event = unsafe { (api.wait_event)(mpv, 0.25) };
        if !event.is_null() {
            let event = unsafe { &*event };
            match event.event_id {
                MPV_EVENT_LOG_MESSAGE => {
                    // Capture a few real engine lines (VO setup, hardware decode,
                    // demuxer) as evidence, without flooding the report.
                    let msg = unsafe { &*(event.data as *const MpvEventLogMessage) };
                    if !msg.text.is_null() && mpv_log_seen < 12 {
                        let prefix = cstr_or(msg.prefix, "mpv");
                        let text = cstr_or(msg.text, "").trim().to_string();
                        if !text.is_empty() {
                            note(format!("[{prefix}] {text}"));
                            mpv_log_seen += 1;
                        }
                    }
                }
                MPV_EVENT_FILE_LOADED => {
                    loaded_after = Some(load_started.elapsed().as_secs_f64());
                    duration = api.get_f64(mpv, "duration").unwrap_or(0.0);
                    width = api.get_i64(mpv, "width").unwrap_or(0);
                    height = api.get_i64(mpv, "height").unwrap_or(0);
                    video_codec = api.get_string(mpv, "video-codec").unwrap_or_default();
                    audio_codec = api.get_string(mpv, "audio-codec").unwrap_or_default();
                    container = api.get_string(mpv, "file-format").unwrap_or_default();
                }
                MPV_EVENT_END_FILE => {
                    finished = true;
                    break;
                }
                _ => {}
            }
        }

        if Instant::now() >= next_sample {
            next_sample = Instant::now() + Duration::from_secs(1);
            let pos = api.get_f64(mpv, "time-pos").unwrap_or(0.0);
            max_position = max_position.max(pos);
            let current_hwdec = api.get_string(mpv, "hwdec-current").unwrap_or_default();
            if !current_hwdec.is_empty() && current_hwdec != "no" {
                hwdec = current_hwdec;
            }
            if pos > 0.0 {
                note(format!(
                    "t={pos:>5.2}s  frame a/v: hwdec={:<8} dropped={}",
                    if hwdec.is_empty() { "-" } else { &hwdec },
                    api.get_i64(mpv, "frame-drop-count").unwrap_or(0)
                ));
            }
        }
    }

    unsafe { (api.terminate_destroy)(mpv) };

    // ---- report ------------------------------------------------------------
    let played = max_position.max(if finished { duration } else { 0.0 });
    let ok = loaded_after.is_some() && played > 1.0;

    note(format!(
        "result: {}",
        if ok {
            "loaded and rendered frames"
        } else {
            "did not reach playback"
        }
    ));
    note(format!(
        "container={} video={} audio={} {}x{} duration={:.2}s",
        empty_dash(&container),
        empty_dash(&video_codec),
        empty_dash(&audio_codec),
        width,
        height,
        duration
    ));
    note(match loaded_after {
        Some(ms) => format!("file opened in {ms:.2}s"),
        None => "file-open event never arrived".to_string(),
    });
    note(format!(
        "hardware decode: {}",
        if hwdec.is_empty() {
            "not active (software)".to_string()
        } else {
            hwdec.clone()
        }
    ));
    note(format!(
        "reached position {:.2}s of {:.2}s{}",
        played,
        duration,
        if finished { " (end of file)" } else { " (cut off)" }
    ));

    let summary = if ok {
        format!(
            "PASS — libmpv rendered {:.1}s of {:.1}s · {}×{} {} · hwdec {}",
            played,
            duration,
            width,
            height,
            empty_dash(&video_codec),
            if hwdec.is_empty() { "software" } else { &hwdec }
        )
    } else {
        "FAIL — libmpv loaded but no frames were produced".to_string()
    };

    Ok(SpikeReport {
        ok,
        summary,
        lines,
    })
}

fn cstr_or(p: *const c_char, fallback: &str) -> String {
    if p.is_null() {
        return fallback.to_string();
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    if s.is_empty() {
        fallback.to_string()
    } else {
        s
    }
}

fn empty_dash(s: &str) -> &str {
    if s.is_empty() {
        "-"
    } else {
        s
    }
}
