-- Library monitoring: folder health, missing-file dismissal and new content
-- discovered by an incremental scan, waiting for review before it joins the
-- library. Nothing here deletes files: the database only tracks state.

-- Last known state of each folder: 'available', 'drive_disconnected' or
-- 'folder_missing'. A disconnected drive never marks its files as missing.
ALTER TABLE library_folders ADD COLUMN last_status TEXT NOT NULL DEFAULT 'available';
ALTER TABLE library_folders ADD COLUMN last_checked_at TEXT;
ALTER TABLE library_folders ADD COLUMN last_scan_at TEXT;

-- A missing file can be ignored: it stays registered in the library, but the
-- warning is dismissed until the file comes back (or is marked missing again).
ALTER TABLE file_identities ADD COLUMN missing_ignored INTEGER NOT NULL DEFAULT 0;

-- New video files found by change scans stay here until the user adds them to
-- the library. Dismissed rows stay so the same file is not offered again.
CREATE TABLE pending_files (
    id            INTEGER PRIMARY KEY,
    folder_id     INTEGER NOT NULL REFERENCES library_folders(id) ON DELETE CASCADE,
    absolute_path TEXT NOT NULL UNIQUE,
    relative_path TEXT NOT NULL,
    size_bytes    INTEGER NOT NULL DEFAULT 0,
    mtime_unix    INTEGER NOT NULL DEFAULT 0,
    dismissed     INTEGER NOT NULL DEFAULT 0,
    discovered_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX idx_pending_files_folder ON pending_files(folder_id, dismissed);
