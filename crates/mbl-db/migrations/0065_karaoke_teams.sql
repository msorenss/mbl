-- The team (0-3) someone in a karaoke room sang for when the song ended; empty without teams.
ALTER TABLE karaoke_history_members ADD COLUMN team INTEGER;
