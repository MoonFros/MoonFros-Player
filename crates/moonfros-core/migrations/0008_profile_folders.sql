-- Profiles see only the folders they have scanned. A new profile starts empty,
-- like a fresh streaming account. The first profile inherits existing folders.
CREATE TABLE profile_folders (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    folder_id  INTEGER NOT NULL REFERENCES library_folders(id) ON DELETE CASCADE,
    PRIMARY KEY (profile_id, folder_id)
);

INSERT OR IGNORE INTO profile_folders (profile_id, folder_id)
SELECT 1, id FROM library_folders;

-- `S1EP01` release names are now understood; re-parse existing rows once.
INSERT OR REPLACE INTO settings(key, value, updated_at)
VALUES ('reparse_required', '1', datetime('now'));
