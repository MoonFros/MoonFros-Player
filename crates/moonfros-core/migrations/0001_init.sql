-- Phase 0 baseline schema.
-- Applied once, tracked with PRAGMA user_version. Never edit this file after it
-- ships: add 0002_*.sql instead.

CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Physical drives / shares that library folders live on, so we can tell
-- "file is missing" apart from "drive is unplugged".
CREATE TABLE volumes (
    id           INTEGER PRIMARY KEY,
    mount_path   TEXT NOT NULL UNIQUE,
    label        TEXT,
    last_seen_at TEXT
);

CREATE TABLE library_folders (
    id         INTEGER PRIMARY KEY,
    path       TEXT NOT NULL UNIQUE,
    kind       TEXT NOT NULL DEFAULT 'mixed',   -- movies | shows | mixed
    volume_id  INTEGER REFERENCES volumes(id) ON DELETE SET NULL,
    enabled    INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE shows (
    id          INTEGER PRIMARY KEY,
    title       TEXT NOT NULL,
    sort_title  TEXT,
    year        INTEGER,
    provider    TEXT,                            -- tmdb | anilist | local
    provider_id TEXT,
    overview    TEXT,
    poster_path TEXT,                            -- cached local image
    backdrop_path TEXT,
    genres      TEXT,                            -- JSON array of strings
    is_anime    INTEGER NOT NULL DEFAULT 0,
    created_at  TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE UNIQUE INDEX idx_shows_provider
    ON shows(provider, provider_id)
    WHERE provider_id IS NOT NULL;

CREATE TABLE episodes (
    id              INTEGER PRIMARY KEY,
    show_id         INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
    season          INTEGER NOT NULL,
    episode         INTEGER NOT NULL,
    absolute_number INTEGER,
    title           TEXT,
    overview        TEXT,
    air_date        TEXT,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (show_id, season, episode)
);

-- One row per logical thing the user sees ("The Matrix", "Frieren S01E03").
CREATE TABLE media_items (
    id              INTEGER PRIMARY KEY,
    library_folder_id INTEGER REFERENCES library_folders(id) ON DELETE CASCADE,
    kind            TEXT NOT NULL,               -- movie | episode | extra | unknown
    parsed_title    TEXT,
    parsed_year     INTEGER,
    season          INTEGER,
    episode         INTEGER,
    absolute_number INTEGER,
    show_id         INTEGER REFERENCES shows(id) ON DELETE SET NULL,
    episode_id      INTEGER REFERENCES episodes(id) ON DELETE SET NULL,
    metadata_provider  TEXT,
    metadata_provider_id TEXT,
    title           TEXT,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at      TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_media_items_kind ON media_items(kind);
CREATE INDEX idx_media_items_show ON media_items(show_id);

-- One row per file on disk. A media item can be backed by several files
-- (multi-part movies, alternate rips at different resolutions).
CREATE TABLE file_identities (
    id            INTEGER PRIMARY KEY,
    media_item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    absolute_path TEXT NOT NULL UNIQUE,
    relative_path TEXT NOT NULL,
    size_bytes    INTEGER NOT NULL,
    mtime_unix    INTEGER NOT NULL,
    quick_hash    TEXT,        -- cheap (size + mtime + head/tail bytes) fingerprint
    content_hash  TEXT,        -- strong hash, computed lazily
    duration_ms   INTEGER,
    width         INTEGER,
    height        INTEGER,
    video_codec   TEXT,
    audio_codec   TEXT,
    subtitle_langs TEXT,       -- JSON array, e.g. ["eng","jpn"]
    missing       INTEGER NOT NULL DEFAULT 0,
    last_seen_at  TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_file_identities_missing ON file_identities(missing);

CREATE TABLE playback_progress (
    id            INTEGER PRIMARY KEY,
    media_item_id INTEGER NOT NULL UNIQUE REFERENCES media_items(id) ON DELETE CASCADE,
    position_ms   INTEGER NOT NULL DEFAULT 0,
    duration_ms   INTEGER NOT NULL DEFAULT 0,
    watched       INTEGER NOT NULL DEFAULT 0,
    finished_at   TEXT,
    updated_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Raw history, kept so "recently watched" and viewing stats stay honest even
-- after progress is reset.
CREATE TABLE watch_sessions (
    id              INTEGER PRIMARY KEY,
    media_item_id   INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    started_at      TEXT NOT NULL DEFAULT (datetime('now')),
    ended_at        TEXT,
    start_position_ms INTEGER NOT NULL DEFAULT 0,
    end_position_ms   INTEGER NOT NULL DEFAULT 0,
    seconds_watched   INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX idx_watch_sessions_item ON watch_sessions(media_item_id, started_at);

-- Provider responses cached so the library loads offline and we stay polite
-- with rate limits.
CREATE TABLE metadata_cache (
    key        TEXT PRIMARY KEY,     -- e.g. "tmdb:movie:603"
    provider   TEXT NOT NULL,
    payload    TEXT NOT NULL,        -- raw JSON
    fetched_at TEXT NOT NULL DEFAULT (datetime('now')),
    expires_at TEXT
);

-- The user says "no, this file is actually X". Beats any automatic guess.
CREATE TABLE match_overrides (
    id            INTEGER PRIMARY KEY,
    media_item_id INTEGER NOT NULL UNIQUE REFERENCES media_items(id) ON DELETE CASCADE,
    provider      TEXT NOT NULL,
    provider_id   TEXT NOT NULL,
    season        INTEGER,
    episode       INTEGER,
    note          TEXT,
    created_at    TEXT NOT NULL DEFAULT (datetime('now'))
);
