-- Songs played from a site (YouTube videos) for lyrics and karaoke (plan K7). The key is
-- `<site>:<id>`, e.g. `youtube:dQw4w9WgXcQ`; these songs are not media items.

-- What MBL knows about a song, saved when someone plays it; lyrics are only looked up for
-- songs in this table.
CREATE TABLE online_songs (
    key          TEXT PRIMARY KEY,
    title        TEXT NOT NULL,
    artist       TEXT,
    album        TEXT,
    duration_ms  INTEGER,
    updated_at   INTEGER NOT NULL
);

-- Online lyrics as for tracks (`lyrics_cache`): provider NULL is a remembered miss.
CREATE TABLE online_lyrics_cache (
    song_key    TEXT PRIMARY KEY REFERENCES online_songs(key) ON DELETE CASCADE,
    provider    TEXT,
    synced      INTEGER NOT NULL DEFAULT 0,
    lyrics      TEXT NOT NULL DEFAULT '',
    fetched_at  INTEGER NOT NULL
);

-- A per-song shift for lyrics and notes (a video's intro is often longer than the record's).
CREATE TABLE online_lyrics_timing (
    song_key   TEXT PRIMARY KEY REFERENCES online_songs(key) ON DELETE CASCADE,
    offset_ms  INTEGER NOT NULL
);

-- The best karaoke scores per online song, like `karaoke_scores`.
CREATE TABLE online_karaoke_scores (
    id        INTEGER PRIMARY KEY,
    song_key  TEXT NOT NULL REFERENCES online_songs(key) ON DELETE CASCADE,
    user_id   INTEGER REFERENCES users(id) ON DELETE SET NULL,
    name      TEXT NOT NULL,
    score     INTEGER NOT NULL,
    sung_at   INTEGER NOT NULL
);
CREATE INDEX ix_online_karaoke_scores_song ON online_karaoke_scores(song_key, score DESC);
