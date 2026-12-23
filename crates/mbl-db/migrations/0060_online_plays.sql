-- What was played in WebTV, for the statistics page: one row per playback, like `watch_history`
-- for the library. `online_watch` keeps only the latest position per page. The page's address
-- is not kept, only its site.
CREATE TABLE online_plays (
    id           INTEGER PRIMARY KEY,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    source_id    TEXT NOT NULL,
    kind         TEXT NOT NULL,          -- 'video', 'song' or 'episode'
    title        TEXT NOT NULL,
    parent_title TEXT,                   -- the artist or the series
    site         TEXT NOT NULL,
    started_at   INTEGER NOT NULL,
    stopped_at   INTEGER NOT NULL,
    played_ms    INTEGER NOT NULL,
    duration_ms  INTEGER,
    method       TEXT NOT NULL,
    device       TEXT,
    network      TEXT,
    UNIQUE (user_id, started_at)
);
CREATE INDEX idx_online_plays_started ON online_plays(started_at);
