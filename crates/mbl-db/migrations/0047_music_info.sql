-- What MusicBrainz says about an artist or album beyond the common item fields.
-- The MusicBrainz id itself is media_items.musicbrainz_id (artist id or release group id).
CREATE TABLE music_info (
    item_id         INTEGER PRIMARY KEY REFERENCES media_items(id) ON DELETE CASCADE,
    -- Artists: Person, Group, Orchestra, Choir, Character, Other.
    -- Albums: Album, EP, Single, Broadcast, Other.
    kind            TEXT,
    -- Albums: Compilation, Live, Soundtrack, Remix, ... (comma-separated).
    secondary_types TEXT,
    -- Artists: ISO 3166-1 country code.
    country         TEXT,
    -- Artists: born/formed and died/dissolved (YYYY, YYYY-MM or YYYY-MM-DD).
    begin_date      TEXT,
    end_date        TEXT,
    -- The Wikipedia article the biography (media_items.summary) was taken from.
    bio_url         TEXT,
    checked_at      INTEGER NOT NULL
);
