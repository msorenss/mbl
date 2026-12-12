-- Sonic analysis of music tracks, for radio and mixes. One row per analysed track; a row
-- with an error is not tried again until the analysis version changes.
CREATE TABLE track_features (
    item_id      INTEGER PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    version      INTEGER NOT NULL,
    analyzed_at  INTEGER NOT NULL,
    error        TEXT,
    bpm          REAL,
    energy       REAL,
    dynamics     REAL,
    brightness   REAL,
    rolloff      REAL,
    flatness     REAL,
    pulse        REAL,
    musical_key  INTEGER,
    mode         INTEGER,
    chroma       BLOB
);
