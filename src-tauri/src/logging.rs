//! File logging. Everything the app does that a user might need to report lands
//! in `%APPDATA%\MoonFros\logs\moonfros.log.<date>`.

use std::path::PathBuf;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::fmt;

/// Installs the global logger and a panic hook.
///
/// The returned guard must stay alive for the life of the process — dropping it
/// stops the background writer and loses buffered lines.
pub fn init() -> WorkerGuard {
    let dir = crate::app_paths::log_dir();
    std::fs::create_dir_all(&dir).ok();

    let file_appender = tracing_appender::rolling::daily(&dir, "moonfros.log");
    let (writer, guard) = tracing_appender::non_blocking(file_appender);

    let _ = fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .with_thread_ids(true)
        .try_init();

    install_panic_hook();
    tracing::info!(log_dir = %dir.display(), "logging initialised");
    guard
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Record the panic in the log file before the default hook prints it to
        // stderr and the process dies.
        tracing::error!(target: "panic", "{info}");
        default_hook(info);
    }));
}

/// Where logs are written, for the diagnostics panel.
pub fn log_dir() -> PathBuf {
    crate::app_paths::log_dir()
}
