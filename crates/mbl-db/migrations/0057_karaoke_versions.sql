-- Karaoke versions of a song (karaoke K7 Y7d): an instrumental video of a song MBL already
-- knows borrows the original video's lyrics and karaoke file. `version_of` names the original;
-- the version's row in `online_lyrics_timing` is then its shift against the original, and
-- `transpose` how many semitones higher it is played.
ALTER TABLE online_songs ADD COLUMN version_of TEXT;
ALTER TABLE online_lyrics_timing ADD COLUMN transpose INTEGER NOT NULL DEFAULT 0;
