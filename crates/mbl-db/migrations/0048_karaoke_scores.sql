-- The best karaoke scores per song (the top 10 are kept). Scores are measured on the
-- singer's own device, so they are for fun, not proof. Guests have no user.
CREATE TABLE karaoke_scores (
    id       INTEGER PRIMARY KEY,
    item_id  INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    user_id  INTEGER REFERENCES users(id) ON DELETE SET NULL,
    name     TEXT NOT NULL,
    score    INTEGER NOT NULL,
    sung_at  INTEGER NOT NULL
);
CREATE INDEX ix_karaoke_scores_item ON karaoke_scores(item_id, score DESC);
