//! App update check against the GitHub release feed of MoonFros Player.
//!
//! The app asks `https://api.github.com/repos/MoonFros/MoonFros-Player/releases/latest`
//! for the newest release, compares its tag with the running version, and
//! returns the release notes and the download link of the zip file. Nothing is
//! downloaded or installed here; the user opens the release page in a browser.

use std::time::Duration;

use serde::Serialize;

pub const REPO: &str = "MoonFros/MoonFros-Player";
const LATEST_URL: &str = "https://api.github.com/repos/MoonFros/MoonFros-Player/releases/latest";

#[derive(Debug, Clone, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub repo: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub url: Option<String>,
    pub notes: Option<String>,
    /// Release notes split into short lines, so the popup can show a clear list.
    pub changes: Vec<String>,
    /// Browser download link of the release zip, when the release has one.
    pub download_url: Option<String>,
    pub download_name: Option<String>,
}

pub fn current_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

fn clean_version(raw: &str) -> String {
    raw.trim().trim_start_matches(['v', 'V']).to_string()
}

/// True when `latest` is a newer numeric version than `current`.
pub(crate) fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |text: &str| -> Vec<u64> {
        text.split('.')
            .map(|part| {
                part.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect()
    };
    let a = parse(&clean_version(latest));
    let b = parse(&clean_version(current));
    let len = a.len().max(b.len());
    for i in 0..len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

fn text_of<'a>(json: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    json.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Turns a markdown release body into short plain lines for the update popup.
pub(crate) fn parse_changes(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in body.lines() {
        let mut line = raw.trim();
        if line.is_empty() || line.starts_with("```") || line == "---" {
            continue;
        }
        line = line.trim_start_matches('#').trim();
        loop {
            let stripped = line
                .strip_prefix("- ")
                .or_else(|| line.strip_prefix("* "))
                .or_else(|| line.strip_prefix("• "))
                .or_else(|| line.strip_prefix("+ "));
            match stripped {
                Some(rest) => line = rest.trim(),
                None => break,
            }
        }
        if line.is_empty() || line.starts_with("<!--") {
            continue;
        }
        let line: String = line.chars().take(180).collect();
        if !out.contains(&line) {
            out.push(line);
        }
        if out.len() >= 12 {
            break;
        }
    }
    out
}

/// Picks the Windows zip file from the release assets.
/// Returns `(file name, browser download url)`.
fn pick_zip(json: &serde_json::Value) -> Option<(String, String)> {
    let assets = json.get("assets")?.as_array()?;
    let mut best: Option<(String, String)> = None;
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !name.to_ascii_lowercase().ends_with(".zip") || url.is_empty() {
            continue;
        }
        let score = if name.to_ascii_lowercase().contains("win") { 2 } else { 1 };
        let better = match &best {
            None => true,
            Some((old_name, _)) => {
                let old_score = if old_name.to_ascii_lowercase().contains("win") { 2 } else { 1 };
                score > old_score
            }
        };
        if better {
            best = Some((name.to_string(), url.to_string()));
        }
    }
    best
}

/// Reads the version, notes, changes and zip link from a GitHub release answer.
pub(crate) fn parse_release(json: &serde_json::Value) -> Result<UpdateInfo, String> {
    let version = text_of(json, "tag_name")
        .or_else(|| text_of(json, "version"))
        .map(clean_version)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "The release has no version tag.".to_string())?;
    let url = text_of(json, "html_url")
        .or_else(|| text_of(json, "url"))
        .map(str::to_string);
    let body = text_of(json, "body").or_else(|| text_of(json, "notes"));
    let notes = body.map(|s| s.chars().take(2000).collect::<String>());
    let changes = body.map(parse_changes).unwrap_or_default();
    let (download_name, download_url) = match pick_zip(json) {
        Some((name, link)) => (Some(name), Some(link)),
        None => (None, None),
    };
    Ok(UpdateInfo {
        current: String::new(),
        available: false,
        latest: version,
        url,
        notes,
        changes,
        download_url,
        download_name,
    })
}

pub(crate) fn check(current: &str) -> Result<UpdateInfo, String> {
    let response = ureq::get(LATEST_URL)
        .timeout(Duration::from_secs(15))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "MoonFros-Player")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => {
                "No release is published on GitHub yet.".to_string()
            }
            ureq::Error::Status(code, _) => {
                format!("GitHub returned status {code} while checking for updates.")
            }
            other => format!("Could not reach GitHub: {other}"),
        })?;
    let json: serde_json::Value = response
        .into_json()
        .map_err(|e| format!("GitHub returned invalid JSON: {e}"))?;
    let mut info = parse_release(&json)?;
    info.current = current.to_string();
    info.available = is_newer(&info.latest, current);
    Ok(info)
}

#[tauri::command]
pub fn update_status() -> UpdateStatus {
    UpdateStatus {
        current: current_version(),
        repo: REPO.to_string(),
    }
}

#[tauri::command]
pub async fn update_check() -> Result<UpdateInfo, String> {
    let current = current_version();
    tauri::async_runtime::spawn_blocking(move || check(&current))
        .await
        .map_err(|e| format!("update task failed: {e}"))?
}

/// Opens a release or download link in the default browser.
#[tauri::command]
pub fn update_open_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err("Only https links can be opened.".to_string());
    }
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .spawn()
            .map_err(|e| format!("Could not open the browser: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = trimmed;
        Err("Opening a browser is only wired up on Windows.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn newer_versions_are_compared_by_number_not_text() {
        assert!(is_newer("1.10.0", "1.9.0"));
        assert!(is_newer("v2.0", "1.9.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("1.0.0", "1.2.0"));
        assert!(!is_newer("1.0.0", "1.0.0-beta"));
    }

    #[test]
    fn github_release_answer_is_parsed_with_changes_and_zip() {
        let json = json!({
            "tag_name": "v1.2.0",
            "html_url": "https://github.com/MoonFros/MoonFros-Player/releases/tag/v1.2.0",
            "body": "## What is new\n- Larger artwork\n* New details page\n\n",
            "assets": [
                {"name": "notes.txt", "browser_download_url": "https://example.com/notes.txt"},
                {"name": "MoonFros-Player-1.2.0-win64.zip", "browser_download_url": "https://example.com/win.zip"}
            ]
        });
        let info = parse_release(&json).unwrap();
        assert_eq!(info.latest, "1.2.0");
        assert_eq!(
            info.url.as_deref(),
            Some("https://github.com/MoonFros/MoonFros-Player/releases/tag/v1.2.0")
        );
        assert_eq!(
            info.changes,
            vec!["What is new", "Larger artwork", "New details page"]
        );
        assert_eq!(info.download_name.as_deref(), Some("MoonFros-Player-1.2.0-win64.zip"));
        assert_eq!(info.download_url.as_deref(), Some("https://example.com/win.zip"));
    }

    #[test]
    fn bad_answers_fail_clearly() {
        assert!(parse_release(&json!({"hello": "world"})).is_err());
    }

    #[test]
    fn open_url_refuses_non_https_links() {
        assert!(update_open_url("file:///C:/Windows/calc.exe".to_string()).is_err());
        assert!(update_open_url("javascript:alert(1)".to_string()).is_err());
    }
}
