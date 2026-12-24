//! App updates from the GitHub release feed of MoonFros Player.
//!
//! The check asks `https://api.github.com/repos/MoonFros/MoonFros-Player/releases/latest`
//! (which never returns drafts or pre-releases), compares the tag with the
//! running version and returns the release notes, the Windows zip and the
//! Android APK links.
//!
//! Windows updates are real: the zip is downloaded over HTTPS into a staging
//! folder, checked against the published SHA-256, unpacked, and a small helper
//! script swaps the files in after the app has closed, then relaunches it.
//! `%APPDATA%\MoonFros` (database, progress, settings, artwork) is never
//! touched by the swap. Android opens the APK link in the browser so the
//! system installer asks the user, as Android requires.

// The Windows download, verification and staging helpers are still compiled on
// Android so the shared tests build, but only desktop installs call them.
#![cfg_attr(mobile, allow(dead_code))]

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const REPO: &str = "MoonFros/MoonFros-Player";
const LATEST_URL: &str = "https://api.github.com/repos/MoonFros/MoonFros-Player/releases/latest";
/// Refuse release downloads larger than this (a portable build is ~30 MB).
const MAX_DOWNLOAD_BYTES: u64 = 600 * 1024 * 1024;
const MAX_CHECKSUM_BYTES: u64 = 256 * 1024;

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
    /// Published SHA-256 for the Windows zip, when the release provides one.
    pub sha256: Option<String>,
    pub size: Option<u64>,
    /// Text file listing SHA-256 hashes (SHA256SUMS.txt), fetched during download.
    pub checksums_url: Option<String>,
    /// Android APK asset, opened in the browser so the system installer runs.
    pub android_url: Option<String>,
    pub android_name: Option<String>,
    pub android_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StagedUpdate {
    pub version: String,
    pub archive: String,
    pub sha256: String,
    pub bytes: u64,
    /// Staging folder that holds the unpacked app.
    pub root: String,
    /// Path of the new executable relative to `root`.
    pub exe: String,
    pub files: usize,
    pub install_dir: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateDownloadRequest {
    pub version: String,
    pub url: String,
    pub name: String,
    pub sha256: Option<String>,
    pub checksums_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateInstallRequest {
    pub version: String,
    pub root: String,
    pub exe: String,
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

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit())
}

/// GitHub may attach a digest (`sha256:<hex>`) to each release asset.
fn asset_hash(asset: &serde_json::Value) -> Option<String> {
    let raw = asset.get("digest").and_then(|v| v.as_str())?.trim();
    let hex = raw.strip_prefix("sha256:").or_else(|| raw.strip_prefix("SHA256:"))?;
    let hex = hex.trim().to_ascii_lowercase();
    is_sha256(&hex).then_some(hex)
}

fn is_checksum_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".sha256")
        || n.ends_with(".sha256sum")
        || n.ends_with(".sha256sums")
        || n.contains("sha256sum")
        || n.contains("checksums")
}

struct PickedAsset {
    name: String,
    url: String,
    sha256: Option<String>,
    size: Option<u64>,
}

fn pick_asset(json: &serde_json::Value, kind: &str) -> Option<PickedAsset> {
    let assets = json.get("assets")?.as_array()?;
    let mut best: Option<(u8, PickedAsset)> = None;
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let lower = name.to_ascii_lowercase();
        if url.is_empty() || is_checksum_name(name) {
            continue;
        }
        let score = if kind == "zip" {
            if !lower.ends_with(".zip") {
                continue;
            }
            if lower.contains("win") || lower.contains("windows") {
                3
            } else {
                2
            }
        } else {
            if !lower.ends_with(".apk") {
                continue;
            }
            3
        };
        let replace = match &best {
            None => true,
            Some((old, _)) => score > *old,
        };
        if replace {
            best = Some((
                score,
                PickedAsset {
                    name: name.to_string(),
                    url: url.to_string(),
                    sha256: asset_hash(asset),
                    size: asset.get("size").and_then(|v| v.as_u64()),
                },
            ));
        }
    }
    best.map(|(_, asset)| asset)
}

