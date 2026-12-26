//! Android bridge: one small Tauri mobile plugin ("mfmedia") that connects
//! Rust to the Kotlin `MediaPlugin` class in the Android project.
//!
//! The plugin does two jobs:
//! - folder picker and folder scan (Storage Access Framework, with a
//!   MediaStore fallback for shared storage);
//! - video playback with Media3 / ExoPlayer.
//!
//! All calls go through one Kotlin command, `control`, with an `action`
//! string. One entry point keeps the bridge small.

use serde_json::{json, Value};
use tauri::{
    plugin::{Builder as PluginBuilder, PluginHandle, TauriPlugin},
    AppHandle, Manager, Runtime,
};

const PLUGIN_IDENTIFIER: &str = "studio.tentuitive.moonfros";

pub struct MobileMedia<R: Runtime>(PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    PluginBuilder::new("mfmedia")
        .setup(|app, api| {
            let handle = api.register_android_plugin(PLUGIN_IDENTIFIER, "MediaPlugin")?;
            app.manage(MobileMedia(handle));
            Ok(())
        })
        .build()
}

/// Runs one action in the Kotlin plugin and waits for its answer.
/// Blocks, so call it only from a worker thread, never from the UI thread.
pub(crate) fn call_blocking<R: Runtime>(
    app: &AppHandle<R>,
    action: &str,
    args: Value,
) -> Result<Value, String> {
    let media = app.state::<MobileMedia<R>>();
    let mut payload = serde_json::Map::new();
    payload.insert("action".to_string(), Value::String(action.to_string()));
    if let Value::Object(map) = args {
        for (k, v) in map {
            payload.insert(k, v);
        }
    }
    media
        .0
        .run_mobile_plugin::<Value>("control", Value::Object(payload))
        .map_err(|e| e.to_string())
}

/// Same as `call_blocking`, on a worker thread so it is safe from async
/// commands.
pub async fn call<R: Runtime>(
    app: AppHandle<R>,
    action: &'static str,
    args: Value,
) -> Result<Value, String> {
    let action_name = action.to_string();
    tauri::async_runtime::spawn_blocking(move || call_blocking(&app, action, args))
        .await
        .map_err(|e| format!("{action_name} task failed: {e}"))?
}

/// Opens the Android folder picker and keeps read access to the chosen folder.
/// Returns `None` when the user closes the picker without choosing.
#[tauri::command]
pub async fn media_pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    let value = call(app, "pickFolder", json!({})).await?;
    Ok(value
        .get("uri")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string))
}

/// Takes the video URI handed to the app from Open With or Share, if one is
/// waiting. Each URI is returned once; `None` means nothing is waiting.
#[tauri::command]
pub async fn media_take_external(app: AppHandle) -> Result<Option<String>, String> {
    let value = call(app, "takeExternal", json!({})).await?;
    Ok(value
        .get("uri")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string))
}

/// Opens the Android share sheet for a library file (a content URI or a file
/// path). The file itself is not copied unless the system needs a cache copy.
#[tauri::command]
pub async fn media_share_file(app: AppHandle, path: String) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("No file was given to share.".to_string());
    }
    call(app, "share", json!({ "path": path })).await?;
    Ok(())
}

/// VLC-style device folder browser: lists the immediate sub-folders and video
/// files inside a granted SAF folder (`uri` is the tree URI, `doc_id` selects
/// a sub-folder; empty means the root of the tree).
#[tauri::command]
pub async fn media_browse_folder(
    app: AppHandle,
    uri: String,
    doc_id: Option<String>,
) -> Result<Value, String> {
    if uri.trim().is_empty() {
        return Err("No folder was given.".to_string());
    }
    call(
        app,
        "browseFolder",
        json!({ "uri": uri, "docId": doc_id.unwrap_or_default() }),
    )
    .await
}
