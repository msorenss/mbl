-- How strict the points were (easy, normal or hard). Everything sung before was on normal.
ALTER TABLE karaoke_scores ADD COLUMN level TEXT NOT NULL DEFAULT 'normal';
ALTER TABLE online_karaoke_scores ADD COLUMN level TEXT NOT NULL DEFAULT 'normal';
ALTER TABLE karaoke_history_members ADD COLUMN level TEXT NOT NULL DEFAULT 'normal';
