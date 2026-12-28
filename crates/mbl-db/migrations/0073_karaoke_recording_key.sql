-- The key a recording was sung in, in semitones from the song's own. A recording with only the
-- voice is played over the song in that key.
ALTER TABLE karaoke_recordings ADD COLUMN key_shift INTEGER NOT NULL DEFAULT 0;
