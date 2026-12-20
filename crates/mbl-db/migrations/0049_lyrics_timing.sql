-- A per-track shift for lyrics and karaoke notes, for files whose times do not match this
-- recording (another release, a longer intro). Positive values show the words later.
CREATE TABLE lyrics_timing (
    item_id   INTEGER PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    offset_ms INTEGER NOT NULL
);
