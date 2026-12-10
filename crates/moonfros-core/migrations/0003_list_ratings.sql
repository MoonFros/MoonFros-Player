-- P5: My List and personal ratings, both per profile.

CREATE TABLE my_list (
    id            INTEGER PRIMARY KEY,
    profile_id    INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    kind          TEXT NOT NULL DEFAULT 'favorite',   -- favorite | later
    created_at    TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (profile_id, media_item_id, kind)
);

CREATE INDEX idx_my_list_profile ON my_list(profile_id, created_at);

CREATE TABLE ratings (
    id            INTEGER PRIMARY KEY,
    profile_id    INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    media_item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    value         INTEGER NOT NULL,                   -- 1 up, -1 down
    updated_at    TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE (profile_id, media_item_id)
);
