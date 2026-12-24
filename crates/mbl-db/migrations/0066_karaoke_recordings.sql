-- Singers' own recordings (one audio file each beside the database, named by the id). A song
-- that is removed leaves its recordings to their owner; `shared` lets other accounts that may
-- open the song hear it.
CREATE TABLE karaoke_recordings (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id      INTEGER REFERENCES media_items(id) ON DELETE SET NULL,
    song_key     TEXT,
    title        TEXT NOT NULL,
    artist       TEXT,
    start_ms     INTEGER NOT NULL,
    duration_ms  INTEGER NOT NULL,
    size_bytes   INTEGER NOT NULL,
    mime_type    TEXT NOT NULL,
    with_music   INTEGER NOT NULL,
    score        INTEGER,
    shared       INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL
);
CREATE INDEX ix_karaoke_recordings_user ON karaoke_recordings(user_id, id);
CREATE INDEX ix_karaoke_recordings_shared ON karaoke_recordings(id) WHERE shared = 1;
