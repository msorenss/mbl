-- 1.14: shows a viewer has watched in WebTV "By series", for a row on Home.
CREATE TABLE online_series_recent (
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    tmdb_id    INTEGER NOT NULL,
    title      TEXT NOT NULL,
    poster     TEXT,
    season     INTEGER NOT NULL,
    episode    INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, tmdb_id)
);
CREATE INDEX ix_online_series_recent_user ON online_series_recent(user_id, updated_at DESC);
