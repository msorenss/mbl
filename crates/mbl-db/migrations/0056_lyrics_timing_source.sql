-- Who set a video's lyrics shift (karaoke K7 Y7b): 'admin', 'auto' (found by matching the
-- karaoke file's notes with the separated voice), or 'none' (looked for, nothing fitted).
ALTER TABLE online_lyrics_timing ADD COLUMN source TEXT NOT NULL DEFAULT 'admin';
