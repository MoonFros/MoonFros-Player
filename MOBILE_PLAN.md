# MoonFros Player — Android app plan

The Android app uses the same code as the desktop app: Tauri 2, the React user
interface in `src/`, and the Rust core in `crates/moonfros-core`. There is no
second user interface to keep in step.

Choices you made:

- Stack: Tauri 2 mobile (React).
- Platform: Android first. iPhone can follow later; most of this plan applies.
- Video source: phone storage and the SD card.

No telemetry. The TMDB key stays on the phone.

## What the first Android version must do

1. Scan video folders on the phone and on the SD card.
2. Play local files. Hardware decoding first, software decoding as a fallback.
3. Match titles with TMDB (movies) and AniList (anime), using the same rules as
   the desktop app.
4. Keep the library on the phone: Continue watching, My list, history,
   bookmarks, profiles.
5. Look like the desktop app: dark screens, large artwork, details page.

## How the code is arranged now

- `src-tauri/src/main.rs` is a small desktop entry point. It calls
  `moonfros_lib::run()`.
- `src-tauri/src/lib.rs` holds the app. Both the desktop start and the Android
  start call `run()`.
- `src-tauri/src/player.rs` plays video on Windows with libmpv. It builds only
  on Windows.
- `src-tauri/src/player_mobile.rs` holds the Android player commands. It has the
  same command names and the same data shapes, so `src/App.tsx` needs no
  change. It sends each command to the Kotlin `MediaPlugin` and maps the answer
  into `PlayerStatus`.
- `src-tauri/src/mobile_media.rs` is a small app-local Tauri mobile plugin
  (`mfmedia`) that connects Rust to `MediaPlugin.kt`
  (`src-tauri/gen/android/app/src/main/java/studio/tentuitive/moonfros/`).
  One Kotlin command, `control`, takes an `action` name for every call.
- `app_paths` gets the Android app data folder from Tauri at startup. Logs and
  the database go there, as they go to `%APPDATA%\MoonFros` on Windows.
- The Windows-only dependencies (`windows-sys`) build only for Windows.

## Steps and status

### M0 — Build the app shell (done for arm64 debug)

- [x] Rust Android targets installed (`aarch64`, `armv7`, `i686`, `x86_64`).
- [x] Android NDK r27c and command-line tools unpacked into the SDK.
- [x] `tauri android init` makes the Gradle project under `src-tauri/gen/android`.
- [x] `tauri android build --debug --target aarch64 --apk` makes
  `src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`.
  It carries only `arm64-v8a` and no `libmpv-2.dll`.
- [ ] Install and open the APK on a phone (no phone or emulator connected yet).
- [x] Desktop still builds: `npm run tauri build` makes
  `target/release/bundle/nsis/MoonFros Player_1.3.0_x64-setup.exe` together
  with `target/release/moonfros.exe`.
- Build note: the Android manifest no longer lists video file types, because
  those came from the Windows-only config. It now lists the app's own Open With
  and Share targets. Use `--no-daemon` for Gradle
  (`GRADLE_OPTS=-Dorg.gradle.daemon=false`) if a killed build leaves a bad
  daemon registry.
- Release signing: `app/build.gradle.kts` reads `gen/android/keystore.properties`
  (git-ignored) when present. CI writes it from the `ANDROID_KEYSTORE_BASE64`,
  `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD` Actions secrets; without
  those secrets the release build falls back to the debug key so the APK
  still installs.

### M0b — Phone look and splash (done for arm64 debug)

- [x] App icon fixed. `tauri android init` left the wrong art in
  `src-tauri/gen/android/app/src/main/res/mipmap-*`. The res files now come from
  `src-tauri/icons/android/` (the frog mark). Added
  `res/mipmap-anydpi-v26/ic_launcher.xml` and `ic_launcher_round.xml` (adaptive
  icon, dark `#0B1020` background) and `android:roundIcon` in the manifest.
- [x] Native splash with AndroidX `core-splashscreen`: background `#090A0F`, the
  frog mark, theme `Theme.moonfros.Splash` on `MainActivity`. The React splash
  screen now runs on desktop only, so Android never shows the desktop layout
  first.
