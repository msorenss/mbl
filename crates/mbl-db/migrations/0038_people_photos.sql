-- Cast photos served by MBL (`GET /api/v1/people/{id}/photo`) instead of each client fetching
-- TMDB's full-size picture: the stored original's hash and the address it came from, so a
-- changed `thumb_url` is fetched again (docs: handbook "Libraries").
ALTER TABLE people ADD COLUMN photo_hash TEXT;
ALTER TABLE people ADD COLUMN photo_source TEXT;
