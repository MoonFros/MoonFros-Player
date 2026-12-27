//! MoonFros Player application core. Both the desktop `main` and the Android
//! entry point call [`run`], so one React app drives every platform.

// Desktop-only helpers and UI-test scripts live in this file so desktop and
// tests keep one source. On Android they are compiled but never called; keep
// those intentional desktop-only paths out of the mobile warning list.
#![cfg_attr(mobile, allow(dead_code))]

mod app_paths;
mod appearance;
mod artwork;
mod details;
mod discover;
mod logging;
mod library;
#[cfg(mobile)]
mod mobile_media;
#[cfg(windows)]
mod mpv;
// Windows plays video with libmpv inside the app window. Phones use their own
// player module, with the same command names, so the React app does not change.
#[cfg(windows)]
#[path = "player.rs"]
mod player;
#[cfg(mobile)]
#[path = "player_mobile.rs"]
mod player;
mod profiles;
mod providers;
mod storage;
mod update;

// Brings `App::manage` and `AppHandle::run_on_main_thread` into scope.
use tauri::Manager;
#[cfg(desktop)]
use tauri::Emitter;

/// The video passed on the command line when the app started, until the screen
/// asks for it.
static STARTUP_FILE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The first argument that is a video file on disk. Uses the same strict
/// whitelist as library scans (`moonfros_core::parser::is_video_path`), so a
/// subtitle, audio track, executable or archive is never opened as a video.
fn video_from_args(args: impl Iterator<Item = String>) -> Option<String> {
    args.skip(1).find(|arg| {
        moonfros_core::parser::is_video_path(std::path::Path::new(arg))
            && std::path::Path::new(arg).is_file()
    })
}

/// Gives the screen the video the app was started with. Called once at startup.
#[tauri::command]
fn opened_file() -> Option<String> {
    STARTUP_FILE.lock().ok().and_then(|mut guard| guard.take())
}

/// Windows mutex that marks this app as the one running copy.
#[cfg(windows)]
fn claim_single_instance() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = "Local\\MoonFrosPlayerInstance\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return true;
    }
    // The OS releases the mutex when the process ends; no close is needed.
    let _ = handle;
    unsafe { GetLastError() != ERROR_ALREADY_EXISTS }
}

#[cfg(not(windows))]
fn claim_single_instance() -> bool {
    true
}

/// Leaves a note for the running copy: open this video, or just come to front.
fn ask_running_instance(file: Option<&str>) -> std::io::Result<()> {
    use std::io::Write;
    let dir = app_paths::data_dir();
    std::fs::create_dir_all(&dir)?;
    let mut note = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("open-request.txt"))?;
    writeln!(note, "f:{}", file.unwrap_or_default())
}

/// Watches for notes from later launches and hands each video to the screen.
#[cfg(desktop)]
fn watch_open_requests(app: tauri::AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(400));
        let path = app_paths::data_dir().join("open-request.txt");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let _ = std::fs::remove_file(&path);
        for line in text.lines() {
            let file = line.strip_prefix("f:").unwrap_or(line).trim().to_string();
            let handle = app.clone();
            let inner = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                if let Some(window) = inner.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
                if !file.is_empty() {
                    let _ = inner.emit("open-file", file);
                }
            });
        }
    });
}

/// Tells the React app which platform it runs on. Mobile hides desktop-only
/// controls such as the video window.
#[tauri::command]
fn app_platform() -> &'static str {
    if cfg!(mobile) {
        "android"
    } else {
        "desktop"
    }
}

/// Starts the app. The desktop `main` and the Android entry point both call it.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Held for the whole process so buffered log lines reach the file on exit.
    // On phones the data folder is only known after the app starts, so the
    // logger is set up in `setup` instead.
    #[cfg(desktop)]
    let _log_guard = logging::init();
    #[cfg(desktop)]
    let requested = video_from_args(std::env::args());

    // Only one copy may run. A later launch tells the running copy what to do
    // and then quits, so a video always opens in the player that is already up.
    #[cfg(desktop)]
    if !claim_single_instance() {
        if let Err(e) = ask_running_instance(requested.as_deref()) {
            tracing::warn!(error = %e, "could not pass the file to the running app");
        }
        return;
    }
    #[cfg(desktop)]
    if let Ok(mut guard) = STARTUP_FILE.lock() {
        *guard = requested;
    }

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        arch = std::env::consts::ARCH,
        "MoonFros Player starting"
    );

    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    // One small Android plugin: folder picker, folder scan and Media3 playback.
    #[cfg(mobile)]
    let builder = builder.plugin(mobile_media::init());
    builder
        .on_window_event(|window, event| {
            #[cfg(windows)]
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Focused(true)) {
                // Re-park the native video popup right behind this window before
                // anything else can be seen through the transparent player page.
                player::surface_refresh();
            }
            #[cfg(not(windows))]
            let _ = (window, event);
        })
        .setup(|app| {
            // A phone has no `%APPDATA%`: take the folder Tauri gives the app.
            #[cfg(mobile)]
            {
                if let Ok(dir) = app.path().app_data_dir() {
                    app_paths::set_data_dir(dir);
                }
                // Keep the log writer alive for the whole process.
                let _ = Box::leak(Box::new(logging::init()));
            }
            let database = storage::open()?;
            app.manage(database);
            library::start_monitor(app.handle().clone());
            tracing::info!("startup complete");
            #[cfg(desktop)]
            {
                watch_open_requests(app.handle().clone());
                run_spike_if_requested(app);
                run_player_if_requested(app);
                run_ui_test_if_requested(app);
                run_scan_if_requested(app);
                run_meta_if_requested(app);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(windows)]
            mpv::spike_play,
            app_platform,
            opened_file,
            storage::            db_status,
            storage::backup_create,
            storage::backup_restore,
            player::player_open,
            player::player_close,
            player::player_status,
            player::cursor_position,
            player::player_toggle_pause,
            player::player_seek,
            player::player_seek_relative,
            player::player_set_volume,
            player::player_set_speed,
            player::player_set_mute,
            player::player_cycle_track,
            player::player_screenshot,
            player::player_fix_video,
            player::player_raise,
            player::player_adjust,
            player::player_subtitle_style,
            player::player_frame_step,
            player::player_ab_loop,
            player::player_chapter,
            player::player_toggle_subtitles,
            player::player_add_subtitle,
            player::player_reload,
            player::player_media_info,
            player::player_set_rect,
            player::player_skip,
            player::player_track_select,
            player::player_track_memory,
            player::player_set_aspect,
            player::player_diagnose,
            #[cfg(mobile)]
            player::player_fullscreen,
            #[cfg(mobile)]
            player::player_pick_subtitle,
            #[cfg(mobile)]
            player::player_set_brightness,
            #[cfg(mobile)]
            player::player_set_orientation,
            #[cfg(mobile)]
            player::player_orientation,
            #[cfg(mobile)]
            player::player_keep_awake,
            #[cfg(mobile)]
            player::player_set_screen_lock,
            #[cfg(mobile)]
            mobile_media::media_pick_folder,
            #[cfg(mobile)]
            mobile_media::media_browse_folder,
            #[cfg(mobile)]
            mobile_media::media_take_external,
            #[cfg(mobile)]
            mobile_media::media_share_file,
            #[cfg(mobile)]
            app_exit,
            library::next_episode_get,
            player::parse_media,
            player::demo_media_path,
            player::ui_test_log,
            player::uitest_video_windows,
            player::uitest_mode,
            player::uitest_tour_step,
            library::library_scan,
            library::library_reparse,
            library::library_overview,
            library::progress_save,
            library::progress_get,
            library::history_start,
            library::history_end,
            library::history_list,
            library::history_remove,
            library::recap_get,
            library::my_list_get,
            library::my_list_toggle,
            library::rating_set,
            library::library_folder_remove,
            library::library_cleanup_missing,
            library::library_reconcile,
            library::library_maintenance,
            library::library_pending_accept,
            library::library_pending_dismiss,
            library::library_item_remove,
            library::library_title_remove,
            library::library_series_remove,
            library::library_item_ignore,
            library::library_item_check,
            library::library_item_locate,
            library::library_folder_check,
            library::library_folder_relocate,
            appearance::appearance_get,
            appearance::appearance_set,
            profiles::profiles_list,
            profiles::profile_create,
            profiles::profile_set_active,
            profiles::profile_rename,
            profiles::profile_delete,
            profiles::profile_set_style,
            profiles::onboarding_status,
            profiles::onboarding_complete,
            providers::metadata_status,
            providers::set_tmdb_key,
            providers::metadata_test_key,
            providers::metadata_fetch,
            providers::metadata_search,
            providers::metadata_apply,
            providers::metadata_apply_item,
            providers::metadata_clear_item,
            providers::metadata_autofind,
            providers::offline_cache_all,
            details::metadata_enrich_batch,
            details::metadata_enrich_reset,
            details::metadata_enrich_status,
            discover::discover_get,
            discover::similar_titles,
            discover::library_health,
            discover::uitest_seed_details,
            library::bookmarks_list,
            library::bookmark_add,
            library::bookmark_remove,
            artwork::artwork_fetch,
            artwork::artwork_status,
            artwork::artwork_clear,
            artwork::artwork_cache_all,
            update::update_status,
            update::update_open_url,
            update::update_check,
            update::update_download,
            update::update_install
        ])
        .run(tauri::generate_context!())
        .expect("failed to start MoonFros Player");
}

/// Closes the app when Back is pressed on the first screen (Android only).
#[cfg(mobile)]
#[tauri::command]
fn app_exit(app: tauri::AppHandle) {
    let _ = mobile_media::call_blocking(&app, "exit", serde_json::json!({}));
}

/// Headless metadata fetch, for checking a match from a terminal.
///
/// `MOONFROS_META=<path>` parses the path, asks AniList (anime) or TMDB
/// (everything else), prints the best match, then exits.
#[cfg(desktop)]
fn run_meta_if_requested(app: &tauri::App) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Ok(path) = std::env::var("MOONFROS_META") else {
        return;
    };
    if path.trim().is_empty() {
        return;
    }

    let handle = app.handle().clone();
    let db_path = app.state::<storage::Database>().path.clone();

    tauri::async_runtime::spawn(async move {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let result = tauri::async_runtime::spawn_blocking(move || {
            let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
            providers::fetch(&mut conn, &path)
        })
        .await;

        let code = match result {
            Ok(Ok(meta)) => {
                println!(
                    "[meta] provider={} id={} score={:.3}",
                    meta.provider, meta.provider_id, meta.score
                );
                println!(
                    "[meta] query={:?} -> title={:?} year={:?}",
                    meta.query, meta.title, meta.year
                );
                println!("[meta] poster={}", meta.poster_url.as_deref().unwrap_or("-"));
                let overview: String = meta.overview.chars().take(180).collect();
                println!("[meta] overview={overview}");
                0
            }
            Ok(Err(e)) => {
                println!("[meta] ERROR {e}");
                1
            }
            Err(e) => {
                println!("[meta] ERROR task failed: {e}");
                1
            }
        };
        println!("[meta] finished");
        handle.exit(code);
    });
}

