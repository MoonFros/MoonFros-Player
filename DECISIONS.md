# Decisions

This is a historical engineering log. Old phase labels refer to the original
build plan, not to parts of the shipped application.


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
played 5.76 s of 5.76 s with 0 dropped frames. From Phase 1 the whole mode is
compiled out of release builds by a `if !cfg!(debug_assertions) { return; }`
guard at the top of `run_spike_if_requested`, so a shipped binary has no spike
back door.

## D10 — Filename parser design (Phase 1)

- **No `regex` crate.** The parser uses a hand-written tokenizer plus table-driven
  tag lists. It keeps the crate dependency-light and makes each rule easy to test;
  release names are regular enough that a tokenizer is sufficient.
- **Dots/underscores split, but short decimals stay together.** `2.0` and `5.1`
  are kept as one token (digit run <= 2 on each side), so `Movie.Name.2.0.2012`
  keeps its version and audio layouts survive.
- **Last year wins.** When several 4-digit years appear, the last one in
  year range (1900-2099) is the release year: `Blade.Runner.2049.2017` -> title
  "Blade Runner 2049", year 2017.
- **Anime absolute numbering only in context.** A bare number becomes an episode
  when a leading `[Group]` bracket exists, a parent folder exists, or the number
  follows a `-` (`One Piece - 1015`). This avoids reading `Movie 2` as episode 2.
- **`2.0` is a channel layout only next to an audio codec.** Without an adjacent
  audio tag it stays title text, which is what `Movie.Name.2.0.2012` needs.
  `5.1` and `7.1` are strong enough to be read on their own.
- **Season folders are hints.** `Season 2`, `S02` in a parent folder set the
  season; generic or tech-named folders are skipped. If the file name has no
  title (e.g. `E01.mkv`), the nearest non-season folder becomes the title.
- Public API: `parse_name(&str)` and `parse_path(impl AsRef<Path>)` return
  `ParsedMedia` (title, year, season/episode/absolute, group, tech tags, flags,
  confidence). Both are pure: no I/O, no network.

## D11 — Playback screen and controls (Phase 2)

- **One session at a time.** A single `Mutex<Option<Session>>` in `player.rs`
  owns the libmpv handle and the native child window. Opening a new file
  terminates and destroys the previous session first.
- **Controls sit below the native video surface, not on top of it.** D2 already
  allowed this: HTML cannot paint over a native child window, so the React
  control bar occupies a strip under the video rectangle. A separate transparent
  overlay window is deliberately deferred; the bar is honest, visible, and every
  control works.
- **The React screen measures the video rectangle** with `getBoundingClientRect`
  and passes CSS pixels to `player_open` / `player_set_rect`. Rust multiplies by
  the window scale factor and moves the child window with `MoveWindow`, so DPI
  scaling and window resizes keep video and controls aligned.
- **Status is pulled, not pushed.** The UI polls `player_status` every 300 ms.
  That poll also drains `mpv_wait_event`; without draining, `time-pos` stayed at
  0 in the first Phase 2 run. The queue drain is what makes the clock advance.
- **Phase 1 feeds the screen.** `parse_media` returns the full `ParsedMedia` for
  the home screen, and `player_status` includes parser-derived badges (resolution,
  source, codecs, group, anime/OVA) beside the live mpv codec/hwdec data.
- **Proof without clicks.** `MOONFROS_PLAY=<file>` opens the real `player::open`
  path, plays for `MOONFROS_PLAY_SECONDS`, prints position/hwdec/dropped lines,
  and exits 0 on success. Verified: 5.53 s of 5.76 s, `d3d11va`, 0 dropped.
- **On-screen control self-test.** `MOONFROS_UITEST=1` injects a script into the
  real webview, clicks the actual React buttons (Play sample, Pause, Play,
  sliders, Close), and reads `player_status` after each step. This exercises the
  same handlers a user does. Verified with the dev server running: pause set
  `paused=true`, play resumed, seek reached 3.9 s, volume became 35, and close
  set `open=false`.

## D12 — Library scan and browse (Phase 3)

- **No written phase list exists in the repo.** Phase 3 is taken as *library scan
  and browse*: pick a folder, walk it, parse every file, store it, and show a
  browsable grid. This is the natural step before metadata; recorded here so
  later work does not re-decide it.
- **Scanning uses `walkdir` and the Phase 1 parser.** Every video file becomes
  one `media_items` row plus one `file_identities` row. Re-scan upserts by
  `absolute_path`; files that disappeared are marked `missing=1` instead of
  deleted. No schema change was needed: `0001_init.sql` already has the columns.
- **Folder picker uses `tauri-plugin-dialog`.** The desktop app gets a native
  directory picker; a text path box remains as a fallback and for single-file
  playback.
