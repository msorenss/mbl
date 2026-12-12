-- Where each person is in a book (e-book, PDF or comic).
CREATE TABLE reading_progress (
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id    INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    -- The reader's own position: an EPUB document and its scroll share, or a page.
    locator    TEXT    NOT NULL,
    -- 0..1 through the whole book.
    progress   REAL    NOT NULL,
    finished   INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
);

CREATE INDEX reading_progress_recent ON reading_progress (user_id, updated_at DESC);