/// Headless library scan, for checking a folder from a terminal.
///
/// `MOONFROS_SCAN=<folder>` scans the folder into the app database, prints the
/// report and the first entries, then exits.
fn run_scan_if_requested(app: &tauri::App) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Ok(folder) = std::env::var("MOONFROS_SCAN") else {
        return;
    };
    if folder.trim().is_empty() {
        return;
    }

    let handle = app.handle().clone();
    let db_path = app.state::<storage::Database>().path.clone();

    tauri::async_runtime::spawn(async move {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let result = tauri::async_runtime::spawn_blocking(move || {
            let mut conn = moonfros_core::db::open(&db_path).map_err(|e| e.to_string())?;
            let report = library::scan(&mut conn, std::path::Path::new(&folder))?;
            let view = library::overview(&conn)?;
            Ok::<_, String>((report, view))
        })
        .await;

        let code = match result {
            Ok(Ok((report, view))) => {
                println!("[scan] folder={}", report.folder);
                println!(
                    "[scan] {} files: {} added, {} updated, {} missing, {} errors, {} ms",
                    report.files_seen,
                    report.added,
                    report.updated,
                    report.missing,
                    report.errors.len(),
                    report.duration_ms
                );
                for e in &report.errors {
                    println!("[scan] error {e}");
                }
                println!(
                    "[scan] library: {} movies, {} episodes, {} extras, {} files, {} folders",
                    view.movies,
                    view.episodes,
                    view.extras,
                    view.files,
                    view.folders.len()
                );
                for entry in view.entries.iter().take(20) {
                    let place = match (entry.season, entry.episode) {
                        (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
                        _ => match entry.absolute {
                            Some(a) => format!("abs {a}"),
                            None => entry
                                .year
                                .map(|y| y.to_string())
                                .unwrap_or_else(|| "-".to_string()),
                        },
                    };
                    println!(
                        "[scan] {:>7} {:?} {} {}",
                        entry.kind,
                        entry.title,
                        place,
                        entry.relative_path
                    );
                    if !entry.tags.is_empty() {
                        println!("[scan]         tags: {}", entry.tags.join(" | "));
                    }
                }
                if report.files_seen == 0 {
                    println!("[scan] WARN no video files found");
                }
                0
            }
            Ok(Err(e)) => {
                println!("[scan] ERROR {e}");
                1
            }
            Err(e) => {
                println!("[scan] ERROR task failed: {e}");
                1
            }
        };
        println!("[scan] finished");
        handle.exit(code);
    });
}

/// Script injected into the real webview to click the on-screen controls and
/// report the resulting backend state. Debug-only; see `run_ui_test_if_requested`.
const UI_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const setSlider = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  try {
    await sleep(1500);
    const root = document.getElementById('root');
    log('diag url=' + location.href + ' state=' + document.readyState + ' hasRoot=' + (!!root) + ' rootKids=' + (root ? root.children.length : -1) + ' title=' + document.title);
    log('diag body=' + ((document.body && document.body.innerText) || '').replace(/\s+/g, ' ').slice(0, 300));
    let sample = false;
    for (let i = 0; i < 20 && !sample; i++) {
      await sleep(500);
      sample = buttons().some((e) => (e.textContent || '').trim() === 'Play sample clip');
    }
    log('home ready=' + sample + ' buttons=' + buttons().map((b) => b.textContent.trim()).join('|'));
    if (!sample) { log('FAIL no sample button'); return; }
    if (!click('Play sample clip')) { log('FAIL sample click'); return; }
    await sleep(3000);
    log('screen=' + (document.body.innerText || '').replace(/\s+/g, ' ').slice(0, 400));
    let st = await inv('player_status');
    log('opened open=' + st.open + ' title=' + st.title + ' dur=' + st.duration.toFixed(2));
    if (!st.open) { log('FAIL not open'); return; }
    if (!click('Pause')) log('FAIL no Pause');
    await sleep(900);
    st = await inv('player_status');
    log('pause paused=' + st.paused + ' pos=' + st.position.toFixed(2));
    if (!click('Play')) log('FAIL no Play');
    await sleep(900);
    st = await inv('player_status');
    log('play paused=' + st.paused + ' pos=' + st.position.toFixed(2));
    let sliders = Array.from(document.querySelectorAll('input[type=range]'));
    log('sliders=' + sliders.length);
    if (sliders.length >= 1) {
      setSlider(sliders[0], 3.0);
      sliders[0].dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
    }
    await sleep(1000);
    st = await inv('player_status');
    log('seek pos=' + st.position.toFixed(2));
    sliders = Array.from(document.querySelectorAll('input[type=range]'));
    if (sliders.length >= 2) setSlider(sliders[1], 35);
    await sleep(1000);
    st = await inv('player_status');
    log('volume vol=' + st.volume);
    if (!click('Close')) log('FAIL no Close');
    await sleep(1500);
    st = await inv('player_status');
    log('close open=' + st.open);
    log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Library version of the on-screen test: scans a folder from the UI, clicks a
/// card, and checks the player state.
const UI_LIBRARY_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const clickContains = (text) => {
    const b = buttons().find((e) => (e.textContent || '').includes(text));
    if (!b) return false;
    b.click();
    return true;
  };
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  try {
    let ready = false;
    for (let i = 0; i < 25 && !ready; i++) {
      await sleep(300);
      ready = buttons().some((b) => (b.textContent || '').includes('The Matrix'));
    }
    log('library ready=' + ready + ' text=' + (document.body.innerText || '').replace(/\s+/g, ' ').slice(0, 500));
    if (!ready) { log('FAIL library entries not shown'); return; }
    const folder = window.__MF_TEST_FOLDER;
    if (folder) {
      const input = document.querySelector('input:not([type]), input[type=text]');
      if (input) { setInput(input, folder); await sleep(200); }
      if (!click('Scan folder')) { log('FAIL no Scan folder button'); return; }
      await sleep(2500);
      const body = (document.body.innerText || '').replace(/\s+/g, ' ');
      const idx = body.indexOf('scanned');
      log('ui scan=' + (idx >= 0 ? body.slice(idx, idx + 220) : 'no report text'));
    }
    if (!clickContains('The Matrix')) { log('FAIL no Matrix card'); return; }
    await sleep(3000);
    let st = await inv('player_status');
    log('opened open=' + st.open + ' title=' + st.title + ' dur=' + st.duration.toFixed(2));
    if (!st.open) { log('FAIL not open'); return; }
    if (!click('Pause')) log('FAIL no Pause');
    await sleep(800);
    st = await inv('player_status');
    log('pause paused=' + st.paused + ' pos=' + st.position.toFixed(2));
    if (!click('Close')) log('FAIL no Close');
    await sleep(1200);
    st = await inv('player_status');
    log('close open=' + st.open);
    log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Metadata version of the on-screen test: scans a folder from the UI, opens
/// the Info modal for an anime and a movie, checks the key banner, and saves a
/// key. Debug-only; see `run_ui_test_if_requested`.
const UI_META_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const cardWith = (needle) => {
    const b = buttons().find((e) => (e.textContent || '').includes(needle));
    return b ? b.closest('.group') : null;
  };
  const clickInfo = (needle) => {
    const card = cardWith(needle);
    if (!card) return false;
    const b = Array.from(card.querySelectorAll('button')).find((e) => (e.textContent || '').trim() === 'Info');
    if (!b) return false;
    b.click();
    return true;
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Add folder'));
    }
    log('ready=' + ready);
    log('banner first-run=' + text().includes('TMDB API key (optional)'));
    const folder = window.__MF_TEST_FOLDER;
    if (folder) {
      const input = document.querySelector('input:not([type]), input[type=text]');
      if (input) { setInput(input, folder); await sleep(200); }
      if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
      await sleep(2500);
      const t = text();
      const i = t.indexOf('scanned');
      log('ui scan=' + (i >= 0 ? t.slice(i, i + 180) : 'no report text'));
    }
    let cards = false;
    for (let i = 0; i < 30 && !cards; i++) {
      await sleep(300);
      cards = !!cardWith('Sousou no Frieren') && !!cardWith('The Matrix');
    }
    log('cards=' + cards);
    if (!cards) { log('FAIL cards missing: ' + text().slice(0, 400)); return; }
    if (click('Skip')) log('banner skip=ok'); else log('FAIL no Skip');
    await sleep(300);
    log('banner hidden=' + !text().includes('TMDB API key (optional)'));
    if (!clickInfo('Sousou no Frieren')) { log('FAIL no Frieren Info'); return; }
    let loaded = false;
    for (let i = 0; i < 60 && !loaded; i++) {
      await sleep(400);
      const t2 = text();
      loaded = t2.includes('score') || t2.includes('returned no') || t2.includes('request failed') || t2.includes('rejected') || t2.includes('not set');
    }
    log('anime modal loaded=' + loaded);
    const modal = text();
    const titleOk = modal.includes('Frieren: Beyond Journey');
    const yearOk = modal.includes('2023');
    const overviewOk = modal.includes('elf mage');
    let img = null;
    for (let i = 0; i < 25 && !img; i++) {
      await sleep(200);
      img = Array.from(document.querySelectorAll('img')).find((e) => (e.src || '').includes('anilistcdn'));
    }
    if (img) {
      for (let i = 0; i < 25 && !(img.complete && img.naturalWidth > 0); i++) await sleep(200);
    }
    log('anime title=' + titleOk + ' year=' + yearOk + ' overview=' + overviewOk + ' poster=' + (!!img) + ' imgLoaded=' + (img ? img.complete && img.naturalWidth > 0 : false) + ' w=' + (img ? img.naturalWidth : 0));
    if (img) log('poster src=' + img.src.slice(0, 80));
    const si = modal.indexOf('score');
    log('anime line=' + (si >= 0 ? modal.slice(Math.max(0, si - 40), si + 40) : 'none'));
    if (!titleOk || !yearOk || !overviewOk || !img) fails.push('anime content');
    if (!click('Close')) log('FAIL no modal Close');
    await sleep(400);
    log('modal closed=' + !text().includes('elf mage'));
    if (!clickInfo('The Matrix')) { log('FAIL no Matrix Info'); return; }
    let gate = '';
    for (let i = 0; i < 20; i++) {
      await sleep(250);
      gate = text();
      if (gate.includes('TMDB API key is not set')) break;
    }
    log('movie gate=' + gate.includes('TMDB API key is not set'));
    if (!click('Close')) log('FAIL no gate Close');
    await sleep(300);
    if (!click('TMDB key')) { log('FAIL no TMDB key button'); return; }
    await sleep(300);
    const pass = document.querySelector('input[type=password]');
    if (!pass) { log('FAIL no key input'); return; }
    setInput(pass, 'test-key-123');
    await sleep(200);
    if (!click('Save key')) { log('FAIL no Save key'); return; }
    await sleep(600);
    log('key saved=' + text().includes('TMDB key \u2713'));
    if (!clickInfo('The Matrix')) { log('FAIL no Matrix Info 2'); return; }
    let used = '';
    for (let i = 0; i < 30; i++) {
      await sleep(300);
      used = text();
      if (used.includes('rejected') || used.includes('request failed')) break;
    }
    log('key used=' + (used.includes('rejected') || used.includes('request failed')));
    if (!used.includes('rejected') && !used.includes('request failed')) fails.push('key used');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Progress version of the on-screen test: plays a card, seeks, closes, checks
/// that the position was saved, reopens the card, and checks that it resumed.
const UI_PROGRESS_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const cardWith = (needle) => {
    const b = buttons().find((e) => (e.textContent || '').includes(needle));
    return b ? b.closest('.group') : null;
  };
  const playCard = async (needle) => {
    const card = cardWith(needle);
    if (!card) return false;
    const b = Array.from(card.querySelectorAll('button')).find((e) => (e.textContent || '').trim() !== 'Info');
    if (!b) return false;
    b.click();
    // A series card opens the series page first; press its Play button.
    await sleep(700);
    const st = await inv('player_status');
    if (st.open) return true;
    const play = buttons().find((e) => /^(Play|Resume)/.test((e.textContent || '').trim()));
    if (!play) return false;
    play.click();
    return true;
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Add folder'));
    }
    const folder = window.__MF_TEST_FOLDER;
    if (folder) {
      const input = document.querySelector('input:not([type]), input[type=text]');
      if (input) { setInput(input, folder); await sleep(200); }
      if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
      await sleep(2500);
    }
    let cards = false;
    for (let i = 0; i < 30 && !cards; i++) {
      await sleep(300);
      cards = !!cardWith('Sousou no Frieren');
    }
    log('cards=' + cards);
    if (!cards) { log('FAIL no Frieren card'); return; }
    const card = cardWith('Sousou no Frieren');
    const path = card ? card.getAttribute('title') || '' : '';
    log('path=' + path.slice(-40));
    if (!(await playCard('Sousou no Frieren'))) { log('FAIL no play button'); return; }
    let st = null;
    for (let i = 0; i < 40; i++) {
      await sleep(300);
      st = await inv('player_status');
      if (st.open && st.duration > 1) break;
    }
    log('opened=' + (st ? st.open : false) + ' duration=' + (st ? st.duration.toFixed(2) : '0'));
    if (!st || !st.open) { log('FAIL player did not open'); return; }
    await inv('player_seek', { position: 2.5 });
    await sleep(1200);
    st = await inv('player_status');
    log('played open=' + st.open + ' pos=' + st.position.toFixed(2));
    if (!click('Close')) { log('FAIL no player Close'); return; }
    await sleep(1500);
    const p = await inv('progress_get', { path });
    log('saved=' + JSON.stringify(p));
    if (!p || p.position_ms < 1000) fails.push('no saved progress');
    await sleep(700);
    const hasRow = text().includes('Continue watching');
    const hasResume = /resume/i.test(text());
    log('continue row=' + hasRow + ' resume label=' + hasResume);
    if (!hasRow) fails.push('no Continue watching');
    if (!hasResume) fails.push('no Resume label');
    if (!(await playCard('Sousou no Frieren'))) { log('FAIL no second play'); return; }
    let openedAgain = false;
    for (let i = 0; i < 40; i++) {
      await sleep(300);
      const s2 = await inv('player_status');
      if (s2.open && s2.duration > 1) { openedAgain = true; break; }
    }
    await sleep(700);
    st = await inv('player_status');
    const expected = p ? p.position_ms / 1000 : 2.5;
    log('resumed opened=' + openedAgain + ' pos=' + st.position.toFixed(2) + ' expected>=' + (expected - 0.8).toFixed(2));
    if (!openedAgain || !(st.position >= expected - 0.8)) fails.push('did not resume');
    if (!click('Close')) { log('FAIL no second Close'); return; }
    await sleep(500);
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Search and sort version of the on-screen test.
const UI_SEARCH_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const cardTitles = () => Array.from(document.querySelectorAll('.group')).map((e) => ((e.getAttribute('title') || '').split(/[\\/]/).pop() || ''));
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Add folder'));
    }
    const folder = window.__MF_TEST_FOLDER;
    if (folder) {
      const input = document.querySelector('input:not([type]), input[type=text]');
      if (input) { setInput(input, folder); await sleep(200); }
      if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
      await sleep(2500);
    }
    let cards = false;
    for (let i = 0; i < 30 && !cards; i++) {
      await sleep(300);
      cards = document.querySelectorAll('.group').length > 0;
    }
    log('cards=' + document.querySelectorAll('.group').length);
    if (document.querySelectorAll('.group').length < 2) { log('FAIL need two cards'); return; }
    const search = document.querySelector('input[placeholder="Search title, path or tag"]');
    if (!search) { log('FAIL no search box'); return; }
    setInput(search, 'matrix');
    await sleep(400);
    log('matrix filter=' + JSON.stringify(cardTitles()));
    if (cardTitles().length !== 1 || !/matrix/i.test(cardTitles().join(' '))) fails.push('matrix filter');
    if (text().includes('Sousou no Frieren')) fails.push('frieren not filtered');
    setInput(search, 'zzz');
    await sleep(400);
    log('zzz no-match=' + text().includes('No matches'));
    if (!text().includes('No matches')) fails.push('no no-match message');
    setInput(search, '');
    await sleep(300);
    const sel = document.querySelector('#sort');
    if (!sel) { log('FAIL no sort select'); return; }
    sel.value = 'year';
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    await sleep(500);
    log('year order=' + JSON.stringify(cardTitles()));
    const yo = cardTitles();
    // Frieren has no parsed year (the file name has none), so Matrix (1999)
    // sorts before it when ordering by year descending.
    if (!(yo.length >= 2 && /matrix/i.test(yo[0] || '') && /frieren/i.test(yo[1] || ''))) fails.push('year order');
    sel.value = 'title';
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    await sleep(400);
    sel.value = 'added';
    sel.dispatchEvent(new Event('change', { bubbles: true }));
    await sleep(400);
    log('added order=' + JSON.stringify(cardTitles()));
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Posters version of the on-screen test: check that a card shows a saved poster.
const UI_POSTERS_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Add folder'));
    }
    const folder = window.__MF_TEST_FOLDER;
    if (folder) {
      const input = document.querySelector('input:not([type]), input[type=text]');
      if (input) { setInput(input, folder); await sleep(200); }
      if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
      await sleep(2500);
    }
    let cards = false;
    for (let i = 0; i < 30 && !cards; i++) {
      await sleep(300);
      cards = document.querySelectorAll('.group').length > 0;
    }
    log('cards=' + document.querySelectorAll('.group').length);
    if (document.querySelectorAll('.group').length < 1) { log('FAIL no cards'); return; }
    const posterImgs = Array.from(document.querySelectorAll('.group img')).filter((e) => (e.getAttribute('src') || '').includes('anilistcdn'));
    log('card poster imgs=' + posterImgs.length);
    for (let i = 0; i < 40 && posterImgs.some((e) => !(e.complete && e.naturalWidth > 0)); i++) await sleep(250);
    log('poster widths=' + posterImgs.map((e) => e.naturalWidth).join(','));
    if (posterImgs.length === 0) fails.push('no poster on card');
    else if (!posterImgs.some((e) => e.complete && e.naturalWidth > 0)) fails.push('poster image did not load');
    const titles = Array.from(document.querySelectorAll('.group')).map((e) => (e.querySelector('.truncate')?.textContent || '').trim());
    log('titles=' + JSON.stringify(titles));
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Checks that a card poster loads from the local artwork folder.
const UI_LOCALART_TEST_SCRIPT: &str = r#"
(async () => {
  const log = (m) => {
    try { window.__TAURI_INTERNALS__.invoke('ui_test_log', { message: String(m) }); }
    catch (e) { console.log('localart ' + m); }
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  try {
    log('start internals=' + !!window.__TAURI_INTERNALS__);
    await sleep(1500);
    log('body=' + (document.body.innerText || '').replace(/\s+/g, ' ').slice(0, 160));
    let img = null;
    for (let i = 0; i < 60 && !img; i++) {
      await sleep(300);
      img = document.querySelector('.group img');
    }
    if (!img) { log('FAIL no card image'); return; }
    for (let i = 0; i < 80; i++) {
      await sleep(250);
      const now = document.querySelector('.group img');
      if (!now) continue;
      if (now.complete && now.naturalWidth > 0) {
        log('src=' + now.getAttribute('src'));
        log('natural=' + now.naturalWidth + 'x' + now.naturalHeight);
        log('DONE');
        return;
      }
    }
    const last = document.querySelector('.group img');
    log('FAIL picture did not load, src=' + (last ? last.getAttribute('src') : 'gone'));
  } catch (e) { log('ERROR ' + (e && e.message ? e.message : e)); }
})();
"#;

/// Checks the player controls and the full-screen auto-hide.
const UI_PLAYERUI_TEST_SCRIPT: &str = r#"
(async () => {
  const log = (m) => {
    try { window.__TAURI_INTERNALS__.invoke('ui_test_log', { message: String(m) }); }
    catch (e) { console.log('playerui ' + m); }
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const bar = () => document.querySelector('.mf-player-bar');
  try {
    for (let i = 0; i < 80 && !bar(); i++) await sleep(250);
    if (!bar()) { log('FAIL no player bar'); return; }
    log('controls=' + document.querySelectorAll('.mf-controls button').length);
    log('play button=' + (document.querySelector('.mf-round-lg') ? 'yes' : 'no'));
    log('speed=' + (document.querySelector('.mf-pill') ? document.querySelector('.mf-pill').textContent : 'none'));
    const fs = Array.from(document.querySelectorAll('button')).find((b) => (b.getAttribute('title') || '').indexOf('Full screen') === 0);
    if (!fs) { log('FAIL no full screen button'); return; }
    fs.click();
    await sleep(4200);
    log('bars while idle=' + (bar() ? 'shown' : 'hidden'));
    log('surface height=' + Math.round(document.querySelector('.mf-video-surface').getBoundingClientRect().height));
    window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true }));
    await sleep(500);
    log('bars after move=' + (bar() ? 'shown' : 'hidden'));
    log('DONE');
  } catch (e) { log('ERROR ' + (e && e.message ? e.message : e)); }
})();
"#;