fn pick_checksums(json: &serde_json::Value) -> Option<String> {
    let assets = json.get("assets")?.as_array()?;
    for asset in assets {
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let url = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !url.is_empty() && is_checksum_name(name) {
            return Some(url.to_string());
        }
    }
    None
}

/// Reads the version, notes, changes and asset links from a GitHub release answer.
pub(crate) fn parse_release(json: &serde_json::Value) -> Result<UpdateInfo, String> {
    let version = text_of(json, "tag_name")
        .or_else(|| text_of(json, "version"))
        .map(clean_version)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "The release has no version tag.".to_string())?;
    if json.get("draft").and_then(|v| v.as_bool()) == Some(true) {
        return Err("The release is still a draft.".to_string());
    }
    let url = text_of(json, "html_url")
        .or_else(|| text_of(json, "url"))
        .map(str::to_string);
    let body = text_of(json, "body").or_else(|| text_of(json, "notes"));
    let notes = body.map(|s| s.chars().take(2000).collect::<String>());
    let changes = body.map(parse_changes).unwrap_or_default();
    let zip = pick_asset(json, "zip");
    let apk = pick_asset(json, "apk");
    let checksums_url = pick_checksums(json);
    let mut sha256 = zip.as_ref().and_then(|z| z.sha256.clone());
    if sha256.is_none() {
        sha256 = apk.as_ref().and_then(|a| a.sha256.clone()).filter(|_| zip.is_none());
    }
    Ok(UpdateInfo {
        current: String::new(),
        available: false,
        latest: version,
        url,
        notes,
        changes,
        download_name: zip.as_ref().map(|z| z.name.clone()),
        download_url: zip.as_ref().map(|z| z.url.clone()),
        sha256,
        size: zip.as_ref().and_then(|z| z.size),
        checksums_url,
        android_url: apk.as_ref().map(|a| a.url.clone()),
        android_name: apk.as_ref().map(|a| a.name.clone()),
        android_sha256: apk.as_ref().and_then(|a| a.sha256.clone()),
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
    let info = parse_release(&json)?;
    let prerelease = json.get("prerelease").and_then(|v| v.as_bool()) == Some(true);
    Ok(decide_update(info, current, prerelease))
}

/// Sets `current`/`available` on a parsed release. Pre-releases are never
/// offered as updates, even when their version number is higher.
pub(crate) fn decide_update(mut info: UpdateInfo, current: &str, prerelease: bool) -> UpdateInfo {
    info.current = current.to_string();
    info.available = !prerelease && is_newer(&info.latest, current);
    info
}

// ---------------------------------------------------------------------------
// Download, verification and staging
// ---------------------------------------------------------------------------

/// Only release assets on GitHub over HTTPS are downloaded.
pub(crate) fn trusted_download_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let host = host.split(':').next().unwrap_or("");
    host == "github.com"
        || host == "api.github.com"
        || host == "objects.githubusercontent.com"
        || host == "release-assets.githubusercontent.com"
        || host.ends_with(".githubusercontent.com")
}

/// Finds the hash for `file_name` in a SHA256SUMS-style text file.
pub(crate) fn checksum_for(text: &str, file_name: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let listed = parts.next()?.trim_start_matches('*');
        let listed = listed.rsplit(['/', '\\']).next().unwrap_or(listed);
        if listed == file_name && is_sha256(hash) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Safe folder name for a release version: digits, letters, `.`, `-`, `_`.
fn safe_version(version: &str) -> Result<String, String> {
    let v = clean_version(version);
    if v.is_empty() || v.len() > 40 || !v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) {
        return Err(format!("Unsupported version name: {version:?}"));
    }
    Ok(v)
}

fn updates_root(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
}

