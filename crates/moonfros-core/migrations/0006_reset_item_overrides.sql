-- The first version of per-file metadata made every "Use this" an override,
-- so show folders were gradually turned into standalone movies. Clear those
-- accidental overrides; from now on series is the default and a file only
-- becomes standalone when the user explicitly chooses "This file only".
DELETE FROM item_metadata;
