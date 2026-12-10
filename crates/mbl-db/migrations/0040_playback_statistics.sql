-- What the statistics page needs from each playback: the device, how far it got, how
-- long it actually played and why it was converted. Older rows keep NULLs.
ALTER TABLE watch_history ADD COLUMN device TEXT;
ALTER TABLE watch_history ADD COLUMN position_ms INTEGER;
ALTER TABLE watch_history ADD COLUMN duration_ms INTEGER;
ALTER TABLE watch_history ADD COLUMN played_ms INTEGER;
ALTER TABLE watch_history ADD COLUMN reasons TEXT;
CREATE INDEX IF NOT EXISTS idx_watch_history_started ON watch_history(started_at);