/// Checks the movies and TV shows pages open as their own sections.
const UI_PAGES_TEST_SCRIPT: &str = r#"
(async () => {
  const log = (m) => {
    try { window.__TAURI_INTERNALS__.invoke('ui_test_log', { message: String(m) }); }
    catch (e) { console.log('pages ' + m); }
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const nav = (label) => Array.from(document.querySelectorAll('button')).find((b) => (b.textContent || '').trim() === label);
  try {
    await sleep(1500);
    const movies = nav('Movies');
    if (!movies) { log('FAIL no Movies nav'); return; }
    movies.click();
    await sleep(1800);
    log('movies heading=' + ((document.body.innerText || '').indexOf('Every movie in your library') >= 0));
    log('movie cards=' + document.querySelectorAll('.mf-card, .group').length);
    const shows = nav('TV Shows');
    if (!shows) { log('FAIL no TV Shows nav'); return; }
    shows.click();
    await sleep(1800);
    log('shows heading=' + ((document.body.innerText || '').indexOf('Every series in your library') >= 0));
    log('shows empty=' + ((document.body.innerText || '').indexOf('No tv shows yet') >= 0));
    log('DONE');
  } catch (e) { log('ERROR ' + (e && e.message ? e.message : e)); }
})();
"#;

/// Opens one video, waits for a second launch to queue another, then closes the
/// player and checks that the queued video starts by itself.
const UI_QUEUE_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args || {});
  const log = (m) => {
    try { inv('ui_test_log', { message: String(m) }); }
    catch (e) { console.log('queue ' + m); }
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  // Polls a check every 250 ms until it returns something truthy.
  const waitFor = async (check, tries) => {
    for (let i = 0; i < tries; i++) {
      const hit = await check();
      if (hit) return hit;
      await sleep(250);
    }
    return null;
  };
  const status = () => inv('player_status').catch(() => null);
  const bar = () => document.querySelector('.mf-player-bar');
  try {
    const first = await waitFor(async () => {
      const s = await status();
      return s && s.path ? s : null;
    }, 180);
    log('player open=' + !!bar());
    log('first path=' + (first && first.path));
    if (!first) { log('FAIL first video did not load'); return; }
    const queued = await waitFor(() => (document.body.innerText || '').indexOf('queued') >= 0, 80);
    log('queued badge=' + !!queued);
    if (!queued) { log('FAIL no queued video arrived'); return; }
    await sleep(1200);
    const close = document.querySelector('button[title="Close player (Esc)"]');
    log('close button=' + !!close);
    if (!close) { log('FAIL no close button'); return; }
    close.click();
    const next = await waitFor(async () => {
      const s = await status();
      return s && s.open && s.path && s.path !== first.path ? s : null;
    }, 80);
    log('next path=' + (next && next.path));
    log('player reopened=' + !!bar());
    log(next ? 'DONE' : 'FAIL queued video did not start');
  } catch (e) { log('ERROR ' + (e && e.message ? e.message : e)); }
})();
"#;