- **No network and no posters yet.** Cards use parsed titles and a gradient
  placeholder. TMDB/AniList artwork is a later phase.
- **Manual scan only.** `notify`-based live watching is deferred; the UI has
  Add folder and Rescan. This keeps Phase 3 deterministic and testable.
- **Parser fix found by scanning:** absolute paths always have parent folders,
  and the old "any parent folder means anime" rule turned `Movie 2.mkv` into
  episode 2. Anime absolute numbering now requires a leading `[Group]` bracket
  (the dash form still works). Parent folders are still used for season and
  title hints. Parser tests are now 206.
- **Test hooks:** `MOONFROS_DATA_DIR` points the app at a temporary profile so
  scan tests never touch the real library; `MOONFROS_SCAN=<folder>` scans and
  prints a report headlessly; `MOONFROS_UITEST=library` drives the real library
  screen (scan, card click, player check).

## D13 — Metadata providers (Phase 4)

- **No written phase list exists; Phase 4 is taken as metadata matching.**
  The Phase 1 parser gives a title and year; this phase asks a provider for a
  canonical title, year, overview and poster, and shows the best match.
- **AniList is keyless; TMDB needs the user's key.** Anime (`is_anime`/`is_ova`)
  goes to AniList. Everything else goes to TMDB. The key is saved in the local
  `settings` table through a first-run banner; “Skip” leaves movies without
  metadata but never blocks the library.
- **Trait in core, network in the app.** `MetadataProvider` and the candidate
  types live in `moonfros-core`; the `ureq` clients live in
  `src-tauri/providers.rs`. Responses are cached in `metadata_cache` for seven
  days, so repeat lookups do not hit the network.
- **Alias scoring.** AniList's English title (`Frieren: Beyond Journey's End`)
  hid the original query (`Sousou no Frieren`) and picked a spin-off. Candidates
  now carry aliases (romaji, original title) and are scored on all of them.
  Threshold is 0.75 after observing that unrelated titles reach ~0.7 on
  Jaro-Winkler.
- **Path prefix.** `canonicalize()` on Windows returns `\\?\C:\...`; scans now
  strip that for `library_folders.path` and rewrite older rows on the next scan.
  Unit test `folder_path_has_no_verbatim_prefix` plus a real scan cover it.
- **Library scan tests.** Eleven tests in `library.rs` use an in-memory schema
  and temporary folders: add, ignore non-video, rescan/update, two files, parsed
  episode fields, missing, return, prefix strip, old-row cleanup.
- **Proof.** AniList returned id 154587, “Frieren: Beyond Journey's End”, 2023,
  score 1.000, poster and overview. TMDB without a key returns “TMDB API key is
  not set.” The Info button opens the match in a modal with the poster.

## D14 — Playback progress and resume (Phase 5)

- **No written phase list exists; Phase 5 is taken as progress and resume.** The
  schema already had `playback_progress`, and the player already reports a
  position, so this phase joins them. Parser, player, scan and metadata work are
  unchanged.
- **Saving.** The player calls `progress_save` every five seconds while playing
  and once when it closes or ends. The position is clamped to the duration. A
  file counts as watched at 95%. A path that is not in the library, or a zero
  duration, is ignored, so playing a loose file does not create rows.
- **Resume rule.** A card shows a progress bar and `Resume 0:42` when the saved
  position is at least one second, at least one second before the end, and the
  file is not watched. Clicking the card passes that position to the player,
  which seeks once after mpv reports the duration. Watched files start at zero.
- **Continue watching.** Resumable items get their own first row and are removed
  from Movies, Episodes and Other, so no file is listed twice.
- **Proof.** Four tests in `library.rs` cover save/read, the watched threshold,
  an unknown path and a zero duration. The `progress` on-screen test played the
  Frieren card, seeked to 2.5 s, closed, and read back `position_ms=3533`,
  `duration_ms=5758`, `watched=false`. The Continue watching row and the Resume
  label appeared, and reopening the card started playback at 4.10 s instead of
  0.

## D15 — Search and sort (Phase 6)

- **No written phase list exists; Phase 6 is taken as search and sort.** The
  library already holds the data; this phase makes it findable and orderable.
  No schema change: `mi.created_at` is exposed as `added_at` on `LibEntry`.
- **Search** is one box. A word must appear in the title, the relative path,
  or the tags; several words must all match. An empty result shows “No matches
  for …”.
- **Sort** is a select with three options: Title (A–Z), Year (newest first),
  Recently added (newest first, then title). Sorting applies to every row,
  including Continue watching.
- **All work is in the UI.** Filtering and ordering run in React over the
  loaded overview; there are no new commands or tables.
- **Proof.** The `search` on-screen test scans the folder, types “matrix” and
  keeps only the Matrix card, types “zzz” and gets the No matches message, then
  sorts by year and shows Frieren before Matrix. Exit 0.

## D16 — Posters on cards (Phase 7)

- **Reuse `shows`, no new table.** `fetch` upserts a `shows` row on
  `(provider, provider_id)` and points `media_items.show_id` at it. The library
  overview joins `shows` and exposes `meta_title`, `meta_year`, `meta_overview`,
  `meta_poster` and `meta_provider` on `LibEntry`. Schema stays at version 1.
- **No bulk button.** The per-card Info button is the only fetch action. It
  saves the match and reloads the overview, so the card updates at once.
- **`poster_path` holds the provider URL.** A local image cache can fill it
  later with no schema change.
- **Network timeout.** Both providers now give up after 20 seconds instead of
  waiting forever.
- **Proof.** Three new `library.rs` tests cover save-and-read, a second save
  updating one show, and an unknown path staying out of the database (18 tests
  in total). The `posters` on-screen test scans the folder and checks that the
  card shows the saved poster and the image loads: `card poster imgs=1`,
  `poster widths=230`, title `Frieren: Beyond Journey's End`, exit 0.