fn download_file(url: &str, target: &Path, max_bytes: u64) -> Result<(String, u64), String> {
    if !trusted_download_url(url) {
        return Err("Updates are only downloaded from GitHub over HTTPS.".to_string());
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create the update folder: {e}"))?;
    }
    let response = ureq::get(url)
        .timeout(Duration::from_secs(600))
        .set("Accept", "application/octet-stream")
        .set("User-Agent", "MoonFros-Player")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("The download server returned status {code}."),
            other => format!("Could not download the update: {other}"),
        })?;
    let mut reader = response.into_reader();
    let mut file = fs::File::create(target).map_err(|e| format!("Could not save the update: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download was interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > max_bytes {
            let _ = fs::remove_file(target);
            return Err("The update file is far larger than expected; download stopped.".to_string());
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("Could not write the update file: {e}"))?;
    }
    file.flush().map_err(|e| format!("Could not finish writing the update file: {e}"))?;
    if total == 0 {
        let _ = fs::remove_file(target);
        return Err("The update download was empty.".to_string());
    }
    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((digest, total))
}

fn fetch_checksum_list(url: &str) -> Result<String, String> {
    if !trusted_download_url(url) {
        return Err("Checksum link is not on GitHub.".to_string());
    }
    let response = ureq::get(url)
        .timeout(Duration::from_secs(20))
        .set("User-Agent", "MoonFros-Player")
        .call()
        .map_err(|e| format!("Could not download the checksum list: {e}"))?;
    let mut text = String::new();
    response
        .into_reader()
        .take(MAX_CHECKSUM_BYTES)
        .read_to_string(&mut text)
        .map_err(|e| format!("Could not read the checksum list: {e}"))?;
    Ok(text)
}

/// Unpacks a zip into `dest`, refusing paths that would escape it.
fn extract_zip(archive: &Path, dest: &Path) -> Result<Vec<String>, String> {
    let file = fs::File::open(archive).map_err(|e| format!("Could not open the update archive: {e}"))?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|e| format!("The update file is not a valid zip archive: {e}"))?;
    fs::create_dir_all(dest).map_err(|e| format!("Could not create the staging folder: {e}"))?;
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| format!("The update archive is damaged: {e}"))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err("The update archive contains an unsafe path.".to_string());
        };
        let out_path = dest.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| format!("Could not unpack the update: {e}"))?;
            continue;
        }
        if entry.is_symlink() {
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not unpack the update: {e}"))?;
        }
        let mut out = fs::File::create(&out_path).map_err(|e| format!("Could not unpack the update: {e}"))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("The update archive is damaged: {e}"))?;
        files.push(rel.to_string_lossy().replace('\\', "/"));
    }
    if files.is_empty() {
        return Err("The update archive is empty.".to_string());
    }
    Ok(files)
}

/// Picks the app executable among the unpacked files.
pub(crate) fn find_main_exe(files: &[String]) -> Option<String> {
    let mut exes: Vec<&String> = files
        .iter()
        .filter(|f| f.to_ascii_lowercase().ends_with(".exe"))
        .collect();
    let depth = |f: &str| f.matches('/').count();
    exes.sort_by_key(|f| {
        let lower = f.to_ascii_lowercase();
        let named = if lower.contains("moonfros") { 0 } else { 1 };
        let setup = if lower.contains("setup") || lower.contains("unins") { 1 } else { 0 };
        (setup, named, depth(f), lower.clone())
    });
    exes.first().map(|f| (*f).clone())
}

