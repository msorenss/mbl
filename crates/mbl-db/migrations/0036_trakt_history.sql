-- Trakt: watch history both ways and scrobbling (docs: handbook "Libraries", Trakt).

-- Per account: sync watched titles and progress, and scrobble while playing. Both on by default.
ALTER TABLE trakt_accounts ADD COLUMN sync_history INTEGER NOT NULL DEFAULT 1;
ALTER TABLE trakt_accounts ADD COLUMN scrobble INTEGER NOT NULL DEFAULT 1;

-- Titles both MBL and Trakt had as watched after the last sync. A title that later disappears
-- on one side was unwatched there, so the sync unwatches it on the other side too.
CREATE TABLE trakt_watched (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, item_id)
);
