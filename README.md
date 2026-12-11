# MoonFros Player

A local-first desktop video player and library manager by **Tentuitive Studios**.
*You shall not buffer.*

Windows 10/11 x64 first. Built with Tauri 2 (Rust) + React/TypeScript, playing
video through **libmpv** rather than HTML5 `<video>`, so MKV/HEVC/ASS content
plays exactly as it would in mpv.

## Status

P7 of the new roadmap — player extras. The player reads chapter markers to show
Skip Intro and Skip Credits, remembers the audio and subtitle language per show,
counts down to the next episode with Watch credits and Cancel, and shows quality
badges (4K, 1080p, 720p, HDR, Dual Audio) on cards and in the player. The Recap
page, My List, ratings, grouped history, the Home page, library tabs, settings
key, themes and profiles from earlier phases still work.

## Requirements to build

- Rust stable with the `x86_64-pc-windows-msvc` target
- Node.js 20+ and npm
- Visual Studio Build Tools with the C++ workload and a Windows 10/11 SDK
- WebView2 runtime (preinstalled on Windows 11 and current Windows 10)

## First run

```bash
npm install
# libmpv must be present before the player will start
npm run tauri dev
```

### libmpv (`src-tauri/lib/libmpv-2.dll`)

Native binaries are gitignored, so a fresh clone needs this step:

```bash
mkdir -p src-tauri/lib
curl -L -o /tmp/libmpv.zip \
  https://github.com/mpv-player/mpv/releases/download/v0.42.0/libmpv-v0.42.0-x86_64-w64-mingw32-lgpl.zip
unzip -j /tmp/libmpv.zip -d src-tauri/lib
```

Originally this project used LGPL libmpv builds so the application's own licence
stays ours. See `DECISIONS.md` for why.

## Layout

| Path | What lives there |
| --- | --- |
| `crates/moonfros-core` | Pure Rust: filename parsing, matching, models, database. No UI, no network. |
| `src-tauri` | Tauri shell: windows, commands, scanning, metadata providers, libmpv host. |
| `src` | React/TypeScript interface. |

## Logs and data

- Database: `%APPDATA%\MoonFros\moonfros.db`
- Logs: `%APPDATA%\MoonFros\logs\`