- **Not proven here:** the live AniList call. On this machine the request now
  ends in `Network Error: timed out reading response` (curl works), so the
  on-screen test used a `shows` row written the same way `save_metadata` writes
  it. The per-card fetch path needs a retry on a normal network.

## D17 — New plan after Phase 7

- The spec addendum of 10 Dec 2026 replaces the old "Phase 7 of 7" idea with a
  larger product plan. `ROADMAP.md` splits it into P1–P9, one phase per step.
- Order: profiles and schema first, then the shell, then pages, then player
  extras, then onboarding and backup. Every phase keeps the rule: no button
  that does nothing.
- Version 1.1 and later items stay out of the roadmap phases.

## D18 — Profiles (P1)

- **Schema v2.** New `profiles` table with one seed row, `Me`. Progress moved to
  `(profile_id, media_item_id)`; `watch_sessions` gained `profile_id`. The
  migration rebuilds `playback_progress` and copies old rows to profile 1.
- **Active profile lives in `settings`.** `active_profile_id`; a missing or
  deleted id falls back to the oldest profile, so startup cannot break.
- **History is written.** The player opens a `watch_sessions` row with
  `history_start` and closes it with `history_end` (end position and seconds).
- **Close saves before it reloads.** The Close button awaits `progress_save`
  and `history_end` before leaving the player, so the library reload sees the
  new position and shows Resume at once.
- **UI.** A profile select and a New profile button sit in the top bar. A new
  profile is named `Profile N` and becomes active. Rename and PIN come later.
- **Proof.** 4 `profiles.rs` tests (default active, create makes active, empty
  name and unknown id refused, broken stored id falls back), 2 new `db.rs`
  tests (default row, v1 progress kept on upgrade), 22 library-side tests and
  217 core tests pass. On-screen `profiles` test: played to 1.93 s, card showed
  Resume, new profile showed no Resume, switching back showed Resume again,
  exit 0.

## D19 — Shell, routes and theme (P2)

- **No router library.** Routes are the URL hash (`#/home`, `#/library`,
  `#/history`, `#/list`, `#/recap`, `#/settings`). A `hashchange` listener keeps
  the page in sync, so back and forward work and there is no new dependency.
- **Pages:** Home (counts and Continue watching), Library (the old screen),
  Recently Watched and Recap (both from `watch_sessions`), My List (empty until
  P5), Settings. No page has a button that does nothing.
- **Theme is data.** `appearance_theme` (`dark`, `light`, `system`) and
  `appearance_accent` (`#rrggbb`) live in `settings`. The document gets
  `data-theme` and two CSS variables; every surface uses the tokens in
  `styles.css`. Five accent presets.
- **System theme** follows `prefers-color-scheme` and listens for changes.
- **Sidebar** collapses to icons; the profile select and New profile button
  moved from the library header to the top bar.
- **Proof.** 3 `appearance.rs` tests (defaults, round trip, bad values), 25 app
  tests and 217 core tests pass, web build 0. On-screen `shell` test: all six
  routes opened with titles, theme flipped from `rgb(7, 8, 15)` to
  `rgb(242, 245, 250)` with `data-theme=light`, accent became `#a78bfa` and was
  stored. Screenshots in both light and dark looked right.
- **Regression check after P2.** The old on-screen tests were run again:
  `search` DONE, `profiles` DONE, `posters` DONE (with a seeded `shows` row),
  and `library` DONE when it ran against a folder that had been scanned — that
  test never scanned on its own, so an empty data dir fails it.

