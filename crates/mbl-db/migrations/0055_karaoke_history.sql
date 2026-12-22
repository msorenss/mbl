-- What was sung in karaoke rooms (karaoke K7 Y6d): one row per song the host finished, with
-- everyone who was in the room then and their score (0 when they did not sing). A room code
-- comes back after the room is gone, so a room is its code and when it started. Scores are
-- measured on the singer's own device: for fun, not proof. Guests have no user, only a name.
CREATE TABLE karaoke_history (
    id               INTEGER PRIMARY KEY,
    room             TEXT NOT NULL,
    room_started_at  INTEGER NOT NULL,
    item_id          INTEGER REFERENCES media_items(id) ON DELETE SET NULL,
    song_key         TEXT,
    title            TEXT NOT NULL,
    sung_at          INTEGER NOT NULL
);
CREATE INDEX ix_karaoke_history_sung ON karaoke_history(sung_at);

CREATE TABLE karaoke_history_members (
    id          INTEGER PRIMARY KEY,
    history_id  INTEGER NOT NULL REFERENCES karaoke_history(id) ON DELETE CASCADE,
    user_id     INTEGER REFERENCES users(id) ON DELETE SET NULL,
    name        TEXT NOT NULL,
    score       INTEGER NOT NULL
);
CREATE INDEX ix_karaoke_history_members_song ON karaoke_history_members(history_id);
CREATE INDEX ix_karaoke_history_members_user ON karaoke_history_members(user_id, history_id);
