-- YouTube videos a USDB song's page links to (karaoke K7, step Y4): the comments of most
-- songs embed the video the file was made for. Read from the page once and kept, so a
-- video finds its file without asking USDB again.
CREATE TABLE usdb_song_videos (
    usdb_id    INTEGER PRIMARY KEY,
    -- Video ids in page order, separated by spaces; empty when the page names none.
    videos     TEXT NOT NULL,
    fetched_at INTEGER NOT NULL
);