## D20 — Library page (P3)

- **Tabs:** All, Movies, Series, Anime, Needs review, each with a count.
  Series means `kind = episode`; Anime means the `anime` tag from the file name;
  Needs review means no saved metadata yet.
- **Filters:** watched or unwatched, resolution from the file name tags
  (4K/1080p/720p/480p/unknown), and a year list built from the library.
- **Sort:** title, year, recently added, last watched (`playback_progress.updated_at`)
  and runtime (`duration_ms`). Runtime is only known after a file has played;
  unknown runtimes sort last.
- **No rating sort yet.** There is no rating column and the providers do not
  write one. It goes in with P5 ratings instead of showing a control that
  cannot sort.
- **Manage folders:** each folder shows Online or Offline (from the path),
  file and missing counts, Rescan, and Remove. Remove asks for a second click
  (Confirm remove / Cancel), because a Windows dialog cannot be clicked by the
  test. Clean up missing deletes missing file rows and items left with no file.
- **Proof.** 3 new tests (folder state and missing counts, folder remove removes
  items, cleanup drops missing files and empty items): 28 app tests pass, web
  and app builds 0. On-screen `p3` test exit 0: tabs `All 2|Movies 1|Series 1|
  Anime 1|Needs review 2`, Movies showed 1 card, Anime 1, 4K filter showed
  `0 shown`, Cancel kept 2 cards, and Confirm remove left 0 cards.

## D21 — Home page (P4)

- **Hero** picks up to five entries at random when Home mounts (so every
  launch reshuffles), shows poster, title, year, runtime and synopsis, and has
  Play, More info and slide dots. It advances every 8 seconds and pauses while
  the mouse is over it. Without a saved poster it falls back to a gradient.
- **Rows:** Continue watching, Recently added, Movies, Episodes. Genres and
  Top 10 need data the app does not have yet, so they are not shown.
- **Player lives in the shell now.** Any page can start playback; closing it
  bumps a counter that makes the Library reload, so Resume is fresh.
- **More info on Home** moves to the Library page and opens the metadata modal
  for that item (`pendingInfo` prop).
- **The TMDB key moved to Settings → Metadata.** The Library page no longer
  shows a key banner or a key button. The form saves the key and reports it.
- **Proof.** Web and app builds 0, 28 tests still pass. On-screen `home` test,
  exit 0: `PICK 1 OF 3 Sousou no Frieren`, 3 slides, slide 2 showed
  `PICK 2 OF 3 Second Show`, Play opened the player (`open=true`), rows read
  `Continue watching|Recently added|Movies|Episodes`, the Settings key field
  saved (`key saved=true`) and the Library no longer had the key banner.
- **Not looked at on screen.** The Home layout was checked through the DOM, not
  by eye. The page opens behind the Library route for now, so a screenshot of it
  needs a click.

## D22 — History, My List and ratings (P5)

- **Schema v3.** Two per-profile tables: `my_list` (kind `favorite`, ready for
  `later`) and `ratings` (1 up, -1 down). Both cascade with the profile and the
  item.
- **History groups** come from `days_ago`, computed in SQL as the whole days
  between `started_at` and now, in UTC. Groups: Today, Yesterday, This week,
  Earlier. Each row has Resume (start at the saved end position) and Remove;
  Remove deletes only that session, not the progress.
- **My List** lists saved items for the active profile with poster, thumbs and
  Remove. The Info panel on a card gets Add to my list, thumbs up and thumbs
  down, and shows the saved state from the overview.
- **Ratings and list state ride on `LibEntry`**, so cards, the Info panel and My
  List all read one source instead of extra round trips.
- **Proof.** Schema tests updated (v3, the two new tables, the v1 upgrade path),
  3 new library tests (list toggle, ratings per profile, history remove): 31 app
  tests and 217 core tests pass; web and app builds 0. On-screen `p5` test exit
  0: `Today` group with the Frieren row, Remove left `No watch history`, Add to
  my list then `In my list`, the server list had `rating: 1`, My List showed the
  item, a new profile had `Nothing saved yet`, and switching back showed it
  again.
- **Not checked:** a session from an older day, so Yesterday/This week/Earlier
  were not seen on screen. The grouping function is covered by the SQL only.

## D23 — Recap (P6)

- **Totals come from SQL, not the page.** One `recap_get` command groups
  `watch_sessions` by `strftime` key per profile: months as `YYYY-MM`, years as
  `YYYY`. It also returns total seconds, total sessions and distinct titles, so
  the page cannot drift from the database.
- **Page layout:** four stat pills (session count with total time, sessions,
  titles, years), then a bar list By year and a bar list By month. Bar length is
  relative to the biggest month. Month names come from a fixed list, not the
  machine locale, so labels stay stable.
