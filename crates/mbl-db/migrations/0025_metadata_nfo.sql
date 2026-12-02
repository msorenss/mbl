-- Richer metadata (docs/plans/metadata-expansion.md, phases 2 and 4).

-- Ratings from several sources: NFO <ratings>, later MDBList (IMDb, Rotten Tomatoes, ...).
-- `source` is `imdb`, `tmdb`, `trakt`, `letterboxd`, `rt_critics`, `rt_audience`,
-- `metacritic`, `metacritic_user` or `nfo:<name>`; `provider` says who delivered it.
CREATE TABLE item_ratings (
    item_id    INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    source     TEXT NOT NULL,
    value      REAL NOT NULL,
    max        REAL NOT NULL,
    votes      INTEGER,
    url        TEXT,
    provider   TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    PRIMARY KEY (item_id, source)
);

-- A trailer link (YouTube/Vimeo page) from an NFO or TMDB.
ALTER TABLE media_items ADD COLUMN trailer_url TEXT;

-- Collections MBL made from metadata (an NFO <set> or TMDB's collection), so a refresh can
-- update them without touching the ones people made themselves.
ALTER TABLE collections ADD COLUMN auto_source TEXT;
ALTER TABLE collections ADD COLUMN tmdb_id INTEGER;
CREATE UNIQUE INDEX ux_collections_auto ON collections(auto_source, name) WHERE auto_source IS NOT NULL;