/// Prints the colours the player header really uses.
const UI_PROBE_TEST_SCRIPT: &str = r#"
(async () => {
  const log = (m) => {
    try { window.__TAURI_INTERNALS__.invoke('ui_test_log', { message: String(m) }); }
    catch (e) { console.log('probe ' + m); }
  };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  try {
    for (let i = 0; i < 40 && !document.querySelector('.mf-player-bar'); i++) await sleep(250);
    const head = document.querySelector('.mf-player > div');
    log('head class=' + (head ? head.className : 'none'));
    log('head bg=' + (head ? getComputedStyle(head).backgroundColor : 'none'));
    log('theme=' + document.documentElement.getAttribute('data-theme'));
    log('body bg=' + getComputedStyle(document.body).backgroundColor);
    log('bar bg=' + getComputedStyle(document.querySelector('.mf-player-bar')).backgroundColor);
    log('DONE');
  } catch (e) { log('ERROR ' + (e && e.message ? e.message : e)); }
})();
"#;

/// Shell version of the on-screen test: every route opens, and the theme and
/// accent change the painted colors and persist.
const UI_SHELL_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => e.getAttribute('title') === label) ||
      buttons().find((e) => (e.textContent || '').includes(label));
    if (!b) return false;
    b.click();
    return true;
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Library'));
    }
    const labels = ['Home', 'Library', 'Recently Watched', 'My List', 'Recap', 'Settings'];
    const missing = labels.filter((l) => !buttons().some((b) => b.getAttribute('title') === l));
    log('sidebar=' + labels.join('|'));
    log('hash first=' + window.location.hash);
    if (missing.length) fails.push('missing nav: ' + missing.join(','));
    for (const label of labels) {
      if (!nav(label)) { fails.push('no nav ' + label); continue; }
      await sleep(500);
      log(label + ' hash=' + window.location.hash + ' title=' + (document.querySelector('h1')?.textContent || ''));
      if (!window.location.hash.includes(label.toLowerCase().split(' ')[0])) {
        log('note: hash for ' + label + ' is ' + window.location.hash);
      }
    }
    if (!nav('Settings')) { log('FAIL no Settings'); return; }
    await sleep(600);
    const before = getComputedStyle(document.body).backgroundColor;
    const themeSelect = document.querySelector('select[title="Theme"]');
    if (!themeSelect) { log('FAIL no theme select'); return; }
    const setter = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value').set;
    setter.call(themeSelect, 'light');
    themeSelect.dispatchEvent(new Event('change', { bubbles: true }));
    await sleep(900);
    const after = getComputedStyle(document.body).backgroundColor;
    const attr = document.documentElement.dataset.theme;
    log('theme before=' + before + ' after=' + after + ' attr=' + attr);
    if (attr !== 'light') fails.push('theme attr not light');
    if (before === after) fails.push('background did not change');
    const accentBtns = buttons().filter((b) => (b.getAttribute('title') || '').startsWith('Accent'));
    const accentBtn = accentBtns[1] || accentBtns[0];
    if (accentBtn) {
      accentBtn.click();
      await sleep(700);
    } else {
      fails.push('no accent button');
    }
    const accent = getComputedStyle(document.documentElement).getPropertyValue('--mf-accent').trim();
    const stored = await inv('appearance_get').catch((e) => 'ERR');
    log('accent=' + accent + ' stored=' + JSON.stringify(stored));
    if (!accent || accent !== '#a78bfa') fails.push('accent did not change');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Backup and restore on-screen test.
const UI_BACKUP_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => e.getAttribute('title') === label);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const setBackupPath = async () => {
    if (!nav('Settings')) return false;
    await sleep(900);
    const input = document.querySelector('input[title="Backup path"]');
    if (!input) return false;
    setInput(input, window.__MF_BACKUP_PATH);
    await sleep(200);
    return true;
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 120 && !ready; i++) {
      await sleep(250);
      ready = nav('Library');
    }
    if (!ready) { log('FAIL no Library nav'); return; }
    await sleep(1200);
    const folder = window.__MF_TEST_FOLDER;
    const pathInput = document.querySelector('input:not([type]), input[type=text]');
    if (pathInput && folder) { setInput(pathInput, folder); await sleep(200); }
    let scanned = false;
    for (let i = 0; i < 20 && !scanned; i++) { scanned = click('Scan folder'); await sleep(300); }
    if (!scanned) { log('FAIL no Scan folder'); return; }
    await sleep(2500);
    const card = Array.from(document.querySelectorAll('.group')).find((c) => (c.textContent || '').includes('Frieren'));
    if (!card) { log('FAIL no Frieren card'); return; }
    card.querySelector('button').click();
    for (let i = 0; i < 60; i++) {
      await sleep(300);
      const s = await inv('player_status').catch(() => null);
      if (s && s.position > 1.6) break;
    }
    if (!click('Close')) { log('FAIL no player Close'); return; }
    await sleep(1200);
    const before = await inv('history_list').catch(() => []);
    log('history before=' + before.length);
    if (before.length < 1) { log('FAIL no history was recorded'); return; }

    if (!(await setBackupPath())) { log('FAIL no backup path field'); return; }
    log('backup path=' + window.__MF_BACKUP_PATH);
    if (!click('Save backup')) { log('FAIL no Save backup'); return; }
    let saved = false;
    for (let i = 0; i < 30 && !saved; i++) {
      await sleep(300);
      saved = text().includes('Backup saved');
    }
    log('saved text=' + (text().match(/Backup saved[^.]*\./) || ['none'])[0]);
    if (!saved) fails.push('backup was not saved');

    // Change the data: drop every history row.
    for (const row of before) {
      await inv('history_remove', { sessionId: row.id }).catch(() => {});
    }
    const emptied = await inv('history_list').catch(() => []);
    log('history after removal=' + emptied.length);
    if (emptied.length !== 0) fails.push('history was not cleared before the restore');

    if (!(await setBackupPath())) { log('FAIL no backup path field 2'); return; }
    if (!click('Restore backup')) { log('FAIL no Restore backup'); return; }
    let restored = false;
    for (let i = 0; i < 40 && !restored; i++) {
      await sleep(300);
      restored = text().includes('Restored');
    }
    log('restore text=' + (text().match(/Restored[^.]*\./) || ['none'])[0]);
    if (!restored) fails.push('restore did not report success');
    const after = await inv('history_list').catch(() => []);
    log('history after restore=' + after.length);
    if (after.length !== before.length) fails.push('restored history does not match');
    if (!nav('Recently Watched')) { log('FAIL no history nav'); return; }
    await sleep(1200);
    log('history page=' + text().slice(-140));
    if (!text().includes('Frieren')) fails.push('the history page has no restored row');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// First-run wizard on-screen test.
