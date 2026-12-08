-- Personal ratings with a TMDB account, and ratings and watch history sent to MDBList
-- (docs: handbook "Libraries").

-- A user's TMDB account. `session_id` is a secret and never returned; it is NULL while the
-- user has not yet approved `request_token` on themoviedb.org.
CREATE TABLE tmdb_accounts (
    user_id            INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    session_id         TEXT,
    account_id         INTEGER,
    username           TEXT,
    request_token      TEXT,
    request_expires_at INTEGER,
    connected_at       INTEGER,
    last_sync_at       INTEGER,
    last_error         TEXT
);

-- The rating both MBL and TMDB had after the last sync. TMDB keeps no time for a rating, so
-- a side whose rating differs from this one changed it.
CREATE TABLE tmdb_synced_ratings (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    rating  INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
);

-- A user's MDBList API key (a secret, never returned) and what to send.
CREATE TABLE mdblist_accounts (
    user_id      INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    api_key      TEXT NOT NULL,
    username     TEXT,
    sync_history INTEGER NOT NULL DEFAULT 1,
    scrobble     INTEGER NOT NULL DEFAULT 1,
    connected_at INTEGER NOT NULL,
    last_sync_at INTEGER,
    last_error   TEXT
);

-- What MBL last sent to MDBList: kind 'rating' (value 1–10) or 'watched' (value = watched at).
CREATE TABLE mdblist_sent (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    kind    TEXT NOT NULL,
    value   INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id, kind)
);
