-- Cached online lyrics fetched from Karalyr or LRCLIB (one row per track so APIs are queried once).
CREATE TABLE IF NOT EXISTS lyrics_cache (
    item_id     INTEGER PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    -- 'karalyr', 'lrclib', or NULL when neither provider had lyrics (negative cache).
    provider    TEXT,
    synced      INTEGER NOT NULL DEFAULT 0,
    lyrics      TEXT NOT NULL DEFAULT '',
    fetched_at  INTEGER NOT NULL
);
