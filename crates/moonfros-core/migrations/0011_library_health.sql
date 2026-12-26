-- Library health, persisted alert transitions and automatic metadata matching.
-- A status change is announced once per real transition, even across restarts,
-- and unmatched titles remember when auto-find last tried them.

ALTER TABLE library_folders ADD COLUMN notified_status TEXT;
ALTER TABLE library_folders ADD COLUMN notified_missing INTEGER NOT NULL DEFAULT 0;

CREATE TABLE autofind_state (
    series_key      TEXT PRIMARY KEY,
    last_attempt_at TEXT NOT NULL DEFAULT (datetime('now')),
    status          TEXT NOT NULL,
    message         TEXT
);