- [x] Mobile shell in `src/mobile.tsx`: compact header with back, search and
  profile, plus a five item bottom bar (Home, Movies, TV shows, Library,
  Settings). Safe-area padding, 44dp touch targets, full-screen search.
  The desktop rail and window controls do not render on Android.
- [x] App-like base: viewport locked (no pinch or double-tap zoom), WebView
  zoom and text scale locked at 100%, no overscroll, no long-press menu, no
  desktop shell flashed before `app_platform` answers.

### M1 — Files on the phone (built, not yet tried on a phone)

- [x] Android folder picker (Storage Access Framework, `ACTION_OPEN_DOCUMENT_TREE`)
  through `media_pick_folder`. The chosen folder gets a lasting read grant, so
  it stays open after a restart. The SD card is a normal folder in the picker.
- [x] Folder scan: `MediaPlugin.kt` walks the picked folder with
  `DocumentsContract`. On Android 10+ it also asks MediaStore for the folder and
  merges both lists in a `LinkedHashMap` keyed by the normalized path inside the
  picked folder, with SAF entries winning, so the same video is never listed
  twice. `library_scan` keeps its name: a `content://` path goes to the phone
  scan, any other path to the desktop scan.
- [x] Revoked or restricted folder access: when the tree walk is denied and
  neither SAF nor MediaStore found anything, the scan rejects with a plain
  explanation instead of an empty folder. If MediaStore still finds videos,
  the scan returns them with a warning that access is restricted and the
  folder row shows the warning with a "Pick folder again" button. That button
  runs the system picker again and relocates the folder with
  `library_folder_relocate`, which validates the new `content://` grant before
  touching the library. Folder paths are shown as "Shared storage › Movies"
  instead of a raw URI, and nothing is deleted when access is lost.
- [x] Open With: the manifest accepts `ACTION_VIEW` for `content` and `file`
  videos, `MainActivity` captures the first URI (and `onNewIntent` while
  running), takes a persistable read grant when offered, and tells the page
  with an `mf-external-open` event. The page pulls the URI once through
  `media_take_external` and opens it in the player without adding a history
  entry.
- [x] Share: the player bar has a Share button on Android. It calls
  `media_share_file`; `MediaPlugin` builds an `ACTION_SEND` chooser with a read
  grant, passing `content://` URIs straight through and wrapping app-private
  paths with a `FileProvider` (copying outside its roots into the cache).
- [x] Files are stored with the content URI as `absolute_path` and the display
  path inside the folder as `relative_path`. Titles, seasons and episodes come
  from the same parser. Folders and files live in the same tables, so the
  library, progress, history and profiles work as on the desktop.
- [x] The Library page hides the typed path box on Android and uses the system
  picker for "Add folder".
- [ ] Try it on a phone: pick a folder, scan, restart the app, check the list,
  then revoke access in system settings and check the "Pick folder again"
  flow, Open With and Share.

### M2 — Video playback (built, not yet tried on a phone)

- [x] Media3 / ExoPlayer in `MediaPlugin.kt` (dependencies
  `androidx.media3:media3-exoplayer:1.5.1` and `media3-ui:1.5.1`). Hardware
  decoding first, software decoding as the Media3 fallback.
- [x] The video view is placed over the React video area and sized from the
  rect the page sends. Touches pass through it to the page, so the React
  controls, seek bar, speed, audio and subtitle lists work. A tap on the video
  plays or pauses.
- [x] All existing command names stay: `player_open`, `player_status`,
  `player_toggle_pause`, `player_seek`, `player_seek_relative`,
  `player_set_volume`, `player_set_speed`, `player_set_mute`,
  `player_set_rect`, `player_close`, `player_cycle_track`,
  `player_toggle_subtitles`, `player_track_select`, `player_track_memory`,
  `player_subtitle_style`, `player_reload`, `player_media_info`, `player_skip`.
- [x] Phone full screen uses a new `player_fullscreen` command that hides the
  Android system bars (the Tauri window full screen call does not exist on
  Android).
