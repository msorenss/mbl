-- TMDB details shown on the title page (metadata plan phase 5).
ALTER TABLE media_items ADD COLUMN status TEXT;
ALTER TABLE media_items ADD COLUMN original_language TEXT;
