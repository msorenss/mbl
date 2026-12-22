-- Karaoke lists (karaoke K7 Y6c): an account's songs for an evening, library tracks and videos
-- from sites mixed, in order. Playlists hold library items only (and apps made for Jellyfin and
-- Subsonic read them), so these are a list of their own. A song is a track (`item_id`) or a
-- video (`song_key`, e.g. 'youtube:<id>'), with its title and artist as they were when added.
CREATE TABLE karaoke_lists (
    id         INTEGER PRIMARY KEY,
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX ix_karaoke_lists_user ON karaoke_lists(user_id, updated_at);

CREATE TABLE karaoke_list_songs (
    id       INTEGER PRIMARY KEY,
    list_id  INTEGER NOT NULL REFERENCES karaoke_lists(id) ON DELETE CASCADE,
    item_id  INTEGER REFERENCES media_items(id) ON DELETE CASCADE,
    song_key TEXT,
    title    TEXT NOT NULL,
    artist   TEXT,
    position INTEGER NOT NULL,
    CHECK ((item_id IS NULL) <> (song_key IS NULL))
);
CREATE INDEX ix_karaoke_list_songs_list ON karaoke_list_songs(list_id, position);
