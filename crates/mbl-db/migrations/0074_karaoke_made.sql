-- Karaoke files MBL made itself: the separated voice's notes with the words of timed lyrics.
-- One row for each song tried, so that a song that gave no good file is not tried again with
-- the same voice, lyrics and method, and one an administrator took away stays away.
CREATE TABLE karaoke_made (
    -- One of the two.
    item_id   INTEGER UNIQUE REFERENCES media_items(id) ON DELETE CASCADE,
    song_key  TEXT UNIQUE REFERENCES online_songs(key) ON DELETE CASCADE,
    -- The version of the method; a newer one makes the file again.
    method    INTEGER NOT NULL,
    -- What it was made from (voice and lyrics); a change makes it again.
    made_from TEXT NOT NULL,
    -- The lines with their notes as JSON; NULL when no good file could be made.
    lines     TEXT,
    rejected  INTEGER NOT NULL DEFAULT 0,
    made_at   INTEGER NOT NULL,
    CHECK ((item_id IS NULL) <> (song_key IS NULL))
);
