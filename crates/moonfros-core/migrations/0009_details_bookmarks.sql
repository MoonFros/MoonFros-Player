-- Richer title details for discovery and recommendations, plus playback bookmarks.
-- Details are stored as one JSON object per show so the app stays offline-first:
-- genres, keywords, cast, crew, studios, rating, runtime and episode counts.
ALTER TABLE shows ADD COLUMN details_json TEXT;
ALTER TABLE shows ADD COLUMN enriched_at TEXT;
ALTER TABLE shows ADD COLUMN enrich_attempts INTEGER NOT NULL DEFAULT 0;

CREATE TABLE bookmarks (
    id            INTEGER PRIMARY KEY,
    profile_id    INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    position_ms   INTEGER NOT NULL,
    note          TEXT NOT NULL DEFAULT '',
    created_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_bookmarks_profile_item ON bookmarks(profile_id, media_item_id);
