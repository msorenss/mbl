-- A series' episode order: NULL/'aired', 'absolute', 'dvd' or a TMDB episode group id.
-- The files keep their numbers; the order says what they mean when metadata is matched.
ALTER TABLE media_items ADD COLUMN episode_order TEXT;
ALTER TABLE media_items ADD COLUMN anilist_id INTEGER;
