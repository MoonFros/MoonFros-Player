//! P2: theme and accent color.
//!
//! Two small settings, stored in `settings` so they survive a restart. The UI
//! maps them to CSS variables; nothing here knows about colors beyond the
//! preset list.

use rusqlite::Connection;
use serde::Serialize;

const THEME_KEY: &str = "appearance_theme";
const ACCENT_KEY: &str = "appearance_accent";

pub const THEMES: [&str; 3] = ["dark", "light", "system"];

#[derive(Debug, Clone, Serialize)]
pub struct Appearance {
    pub theme: String,
    pub accent: String,
}

fn valid_accent(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn get(conn: &Connection) -> Result<Appearance, String> {
    let theme = crate::providers::get_setting(conn, THEME_KEY)?
        .filter(|t| THEMES.contains(&t.as_str()))
        .unwrap_or_else(|| "dark".to_string());
    let accent = crate::providers::get_setting(conn, ACCENT_KEY)?
        .filter(|a| valid_accent(a))
        .unwrap_or_else(|| "#7aa2ff".to_string());
    Ok(Appearance { theme, accent })
}

pub(crate) fn set(conn: &Connection, theme: &str, accent: &str) -> Result<Appearance, String> {
    if !THEMES.contains(&theme) {
        return Err(format!("unknown theme {theme:?}"));
    }
    let accent = accent.trim().to_lowercase();
    if !valid_accent(&accent) {
        return Err(format!("accent {accent:?} is not a #rrggbb color"));
    }
    crate::providers::set_setting(conn, THEME_KEY, theme)?;
    crate::providers::set_setting(conn, ACCENT_KEY, &accent)?;
    Ok(Appearance {
        theme: theme.to_string(),
        accent,
    })
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn appearance_get(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<Appearance, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    get(&conn)
}

#[tauri::command]
pub fn appearance_set(
    state: tauri::State<'_, crate::storage::Database>,
    theme: String,
    accent: String,
) -> Result<Appearance, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    set(&conn, &theme, &accent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        moonfros_core::db::migrate(&mut conn).unwrap();
        conn
    }

    #[test]
    fn defaults_are_dark_blue() {
        let conn = db();
        let look = get(&conn).unwrap();
        assert_eq!(look.theme, "dark");
        assert_eq!(look.accent, "#7aa2ff");
    }

    #[test]
    fn saved_look_is_read_back() {
        let conn = db();
        set(&conn, "light", "#a78bfa").unwrap();
        let look = get(&conn).unwrap();
        assert_eq!(look.theme, "light");
        assert_eq!(look.accent, "#a78bfa");
    }

    #[test]
    fn bad_values_are_refused() {
        let conn = db();
        assert!(set(&conn, "neon", "#7aa2ff").is_err());
        assert!(set(&conn, "dark", "blue").is_err());
        assert_eq!(get(&conn).unwrap().theme, "dark");
    }
}