const UI_WIZARD_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const clickWait = async (text, tries = 20) => {
    for (let i = 0; i < tries; i++) {
      if (click(text)) return true;
      await sleep(300);
    }
    return false;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setByTitle = (title, value, tag = 'input') => {
    const el = document.querySelector(tag + '[title="' + title + '"]');
    if (!el) return false;
    const proto = tag === 'select' ? window.HTMLSelectElement.prototype : window.HTMLInputElement.prototype;
    const setter = Object.getOwnPropertyDescriptor(proto, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event(tag === 'select' ? 'change' : 'input', { bubbles: true }));
    return true;
  };
  const fails = [];
  try {
    let welcome = false;
    for (let i = 0; i < 80 && !welcome; i++) {
      await sleep(250);
      welcome = text().includes('Welcome to MoonFros Player');
    }
    if (!welcome) { log('FAIL no welcome step on a fresh data dir'); return; }
    log('welcome=' + text().slice(-120));
    if (!setByTitle('Profile name', 'Sam')) { log('FAIL no profile name field'); return; }
    await sleep(200);
    if (!(await clickWait('Next'))) { log('FAIL no Next'); return; }
    await sleep(700);
    if (!text().includes('Add your first folder')) { log('FAIL no folder step'); return; }
    if (!setByTitle('Folder path', window.__MF_TEST_FOLDER)) { log('FAIL no folder field'); return; }
    await sleep(200);
    if (!(await clickWait('Scan folder'))) { log('FAIL no Scan folder'); return; }
    let scanned = false;
    for (let i = 0; i < 60 && !scanned; i++) {
      await sleep(400);
      scanned = text().includes('Scanned') || text().includes('TMDB');
    }
    log('after scan=' + text().slice(-160));
    if (!scanned) fails.push('scan did not finish in the wizard');
    if (!text().includes('TMDB key')) fails.push('did not advance to the key step');
    if (!(await clickWait('Skip for now'))) { log('FAIL no Skip for now'); return; }
    await sleep(600);
    if (!text().includes('You are ready')) fails.push('no finish step');
    log('summary=' + text().slice(-200));
    if (!text().includes('Profile: Sam')) fails.push('wizard summary has the wrong profile');
    if (!text().includes('Scanned')) fails.push('wizard summary has no scan result');
    if (!(await clickWait('Finish'))) { log('FAIL no Finish'); return; }
    await sleep(2500);
    const page = text();
    log('after finish=' + page.slice(-200));
    if (page.includes('Welcome to MoonFros Player')) fails.push('wizard did not close');
    if (!page.includes('Frieren')) fails.push('library is empty after the wizard scan');
    const profiles = await inv('profiles_list').catch(() => []);
    const status = await inv('onboarding_status').catch(() => null);
    log('profiles=' + JSON.stringify(profiles));
    log('onboarding=' + JSON.stringify(status));
    if (!profiles.some((p) => p.name === 'Sam')) fails.push('profile was not renamed');
    if (!status || !status.complete) fails.push('onboarding was not marked done');
    const picker = document.querySelector('select[title="Profile"]');
    const pickerText = picker ? picker.textContent.replace(/\s+/g, ' ').trim() : 'none';
    log('profile picker=' + pickerText);
    if (!pickerText.includes('Sam')) fails.push('profile picker still shows the old name');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Second launch on-screen test: the wizard must not reappear.
const UI_WIZARD_KEEP_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  try {
    await sleep(3500);
    const page = text();
    log('second launch=' + page.slice(-180));
    if (page.includes('Welcome to MoonFros Player')) { log('FAIL the wizard came back'); return; }
    if (!page.includes('Frieren')) { log('FAIL the library is empty on the second launch'); return; }
    const status = await inv('onboarding_status').catch(() => null);
    if (!status || !status.complete) { log('FAIL onboarding was not saved'); return; }
    log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Empty pages on-screen test.
const UI_EMPTY_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const clickWait = async (text, tries = 20) => {
    for (let i = 0; i < tries; i++) {
      if (click(text)) return true;
      await sleep(300);
    }
    return false;
  };
  const nav = (label) => {
    const b = buttons().find((e) => e.getAttribute('title') === label);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const fails = [];
  try {
    let welcome = false;
    for (let i = 0; i < 80 && !welcome; i++) {
      await sleep(250);
      welcome = text().includes('Welcome to MoonFros Player');
    }
    if (!welcome) { log('FAIL no welcome step'); return; }
    if (!(await clickWait('Next'))) { log('FAIL no Next'); return; }
    await sleep(500);
    if (!(await clickWait('Skip for now'))) { log('FAIL no folder skip'); return; }
    await sleep(500);
    if (!(await clickWait('Skip for now'))) { log('FAIL no key skip'); return; }
    await sleep(500);
    if (!(await clickWait('Finish'))) { log('FAIL no Finish'); return; }
    await sleep(2000);
    log('library empty=' + text().slice(-160));
    if (!text().includes('No files in the library yet.')) fails.push('library empty text is missing');
    if (!text().includes('Open Settings')) fails.push('library has no Open Settings button');
    if (!(await clickWait('Open Settings'))) fails.push('Open Settings did not respond');
    await sleep(1000);
    if (!text().includes('Settings')) fails.push('did not open Settings');
    if (!nav('Home')) { log('FAIL no Home nav'); return; }
    await sleep(1000);
    log('home empty=' + text().slice(-140));
    if (!text().includes('Your library is empty.')) fails.push('home empty text is missing');
    if (!text().includes('Open Settings')) fails.push('home has no Open Settings button');
    if (!nav('Recently Watched')) { log('FAIL no history nav'); return; }
    await sleep(900);
    if (!text().includes('No watch history for this profile yet.')) fails.push('history empty text is missing');
    if (!text().includes('Open Library')) fails.push('history has no Open Library button');
    if (!nav('My List')) { log('FAIL no list nav'); return; }
    await sleep(900);
    if (!text().includes('Nothing saved yet.')) fails.push('my list empty text is missing');
    if (!text().includes('Add to my list')) fails.push('my list does not say the next action');
    if (!nav('Recap')) { log('FAIL no recap nav'); return; }
    await sleep(900);
    if (!text().includes('No watch sessions for this profile yet.')) fails.push('recap empty text is missing');
    if (!text().includes('Watch time appears here') && !text().includes('Watch something from the Library')) fails.push('recap does not say the next action');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// P7 on-screen test: chapter skips, track memory, next episode and badges.
const UI_P7_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => e.getAttribute('title') === label);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 120 && !ready; i++) {
      await sleep(250);
      ready = nav('Library');
    }
    if (!ready) { log('FAIL no Library nav'); return; }
    await sleep(1200);
    const folder = window.__MF_TEST_FOLDER;
    const input = document.querySelector('input:not([type]), input[type=text]');
    if (input && folder) { setInput(input, folder); await sleep(200); }
    let scanned = false;
    for (let i = 0; i < 20 && !scanned; i++) { scanned = click('Scan folder'); await sleep(300); }
    if (!scanned) { log('FAIL no Scan folder'); return; }
    await sleep(3000);
    const page = text();
    log('badges=' + ((page.match(/1080p/g) || []).length) + ' cards');
    if (!page.includes('1080p')) fails.push('no quality badge on the cards');
    const first = Array.from(document.querySelectorAll('.group')).find((c) => (c.getAttribute('title') || '').includes('- 01'));
    if (!first) { log('FAIL no episode 01 card'); return; }
    first.querySelector('button').click();
    let st = null;
    for (let i = 0; i < 60; i++) {
      await sleep(300);
      st = await inv('player_status').catch(() => null);
      if (st && st.duration > 1) break;
    }
    if (!st) { log('FAIL no player status'); return; }
    log('open: intro=' + JSON.stringify(st.intro) + ' credits=' + JSON.stringify(st.credits));
    log('open: quality=' + JSON.stringify(st.quality) + ' audio=' + JSON.stringify(st.audio.map((t) => t.lang + (t.selected ? '*' : ''))));
    if (!st.intro) fails.push('no intro chapter found');
    if (!st.credits) fails.push('no credits chapter found');
    if (st.audio.length !== 2) fails.push('expected 2 audio tracks');
    if (!st.quality.includes('1080p')) fails.push('player has no 1080p badge');
    let skipped = false;
    for (let i = 0; i < 20 && !skipped; i++) { skipped = click('Skip Intro'); await sleep(300); }
    if (!skipped) fails.push('no Skip Intro button');
    await sleep(900);
    st = await inv('player_status');
    log('after skip intro position=' + st.position.toFixed(2) + ' intro ends at ' + (st.intro ? st.intro.end : '?'));
    if (skipped && st.position < 1.7) fails.push('skip intro did not move past 2s');

    // Switch to the Japanese track, which the app should remember for this show.
    const audio = document.querySelector('select[title="Audio track"]');
    if (!audio) fails.push('no audio picker');
    else {
      const jpn = Array.from(audio.options).find((o) => o.textContent.toUpperCase().startsWith('JPN'));
      if (!jpn) fails.push('no JPN audio option');
      else {
        const setter = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value').set;
        setter.call(audio, jpn.value);
        audio.dispatchEvent(new Event('change', { bubbles: true }));
        await sleep(900);
        st = await inv('player_status');
        const sel = st.audio.find((t) => t.selected) || {};
        log('selected audio=' + sel.lang);
        if (sel.lang !== 'jpn') fails.push('audio switch did not take');
      }
    }

    let overlay = '';
    for (let i = 0; i < 40; i++) {
      await sleep(400);
      if (text().includes('Up next')) { overlay = text(); break; }
    }
    log('overlay=' + overlay.slice(-220));
    if (!overlay) fails.push('no next episode overlay after the file ended');
    if (overlay && !overlay.includes('Watch credits')) fails.push('overlay has no Watch credits');
    if (overlay && !overlay.includes('Cancel')) fails.push('overlay has no Cancel');
    if (!click('Play next')) fails.push('no Play next button');
    await sleep(2500);
    st = await inv('player_status');
    log('next file=' + st.path);
    if (!st.path.includes('- 02')) fails.push('the next episode did not open');
    const selLang = (st.audio.find((t) => t.selected) || {}).lang;
    log('memory audio on next file=' + selLang);
    if (selLang !== 'jpn') fails.push('track memory was not applied to the next episode');
    if (!click('Close')) fails.push('no Close button');
    await sleep(800);
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// P6 on-screen test: Recap month and year totals match the sessions in the DB.
const UI_P6_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => e.getAttribute('title') === label);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const fails = [];
  const playOnce = async (label) => {
    if (!nav('Library')) return 'no Library nav';
    await sleep(800);
    const card = Array.from(document.querySelectorAll('.group')).find((c) => (c.textContent || '').includes('Frieren'));
    if (!card) return 'no Frieren card';
    card.querySelector('button').click();
    let pos = 0;
    for (let i = 0; i < 60; i++) {
      await sleep(300);
      const s = await inv('player_status').catch(() => null);
      pos = s && s.position ? s.position : 0;
      if (pos > 1.6) break;
    }
    log(label + ' played to ' + pos.toFixed(2));
    if (!click('Close')) return 'no player Close';
    await sleep(1200);
    return null;
  };
  try {
    let ready = false;
    for (let i = 0; i < 120 && !ready; i++) {
      await sleep(250);
      ready = nav('Library');
    }
    if (!ready) { log('FAIL no Library nav'); return; }
    await sleep(1200);
    const folder = window.__MF_TEST_FOLDER;
    const input = document.querySelector('input:not([type]), input[type=text]');
    if (input && folder) { setInput(input, folder); await sleep(200); }
    let scanned = false;
    for (let i = 0; i < 20 && !scanned; i++) { scanned = click('Scan folder'); await sleep(300); }
    if (!scanned) { log('FAIL no Scan folder'); return; }
    await sleep(2500);
    let err = await playOnce('first');
    if (err) { log('FAIL ' + err); return; }
    err = await playOnce('second');
    if (err) { log('FAIL ' + err); return; }
    const history = await inv('history_list').catch(() => []);
    const sum = history.reduce((a, r) => a + Math.max(0, r.seconds), 0);
    const recap = await inv('recap_get').catch(() => null);
    log('history sessions=' + history.length + ' seconds=' + sum);
    log('recap=' + JSON.stringify(recap));
    if (!recap) { log('FAIL no recap from the backend'); return; }
    if (recap.total_sessions !== history.length) fails.push('session count differs from history');
    if (recap.total_seconds !== sum) fails.push('seconds differ from history');
    if (recap.months.reduce((a, b) => a + b.seconds, 0) !== sum) fails.push('months do not add up');
    if (recap.years.reduce((a, b) => a + b.seconds, 0) !== sum) fails.push('years do not add up');
    if (!nav('Recap')) { log('FAIL no Recap nav'); return; }
    await sleep(1400);
    const page = text();
    log('recap page=' + page.slice(-420));
    if (!page.includes('By year')) fails.push('no year section');
    if (!page.includes('By month')) fails.push('no month section');
    if (!page.includes('total watch time')) fails.push('no total watch time pill');
    if (!page.includes(history.length + ' sessions')) fails.push('page session count is wrong');
    const months = ['January','February','March','April','May','June','July','August','September','October','November','December'];
    const now = new Date();
    const monthName = months[now.getMonth()] + ' ' + now.getFullYear();
    if (!page.includes(monthName)) fails.push('no month row for ' + monthName);
    if (!page.includes(String(now.getFullYear()))) fails.push('no year row');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// P5 on-screen test: grouped history, My List and per-profile ratings.
const UI_P5_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => e.getAttribute('title') === label);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Library'));
    }
    if (!nav('Library')) { log('FAIL no Library nav'); return; }
    await sleep(900);
    const folder = window.__MF_TEST_FOLDER;
    const input = document.querySelector('input:not([type]), input[type=text]');
    if (input && folder) { setInput(input, folder); await sleep(200); }
    if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
    await sleep(2500);
    const card = Array.from(document.querySelectorAll('.group')).find((c) => (c.textContent || '').includes('Frieren'));
    if (!card) { log('FAIL no Frieren card'); return; }
    card.querySelector('button').click();
    let pos = 0;
    for (let i = 0; i < 60; i++) {
      await sleep(300);
      const s = await inv('player_status').catch(() => null);
      pos = s && s.position ? s.position : 0;
      if (pos > 1.8) break;
    }
    log('played to ' + pos.toFixed(2));
    if (!click('Close')) { log('FAIL no player Close'); return; }
    await sleep(1500);
    if (!nav('Recently Watched')) { log('FAIL no history nav'); return; }
    await sleep(1200);
    log('history text=' + text().slice(-260));
    if (!text().includes('Today')) fails.push('no Today group');
    if (!text().includes('Frieren')) fails.push('no history row');
    if (!click('Remove')) { log('FAIL no history Remove'); return; }
    await sleep(1200);
    log('history after remove=' + text().slice(-120));
    if (!text().includes('No watch history')) fails.push('history row was not removed');
    if (!nav('Library')) { log('FAIL no Library nav 2'); return; }
    await sleep(900);
    const frieren = Array.from(document.querySelectorAll('.group')).find((c) => (c.textContent || '').includes('Frieren'));
    const info = frieren && Array.from(frieren.querySelectorAll('button')).find((b) => (b.textContent || '').trim() === 'Info');
    if (!info) { log('FAIL no Info button'); return; }
    info.click();
    await sleep(900);
    if (!click('Add to my list')) fails.push('no Add to my list');
    await sleep(1200);
    log('list button now=' + (text().includes('In my list') ? 'In my list' : 'missing'));
    if (!text().includes('In my list')) fails.push('item was not added to the list');
    const up = buttons().find((b) => b.getAttribute('title') === 'Thumbs up');
    if (!up) fails.push('no thumbs up in the info panel');
    else { up.click(); await sleep(1000); }
    const list = await inv('my_list_get').catch(() => []);
    log('server list=' + JSON.stringify(list).slice(0, 200));
    if (!Array.isArray(list) || list.length !== 1) fails.push('server list is not 1 item');
    else if (list[0].rating !== 1) fails.push('rating was not saved');
    if (!click('Close')) fails.push('no Close in the info panel');
    await sleep(600);
    if (!nav('My List')) { log('FAIL no My List nav'); return; }
    await sleep(1200);
    log('my list text=' + text().slice(-200));
    if (!text().includes('Frieren')) fails.push('My List does not show the item');
    if (!click('New profile')) fails.push('no New profile');
    await sleep(1600);
    log('my list on new profile=' + text().slice(-100));
    if (text().includes('Frieren')) fails.push('My List leaked into the new profile');
    const sel = document.querySelector('select[title="Profile"]');
    if (sel) {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value').set;
      setter.call(sel, sel.options[0].value);
      sel.dispatchEvent(new Event('change', { bubbles: true }));
    }
    await sleep(1500);
    log('my list back=' + text().slice(-100));
    if (!text().includes('Frieren')) fails.push('My List missing after switching back');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Home page version of the on-screen test: hero slides, rows and the settings key.
const UI_HOME_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => e.getAttribute('title') === label);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Library'));
    }
    if (!nav('Library')) { log('FAIL no Library nav'); return; }
    await sleep(900);
    const folder = window.__MF_TEST_FOLDER;
    const input = document.querySelector('input:not([type]), input[type=text]');
    if (input && folder) { setInput(input, folder); await sleep(200); }
    if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
    await sleep(2500);
    if (!nav('Home')) { log('FAIL no Home nav'); return; }
    await sleep(1500);
    const hero = document.querySelector('section[title="Hero"]');
    log('hero=' + (hero ? hero.innerText.replace(/\s+/g, ' ').slice(0, 160) : 'none'));
    if (!hero) fails.push('no hero');
    const slideBtns = buttons().filter((b) => (b.getAttribute('title') || '').startsWith('Slide '));
    log('slides=' + slideBtns.length);
    if (slideBtns.length < 2) fails.push('fewer than 2 slides');
    if (slideBtns[1]) {
      slideBtns[1].click();
      await sleep(600);
      const hero2 = document.querySelector('section[title="Hero"]');
      const t2 = hero2 ? hero2.innerText.replace(/\s+/g, ' ') : '';
      log('hero after slide 2=' + t2.slice(0, 120));
      if (!/pick 2 of/i.test(t2)) fails.push('slide 2 did not show');
    }
    if (!click('Play')) { log('FAIL no hero Play'); return; }
    await sleep(2500);
    const st = await inv('player_status').catch(() => null);
    log('player open=' + (st && st.open) + ' title=' + (st && st.title));
    if (!st || !st.open) fails.push('hero Play did not open the player');
    if (!click('Close')) { log('FAIL no player Close'); return; }
    await sleep(2000);
    log('rows=' + ['Continue watching', 'Recently added', 'Movies', 'Episodes'].filter((h) => text().includes(h)).join('|'));
    if (!text().includes('Recently added')) fails.push('no Recently added row');
    if (!text().includes('Movies')) fails.push('no Movies row');
    if (!nav('Settings')) { log('FAIL no Settings nav'); return; }
    await sleep(900);
    const keyInput = document.querySelector('input[title="TMDB key"]');
    log('settings key field=' + !!keyInput);
    if (!keyInput) fails.push('no API key field in Settings');
    if (keyInput) {
      setInput(keyInput, 'test-key-456');
      await sleep(300);
      if (!click('Save key')) fails.push('no Save key button');
      await sleep(1200);
      log('settings text=' + text().slice(-160));
      const status = await inv('metadata_status').catch(() => null);
      log('key saved=' + (status && status.tmdb_key_set));
      if (!status || !status.tmdb_key_set) fails.push('key was not saved');
    }
    if (!nav('Library')) { log('FAIL no Library nav 2'); return; }
    await sleep(800);
    log('library has key banner=' + text().includes('TMDB API key'));
    if (text().includes('TMDB API key')) fails.push('key form still on the Library page');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Library page version of the on-screen test: tabs, filters and folder tools.
