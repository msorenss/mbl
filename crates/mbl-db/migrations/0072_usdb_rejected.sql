-- USDB songs whose karaoke file an administrator took away because it did not fit: MBL does not
-- fetch them for that track or video again by itself. Choosing one by hand still works.
CREATE TABLE usdb_track_rejections (
    item_id      INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    usdb_id      INTEGER NOT NULL,
    rejected_at  INTEGER NOT NULL,
    PRIMARY KEY (item_id, usdb_id)
);

CREATE TABLE usdb_video_rejections (
    song_key     TEXT NOT NULL REFERENCES online_songs(key) ON DELETE CASCADE,
    usdb_id      INTEGER NOT NULL,
    rejected_at  INTEGER NOT NULL,
    PRIMARY KEY (song_key, usdb_id)
);
