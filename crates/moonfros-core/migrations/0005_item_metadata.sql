-- A metadata choice made for one file in a folder belongs to that file only.
-- Shows keep the shared series metadata; these rows override it per item.
-- standalone=1 makes the item appear as its own movie instead of an episode.
CREATE TABLE item_metadata (
    media_item_id INTEGER PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    year INTEGER,
    overview TEXT,
    poster_path TEXT,
    poster_local TEXT,
    provider TEXT,
    provider_id TEXT,
    standalone INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_item_metadata_standalone ON item_metadata(standalone);