const UI_P3_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const clickTitle = (text) => {
    const b = buttons().find((e) => (e.getAttribute('title') || '').startsWith(text));
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const setSelect = (title, value) => {
    const el = document.querySelector(`select[title="${title}"]`);
    if (!el) return false;
    const setter = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  };
  const cards = () => document.querySelectorAll('.group').length;
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Add folder'));
    }
    const folder = window.__MF_TEST_FOLDER;
    if (folder) {
      const input = document.querySelector('input:not([type]), input[type=text]');
      if (input) { setInput(input, folder); await sleep(200); }
      if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
      await sleep(2500);
    }
    let seen = 0;
    for (let i = 0; i < 30 && !seen; i++) {
      await sleep(300);
      seen = cards();
    }
    log('cards after scan=' + seen);
    if (seen !== 2) fails.push('expected 2 cards, got ' + seen);
    log('tabs=' + buttons().filter((b) => (b.getAttribute('title') || '').startsWith('Tab ')).map((b) => b.textContent.trim()).join('|'));
    if (!clickTitle('Tab Movies')) fails.push('no Movies tab');
    await sleep(600);
    log('movies cards=' + cards());
    if (cards() !== 1) fails.push('Movies tab shows ' + cards());
    if (!clickTitle('Tab Anime')) fails.push('no Anime tab');
    await sleep(600);
    log('anime cards=' + cards() + ' text=' + text().slice(-180));
    if (cards() !== 1) fails.push('Anime tab shows ' + cards());
    if (!clickTitle('Tab Needs review')) fails.push('no review tab');
    await sleep(500);
    log('review cards=' + cards());
    if (!clickTitle('Tab All')) fails.push('no All tab');
    await sleep(500);
    if (!setSelect('Resolution filter', '2160p')) fails.push('no resolution filter');
    await sleep(700);
    log('4k filter cards=' + cards() + ' shown line=' + (text().match(/[0-9]+ shown/) || ['none'])[0]);
    if (cards() !== 0) fails.push('4K filter should hide all cards');
    setSelect('Resolution filter', 'all');
    await sleep(600);
    if (!setSelect('Watched filter', 'unwatched')) fails.push('no watched filter');
    await sleep(600);
    log('unwatched cards=' + cards());
    setSelect('Watched filter', 'all');
    await sleep(500);
    if (!click('Remove')) { log('FAIL no Remove button'); return; }
    await sleep(400);
    if (!click('Cancel')) fails.push('no Cancel after Remove');
    await sleep(400);
    if (cards() < 1) fails.push('Cancel removed the cards');
    log('cards after cancel=' + cards());
    if (!click('Remove')) { log('FAIL no Remove button 2'); return; }
    await sleep(300);
    if (!click('Confirm remove')) { log('FAIL no Confirm remove'); return; }
    await sleep(1500);
    log('folders after remove=' + (text().includes('Manage folders') ? 'panel' : 'none') + ' cards=' + cards());
    if (cards() !== 0) fails.push('folder remove left ' + cards() + ' cards');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Profiles version of the on-screen test: play as one profile, add a second
