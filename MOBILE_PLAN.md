# MoonFros Player — mobile app plan

This is a plan only. No mobile code is written yet.

## What the mobile app should do (first version)

- Scan video folders on the device and on a microSD card.
- Play local video files with software and hardware decoding.
- Match titles with TMDB (movies) and AniList (anime) using the same rules as the desktop app.
- Keep a local library: watch progress, "My list", history, bookmarks, profiles.
- Show the same style: dark UI, large artwork, details page, Continue watching.
- Later: cast to a TV, and sync watch progress with the desktop app over the local network.
- No telemetry. The TMDB key stays on the device.

## What we already have

- The Android SDK is installed at `%LOCALAPPDATA%\Android\Sdk` (platforms, build-tools, emulator, platform-tools).
- Flutter is installed at `C:\Develop\flutter`.
- The parser and metadata rules live in the shared Rust core (`crates/moonfros-core`). This code is not tied to Windows.

## Stack options

### Option A — Flutter (recommended)

- The tool is already installed on this PC.
- One code base for Android and iPhone later.
- Video: `media_kit` (libmpv on Android) gives the same playback engine as desktop, or `video_player` for simple files.
- Local database: `sqflite` with the same table layout as the desktop database.
- Rust core: call it through `flutter_rust_bridge`, so the path parser and matching rules are shared, not copied.
- One developer can move fast, and the UI is easy to match to the desktop look.

### Option B — React Native (Expo)

- Shares the React skills and UI ideas with the desktop app.
- Video needs a custom native module (ExoPlayer). libmpv is harder here.
- Rust core would need extra native bridging.

### Option C — Kotlin + Jetpack Compose (Android only)

- Best raw access to Android media APIs (Media3/ExoPlayer, SAF, storage).
- Android only. A second app would be needed for iPhone.
- The Rust core can be reused with a small JNI layer.

## Suggested approach with Flutter

1. Create the Flutter project and set `ANDROID_HOME` to `%LOCALAPPDATA%\Android\Sdk`.
2. Build the shell: home page with Continue watching, Movies, TV Shows, Settings, and a bottom tab bar.
3. Add folder picker (Storage Access Framework), scanner, and a local SQLite database with the desktop schema.
4. Add playback with `media_kit` and a player page with the same controls.
5. Add metadata: TMDB/AniList search, details from `moonfros-core`, artwork cache.
6. Add profiles, My list, history, Recap.
7. Test on the Android emulator, then on a real phone.

## Open questions

- Which stack do you want: Flutter (recommended), React Native, or Kotlin?
- Android only first, or Android and iPhone together?
- Should the phone read files only from local storage and SD card, or also from a server/NAS?
- Should watch progress sync with the desktop app later?
