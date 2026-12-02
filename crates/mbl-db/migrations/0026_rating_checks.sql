-- When a ratings provider (MDBList) last answered for a title, also when it had no ratings,
-- so titles are asked again on a schedule rather than on every run.
CREATE TABLE rating_checks (
    item_id    INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    provider   TEXT NOT NULL,
    checked_at INTEGER NOT NULL,
    PRIMARY KEY (item_id, provider)
);
