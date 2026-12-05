-- Extras (trailers, featurettes, …) are stored as items of kind 'extra' under their movie;
-- this says which kind of extra a file is.
ALTER TABLE media_items ADD COLUMN extra_kind TEXT;
