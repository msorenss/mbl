-- Each person's own Spotify connection (docs/plans/spotify.md, step S1). Only the sign-in is
-- kept: Spotify's terms do not allow a stored copy of playlists or songs, so those are read
-- when they are shown. Spotify's sign-in lasts 180 days from `authorized_at`, renewed or not.
CREATE TABLE spotify_accounts (
    user_id       INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    spotify_id    TEXT NOT NULL,
    display_name  TEXT,
    access_token  TEXT NOT NULL,
    refresh_token TEXT NOT NULL,
    expires_at    INTEGER NOT NULL,
    authorized_at INTEGER NOT NULL
);