/// profile and check that its progress is separate.
const UI_PROFILES_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const setSelect = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  const fails = [];
  try {
    let ready = false;
    for (let i = 0; i < 40 && !ready; i++) {
      await sleep(250);
      ready = buttons().some((b) => (b.textContent || '').includes('Add folder'));
    }
    const folder = window.__MF_TEST_FOLDER;
    if (folder) {
      const input = document.querySelector('input:not([type]), input[type=text]');
      if (input) { setInput(input, folder); await sleep(200); }
      if (!click('Scan folder')) { log('FAIL no Scan folder'); return; }
      await sleep(2500);
    }
    let cards = false;
    for (let i = 0; i < 30 && !cards; i++) {
      await sleep(300);
      cards = document.querySelectorAll('.group').length > 0;
    }
    log('cards=' + document.querySelectorAll('.group').length);
    if (!cards) { log('FAIL no cards'); return; }
    const sel = document.querySelector('select');
    log('profiles=' + (sel ? Array.from(sel.options).map((o) => o.textContent).join('|') : 'none'));
    const card = Array.from(document.querySelectorAll('.group')).find((c) => (c.textContent || '').includes('Frieren'));
    if (!card) { log('FAIL no Frieren card'); return; }
    card.querySelector('button').click();
    let pos = 0;
    for (let i = 0; i < 60; i++) {
      await sleep(300);
      const s = await inv('player_status').catch(() => null);
      pos = s && s.position ? s.position : 0;
      if (pos > 1.8) break;
    }
    log('played to ' + pos.toFixed(2) + 's');
    if (pos < 1.8) { log('FAIL the player did not play'); return; }
    if (!click('Close')) { log('FAIL no player Close'); return; }
    await sleep(1800);
    const resume = /resume/i.test(text());
    log('resume on profile 1=' + resume);
    if (!resume) fails.push('no resume after playing');
    if (!click('New profile')) { log('FAIL no New profile'); return; }
    await sleep(2200);
    const sel2 = document.querySelector('select');
    log('profiles now=' + (sel2 ? Array.from(sel2.options).map((o) => o.textContent).join('|') : 'none'));
    const leaked = /resume/i.test(text());
    log('resume on new profile=' + leaked);
    if (leaked) fails.push('progress leaked into the new profile');
    if (sel2) setSelect(sel2, sel2.options[0].value);
    await sleep(2200);
    const back = /resume/i.test(text());
    log('resume back on profile 1=' + back);
    if (!back) fails.push('progress missing after switching back');
    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// Debug-only on-screen test: injects `UI_TEST_SCRIPT` and waits for it to exit
/// the app. The script clicks the real React buttons, so it exercises the same
/// On-screen test for the details upgrade: discovery rows, smart filters,
/// details page, player bookmarks and subtitle look, Settings panels and Recap.
const UI_UPGRADE_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const clickTitle = (prefix) => {
    const b = buttons().find((e) => (e.getAttribute('title') || '').startsWith(prefix));
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => {
      const t = (e.getAttribute('title') || '').trim();
      const x = (e.textContent || '').trim();
      return t === label || x === label || x.startsWith(label);
    });
    if (!b) return false;
    b.click();
    return true;
  };
  const text = () => (document.body.innerText || '').replace(/\s+/g, ' ');
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const setSelect = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLSelectElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  const fails = [];
  try {
    // 1. Scan the test folder from the Library page.
    let onLibrary = false;
    for (let i = 0; i < 240 && !onLibrary; i++) {
      await sleep(500);
      const b = buttons().find((e) => e.getAttribute('title') === 'Library');
      if (b) {
        b.click();
        await sleep(400);
        onLibrary = !!document.querySelector('input[placeholder^="Folder path"]');
      }
    }
    const folder = window.__MF_TEST_FOLDER;
    const input = document.querySelector('input[placeholder^="Folder path"]');
    log('scan form: hash=' + location.hash + ' input=' + !!input + ' text=' + text().slice(0, 140));
    if (!input) { log('FAIL no folder field on the Library page'); return; }
    if (folder) { setInput(input, folder); await sleep(200); }
    let scanned = false;
    for (let i = 0; i < 15 && !scanned; i++) {
      scanned = click('Scan folder');
      await sleep(350);
    }
    if (!scanned) { log('FAIL no Scan folder'); return; }
    await sleep(3500);

    // 2. Seed details without the network and give one title progress.
    const seeded = await inv('uitest_seed_details').catch((e) => 'ERR ' + e);
    log('seeded details=' + seeded);
    if (typeof seeded !== 'number' || seeded < 1) fails.push('seed details failed: ' + seeded);
    const view = await inv('library_overview');
    log('entries=' + view.entries.length + ' with details=' + view.entries.filter((e) => e.details).length);
    if (!view.entries.some((e) => e.details)) fails.push('overview carries no details');
    const matrix = view.entries.find((e) => /matrix/i.test(e.meta_title || e.title));
    if (!matrix) { log('FAIL no Matrix entry in ' + JSON.stringify(view.entries.map((e) => e.title))); return; }
    const reloaded = view.entries.find((e) => /reloaded/i.test(e.meta_title || e.title));
    if (!reloaded) { log('FAIL no Matrix Reloaded entry in ' + JSON.stringify(view.entries.map((e) => e.title))); return; }
    const okA = await inv('progress_save', { path: matrix.path, position: 10000, duration: 40000 }).catch((e) => 'ERR ' + e);
    const okB = await inv('progress_save', { path: reloaded.path, position: 39000, duration: 40000 }).catch((e) => 'ERR ' + e);
    log('progress saved: matrix=' + okA + ' reloaded=' + okB);
    if (okA !== true || okB !== true) fails.push('progress_save failed');
    const sid = await inv('history_start', { path: matrix.path }).catch(() => null);
    if (sid) await inv('history_end', { sessionId: sid, position: 5000 }).catch(() => {});

    // 3. Home discovery rows.
    if (!nav('Home')) fails.push('no Home nav');
    await sleep(2500);
    const home = text();
    log('home rows=' + ['Because you watched', 'Hidden gems', 'Top rated', 'Watch again', 'Anime corner', 'Recently added'].filter((h) => home.includes(h)).join('|'));
    if (!home.includes('Because you watched The Matrix')) fails.push('no explained Because you watched row');
    if (!home.includes('Shared genres')) fails.push('recommended cards show no reason');
    if (!home.includes('Top rated')) fails.push('no Top rated row');
    if (!home.includes('Watch again')) fails.push('no Watch again row');

    // 4. Movies page with smart filters.
    if (!nav('Movies')) fails.push('no Movies nav');
    await sleep(1500);
    const shown = () => { const m = text().match(/(\d+) shown/); return m ? m[1] : '?'; };
    log('movies before filters=' + shown());
    if (shown() !== '2') fails.push('expected 2 movies before filters');
    const genreSel = document.querySelector('select[title="Filter by genre"]');
    if (!genreSel) fails.push('no genre filter');
    else {
      const opt = Array.from(genreSel.options).find((o) => /Science Fiction/i.test(o.textContent || ''));
      if (!opt) fails.push('genre options have no seeded genre');
      else {
        setSelect(genreSel, opt.value);
        await sleep(500);
        if (shown() !== '2') fails.push('genre filter gave ' + shown() + ' instead of 2');
      }
    }
    const decadeSel = document.querySelector('select[title="Filter by release decade"]');
    if (!decadeSel) fails.push('no decade filter');
    else {
      const opt = Array.from(decadeSel.options).find((o) => (o.textContent || '').trim() === '1990s');
      if (!opt) fails.push('no 1990s decade option');
      else {
        setSelect(decadeSel, opt.value);
        await sleep(500);
        log('after genre+decade=' + shown() + ' shown');
        if (shown() !== '1') fails.push('decade filter did not narrow to 1 movie');
      }
    }
    const ratingSel = document.querySelector('select[title="Filter by rating"]');
    if (!ratingSel) fails.push('no rating filter');
    else { setSelect(ratingSel, '8'); await sleep(400); }
    if (shown() !== '1') fails.push('rating filter changed the 1 shown result');
    if (!click('Clear filters')) fails.push('no Clear filters button');
    await sleep(500);
    log('after clear filters=' + shown());
    if (shown() !== '2') fails.push('Clear filters did not restore both movies');

    // 5. Movie details page.
    if (!click('Details')) fails.push('no Details button on a movie card');
    await sleep(1800);
    const detail = text();
    log('details page=' + ['Movie', 'Cast:', 'Director:', 'More like this', 'Play movie', 'Resume'].filter((h) => detail.includes(h)).join('|'));
    if (!detail.includes('Cast:')) fails.push('details page has no cast');
    if (!detail.includes('More like this')) fails.push('details page has no similar titles');
    if (!click('Back')) fails.push('no Back from details');
    let backOk = false;
    let card = null;
    for (let i = 0; i < 60 && !backOk; i++) {
      await sleep(250);
      const cards = Array.from(document.querySelectorAll('.mf-card'));
      card = cards.find((c) => c.getAttribute('title') === matrix.path) || null;
      backOk = !!card && !text().includes('More like this');
    }
    if (!backOk || !card) { log('FAIL did not return to the movies grid; page=' + text().slice(0, 160)); return; }

    // 6. Player: bookmarks and subtitle look.
    const cardBtn = card.querySelector('button[title="Play now"]') || card.querySelector('button');
    if (!cardBtn) { log('FAIL no movie card button'); return; }
    cardBtn.click();
    let st = null;
    for (let i = 0; i < 150; i++) {
      await sleep(400);
      st = await inv('player_status').catch(() => null);
      if (st && st.open && st.duration > 1) break;
    }
    if (!st || !st.open) {
      log('FAIL player did not open; status=' + JSON.stringify(st && { open: st.open, duration: st.duration }) + ' page=' + text().slice(0, 220));
      return;
    }
    for (let i = 0; i < 60 && !(st && st.duration > 1); i++) {
      await sleep(400);
      st = await inv('player_status').catch(() => null);
    }
    if (!st || !(st.duration > 1)) {
      log('FAIL player opened but never reported a duration; page=' + text().slice(0, 220));
      return;
    }
    log('player open title=' + st.title + ' dur=' + (st.duration || 0).toFixed(1));
    if (!text().includes('Fix video')) fails.push('player has no Fix video reminder');
    if (!clickTitle('Picture, subtitle')) fails.push('no player settings button');
    await sleep(900);
    const adj = text();
    if (!adj.includes('Fix video')) fails.push('player panel has no Fix video button');
    if (!adj.includes('Bookmarks')) fails.push('player panel has no Bookmarks');
    if (!adj.includes('Subtitle size')) fails.push('player panel has no subtitle size');
    if (!adj.includes('Subtitle position')) fails.push('player panel has no subtitle position');
    if (!click('+ Bookmark here')) fails.push('no bookmark button');
    await sleep(700);
    let marks = await inv('bookmarks_list', { path: matrix.path }).catch(() => []);
    log('bookmarks=' + marks.length + ' at ' + (marks[0] ? marks[0].position_ms : '?'));
    if (marks.length !== 1) fails.push('bookmark was not saved');
    if (!clickTitle('Larger subtitles')) fails.push('no subtitle size button');
    await sleep(600);
    const storedSize = window.localStorage.getItem('mf.subSize');
    log('subtitle size stored=' + storedSize);
    if (Number(storedSize) !== 60) fails.push('subtitle size was not saved');
    const shot = await inv('player_screenshot').catch((e) => 'ERR ' + e);
    log('screenshot bytes=' + String(shot).length);
    if (!shot || String(shot).startsWith('ERR')) fails.push('player broke after subtitle style change');
    if (marks[0]) {
      if (!clickTitle('Jump to this bookmark')) fails.push('no bookmark jump button');
      await sleep(900);
      const after = await inv('player_status');
      const want = marks[0].position_ms / 1000;
      log('bookmark jump position=' + after.position.toFixed(2) + ' want=' + want.toFixed(2));
      if (Math.abs(after.position - want) > 3) fails.push('bookmark jump did not seek');
    }
    if (!click('Remove')) fails.push('no Remove bookmark button');
    await sleep(600);
    marks = await inv('bookmarks_list', { path: matrix.path }).catch(() => []);
    if (marks.length !== 0) fails.push('bookmark was not removed');
    if (!clickTitle('Close player')) fails.push('no player close button');
    await sleep(1800);

    const videoWins = await inv('uitest_video_windows').catch(() => -1);
    log('video windows after close=' + videoWins);
    if (videoWins !== 0) fails.push('video window stayed on screen after close: ' + videoWins);

    // 7. Settings: details panel and library health.
    if (!nav('Settings')) fails.push('no Settings nav');
    await sleep(1800);
    const settings = text();
    log('settings panels=' + ['Details and recommendations', 'Library health', 'Update missing details', 'Refresh all details'].filter((h) => settings.includes(h)).join('|'));
    if (!settings.includes('Details and recommendations')) fails.push('no details panel in Settings');
    if (!settings.includes('Library health')) fails.push('no library health panel');
    if (!settings.includes('App updates')) fails.push('no App updates panel in Settings');
    if (!settings.includes('Check for updates')) fails.push('no Check for updates button');
    const card2 = text();
    if (!click('Check again')) fails.push('no Check again button');
    await sleep(900);
    const health = text();
    const healthLine = (/details saved: \d+ of \d+ matched titles/.exec(health) || [''])[0];
    log('health=' + healthLine + ' bookmarkCard=' + card2.length);
    if (!healthLine) fails.push('health shows no details counts');

    // 8. Recap with taste and personality.
    if (!nav('Recap')) fails.push('no Recap nav');
    await sleep(1600);
    const recap = text().toLowerCase();
    log('recap=' + ['your viewing personality', 'favourite genre', 'top titles', 'most-watched genres', 'most-watched actors'].filter((h) => recap.includes(h)).join('|'));
    if (!recap.includes('favourite genre')) fails.push('recap has no genre personality');
    if (!recap.includes('top titles')) fails.push('recap has no top titles');
    if (!recap.includes('most-watched genres')) fails.push('recap has no genre breakdown');

    if (fails.length) log('FAIL ' + fails.join(', ')); else log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

/// handlers a user does.
/// Debug-only visual tour: walks the main screens and tells an outside script
/// the name of each screen, so screenshots can be taken for a visual review.
const UI_TOUR_TEST_SCRIPT: &str = r#"
(async () => {
  const inv = window.__TAURI_INTERNALS__.invoke;
  const log = (m) => inv('ui_test_log', { message: String(m) }).catch(() => {});
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const buttons = () => Array.from(document.querySelectorAll('button'));
  const click = (text) => {
    const b = buttons().find((e) => (e.textContent || '').trim() === text);
    if (!b) return false;
    b.click();
    return true;
  };
  const nav = (label) => {
    const b = buttons().find((e) => {
      const t = (e.getAttribute('title') || '').trim();
      const x = (e.textContent || '').trim();
      return t === label || x === label || x.startsWith(label);
    });
    if (!b) return false;
    b.click();
    return true;
  };
  const setInput = (el, value) => {
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, String(value));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const step = async (name) => {
    await inv('uitest_tour_step', { step: name }).catch(() => {});
    log('TOUR ' + name);
  };
  try {
    const probeMode = await inv('uitest_mode').catch((e) => 'ERR ' + e);
    log('uitest_mode=' + JSON.stringify(probeMode) + ' winMode=' + JSON.stringify(window.__MF_UITEST_MODE));
    await step('splash');
    await sleep(1300);
    let homeText = '';
    let startHome = false;
    const startHash = window.location.hash;
    for (let i = 0; i < 15 && !startHome; i++) {
      await sleep(300);
      homeText = document.body.innerText || '';
      startHome = startHash === '#/home' && (homeText.includes('Browse by genre') || homeText.includes('Your library is empty') || homeText.includes('Continue watching'));
    }
    log('start page hash=' + startHash + ' home=' + startHome);
    if (!startHome) log('FAIL start page is not Home');
    let onLibrary = false;
    for (let i = 0; i < 120 && !onLibrary; i++) {
      const b = buttons().find((e) => e.getAttribute('title') === 'Library');
      if (b) {
        b.click();
        await sleep(400);
        onLibrary = !!document.querySelector('input[placeholder^="Folder path"]');
      }
      if (!onLibrary) await sleep(400);
    }
    const folder = window.__MF_TEST_FOLDER;
    const input = document.querySelector('input[placeholder^="Folder path"]');
    if (input && folder) { setInput(input, folder); await sleep(200); }
    for (let i = 0; i < 15; i++) {
      if (click('Scan folder')) break;
      await sleep(350);
    }
    await sleep(3500);
    await inv('uitest_seed_details').catch(() => {});
    const view = await inv('library_overview').catch(() => null);
    if (view) {
      const m = view.entries.find((e) => /matrix/i.test(e.meta_title || e.title) && !/reloaded/i.test(e.meta_title || e.title));
      if (m) {
        await inv('progress_save', { path: m.path, position: 10000, duration: 40000 }).catch(() => {});
        const sid = await inv('history_start', { path: m.path }).catch(() => null);
        if (sid) await inv('history_end', { sessionId: sid, position: 30000 }).catch(() => {});
      }
    }
    nav('Home'); await sleep(2800); await step('home'); await sleep(1800);
    nav('Movies'); await sleep(2400); await step('movies'); await sleep(1800);
    click('Details'); await sleep(2800); await step('details'); await sleep(1800);
    const playBtn = buttons().find((b) => /^(Play|Resume)/.test((b.textContent || '').trim()));
    if (playBtn) {
      playBtn.click();
      await sleep(3200);
      await step('player');
      await sleep(1600);
      const closeBtn = buttons().find((b) => (b.getAttribute('title') || '').startsWith('Close player'));
      if (closeBtn) closeBtn.click();
      await sleep(1800);
    }
    nav('Settings'); await sleep(2000);
    const upd = Array.from(document.querySelectorAll('h3')).find((h) => (h.textContent || '').trim() === 'App updates');
    if (upd) upd.scrollIntoView({ block: 'center' });
    await sleep(1200); await step('settings'); await sleep(1800);
    nav('Recap'); await sleep(2800); await step('recap'); await sleep(1800);
    await step('end');
    log('DONE');
  } catch (e) {
    log('ERROR ' + (e && e.message ? e.message : e));
  }
})();
"#;

#[cfg(desktop)]
fn run_ui_test_if_requested(app: &tauri::App) {
    if !cfg!(debug_assertions) {
        return;
    }
    let mode = std::env::var("MOONFROS_UITEST").unwrap_or_default();
    if mode != "1" && mode != "library" && mode != "meta" && mode != "progress" && mode != "search" && mode != "posters" && mode != "profiles" && mode != "shell" && mode != "p3" && mode != "home" && mode != "p5" && mode != "p6" && mode != "p7" && mode != "p8" && mode != "p8e" && mode != "p8keep" && mode != "p9" && mode != "localart" && mode != "playerui" && mode != "pages" && mode != "probe" && mode != "queuecheck" && mode != "upgrade" && mode != "tour" {
        return;
    }
    let handle = app.handle().clone();
    let Some(window) = app.get_webview_window("main") else {
        println!("[uitest] ERROR no main window");
        handle.exit(1);
        return;
    };
    let test_folder = std::env::var("MOONFROS_TEST_FOLDER").ok();
    tauri::async_runtime::spawn(async move {
        // Wait until the page has loaded. An eval runs in the current document,
        // so injecting while the window is still about:blank loses the script.
        let mut waited = 0u64;
        loop {
            let ready = window
                .url()
                .map(|u| {
                    let s = u.to_string();
                    !s.is_empty() && s != "about:blank"
                })
                .unwrap_or(false);
            if ready || waited >= 30_000 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
            waited += 500;
        }
        // Give the React app time to mount and finish its first data loads.
        std::thread::sleep(std::time::Duration::from_millis(2200));
        if let Some(folder) = test_folder {
            let json = serde_json::to_string(&folder).unwrap_or_else(|_| "\"\"".to_string());
            let _ = window.eval(&format!("window.__MF_TEST_FOLDER = {json};"));
        }
        let mode_json = serde_json::to_string(&mode).unwrap_or_else(|_| "\"\"".to_string());
        let _ = window.eval(&format!("window.__MF_UITEST_MODE = {mode_json};"));
        if let Ok(data_dir) = std::env::var("MOONFROS_DATA_DIR") {
            let backup = std::path::PathBuf::from(&data_dir).join("ui-test-backup.mfb");
            let json = serde_json::to_string(&backup.display().to_string())
                .unwrap_or_else(|_| "\"\"".to_string());
            let _ = window.eval(&format!("window.__MF_BACKUP_PATH = {json};"));
        }
        println!("[uitest] injecting {mode} script");
        let script = match mode.as_str() {
            "library" => UI_LIBRARY_TEST_SCRIPT,
            "meta" => UI_META_TEST_SCRIPT,
            "progress" => UI_PROGRESS_TEST_SCRIPT,
            "search" => UI_SEARCH_TEST_SCRIPT,
            "posters" => UI_POSTERS_TEST_SCRIPT,
            "profiles" => UI_PROFILES_TEST_SCRIPT,
            "shell" => UI_SHELL_TEST_SCRIPT,
            "p3" => UI_P3_TEST_SCRIPT,
            "home" => UI_HOME_TEST_SCRIPT,
            "p5" => UI_P5_TEST_SCRIPT,
            "p6" => UI_P6_TEST_SCRIPT,
            "p7" => UI_P7_TEST_SCRIPT,
            "p8" => UI_WIZARD_TEST_SCRIPT,
            "p8e" => UI_EMPTY_TEST_SCRIPT,
            "p8keep" => UI_WIZARD_KEEP_TEST_SCRIPT,
            "p9" => UI_BACKUP_TEST_SCRIPT,
            "localart" => UI_LOCALART_TEST_SCRIPT,
            "playerui" => UI_PLAYERUI_TEST_SCRIPT,
            "pages" => UI_PAGES_TEST_SCRIPT,
            "probe" => UI_PROBE_TEST_SCRIPT,
            "queuecheck" => UI_QUEUE_TEST_SCRIPT,
            "upgrade" => UI_UPGRADE_TEST_SCRIPT,
            "tour" => UI_TOUR_TEST_SCRIPT,
            _ => UI_TEST_SCRIPT,
        };
        if let Err(e) = window.eval(script) {
            println!("[uitest] ERROR eval {e}");
            handle.exit(1);
            return;
        }
        let wait = if mode == "meta" {
            90
        } else if mode == "progress" || mode == "search" || mode == "posters" || mode == "profiles" || mode == "shell" || mode == "p3" || mode == "home" || mode == "p5" || mode == "p6" || mode == "p7" || mode == "p8" || mode == "p8e" || mode == "p8keep" || mode == "p9" || mode == "localart" || mode == "playerui" || mode == "pages" || mode == "probe" || mode == "queuecheck" || mode == "upgrade" || mode == "tour" {
            300
        } else {
            30
        };
        std::thread::sleep(std::time::Duration::from_secs(wait));
        println!("[uitest] TIMEOUT");
        let _ = player::player_close(handle.clone(), None).await;
        handle.exit(2);
    });
}

/// Headless player mode for checking playback from a terminal.
///
/// Set `MOONFROS_PLAY=<path>` to open the real player, play for a few seconds,
/// print position/codec lines, and quit. `MOONFROS_PLAY_SECONDS` controls how
/// long it plays (default 6).
#[cfg(desktop)]
fn run_player_if_requested(app: &tauri::App) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Ok(path) = std::env::var("MOONFROS_PLAY") else {
        return;
    };
    if path.trim().is_empty() {
        return;
    }
    let seconds: f64 = std::env::var("MOONFROS_PLAY_SECONDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6.0);

    let handle = app.handle().clone();
    let Some(window) = app.get_webview_window("main") else {
        println!("[player] ERROR no main window");
        handle.exit(1);
        return;
    };

    tauri::async_runtime::spawn(async move {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        println!("[player] opening {path}");

        let code = match player::open(&handle, &window, &path, 0.0, 0.0, 1200.0, 700.0) {
            Ok(status) => {
                println!(
                    "[player] title={:?} kind={} {}x{} duration={:.2}s tags={:?}",
                    status.title,
                    status.kind,
                    status.width,
                    status.height,
                    status.duration,
                    status.tags
                );
                let iterations = (seconds.max(1.0) * 2.0) as usize;
                println!("[player] polling {seconds:.1}s ({iterations} samples)");
                let mut last = 0.0f64;
                let mut last_duration = status.duration;
                for _ in 0..iterations {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    let s = player::player_status();
                    last = s.position;
                    if s.duration > 0.0 {
                        last_duration = s.duration;
                    }
                    println!(
                        "[player] t={:.2}s / {:.2}s paused={} hwdec={} dropped={}",
                        s.position, s.duration, s.paused, s.hwdec, s.dropped
                    );
                }
                let ok = last > 1.0;
                if ok {
                    println!(
                        "[player] PASS — played {:.2}s of {:.2}s ({})",
                        last, last_duration, status.title
                    );
                } else {
                    println!("[player] FAIL — playback did not advance");
                }
                let _ = player::player_close(handle.clone(), None).await;
                if ok { 0 } else { 1 }
            }
            Err(e) => {
                println!("[player] ERROR {e}");
                let _ = player::player_close(handle.clone(), None).await;
                1
            }
        };
        println!("[player] finished");
        handle.exit(code);
    });
}

/// Headless spike mode.
///
/// Set `MOONFROS_SPIKE=1` to make the app run the libmpv playback spike against
/// its own window as soon as it starts, print the report to stdout, and quit.
/// Same code path as the "Run playback spike" button; it exists so the spike can
/// be verified from a terminal without a human clicking anything.
#[cfg(desktop)]
fn run_spike_if_requested(app: &tauri::App) {
    // Debug-only back door: never shipped in a release build.
    if !cfg!(debug_assertions) {
        return;
    }
    if std::env::var("MOONFROS_SPIKE").as_deref() != Ok("1") {
        return;
    }

    let handle = app.handle().clone();
    let Some(window) = app.get_webview_window("main") else {
        println!("[spike] ERROR no main window");
        handle.exit(1);
        return;
    };

    tauri::async_runtime::spawn(async move {
        // Give the window a moment to exist on screen before we attach to it.
        std::thread::sleep(std::time::Duration::from_millis(1500));

        println!("[spike] starting");
        let code = match mpv::spike_play(handle.clone(), window).await {
            Ok(report) => {
                println!("[spike] ok={}", report.ok);
                println!("[spike] {}", report.summary);
                for line in &report.lines {
                    println!("[spike] {line}");
                }
                if report.ok {
                    0
                } else {
                    1
                }
            }
            Err(e) => {
                println!("[spike] ERROR {e}");
                1
            }
        };
        println!("[spike] finished");
        handle.exit(code);
    });
}