- **Proof.** New test `recap_groups_watch_time_by_month_and_year` writes two
  sessions on different dates (March 2025, January 2026) and checks both bucket
  lists, the totals and the title count: 32 app tests pass, web build 0, app
  build 0. On-screen `p6` test exit 0: two ~1.6 s plays gave
  `history sessions=2 seconds=10`, `recap_get` returned the same 10 s in one
  month (`2026-12`) and one year (`2026`), and the page read `2 sessions total`,
  `By year 2026 10 s · 2 sessions`, `By month December 2026 10 s · 2 sessions`.
- **Not checked:** a real library with many months of history; the buckets were
  proven with two sessions in the same month only.

## D24 — Player extras (P7)

- **Chapters and tracks come from plain mpv properties.** `chapter-list/count`,
  `chapter-list/{i}/time|title` and the same for `track-list` give the data
  without the node API, so no new unsafe code and no new symbols.
- **Intro and credits are chapter titles.** A chapter whose title starts with
  intro/op/opening is the intro; its end is the next chapter's start. A chapter
  starting with credits/ending/outro/ed is the credits; the skip goes to the end
  of the file. Skip buttons only show when such a chapter exists.
- **Track memory** is a setting per show (`track_memory:<parsed title>`) holding
  the chosen audio and subtitle languages as JSON. The player applies it after
  open and retries for a few seconds, because tracks appear after the file
  loads. Changing a track saves the language, not the track id.
- **Next episode** is a library command: the same parsed title, same season, the
  lowest number above the current one. Anime files without a season use the
  absolute episode number and season 0.
- **Quality badges** (4K, 1080p, 720p, HDR, Dual Audio) come from the video size
  and track count while playing, and from the resolution tag in the filename on
  cards until the scanner probes size. They sit on the card poster and in the
  player bar.
- **Recap pill fix:** total watch time now has its own pill with the value first
  (`10 s total watch time` style: value then label), and sessions have another.
- **Proof.** 34 app tests (new: next episode order, quality badges), 217 core
  tests, web and app builds 0. Test media built with ffmpeg: 3 chapters
  (Intro 0–2 s, Episode 2–4.4 s, Credits 4.4–5.76 s) and two audio tracks
  (eng, jpn). On-screen `p7` test exit 0: card badge `1080p`, `intro=0..2`,
  `credits=4.4..5.758`, audio `eng*,jpn`, Skip Intro moved to 3.17 s, the audio
  picker switched to jpn, the end of file showed `Up next: … E02 · playing in
  10s` with Play next / Watch credits / Cancel, Play next opened episode 02, and
  it started on the jpn track from memory.
- **Not checked:** subtitles (the sample has no subtitle track), the auto
  countdown reaching zero, Cancel and Watch credits behaviour, and skip ranges
  from real Blu-ray chapters.

## D25 — First run and empty pages (P8)

- **One flag, not a table.** `onboarding_done` in `settings` decides whether the
  wizard shows. Finishing sets it; a second launch reads it and goes straight to
  the library. Tests can see the flag with `onboarding_status`.
- **The wizard is four steps:** profile name (renames the default profile), first
  folder (scans it with the same command the library uses), TMDB key (optional,
  both the key and the folder steps can be skipped), and a summary with Finish.
  Every step has a Back-free single path, so there is nothing to get stuck on.
- **Empty pages name the next action:** Home and Library send the user to
  Settings with an Open Settings button, History, My List and Recap send them to
  the Library with an Open Library button, and each says what to do.
- **UI tests keep working:** the wizard only shows when no UI-test mode is set,
  or when the mode is `p8`/`p8e`. Older tests start on fresh data dirs and would
  otherwise block on the welcome screen.
- **Proof.** 36 app tests (new: rename rules, onboarding flag), 217 core tests,
  web and app builds 0. Three on-screen runs, all exit 0:
  - `p8` on a fresh dir: welcome, name Sam, folder typed, Scan folder gave
    `Scanned 1 files and added 1.`, key skipped, summary read `Profile: Sam`, the
    library showed the Frieren card, `profiles_list` had `Sam` and
    `onboarding_status` said `complete: true`.
  - `p8keep` on the same dir: no wizard, library still filled.
  - `p8e` on another fresh dir: skipped folder and key, then Library, Home,
    Recently Watched, My List and Recap all showed their empty text, and the
    Library's Open Settings button opened Settings.
- **Not checked:** a wrong folder path in the wizard (the error line was not
  exercised), a real TMDB key in the wizard, and the wizard being reachable
  again from Settings (it is not; P9 does not need it).

## D26 — Backup and restore (P9)

