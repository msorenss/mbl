-- The lyrics timing a made file was matched at: that place is "on time" for the song from then
-- on. NULL when it is not known (a file from another server).
ALTER TABLE karaoke_made ADD COLUMN placed_ms INTEGER;
-- A file is made again whenever the timing changes, so those kept were made at today's.
UPDATE karaoke_made SET placed_ms = COALESCE(
    (SELECT offset_ms FROM lyrics_timing t WHERE t.item_id = karaoke_made.item_id),
    (SELECT offset_ms FROM online_lyrics_timing t WHERE t.song_key = karaoke_made.song_key),
    0)
WHERE lines IS NOT NULL;
