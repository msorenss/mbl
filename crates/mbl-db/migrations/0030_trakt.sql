-- Trakt sync of each user's own ratings (docs: handbook "Libraries", Trakt).

-- A user's connected Trakt account. The tokens are secrets and never returned.
CREATE TABLE trakt_accounts (
    user_id       INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    access_token  TEXT NOT NULL,
    refresh_token TEXT NOT NULL,
    expires_at    INTEGER NOT NULL,
    username      TEXT,
    connected_at  INTEGER NOT NULL,
    last_sync_at  INTEGER,
    last_error    TEXT
);

-- A device sign-in in progress (the user enters `user_code` on trakt.tv).
CREATE TABLE trakt_device_codes (
    user_id          INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    device_code      TEXT NOT NULL,
    user_code        TEXT NOT NULL,
    verification_url TEXT NOT NULL,
    expires_at       INTEGER NOT NULL,
    interval_secs    INTEGER NOT NULL,
    next_poll_at     INTEGER NOT NULL
);

-- Ratings a user removed, so a sync removes them on Trakt too (newest change wins).
CREATE TABLE user_rating_removals (
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id    INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    removed_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
);