- **One file holds everything.** The database already holds the library, the
  metadata cache, settings and profiles, so a backup is a consistent copy of it
  (`VACUUM INTO`) plus a small header: magic line `MOONFROS-BACKUP-1`, one JSON
  line (schema, profile count, file count, date), then the database bytes.
- **Restore checks before it touches anything.** It validates the magic, parses
  the header, requires a SQLite payload, opens the copy, runs migrations, checks
  `PRAGMA integrity_check`, refuses a schema newer than this build and refuses a
  backup with no profiles. Only then does it close the live connection, remove
  the WAL side files, copy the database into place and reopen it.
- **The app reloads itself** after a restore, so every page shows the restored
  data. UI tests skip that reload (they would lose the script) and check the same
  data through the commands and a page visit.
- **Profile-name fix (reported):** the wizard now hands the renamed profile back
  to the shell as soon as the name is saved, and Finish waits for the profile
  list before closing. The top-right picker cannot render the old name.
- **Proof.** 38 app tests (new: backup round trip, two refusal cases), 217 core
  tests, web and app builds 0. On-screen `p9` exit 0: one play gave 1 history
  row, `Backup saved: 144 KB, schema v3, 1 profiles, 1 files.`, deleting every
  history row left 0, `Restored schema v3 with 1 profiles and 1 files.` brought
  the row back (`history after restore=1`) and Recently Watched showed Frieren
  again. Re-run `p8` ends with `profile picker=Sam`.
- **Not checked:** a restore of a large library, and the automatic reload after
  restore outside test mode.

## D27 — Old-schema restore, big library and the installer

- **Old backups are migrated on restore.** `an_older_schema_backup_is_migrated_on_restore`
  builds a real v1 database (only migration 0001, with a folder, a file,
  progress and a settings row), wraps it in the normal backup container with a
  `schema_version: 1` header, and restores it into a current app database. The
  test does not restore: it asserts the header keeps v1, the live file reports
  `SCHEMA_VERSION` (3), `my_list` and `ratings` now exist, and the old settings
  row and progress (now stamped with profile 1) survived.
- **A larger library round-trips.** `a_large_library_survives_a_round_trip`
  writes 300 items, files and watch sessions, backs up (over 100 KB), deletes
  everything and restores. Files, items and sessions all come back at 300 and the
  header reports 300 files. The run takes about 8 s.
- **The installer ships libmpv.** `bundle.resources` copies `lib/libmpv-2.dll`
  next to the installed exe, because the app loads it from its own folder.
- **Not checked:** a restore of a real multi-terabyte library, and a restore that
  is interrupted halfway.

## D28 — Details upgrade: offline details, discovery, filters, health, bookmarks

- **Details are a cached JSON column, not a new set of tables.** Migration 0009
  adds `shows.details_json`, `shows.enriched_at` and `shows.enrich_attempts`,
  plus a `bookmarks` table. `TitleDetails` (genres, cast, directors, writers,
  studios, keywords, ratings, runtime, episode counts, language, country,
  content rating, network, anime format and status) is parsed by pure functions
  in `moonfros-core` (`details.rs`) and stored as one JSON document per show.
  Old databases upgrade in place; the library view and all features keep
  working with `details: null`.
- **Enrichment never rescans and never changes matches.** `metadata_enrich_batch`
  fills details only for shows that already have a provider id, in small
  batches, and stops retrying a title after 5 attempts. Refresh all resets
  `enriched_at` without deleting the old details first, so offline users keep
  what they had until fresh data replaces it. Enrichment never touches provider
  ids, titles, posters or watch data.
- **Recommendations are explainable and pure.** `recommend.rs` scores titles by
  genres 25, keywords 25, cast 15, director/writer 10, era 10, studio 5,
  language/country 5, viewing 5, and returns the reasons and a strength label
  (“Strong match”, “Good match”, “Similar”). Both the “More like this” rows and
  the Home “Because you watched” rows show those reasons on the card.
- **Discovery rows are built from cached data only.** `discover_get` builds
  “Because you watched”, “Your next episode”, “Hidden gems”, “Top rated”, “Anime
  corner”, “Watch again” and “Recently added”. Rows with nothing meaningful to
  show are left out, so the Home page never shows an empty shelf.
- **Library health is read-only.** `library_health` lists missing files,
  duplicate episodes or movies, titles without metadata, and counts of matched
  titles with and without details. Nothing is deleted or changed.
- **Filters run locally.** Movies and TV pages filter by genre, decade and
  rating using the cached details; text search also matches cast, crew, genres
  and keywords. Filters show only options the library has.
- **Filename cleanup removes only zero-padded ordering numbers.**
  `01 Silent Voice` becomes `Silent Voice`, while `The 100`, `12 Angry Men`
  and `01` stay as they are.
