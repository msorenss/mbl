-- What a person saves and comes back to, on every device: videos saved in WebTV, what they
-- searched for there, and the Live TV channels they watched last.
CREATE TABLE online_saved (
    owner_id   INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    source_id  TEXT NOT NULL,
    document   TEXT NOT NULL,
    -- The site's picture, for sites whose picture does not follow from the address.
    picture    TEXT,
    saved_at   INTEGER NOT NULL,
    PRIMARY KEY (owner_id, source_id)
);

CREATE TABLE online_searches (
    owner_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    query        TEXT NOT NULL COLLATE NOCASE,
    searched_at  INTEGER NOT NULL,
    PRIMARY KEY (owner_id, query)
);

CREATE TABLE channels_recent (
    owner_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    channel_id  INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
    watched_at  INTEGER NOT NULL,
    PRIMARY KEY (owner_id, channel_id)
);
