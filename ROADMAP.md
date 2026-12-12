# MoonFros Player — product notes

This document records what is included in the current build and what is being
considered next. It is not a build checklist.

## Included now

- Profiles with separate progress, ratings, My List and watch history.
- Streaming Home: featured hero, Continue Watching, Top 10, TV shows, Movies,
  Recently Added and recommendation rows, with hover previews.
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
- Kids profiles with a PIN and a content ceiling.
- tracker sync and TV-mode layout.

Anything listed here must keep the rule the rest of the app follows: no dead
buttons. A control either works or is not shown.