- **Bookmarks live per profile; subtitle look lives on the device.** Bookmarks
  are stored in the database against the active profile. Subtitle size and
  position are saved in the webview's local storage and applied through
  `player_subtitle_style` (mpv `sub-font-size` and `sub-pos`) when a video
  opens. If mpv refuses a property, the error is ignored and playback continues.
- **Player safety.** The only player change is the added subtitle-style command
  and UI controls in the existing adjust panel; `player_open`, seeking, audio,
  subtitle tracks, chapter skip and next-episode logic were not changed.
- **Test hook.** `uitest_seed_details` exists only for on-screen tests in debug
  builds and refuses to run in release builds.
- **Not built yet (kept for later):** watch party, watch calendar, multiple
  watchlists, reviews, title compare, custom artwork, collections and trivia.
  The mobile app comes after the PC app.
- **Proof.** 231 core tests and 62 app tests pass; `npm run build` passes (0
  errors). The new on-screen mode `upgrade` (debug build, temp data folder)
  exited 0: it seeded details for 4 titles without the network, then checked:
  Home rows Because you watched / Hidden gems / Top rated / Watch again / Anime
  corner / Recently added; Movies filters (2 → 1 by genre + 1990s, Clear
  filters → 2); the movie details page (Cast, Director, More like this,
  Resume); the player opened The Matrix (40.0 s), saved a bookmark at 10.7 s,
  jumped back to it, removed it, changed subtitle size to 60 (saved, and a
  screenshot still worked); Settings showed Details and recommendations and
  Library health (`details saved: 4 of 4 matched titles`); Recap showed Your
  viewing personality, Favourite genre, Top titles, Most-watched genres and
  actors.
- **Not checked:** the live TMDB/AniList enrichment calls (no key and network in
  the test run); the on-screen run used seeded details instead. The older
  on-screen modes were not re-run this session; the Rust suites cover the
  parser, matching, database, scanner, player helpers and recap logic.

## D29 — Movie info pages, richer details, Recap charts and update check (1.1.0)

- **Version 1.1.0.** The app version is bumped in `package.json`, `Cargo.toml`
  and `tauri.conf.json` so a new build is easy to tell apart from the old one.
- **Movies open their own info page.** Home movie cards and Movies page cards
  open the movie details page, like series cards open the series page. The
  hover preview still has Play, and movie cards get a small Play overlay
  button. The details page keeps the existing facts, adds My List toggle and
  the movie's bookmarks (play from a bookmark or remove it).
- **Details JSON exposes more.** `TitleDetails` gains `cast_details` (name,
  character, photo), `tagline` and `original_title`. TMDB cast photos use
  `w185` profile paths; AniList characters use their `large` image and role.
  Old cached details still parse because every new field has a serde default.
- **Details pages show cast cards.** Both pages show a fact grid (first aired,
  status, network, language, country, rating class, runtime, studio, director,
  writer) and a row of round cast photos with role names. A missing photo
  falls back to the first letter.
- **Home genre tiles.** Genres from cached details become tiles under the
  hero; clicking one opens the Movies page with that genre filter already set.
- **Recap charts.** The page gets a header with totals, a movies vs episodes
  ring, and vertical bar charts for months, weekday and hour of day. Watch
  time per weekday and per hour comes from the same `recap()` SQL pass, so the
  page still cannot drift from the database. Existing lists and personality
  cards stay.
- **Update check is opt-in and report-only.** Settings → App updates saves a
  release JSON address (GitHub latest-release API or `{version, url}`), fetches
  it with a 15-second timeout, compares numeric versions and shows the download
  address. It never downloads or installs anything. There is no update server
  or git remote for this project yet, so no default address is shipped.
- **Proof.** 231 core tests and 66 app tests pass (new: version compare, release
  parse, bad source errors, TMDB and AniList cast card parsing); `npm run build`
  passes. The release build is made with `npm run tauri build`.

## D30 — Large artwork, new details hero, GitHub releases, splash and player overlay fix (1.2.0)

- **Version 1.2.0.** Bumped in `package.json`, `Cargo.toml`, `Cargo.lock`,
  `tauri.conf.json`.
- **Large dedicated artwork.** New matches ask TMDB for w780 posters and
  `original` backdrops, and AniList for `extraLarge` covers (plus banner).
  Existing libraries are upgraded on start: old w342/w500 poster links become
  w780, old w500/w780/w1280 backdrops become `original`, AniList
  `/cover/large/` becomes `/cover/extraLarge/`, and stale local poster files
  are cleared so the larger picture is saved on next load.
- **Details hero.** Movie and series pages use a full-bleed backdrop with no
  blur, a dark gradient scrim, a poster card and a large title. Circular glass
  buttons hold My list and Info; the main Play button stays a pill.
