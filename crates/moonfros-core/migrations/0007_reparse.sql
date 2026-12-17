-- The episode parser now recognises `01. Episode title` inside show folders.
-- Existing rows must be re-parsed once so those episodes stop being movies.
INSERT OR REPLACE INTO settings(key, value, updated_at)
VALUES ('reparse_required', '1', datetime('now'));
