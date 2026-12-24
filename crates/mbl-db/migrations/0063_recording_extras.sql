-- Live TV recordings: kept by hand (never removed to make room), and when captions and ad
-- breaks were looked for in the finished file.
ALTER TABLE recordings ADD COLUMN keep INTEGER NOT NULL DEFAULT 0;
ALTER TABLE recordings ADD COLUMN processed_at INTEGER;