- [x] Android-only hides: the keyboard-shortcuts button, Picture-in-Picture,
  and window controls are hidden on Android. Fix video, diagnostics, aspect
  modes (Fit / Fill / Original / Stretch), volume, speed, audio/subtitle tracks
  and subtitles work on the phone.
- [x] Mobile player gestures: tap shows or hides the controls, double-tap
  seeks, vertical swipes change brightness and volume, horizontal swipes seek,
  with an on-screen HUD inside the player bar.
- [x] Phone playback starts full screen at once (no fullscreen button). Orientation is portrait, landscape or auto, with a rotate button and a remembered choice; it never restarts playback. The screen lock blocks accidental touches.
- [x] Auto-hiding controls while playing or full screen; controls come back
  on tap or pointer move.
- [x] Black-screen and frozen-picture detection runs on the phone too: the
  player retries up to two alternate video outputs automatically, shows a
  friendly message, offers a manual Fix video button and keeps diagnostics in
  the app data folder.
- [ ] Try it on a phone: play, pause, seek, resume, tracks, subtitles, full
  screen, back button, next episode, progress saved, gestures, rotation,
  auto-hide and Fix video.
- Note: on Android 10+ the scan asks for the video library permission (`READ_MEDIA_VIDEO` on 13+, `READ_EXTERNAL_STORAGE` below 13) before the MediaStore fallback. If the user says no, the picked-folder walk still runs and needs no permission. Share and Open With pass `content://` URIs and need no storage permission.

### M3 — Metadata and artwork (built, not yet tried on a phone)

- [x] Reuse `crates/moonfros-core` (`details.rs` / `metadata.rs`) and
  `providers.rs`; the network code works on Android.
- [x] One coordinated fetch returns basics, rating, cast/crew and TV season or
  episode in one pass; loading, partial and error states; offline cache and
  Refresh; a good cached value is never overwritten by an empty answer.
- [x] Artwork cache stays in the app data folder.
- [ ] Try it on a phone: match a film and a series, refresh metadata, restart
  offline and check the cache.

### M4 — Mobile user interface (built, not yet tried on a phone)

- [x] Mobile Library is a device folder browser (`MobileLibrary` in `src/App.tsx`, `media_browse_folder`): open a granted folder and walk into sub-folders, tap a video to play it, like a file manager. Add folder, Rescan, Remove (confirmed) and Pick folder again stay under the folder rows. The Home page still arranges the found videos and series.
- [x] Phone shell in `src/mobile.tsx`: compact header with back, search and
  profile, and a five-item bottom bar (Home, Movies, TV shows, Library,
  Settings). The desktop rail, window buttons and drag areas do not render.
- [x] Desktop-only player controls hidden on the phone: window controls,
  Picture-in-Picture and the keyboard shortcuts button. The on-screen keyboard
  handler is skipped on mobile in favour of the touch gestures.
- [x] App-like base: viewport locked, WebView zoom/text scale locked, no
  overscroll or long-press menu, safe-area padding, 44dp touch targets.
- [x] Splash: Android native splash first, then the preloaded app; no desktop
  layout flashed before `app_platform` answers.
- [x] Startup and periodic update checks run on Android too; the APK update
  link opens through the system browser (see below).
- [ ] Test on a phone and on an Android TV later.

## Things to watch

- The APK must not carry `lib/libmpv-2.dll`. The Windows-only bundle entries
  (`resources` and `fileAssociations`) now live in `tauri.windows.conf.json`,
  which Tauri loads only on Windows. `tauri.conf.json` has no DLL path.
- `update_open_url` uses `rundll32` on Windows; on Android it sends an
  `ACTION_VIEW` intent through `MediaPlugin` so the browser opens the APK link
  and the system installer asks the user. Updates are never installed silently.
- Release builds fall back to the debug signing key when no
  `keystore.properties` is present (no `ANDROID_KEYSTORE_*` secrets yet). A
  debug-signed APK installs normally, but moving to a real release keystore
  later needs one reinstall because Android treats it as a different signer.
- MediaStore is only a second source for folder scans. The scan asks for the
  video library permission on Android 10+; if it is refused, the SAF tree walk
  still runs and does not need that permission.
