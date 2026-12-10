-- P1: local profiles. Progress and watch history become per profile.

CREATE TABLE profiles (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    avatar     TEXT,
    pin        TEXT,
    is_kids    INTEGER NOT NULL DEFAULT 0,
    accent     TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT INTO profiles (id, name) VALUES (1, 'Me');

-- playback_progress used to be one row per item. Rebuild it so the key is
-- (profile_id, media_item_id) and the old rows belong to the default profile.
ALTER TABLE playback_progress RENAME TO playback_progress_old;

CREATE TABLE playback_progress (
    id            INTEGER PRIMARY KEY,
    profile_id    INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position_ms   INTEGER NOT NULL DEFAULT 0,
    duration_ms   INTEGER NOT NULL DEFAULT 0,
    watched       INTEGER NOT NULL DEFAULT 0,
    finished_at   TEXT,
    updated_at    TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (profile_id, media_item_id)
);

INSERT INTO playback_progress
    (id, profile_id, media_item_id, position_ms, duration_ms, watched,
     finished_at, updated_at)
SELECT id, 1, media_item_id, position_ms, duration_ms, watched,
       finished_at, updated_at
FROM playback_progress_old;

DROP TABLE playback_progress_old;

CREATE INDEX idx_playback_progress_item ON playback_progress(media_item_id);

-- History is per profile too. SQLite cannot add a REFERENCES column with a
-- non-NULL default, so the key is added plain; new rows always set it.
ALTER TABLE watch_sessions ADD COLUMN profile_id INTEGER NOT NULL DEFAULT 1;
CREATE INDEX idx_watch_sessions_profile ON watch_sessions(profile_id, started_at);
