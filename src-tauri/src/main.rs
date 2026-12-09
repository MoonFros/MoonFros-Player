#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_paths;
mod logging;
mod mpv;
mod storage;

// Brings `App::manage` and `AppHandle::run_on_main_thread` into scope.
use tauri::Manager;

fn main() {
    // Held for the whole process so buffered log lines reach the file on exit.
    let _log_guard = logging::init();

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        arch = std::env::consts::ARCH,
        "MoonFros Player starting"
    );

    tauri::Builder::default()
        .setup(|app| {
            let database = storage::open()?;
            app.manage(database);
            tracing::info!("startup complete");
            run_spike_if_requested(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![mpv::spike_play, storage::db_status])
        .run(tauri::generate_context!())
        .expect("failed to start MoonFros Player");
}

/// Headless spike mode.
///
/// Set `MOONFROS_SPIKE=1` to make the app run the libmpv playback spike against
/// its own window as soon as it starts, print the report to stdout, and quit.
/// Same code path as the "Run playback spike" button; it exists so the spike can
/// be verified from a terminal without a human clicking anything.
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
