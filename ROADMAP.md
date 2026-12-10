# MoonFros Player — Roadmap after Phase 7

Source: the spec addendum of 10 Dec 2026 ("App Structure and Features").
The addendum is much larger than the first seven phases. It is split into
small phases. Each phase must build, pass its tests, get an on-screen proof,
and be committed before the next one starts.

Rule kept from the first seven phases: no dead buttons. A button either works
or is not shown.

## P1 — Profiles and schema v2

- New `profiles` table (name, avatar, pin, is_kids, accent color).
- One default profile on first run.
- `profile_id` on progress, watch sessions, ratings and My List rows.
- Progress and history read and write for the active profile.
- Profile switcher in the top bar; "Who's watching?" when more than one.
- Proof: two profiles keep separate progress and history; tests cover the
  default profile and the switch.

## P2 — App shell, routes and design tokens

- Collapsible left sidebar, top bar, content area.
- Routes: Home, Library, Recently Watched, My List, Recap, Settings.
- The current library screen moves into Library unchanged.
- Colors, sizes and spacing become CSS variables.
- Dark, light and system themes, plus accent color, stored in `settings`.
- Proof: every route opens; theme change repaints; on-screen test.

## P3 — Library page

- Sub-tabs: All, Movies, Series, Anime, Needs Review.
- Sort: title, year, rating, date added, last watched, runtime.
- Filters: genre, year, rating, watched, resolution, language.
- Manage Folders page: add, remove, drive Online/Offline/Missing, rescan,
  cleanup of missing files.
- Proof: sort and filters narrow the grid; folder remove and rescan work.

## P4 — Home page

- Hero slideshow from the library, random on each launch, with Play and Info.
- Rows: Continue Watching, Recently Added, Top Rated, one row per genre.
- Hover pauses the slideshow.
- Proof: rows show real items; hero buttons open the player and info.

## P5 — Recently Watched, My List and ratings

- History grouped by Today, Yesterday, This Week, Earlier; resume and remove.
- My List with Watch Later.
- Thumbs up/down or stars per item, per profile.
- Proof: watch an item, see it in history, save it to My List, rate it.

## P6 — Recap

- Watch time per month and per year, per profile.
- Proof: numbers match the sessions in the database.

## P7 — Player extras

- Skip Intro and Skip Credits from chapter markers.
- Next Episode countdown with Watch Credits and Cancel.
- Audio and subtitle memory per show.
- Quality badges (4K, 1080p, HDR, Dual Audio) on cards and in the player.
- Proof: on-screen test plays a file with chapters and skips.

## P8 — Onboarding and empty states

- First-run wizard: profile, first folder, TMDB key, first scan.
- Friendly empty pages that say the next action.
- Proof: fresh data dir walks the wizard to a scanned library.

## P9 — Backup and restore

- One file with database, settings and profiles.
- Restore checks the file and reloads the app.
- Proof: back up, change data, restore, get the old data back.

## Not in these phases

Hover previews, Top 10, Because You Watched, collections, studio tiles, cast
pages, version picker, missing episode detector, thumbnail scrubbing, subtitle
search, command palette, Kids profile, PIN, casting, TV mode, tracker sync.
These are version 1.1 or later, as the addendum says.

## Known blocker

The live AniList request times out from the app on the current machine. Any
phase that needs new metadata (genres, ratings, chapters from metadata) must
be checked again on a normal network before it is called done.
