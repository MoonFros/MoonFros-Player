# MoonFros Player — product notes

This document records what is included in the current build and what is being
considered next. It is not a build checklist.

## Included now

- Profiles with separate progress, ratings, My List and watch history.
- Streaming Home: featured hero, Continue Watching, Next Episode, explained
  “Because you watched” rows, Hidden Gems, Top Rated, Anime Corner, Watch Again,
  Top 10, TV shows, Movies and Recently Added, with hover previews.
- Details pages for movies and series (backdrop, tagline, fact grid, cast
  cards with photos, similar titles, file facts, bookmarks and My List), cached
  metadata details for offline use, genre tiles on Home, smart filters by
  genre, decade and rating, library health (missing, duplicates, unmatched),
  profile bookmarks and player subtitle size/position controls.
- Recap with a watch-story header, movies vs episodes ring, month, weekday and
  hour charts, top titles, genres, actors, directors and a viewing personality.
- Updates from GitHub releases: Settings → App updates and a start popup list
  what changed and link to the portable zip. It does not install anything.
- Folder-based libraries: a folder of episodes is one series with season tabs,
  an episode list and episode search. Global search maps episodes to their show.
- Editable TMDB/AniList search with year hints, query cleanup, fallback queries
  and series-wide metadata application; TMDB key validation in Settings.
- libmpv playback with automatic output-plan fallback, sidecar subtitle loading,
  track memory, skip intro/credits, next-episode countdown and a full keyboard
  map modelled on mpv and VLC.
- Backup and restore in one signed file, first-run setup and friendly empty states.

## Being considered

- Trailer-style animated hover previews generated from the video itself.
- Downloaded and cached backdrops in addition to posters.
- Collections, studio tiles and cast pages.
- Watch party, watch calendar, multiple watchlists, reviews and title
  comparisons.
- Kids profiles with a PIN and a content ceiling.
- Tracker sync and TV-mode layout.
- The mobile app: see `MOBILE_PLAN.md` for the first version and stack choices.

Anything listed here must keep the rule the rest of the app follows: no dead
buttons. A control either works or is not shown.
