//! P1: local profiles.
//!
//! Every profile has its own play progress and watch history. Library files and
//! metadata are shared. One profile is always active; the id lives in
//! `settings` under `active_profile_id`.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

const ACTIVE_KEY: &str = "active_profile_id";

#[derive(Debug, Clone, Serialize)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub is_kids: bool,
    pub active: bool,
    pub accent: Option<String>,
    pub avatar: Option<String>,
}

fn row_to_profile(r: &rusqlite::Row<'_>) -> rusqlite::Result<Profile> {
    Ok(Profile {
        id: r.get(0)?,
        name: r.get(1)?,
        is_kids: r.get::<_, i64>(2)? != 0,
        active: false,
        accent: r.get(3)?,
        avatar: r.get(4)?,
    })
}

/// The active profile id. Falls back to the oldest profile when the stored one
/// is missing, so a deleted profile cannot break startup.
pub(crate) fn active_id(conn: &Connection) -> Result<i64, String> {
    if let Some(raw) = crate::providers::get_setting(conn, ACTIVE_KEY)? {
        if let Ok(id) = raw.parse::<i64>() {
            let found: Option<i64> = conn
                .query_row("SELECT id FROM profiles WHERE id = ?1", params![id], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(|e| e.to_string())?;
            if found.is_some() {
                return Ok(id);
            }
        }
    }
    conn.query_row("SELECT id FROM profiles ORDER BY id LIMIT 1", [], |r| {
        r.get(0)
    })
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "no profile exists".to_string())
}

pub(crate) fn list(conn: &Connection) -> Result<Vec<Profile>, String> {
    let active = active_id(conn)?;
    let mut stmt = conn
        .prepare("SELECT id, name, is_kids, accent, avatar FROM profiles ORDER BY id")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_profile)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let mut profile = row.map_err(|e| e.to_string())?;
        profile.active = profile.id == active;
        out.push(profile);
    }
    Ok(out)
}

/// Creates a profile and makes it active. An empty name is refused.
pub(crate) fn create(conn: &Connection, name: &str) -> Result<Profile, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("the profile name is empty".to_string());
    }
    conn.execute("INSERT INTO profiles (name) VALUES(?1)", params![name])
        .map_err(|e| e.to_string())?;
    let id = conn.last_insert_rowid();
    set_active(conn, id)?;
    Ok(Profile {
        id,
        name: name.to_string(),
        is_kids: false,
        active: true,
        accent: None,
        avatar: None,
    })
}

pub(crate) fn set_active(conn: &Connection, id: i64) -> Result<(), String> {
    let found: Option<i64> = conn
        .query_row("SELECT id FROM profiles WHERE id = ?1", params![id], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|e| e.to_string())?;
    if found.is_none() {
        return Err(format!("profile {id} does not exist"));
    }
    crate::providers::set_setting(conn, ACTIVE_KEY, &id.to_string())
}

const ONBOARDING_KEY: &str = "onboarding_done";

#[derive(Debug, Clone, Serialize)]
pub struct OnboardingStatus {
    pub complete: bool,
}

