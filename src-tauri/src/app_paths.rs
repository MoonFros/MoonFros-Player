//! Where the app keeps its data. Platform-specific by design: this is the only
//! place that knows about `%APPDATA%` versus the XDG/macOS equivalents.

use std::path::PathBuf;

/// Root for all MoonFros state (database, logs, cached artwork).
pub fn data_dir() -> PathBuf {
    // Test/portable override: keep library tests away from the real profile.
    if let Some(dir) = std::env::var_os("MOONFROS_DATA_DIR") {
        return PathBuf::from(dir);
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("MoonFros");
        }
        std::env::temp_dir().join("MoonFros")
    }
    #[cfg(target_os = "macos")]
    {
        home().join("Library/Application Support/MoonFros")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("MoonFros");
        }
        home().join(".local/share/MoonFros")
    }
}

#[cfg(not(windows))]
fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

pub fn database_path() -> PathBuf {
    data_dir().join("moonfros.db")
}

pub fn log_dir() -> PathBuf {
    data_dir().join("logs")
}

/// Downloaded posters, kept so the library works with no network.
pub fn artwork_dir() -> PathBuf {
    data_dir().join("artwork")
}
