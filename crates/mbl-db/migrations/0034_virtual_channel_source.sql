-- 1.14: a virtual channel can be filled from libraries and rules (JSON of SmartRules), so it
-- can be refreshed when the library changes.
ALTER TABLE virtual_channels ADD COLUMN source TEXT;
