# MoonFros Player

A private, local-first media centre for Windows 10/11 and Android 7.0+. Point it
at the folders you already have (or pick a phone folder through Android's system
picker); it indexes them, fetches artwork and show details from TMDB or AniList,
and plays them through **libmpv** on Windows and **Media3 / ExoPlayer** on
Android — behind an interface built like a streaming service.

*You shall not buffer.*

## What it does

- **Streaming-style Home** — featured hero, Continue Watching, Top 10, TV shows,
  Movies, Recently Added and "Because you watched" rows, with hover previews
  that show artwork, synopsis, quality badges and the first episodes.
- **Shows from folders** — every folder of episodes becomes one series. Open a
  series for its full episode list, season filters and an episode search.
  Searching an episode in the top bar still takes you to its series page.
- **Editable metadata search** — automatic matching can be overridden. Type any
  search words and a year, choose TMDB or AniList, and apply a result to the
  whole series with one click. A Settings → Test key button validates TMDB keys.
- **A real player** — libmpv with automatic video-output fallback (Direct3D 11,
  gpu-next, ANGLE and legacy fallbacks) so a driver or codec cannot leave you
  with sound and a black picture. Sidecar and embedded subtitles (ASS/SRT) load
  and render; audio and subtitle language memory is per show.
- **Player tools** — chapter skip, intro/credits skip, next-episode countdown,
  episode drawer, media info, picture/subtitle/audio timing controls, A–B loop,
  frame stepping, screenshots, mini player, speed control and a full mpv/VLC-style
  keyboard map (press `?` in the player).
- **Details, discovery and health** — an offline cache of genres, cast
  (with photos and roles), crew, taglines, keywords, ratings, runtime and
  status for each title; explained “Because you watched” rows with reasons;
  similar titles on each details page; smart filters (genre, decade, rating)
  and a details page for both movies and series with backdrops, cast cards,
  facts and your bookmarks; a library health report for missing files,
  duplicates and unmatched titles; and a Recap with charts by month, weekday
  and hour, a movies vs episodes ring, top genres, actors, directors, titles
  and a viewing personality.
- **Android app** — same library, progress, profiles and artwork on a phone.
  Pick folders with Storage Access Framework, play in landscape with ExoPlayer,
  use tap/double-tap/swipe seek, volume and brightness, share the playing video,
  and open videos from other apps with Open With or Share. Revoked folder access
  is explained and fixed with "Pick folder again" without deleting anything.
- **A player that recovers** — auto-hiding controls, remembered Fit / Fill /
  Original / Stretch aspect modes, one-tap playback speed presets (0.5×, 0.75×,
  1×, 1.25×, 1.5×, 2×) with 0.25× fine-tuning, desktop Picture-in-Picture,
  automatic black-screen and frozen-picture detection with Fix video retries,
  a manual Fix video button, and on-device diagnostics on both Windows and
  Android.
- **A library that looks after itself** — background checks, Scan for Changes,
  Review and Rescan modes, New Content Discovered held for review, per-folder
  and per-file Check Again / Locate / Remove (database only, confirmed) /
  Ignore tools, and Available, Drive Disconnected, Folder Missing and File
  Missing states. Offline folders never count as deleted.
- **App updates from GitHub** — the app asks `MoonFros/MoonFros-Player` at start
  and periodically. The popup lists the real release notes and offers Update
  Now, Later and View Changes. On Windows the portable zip is downloaded over
  HTTPS, checked against the published SHA-256 (SHA256SUMS.txt or the GitHub
  asset digest), staged, swapped in by a helper after the app exits and
  relaunched without touching `%APPDATA%\MoonFros`. On Android the APK is opened
  through the browser so the system installer asks first. Releases are built by
  `.github/workflows/release.yml` on `v*` tags.
- **Large artwork and new details hero** — movie and series pages use a crisp
  full-size backdrop with a poster card; posters, backdrops and AniList covers
  use the larger image sizes.
- **Profile bookmarks and subtitle look** — save moments in a file and jump
  back to them, and change subtitle size and position from the player panel
  (the setting is remembered).
- **Profiles and history** — separate progress, ratings, My List and watch time
  per profile, with grouped history and a yearly/monthly Recap.
- **Your data stays yours** — one SQLite database, one-file backup and restore,
  no account, no server and no telemetry.
- **Native app feel** — frameless window with a custom title bar (drag region and
  minimise / maximise / close controls), no browser context menu, no text
  selection, hidden scrollbars and smooth transitions throughout.

## Requirements to build

- Rust stable with the `x86_64-pc-windows-msvc` target
- Node.js 20+ and npm
- Visual Studio Build Tools with the C++ workload and a Windows 10/11 SDK
- WebView2 runtime (preinstalled on Windows 11 and current Windows 10)

For Android builds: Android SDK with platform 37, build-tools 36, NDK
`27.2.12479018`, JDK 21 and the `aarch64-linux-android` Rust target. Release
APKs are signed from the repository Actions secrets `ANDROID_KEYSTORE_BASE64`,
`ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`; when they are not configured
the workflow signs the APK with the debug key so it still installs.

## Install and run

```bash
npm install
npm run tauri dev      # development
npm run tauri build    # installer + portable bundle
```

`libmpv-2.dll` is bundled in the installer. For a fresh source checkout the DLL
must be placed in `src-tauri/lib` before building (native binaries are gitignored):

```powershell
New-Item -ItemType Directory -Force src-tauri/lib
Invoke-WebRequest -Uri "https://github.com/mpv-player/mpv/releases/download/v0.42.0/libmpv-v0.42.0-x86_64-w64-mingw32-lgpl.zip" -OutFile libmpv.zip
Expand-Archive -Path libmpv.zip -DestinationPath src-tauri/lib -Force
```

The project uses LGPL libmpv so the application's own licence stays ours. See
`DECISIONS.md` for the engineering reasoning behind that and other choices.

## Checks

```bash
npm run build           # TypeScript + production bundle
cargo test --workspace  # parser, matcher, database, scanner and player helpers
```

## Where data lives

| Item | Path |
| --- | --- |
| Database | `%APPDATA%\MoonFros\moonfros.db` |
| Logs | `%APPDATA%\MoonFros\logs\` |
| Screenshots | `Pictures\MoonFros\` |
| Bundled video engine | next to `moonfros.exe` as `libmpv-2.dll` |

## Project layout

| Path | Contents |
| --- | --- |
| `crates/moonfros-core` | Pure Rust: filename parsing, matching, models, database. |
| `src-tauri` | Tauri shell: commands, scanning, providers, libmpv host, native video window. |
| `src` | React/TypeScript interface (`App.tsx` screens, `ui.tsx` shared streaming UI). |