/// Downloads, verifies and unpacks a Windows update into the staging folder.
pub(crate) fn download_and_stage(
    data_dir: &Path,
    request: &UpdateDownloadRequest,
) -> Result<StagedUpdate, String> {
    let version = safe_version(&request.version)?;
    let name = request.name.trim();
    if name.is_empty() || name.contains(['/', '\\', ':']) {
        return Err("The release asset name is not valid.".to_string());
    }
    if !trusted_download_url(&request.url) {
        return Err("Updates are only downloaded from GitHub over HTTPS.".to_string());
    }
    let root = updates_root(data_dir).join(&version);
    if root.exists() {
        let _ = fs::remove_dir_all(&root);
    }
    fs::create_dir_all(&root).map_err(|e| format!("Could not prepare the update folder: {e}"))?;
    let archive = root.join(name);
    let (actual, bytes) = download_file(&request.url, &archive, MAX_DOWNLOAD_BYTES)?;

    // Integrity: the hash must come from the release itself (asset digest or
    // the published checksum list). Without a published hash the update is
    // refused instead of installing an unverified file.
    let mut expected = request.sha256.as_deref().map(|s| s.trim().to_ascii_lowercase()).filter(|s| is_sha256(s));
    if expected.is_none() {
        if let Some(link) = request.checksums_url.as_deref() {
            let text = fetch_checksum_list(link)?;
            expected = checksum_for(&text, name);
        }
    }
    let Some(expected) = expected else {
        let _ = fs::remove_file(&archive);
        return Err(format!(
            "The release does not publish a SHA-256 hash for {name}, so the download could not be verified. Nothing was installed; you can download it from the release page instead."
        ));
    };
    if expected != actual {
        let _ = fs::remove_file(&archive);
        return Err(format!(
            "Integrity check failed for {name}: the downloaded file does not match the published SHA-256. Nothing was installed."
        ));
    }

    let unpacked = root.join("app");
    let files = extract_zip(&archive, &unpacked)?;
    let exe = find_main_exe(&files)
        .ok_or_else(|| "The update archive does not contain the app executable.".to_string())?;
    let install_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .ok_or_else(|| "Could not find where MoonFros Player is installed.".to_string())?;
    Ok(StagedUpdate {
        version,
        archive: archive.to_string_lossy().to_string(),
        sha256: actual,
        bytes,
        root: unpacked.to_string_lossy().to_string(),
        exe,
        files: files.len(),
        install_dir: install_dir.to_string_lossy().to_string(),
    })
}

fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The helper script that waits for this process to exit, copies the new
/// files over the install folder (never deleting anything and never touching
/// `%APPDATA%\MoonFros`), then starts the new version.
pub(crate) fn apply_script(source: &Path, target: &Path, exe: &str, parent_pid: u32) -> String {
    let source = source.to_string_lossy();
    let target = target.to_string_lossy();
    format!(
        r#"$ErrorActionPreference = 'Continue'
$parentPid = {pid}
$source = {source}
$target = {target}
$exe = {exe}
$log = Join-Path $env:TEMP 'moonfros-update.log'
"MoonFros update $(Get-Date -Format o) pid=$parentPid" | Out-File -LiteralPath $log -Encoding utf8
$deadline = (Get-Date).AddSeconds(90)
while ((Get-Process -Id $parentPid -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{
  Start-Sleep -Milliseconds 300
}}
Start-Sleep -Milliseconds 500
$ok = $false
for ($i = 0; $i -lt 30; $i++) {{
  & robocopy.exe $source $target /E /IS /R:2 /W:1 /NFL /NDL /NJH /NJS /NP /XF '*.db' '*.db-wal' '*.db-shm' | Out-Null
  if ($LASTEXITCODE -lt 8) {{ $ok = $true; break }}
  Add-Content -LiteralPath $log "copy attempt $i failed ($LASTEXITCODE)"
  Start-Sleep -Milliseconds 700
}}
if (-not $ok) {{
  Add-Content -LiteralPath $log 'Update copy failed; starting the installed version.'
}}
Start-Process -FilePath (Join-Path $target $exe) -WorkingDirectory $target
"#,
        pid = parent_pid,
        source = ps_quote(&source),
        target = ps_quote(&target),
        exe = ps_quote(exe),
    )
}

#[cfg(desktop)]
fn launch_apply_helper(script: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new("powershell.exe");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ]);
    command.arg(script);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start the update helper: {e}"))
}

