# Decisions

Every non-obvious choice made while building MoonFros Player, with the reason.
Rule of the project: if something is ambiguous and the answer is reversible,
decide here instead of asking.

## D1 — Playback engine: libmpv, LGPL build, runtime-loaded

- We use the **LGPL** libmpv build, not the GPL one, so the app's licence stays
  Tentuitive Studios' choice and we do not inherit mpv's GPL obligations.
- libmpv is loaded **at runtime** with `libloading` from `libmpv-2.dll` instead of
  link-time linking. The upstream Windows release ships only a MinGW import
  library (`libmpv.dll.a`), which MSVC cannot consume; runtime loading also lets
  a missing DLL produce a readable in-app error instead of a silent crash at
  startup.
- Where the DLL is looked for, in order:
  1. next to the executable (packaged install),
  2. `src-tauri/lib/libmpv-2.dll` (development).
- Version pinned for Phase 0: **mpv v0.42.0, x86_64-w64-mingw32-lgpl**.

## D2 — How video is embedded (decided after the Phase 0 spike)

The spike in Phase 0 is what settles this. Candidates were:

1. `tauri-plugin-libmpv` (third party, ships its own wrapper DLL),
2. our own Win32 child HWND handed to libmpv via `wid` (chosen),
3. a separate borderless mpv window driven over JSON IPC and parented into the app.

Option 2 is chosen because it needs no third-party wrapper, gives us direct
access to mpv's property API for our own player UI, and keeps the surface small
enough to port per-platform later (the child-window code is 100% isolated in
`src-tauri/src/mpv/win32.rs`). Plugins break on Tauri upgrades; a `wid` + FFI
shim is stable API surface that has not changed in a decade.

**Consequence to design around:** a native child window is painted by the GPU,
not by Chromium, so HTML cannot be drawn *over* the video. All player controls
therefore live in a separate transparent frameless Tauri window overlaying the
video (or outside the video rectangle). This is a Phase 2 concern, recorded now
so it is not discovered late.

## D3 — Project layout

```
crates/moonfros-core   pure Rust: parsing, matching, models, DB schema. No Tauri,
                       no network, no Windows APIs. Reusable on macOS/Linux/mobile.
src-tauri              Tauri shell: windowing, commands, scanning, metadata
                       providers, libmpv host.
src                    React/TS UI.
```

The parser and matcher live in `moonfros-core` so they can be unit-tested
without a GUI and reused by a future mobile/CLI build.

## D4 — Styling: Tailwind CSS 4

Tailwind 4 with the first-party `@tailwindcss/vite` plugin. No `tailwind.config.js`
and no PostCSS chain, which is one less moving part than Tailwind 3; theme values
live in CSS. Framer Motion is added only when the banner/card transitions arrive
(Phase 2), not before.

## D5 — Database

SQLite through `rusqlite` with the `bundled` feature (no system SQLite
dependency, identical behaviour on every machine). Migrations are applied from
day one and tracked with `PRAGMA user_version`. Database file:
`%APPDATA%\MoonFros\moonfros.db`.

## D6 — Logging

`tracing` + `tracing-subscriber`, writing to `%APPDATA%\MoonFros\logs\moonfros.log`
with daily rotation, plus a panic hook that records the backtrace. Every startup
logs the app version and the schema version so a bug report is diagnosable.

## D7 — Spike sample media is not committed

Test clips live in `samples/` and are gitignored. The Phase 0 spike uses
`samples/spike_sample.mkv` (2.8 MB, 5.8 s, 1920x1080 H.264 + AAC, real Matroska —
magic `1a45dfa3`) from download.samplelib.com. It was chosen after test-videos.co.uk
served MP4 bytes from `.mkv` URLs; the container had to be a genuine MKV for the
test to mean anything.

## D8 — Native binaries are not committed

`src-tauri/lib/` (libmpv DLLs, ~50 MB) is gitignored. A `scripts/fetch-libmpv.sh`
note in the README explains how to restore it, so the repo stays small and no
third-party binary licence is baked into history.

## D9 — Headless spike mode

The playback spike can also run without a human clicking anything: start the app
with `MOONFROS_SPIKE=1` and it runs the same `spike_play` command against its own
window, prints the report to stdout, and exits with 0 on success / 1 on failure.
Same code path as the button, so terminal output is real evidence rather than a
second implementation that could drift. Verified on Windows: mpv v0.42.0,
VO `gpu-next` on `d3d11[nv12]`, hardware decode `d3d11va`, 1920x1080 H.264 + AAC,
played 5.76 s of 5.76 s with 0 dropped frames. It is not compiled out of release
builds yet; gate it behind a debug/build flag before shipping Phase 1.