- **Updates live on GitHub.** The app asks
  `api.github.com/repos/MoonFros/MoonFros-Player/releases/latest`; the manual
  source field and its command are removed. The result lists the release
  notes as short lines. A popup at start shows the new version and what
  changed, with a Download zip button that opens the browser. The app never
  installs by itself.
- **Zip releases.** `.github/workflows/release.yml` builds on a `v*` tag,
  downloads `libmpv-2.dll` from the shinchiro mpv Windows build, builds the
  app, packs `MoonFros Player.exe` + `libmpv-2.dll` into
  `MoonFros-Player-<tag>-win64.zip`, and publishes a GitHub release with
  `RELEASE_NOTES.md` as the notes.
- **Tentuitive Studios and splash.** The rail footer shows Tentuitive Studios
  again. A skippable opening screen shows the studio, the app name and the
  slogan, and closes by itself after 3.4 seconds.
- **Player overlay fix.** Closing the player no longer waits for the native
  window. The Rust side hides the video child, destroys it, then repaints the
  webview host and the top window at once. A debug command
  `uitest_video_windows` proves no video window is left; the on-screen test
  checks it is 0 after closing the player.

## D31 — Start on Home, tap-to-skip splash, quiet Fix video reminder (1.2.1)

- **Version 1.2.1.** Bumped in `package.json`, `Cargo.toml`, `Cargo.lock`,
  `tauri.conf.json`.
- **Start on Home.** Shell starts with `page = "home"` and resets the hash to
  `#/home` with `history.replaceState` at launch, so the app never opens on
  Library, whatever page was open last time.
- **Tap anywhere to skip.** The splash closes when the user clicks or taps
  anywhere on it (Enter, Space and Esc also work). The Skip button is gone;
  a quiet line at the bottom says "Tap anywhere to skip". It still closes by
  itself after 4 seconds.
- **Fix video reminder.** The player controls carry a quiet "Fix video" pill.
  A hint line appears when frames are dropping, when a backup video output is
  in use, or when the picture freezes. The help panel mentions Fix video too.
- **Player robustness.** A watchdog checks the playback position every second.
  If the picture stays frozen for 5 seconds while playing, the app switches
  video output once by itself, and then shows the Fix video hint. `player_fix_video`
  keeps the viewer's time, volume, speed and pause state, and the old output
  stays alive until the new one works.

## D32 - 1.4.0: player overlay rebuild, phone folder library, auto-find, remove and status cleanup

- **Version 1.4.0** in `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`,
  `Cargo.lock` and `tauri.conf.json`. Android takes `versionName` and
  `versionCode` (1004000) from the same config.
- **One player component for both platforms (`src/player/`).** The native video
  plane (libmpv child window on Windows, Media3 `PlayerView` on Android) sits
  behind a transparent WebView. All controls are an overlay, so showing chrome,
  menus, subtitles or gestures cannot resize or move the picture. Fullscreen is
  a state of its own; pointer movement only reveals controls.
- **PiP** takes the video's aspect ratio and fills the small window edge to edge.
  Chrome is overlay only. Desktop window controls, PiP and shortcuts stay hidden
  on Android.
- **Android player** starts full screen with no fullscreen button. Orientation
  (auto / portrait / landscape / locked) is a player setting and survives
  rotation. Touch gestures are recognised in the page: single tap, double tap
  seek, horizontal seek, vertical volume/brightness, long-press speed and a
  screen lock.
- **Android scan permission.** `@TauriPlugin` declares `READ_MEDIA_VIDEO`
  (alias `videoLibrary`, 13+) and `READ_EXTERNAL_STORAGE` (alias
  `externalStorage`, 10-12). `scanFolderWithPermission` asks once, then runs the
  scan; a refusal still runs the SAF tree walk.
- **Mobile Library is a folder browser.** `media_browse_folder` lists one SAF
  folder level and `MobileLibrary` renders it with an Up button; Home keeps the
  arranged rows. Desktop Library is unchanged.
- **Auto-find metadata.** `metadata_autofind` groups unmatched titles, skips
  titles that failed within 6 hours unless `force` is set, fills only empty
  metadata, and emits `autofind-progress`. The shell runs one quiet pass at
  start; Settings has the on-demand button.
- **Remove movie / series** on the details pages uses
  `library_title_remove` / `library_series_remove` with a second-click
  confirmation. They delete database rows only; files stay on disk.
- **Status lifecycle.** Folder status and missing-file notices are persisted
  (`0011_library_health.sql`) so a real change is announced once across
  restarts; resolved warnings disappear from the active list.
- **Non-video files** are filtered in every scan path and `purge_non_video`
  cleans older rows on overview and scan without touching files.
