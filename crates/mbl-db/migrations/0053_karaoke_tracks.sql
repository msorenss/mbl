-- Which library tracks can be sung (karaoke K7 Y6b, the song book): an UltraStar file or
-- `.lrc` lyrics beside the audio. MBL reads those files only when a track plays, so the song
-- book keeps what a sweep over the folders found, and a saved karaoke file updates it at once.
-- Where the notes came from is shown on each song: `source` is 'usdb' (with `usdb_id`),
-- 'upload' (an admin's file) or 'folder' (it was beside the audio); `edition` is the file's
-- `#EDITION` (e.g. "SingStar 80s") and `creator` its `#CREATOR`.
CREATE TABLE karaoke_tracks (
    item_id     INTEGER PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    ultrastar   INTEGER NOT NULL DEFAULT 0,
    -- `.lrc` lyrics beside the audio: 0 none, 1 plain text, 2 timed.
    lrc         INTEGER NOT NULL DEFAULT 0,
    source      TEXT,
    usdb_id     INTEGER,
    edition     TEXT,
    creator     TEXT,
    checked_at  INTEGER NOT NULL
);

-- The same for a video's karaoke file (`<data dir>/karaoke/youtube/<id>.txt`).
CREATE TABLE online_karaoke_files (
    song_key    TEXT PRIMARY KEY REFERENCES online_songs(key) ON DELETE CASCADE,
    source      TEXT NOT NULL,
    usdb_id     INTEGER,
    edition     TEXT,
    creator     TEXT,
    saved_at    INTEGER NOT NULL
);