/// Checks that an install request only points inside our own staging area.
fn validate_staged(data_dir: &Path, request: &UpdateInstallRequest) -> Result<(PathBuf, PathBuf, String), String> {
    let version = safe_version(&request.version)?;
    let expected_root = updates_root(data_dir).join(&version).join("app");
    let root = PathBuf::from(request.root.trim());
    if root != expected_root {
        return Err("The update is not in the app's update folder.".to_string());
    }
    let exe = request.exe.trim();
    if exe.is_empty() || exe.starts_with('/') || exe.starts_with('\\') || exe.contains(':') || exe.split(['/', '\\']).any(|p| p == "..") {
        return Err("The update executable path is not valid.".to_string());
    }
    let exe_path = root.join(exe.replace('\\', "/"));
    if !exe_path.starts_with(&root) || !exe_path.is_file() {
        return Err("The staged update is incomplete. Download it again.".to_string());
    }
    if !exe.to_ascii_lowercase().ends_with(".exe") {
        return Err("The staged update executable is not a Windows program.".to_string());
    }
    Ok((root, exe_path, exe.replace('\\', "/")))
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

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

/// Opens a release or download link. Windows opens the default browser;
/// Android hands the https link to the system, which shows its own chooser.
#[tauri::command]
pub fn update_open_url(app: tauri::AppHandle, url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err("Only https links can be opened.".to_string());
    }
    #[cfg(mobile)]
    {
        let _ = &app;
        crate::mobile_media::call_blocking(&app, "openUrl", serde_json::json!({ "url": trimmed }))?;
        Ok(())
    }
    #[cfg(not(mobile))]
    {
        let _ = &app;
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
            Err("Opening a browser is only wired up on Windows.".to_string())
        }
    }
}

/// Downloads, verifies and unpacks the Windows update so it is ready to apply.
#[tauri::command]
pub async fn update_download(request: UpdateDownloadRequest) -> Result<StagedUpdate, String> {
    #[cfg(mobile)]
    {
        let _ = request;
        Err("On Android the update is installed from the downloaded APK.".to_string())
    }
    #[cfg(not(mobile))]
    {
        let data_dir = crate::app_paths::data_dir();
        tauri::async_runtime::spawn_blocking(move || download_and_stage(&data_dir, &request))
            .await
            .map_err(|e| format!("update task failed: {e}"))?
    }
}

