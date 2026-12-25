-- Karaoke files MBL fetches from USDB by itself (setting `usdb_automatic`). A track's file is
-- kept here and not beside the music, so MBL never writes to a music folder unasked; NULL
-- means USDB had none that fits, and it is asked again after a while.
CREATE TABLE usdb_track_files (
    item_id     INTEGER PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    usdb_id     INTEGER,
    text        TEXT,
    checked_at  INTEGER NOT NULL
);

-- Videos USDB had no file for. A video's file lies with the others
-- (`<data dir>/karaoke/youtube/<id>.txt`, `online_karaoke_files`).
CREATE TABLE usdb_video_misses (
    song_key    TEXT PRIMARY KEY REFERENCES online_songs(key) ON DELETE CASCADE,
    checked_at  INTEGER NOT NULL
);
