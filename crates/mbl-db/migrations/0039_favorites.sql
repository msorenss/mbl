-- Favourites per user (Jellyfin's IsFavorite; the Jellyfin-compatible API, 3.0).
CREATE TABLE favorites (
    user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    item_id    INTEGER NOT NULL REFERENCES media_items(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, item_id)
);
CREATE INDEX ix_favorites_item ON favorites(item_id);
