-- What the person let MBL do on Spotify (space-separated scopes), so MBL can ask for a new
-- approval when it needs more, such as controlling playback.
ALTER TABLE spotify_accounts ADD COLUMN scopes TEXT NOT NULL DEFAULT '';