/// Renames a profile. Empty names are refused, like on create.
pub(crate) fn rename(conn: &Connection, id: i64, name: &str) -> Result<Profile, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("the profile name is empty".to_string());
    }
    let changed = conn
        .execute("UPDATE profiles SET name = ?1 WHERE id = ?2", params![name, id])
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err(format!("profile {id} does not exist"));
    }
    let accent: Option<String> = conn
        .query_row("SELECT accent FROM profiles WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();
    let avatar: Option<String> = conn
        .query_row("SELECT avatar FROM profiles WHERE id = ?1", params![id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();
    Ok(Profile {
        id,
        name: name.to_string(),
        is_kids: false,
        active: id == active_id(conn)?,
        accent,
        avatar,
    })
}

pub(crate) fn onboarding_complete_in(conn: &Connection) -> Result<bool, String> {
    Ok(crate::providers::get_setting(conn, ONBOARDING_KEY)?.as_deref() == Some("1"))
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn onboarding_status(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<OnboardingStatus, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    Ok(OnboardingStatus {
        complete: onboarding_complete_in(&conn)?,
    })
}

#[tauri::command]
pub fn onboarding_complete(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<OnboardingStatus, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    crate::providers::set_setting(&conn, ONBOARDING_KEY, "1")?;
    Ok(OnboardingStatus { complete: true })
}

#[tauri::command]
pub fn profile_rename(
    state: tauri::State<'_, crate::storage::Database>,
    id: i64,
    name: String,
) -> Result<Profile, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    rename(&conn, id, &name)
}


/// Deletes a profile. The active one and the last remaining profile are kept.
#[tauri::command]
pub fn profile_delete(
    state: tauri::State<'_, crate::storage::Database>,
    id: i64,
) -> Result<(), String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if count <= 1 {
        return Err("the last profile cannot be deleted".to_string());
    }
    if id == active_id(&conn)? {
        return Err("switch to another profile before deleting this one".to_string());
    }
    conn.execute("DELETE FROM profiles WHERE id = ?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn profile_set_style(
    state: tauri::State<'_, crate::storage::Database>,
    id: i64,
    accent: String,
    avatar: String,
) -> Result<(), String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    conn.execute(
        "UPDATE profiles SET accent = ?1, avatar = ?2 WHERE id = ?3",
        params![accent, avatar, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn profiles_list(
    state: tauri::State<'_, crate::storage::Database>,
) -> Result<Vec<Profile>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    list(&conn)
}

#[tauri::command]
pub fn profile_create(
    state: tauri::State<'_, crate::storage::Database>,
    name: String,
) -> Result<Profile, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    create(&conn, &name)
}

#[tauri::command]
pub fn profile_set_active(
    state: tauri::State<'_, crate::storage::Database>,
    id: i64,
) -> Result<(), String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "database lock was poisoned".to_string())?;
    set_active(&conn, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        moonfros_core::db::migrate(&mut conn).unwrap();
        conn
    }

    #[test]
    fn a_profile_can_be_renamed_and_empty_names_are_refused() {
        let conn = db();
        let renamed = rename(&conn, 1, "  Sam  ").unwrap();
        assert_eq!(renamed.name, "Sam");
        assert!(renamed.active);
        assert_eq!(list(&conn).unwrap()[0].name, "Sam");
        assert!(rename(&conn, 1, "   ").is_err());
        assert!(rename(&conn, 99, "Nobody").is_err());
    }

    #[test]
    fn onboarding_starts_open_and_can_be_finished() {
        let conn = db();
        assert!(!onboarding_complete_in(&conn).unwrap());
        crate::providers::set_setting(&conn, ONBOARDING_KEY, "1").unwrap();
        assert!(onboarding_complete_in(&conn).unwrap());
    }

    #[test]
    fn the_default_profile_is_active() {
        let conn = db();
        assert_eq!(active_id(&conn).unwrap(), 1);
        let profiles = list(&conn).unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Me");
        assert!(profiles[0].active);
    }

    #[test]
    fn creating_a_profile_makes_it_active() {
        let conn = db();
        let created = create(&conn, "Kid").unwrap();
        assert_eq!(active_id(&conn).unwrap(), created.id);
        let profiles = list(&conn).unwrap();
        assert_eq!(profiles.len(), 2);
        assert!(profiles.iter().find(|p| p.id == created.id).unwrap().active);
        assert!(!profiles.iter().find(|p| p.id == 1).unwrap().active);
    }

    #[test]
    fn empty_names_and_unknown_ids_are_refused() {
        let conn = db();
        assert!(create(&conn, "   ").is_err());
        assert!(set_active(&conn, 99).is_err());
        assert_eq!(active_id(&conn).unwrap(), 1);
    }

    #[test]
    fn a_missing_stored_profile_falls_back_to_the_first() {
        let conn = db();
        crate::providers::set_setting(&conn, ACTIVE_KEY, "42").unwrap();
        assert_eq!(active_id(&conn).unwrap(), 1);
    }
}
