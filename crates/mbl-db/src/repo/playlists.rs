//! Playlists and their items (`playlists`, `playlist_items`), including smart filters and order.
use mbl_core::{ItemId, PlaylistId, Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRow {
    pub id: PlaylistId,
    pub user_id: UserId,
    pub name: String,
    pub is_public: bool,
    pub is_smart: bool,
    pub smart_filter: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub item_count: i64,
}

pub async fn create_playlist(
    db: &Db,
    user_id: UserId,
    name: &str,
    is_public: bool,
    is_smart: bool,
    smart_filter: Option<&str>,
) -> Result<PlaylistId> {
    let now = now_ms();
    let res = sqlx::query(
        r#"INSERT INTO playlists (user_id, name, is_public, is_smart, smart_filter, created_at, updated_at)
           VALUES (?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(user_id.0)
    .bind(name)
    .bind(if is_public { 1 } else { 0 })
    .bind(if is_smart { 1 } else { 0 })
    .bind(smart_filter)
    .bind(now)
    .bind(now)
    .execute(&db.write)
    .await?;

    Ok(PlaylistId(res.last_insert_rowid()))
}

pub async fn get_playlist(db: &Db, id: PlaylistId) -> Result<Option<PlaylistRow>> {
    let row = sqlx::query(
        r#"SELECT p.id, p.user_id, p.name, p.is_public, p.is_smart, p.smart_filter,
                  p.created_at, p.updated_at,
                  (SELECT COUNT(*) FROM playlist_items pi WHERE pi.playlist_id = p.id) as item_count
           FROM playlists p
           WHERE p.id = ?"#,
    )
    .bind(id.0)
    .fetch_optional(&db.read)
    .await?;

    Ok(row.map(|r| PlaylistRow {
        id: PlaylistId(r.get("id")),
        user_id: UserId(r.get("user_id")),
        name: r.get("name"),
        is_public: r.get::<i64, _>("is_public") != 0,
        is_smart: r.get::<i64, _>("is_smart") != 0,
        smart_filter: r.get("smart_filter"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
        item_count: r.get("item_count"),
    }))
}

pub async fn list_playlists_for_user(db: &Db, user_id: UserId) -> Result<Vec<PlaylistRow>> {
    let rows = sqlx::query(
        r#"SELECT p.id, p.user_id, p.name, p.is_public, p.is_smart, p.smart_filter,
                  p.created_at, p.updated_at,
                  (SELECT COUNT(*) FROM playlist_items pi WHERE pi.playlist_id = p.id) as item_count
           FROM playlists p
           WHERE p.user_id = ? OR p.is_public = 1
           ORDER BY p.name COLLATE NOCASE ASC"#,
    )
    .bind(user_id.0)
    .fetch_all(&db.read)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| PlaylistRow {
            id: PlaylistId(r.get("id")),
            user_id: UserId(r.get("user_id")),
            name: r.get("name"),
            is_public: r.get::<i64, _>("is_public") != 0,
            is_smart: r.get::<i64, _>("is_smart") != 0,
            smart_filter: r.get("smart_filter"),
            created_at: r.get("created_at"),
            updated_at: r.get("updated_at"),
            item_count: r.get("item_count"),
        })
        .collect())
}

pub async fn update_playlist(db: &Db, id: PlaylistId, name: &str, is_public: bool) -> Result<bool> {
    let now = now_ms();
    let res =
        sqlx::query("UPDATE playlists SET name = ?, is_public = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(if is_public { 1 } else { 0 })
            .bind(now)
            .bind(id.0)
            .execute(&db.write)
            .await?;
    Ok(res.rows_affected() > 0)
}

/// New rules for a smart playlist.
pub async fn set_playlist_smart_filter(
    db: &Db,
    id: PlaylistId,
    filter: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE playlists SET smart_filter = ?, updated_at = ? WHERE id = ?")
        .bind(filter)
        .bind(now_ms())
        .bind(id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn delete_playlist(db: &Db, id: PlaylistId) -> Result<bool> {
    let res =
        sqlx::query("DELETE FROM playlists WHERE id = ?").bind(id.0).execute(&db.write).await?;
    Ok(res.rows_affected() > 0)
}

pub async fn add_item_to_playlist(db: &Db, playlist_id: PlaylistId, item_id: ItemId) -> Result<()> {
    let max_order: Option<i64> =
        sqlx::query_scalar("SELECT MAX(sort_order) FROM playlist_items WHERE playlist_id = ?")
            .bind(playlist_id.0)
            .fetch_optional(&db.read)
            .await?
            .flatten();

    let sort_order = max_order.unwrap_or(0) + 1;
    sqlx::query(
        r#"INSERT INTO playlist_items (playlist_id, item_id, sort_order)
           VALUES (?, ?, ?)"#,
    )
    .bind(playlist_id.0)
    .bind(item_id.0)
    .bind(sort_order)
    .execute(&db.write)
    .await?;

    Ok(())
}

/// Adds items at the end of a playlist, in order, all or none.
pub async fn add_items_to_playlist(
    db: &Db,
    playlist_id: PlaylistId,
    items: &[ItemId],
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    let last: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(sort_order), 0) FROM playlist_items WHERE playlist_id = ?",
    )
    .bind(playlist_id.0)
    .fetch_one(&mut *tx)
    .await?;
    for (n, item) in items.iter().enumerate() {
        sqlx::query(
            "INSERT INTO playlist_items (playlist_id, item_id, sort_order) VALUES (?, ?, ?)",
        )
        .bind(playlist_id.0)
        .bind(item.0)
        .bind(last + 1 + n as i64)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn remove_item_from_playlist(
    db: &Db,
    playlist_id: PlaylistId,
    item_id: ItemId,
) -> Result<bool> {
    let res = sqlx::query("DELETE FROM playlist_items WHERE playlist_id = ? AND item_id = ?")
        .bind(playlist_id.0)
        .bind(item_id.0)
        .execute(&db.write)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn get_playlist_item_ids(db: &Db, playlist_id: PlaylistId) -> Result<Vec<ItemId>> {
    let rows = sqlx::query(
        "SELECT item_id FROM playlist_items WHERE playlist_id = ? ORDER BY sort_order ASC",
    )
    .bind(playlist_id.0)
    .fetch_all(&db.read)
    .await?;

    Ok(rows.into_iter().map(|r| ItemId(r.get("item_id"))).collect())
}

/// A playlist's rows in order as `(row id, item)`; an item can be in a playlist more than once.
pub async fn playlist_rows(db: &Db, playlist_id: PlaylistId) -> Result<Vec<(i64, ItemId)>> {
    let rows = sqlx::query(
        "SELECT id, item_id FROM playlist_items WHERE playlist_id = ? ORDER BY sort_order ASC, id ASC",
    )
    .bind(playlist_id.0)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.into_iter().map(|r| (r.get("id"), ItemId(r.get("item_id")))).collect())
}

/// Number the playlist's rows 1, 2, … in the order given by row id.
pub async fn set_playlist_order(db: &Db, playlist_id: PlaylistId, rows: &[i64]) -> Result<()> {
    let mut tx = db.write.begin().await?;
    for (position, row) in rows.iter().enumerate() {
        sqlx::query("UPDATE playlist_items SET sort_order = ? WHERE playlist_id = ? AND id = ?")
            .bind(position as i64 + 1)
            .bind(playlist_id.0)
            .bind(row)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE playlists SET updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(playlist_id.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