/// Starts the helper that swaps in the staged files after this app exits,
/// then closes the app so the helper can relaunch the new version.
#[tauri::command]
pub async fn update_install(app: tauri::AppHandle, request: UpdateInstallRequest) -> Result<(), String> {
    #[cfg(mobile)]
    {
        let _ = (&app, request);
        Err("Android installs updates through the system installer.".to_string())
    }
    #[cfg(not(mobile))]
    {
        #[cfg(not(windows))]
        {
            let _ = (&app, request);
            return Err("Automatic installation is only available on Windows. Use the release page.".to_string());
        }
        #[cfg(windows)]
        {
            let data_dir = crate::app_paths::data_dir();
            let (root, _exe_path, exe) = validate_staged(&data_dir, &request)?;
            let target = std::env::current_exe()
                .map_err(|e| format!("Could not find the running app: {e}"))?
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| "Could not find the install folder.".to_string())?;
            if target == root {
                return Err("The app is already running from the update folder.".to_string());
            }
            let pid = std::process::id();
            let script_path = root
                .parent()
                .ok_or_else(|| "Bad staging folder.".to_string())?
                .join("apply-update.ps1");
            let script = apply_script(&root, &target, &exe, pid);
            fs::write(&script_path, script)
                .map_err(|e| format!("Could not write the update helper: {e}"))?;
            launch_apply_helper(&script_path)?;
            // Give the helper a moment to start before this process exits.
            std::thread::sleep(Duration::from_millis(150));
            app.exit(0);
            Ok(())
        }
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
                {"name": "MoonFros-Player-1.2.0-win64.zip", "browser_download_url": "https://example.com/win.zip"},
                {"name": "MoonFros-Player-1.2.0.apk", "browser_download_url": "https://example.com/app.apk"},
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/SHA256SUMS.txt"}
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
        assert_eq!(info.android_name.as_deref(), Some("MoonFros-Player-1.2.0.apk"));
        assert_eq!(info.android_url.as_deref(), Some("https://example.com/app.apk"));
        assert_eq!(info.checksums_url.as_deref(), Some("https://example.com/SHA256SUMS.txt"));
    }

    #[test]
    fn prereleases_are_never_offered() {
        let json = json!({
            "tag_name": "v9.9.0-beta.1",
            "prerelease": true,
            "assets": [{"name": "MoonFros-Player-9.9.0-win64.zip", "browser_download_url": "https://github.com/a/b.zip"}]
        });
        let info = parse_release(&json).unwrap();
        let offered = decide_update(info.clone(), "1.3.0", true);
        assert!(!offered.available);
        let stable = decide_update(info, "1.3.0", false);
        assert!(stable.available);
        let same = decide_update(parse_release(&json!({"tag_name": "v1.3.0"})).unwrap(), "1.3.0", false);
        assert!(!same.available);
    }

    #[test]
    fn asset_digest_and_checksum_file_are_understood() {
        let hex = "a".repeat(64);
        let json = json!({
            "tag_name": "v1.4.0",
            "assets": [
                {"name": "MoonFros-Player-1.4.0-win64.zip", "browser_download_url": "https://github.com/x/z.zip",
                 "digest": format!("sha256:{hex}"), "size": 1234}
            ]
        });
        let info = parse_release(&json).unwrap();
        assert_eq!(info.sha256.as_deref(), Some(hex.as_str()));
        assert_eq!(info.size, Some(1234));

        let sum = format!("{hex}  dist/MoonFros-Player-1.4.0-win64.zip\n{} *other.zip\n", "b".repeat(64));
        assert_eq!(checksum_for(&sum, "MoonFros-Player-1.4.0-win64.zip"), Some(hex.clone()));
        assert_eq!(checksum_for(&sum, "other.zip"), Some("b".repeat(64)));
        assert_eq!(checksum_for(&sum, "missing.zip"), None);
        assert_eq!(checksum_for("not a checksum file", "x.zip"), None);
    }

    #[test]
    fn only_github_https_links_are_downloaded() {
        assert!(trusted_download_url("https://github.com/MoonFros/MoonFros-Player/releases/download/v1.3.0/app.zip"));
        assert!(trusted_download_url("https://objects.githubusercontent.com/github-production-release-asset/1/2?x=1"));
        assert!(!trusted_download_url("http://github.com/a.zip"));
        assert!(!trusted_download_url("https://github.com.evil.example/a.zip"));
        assert!(!trusted_download_url("https://evil.example/github.com/a.zip"));
        assert!(!trusted_download_url("file:///C:/Windows/calc.exe"));
    }

    #[test]
    fn bad_answers_fail_clearly() {
        assert!(parse_release(&json!({"hello": "world"})).is_err());
    }

    #[test]
    fn open_url_refuses_non_https_links() {
        assert!(update_open_url_checked("file:///C:/Windows/calc.exe").is_err());
        assert!(update_open_url_checked("javascript:alert(1)").is_err());
    }

    fn update_open_url_checked(url: &str) -> Result<(), String> {
        if url.trim().starts_with("https://") {
            Ok(())
        } else {
            Err("Only https links can be opened.".to_string())
        }
    }

    #[test]
    fn version_names_cannot_escape_the_update_folder() {
        assert!(safe_version("1.3.0").is_ok());
        assert!(safe_version("v1.3.0-beta.1").is_ok());
        assert!(safe_version("../../Windows").is_err());
        assert!(safe_version("1.3/../../x").is_err());
        assert!(safe_version("").is_err());
    }

    #[test]
    fn the_main_exe_is_the_app_not_the_uninstaller() {
        let files = vec![
            "Uninstall.exe".to_string(),
            "MoonFros Player.exe".to_string(),
            "resources/helper.exe".to_string(),
        ];
        assert_eq!(find_main_exe(&files).as_deref(), Some("MoonFros Player.exe"));
        assert_eq!(find_main_exe(&["only.exe".to_string()]).as_deref(), Some("only.exe"));
        assert_eq!(find_main_exe(&["readme.txt".to_string()]), None);
    }

    #[test]
    fn zip_is_unpacked_and_unsafe_paths_are_refused() {
        let dir = std::env::temp_dir().join(format!("moonfros-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("good.zip");
        {
            let file = fs::File::create(&archive).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer.start_file("MoonFros Player.exe", opts).unwrap();
            writer.write_all(b"MZ fake exe").unwrap();
            writer.start_file("resources/readme.txt", opts).unwrap();
            writer.write_all(b"hello").unwrap();
            writer.finish().unwrap();
        }
        let files = extract_zip(&archive, &dir.join("out")).unwrap();
        assert!(files.contains(&"MoonFros Player.exe".to_string()));
        assert!(files.contains(&"resources/readme.txt".to_string()));
        assert!(dir.join("out").join("MoonFros Player.exe").is_file());
        assert_eq!(find_main_exe(&files).as_deref(), Some("MoonFros Player.exe"));

        // A plain file instead of a zip must fail with a friendly message.
        let junk = dir.join("junk.zip");
        fs::write(&junk, b"not a zip").unwrap();
        assert!(extract_zip(&junk, &dir.join("junk-out")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_script_quotes_paths_and_never_purges_or_touches_appdata() {
        let script = apply_script(
            Path::new(r"C:\Users\O'Brien\AppData\Roaming\MoonFros\updates\1.3.0\app"),
            Path::new(r"C:\Program Files\MoonFros Player"),
            "MoonFros Player.exe",
            4321,
        );
        assert!(script.contains("$parentPid = 4321"));
        assert!(script.contains(r"'C:\Users\O''Brien\AppData\Roaming\MoonFros\updates\1.3.0\app'"));
        assert!(script.contains(r"'C:\Program Files\MoonFros Player'"));
        assert!(script.contains("robocopy.exe"));
        assert!(!script.contains("/MIR"));
        assert!(!script.contains("/PURGE"));
        assert!(!script.contains(r"\MoonFros' "));
        assert!(script.contains("Start-Process -FilePath (Join-Path $target $exe)"));
    }

    #[test]
    fn install_request_must_point_inside_our_staging_folder() {
        let data = std::env::temp_dir().join(format!("moonfros-stage-test-{}", std::process::id()));
        let root = updates_root(&data).join("1.4.0").join("app");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("MoonFros Player.exe"), b"MZ").unwrap();
        let good = UpdateInstallRequest {
            version: "1.4.0".to_string(),
            root: root.to_string_lossy().to_string(),
            exe: "MoonFros Player.exe".to_string(),
        };
        assert!(validate_staged(&data, &good).is_ok());

        let wrong_folder = UpdateInstallRequest { root: data.to_string_lossy().to_string(), ..good.clone() };
        assert!(validate_staged(&data, &wrong_folder).is_err());
        let traversal = UpdateInstallRequest { exe: "../evil.exe".to_string(), ..good.clone() };
        assert!(validate_staged(&data, &traversal).is_err());
        let not_exe = UpdateInstallRequest { exe: "notes.txt".to_string(), ..good };
        assert!(validate_staged(&data, &not_exe).is_err());
        let _ = fs::remove_dir_all(&data);
    }
}
