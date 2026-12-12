-- Offline artwork: the provider URL stays in poster_path, the downloaded copy
-- lives in poster_local. Library queries read the local file first.
ALTER TABLE shows ADD COLUMN poster_local TEXT;
