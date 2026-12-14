//! Collections and their items (`collections`, `collection_items`), including smart filters and order.
use mbl_core::{ArtworkId, CollectionId, ItemId, Result, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRow {
    pub id: CollectionId,
    pub name: String,
    pub overview: Option<String>,
    pub poster_id: Option<ArtworkId>,
    pub backdrop_id: Option<ArtworkId>,
    pub is_smart: bool,
    pub smart_filter: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub item_count: i64,
}

pub async fn create_collection(
    db: &Db,
    name: &str,
    overview: Option<&str>,
    is_smart: bool,
    smart_filter: Option<&str>,
) -> Result<CollectionId> {
    let now = now_ms();
    let res = sqlx::query(
        r#"INSERT INTO collections (name, overview, is_smart, smart_filter, created_at, updated_at)
           VALUES (?, ?, ?, ?, ?, ?)"#,
    )
    .bind(name)
    .bind(overview)
    .bind(if is_smart { 1 } else { 0 })
    .bind(smart_filter)
    .bind(now)
    .bind(now)
    .execute(&db.write)
    .await?;

    Ok(CollectionId(res.last_insert_rowid()))
}

pub async fn get_collection(db: &Db, id: CollectionId) -> Result<Option<CollectionRow>> {
    let row = sqlx::query(
        r#"SELECT c.id, c.name, c.overview, c.poster_id, c.backdrop_id, c.is_smart, c.smart_filter,
                  c.created_at, c.updated_at,
                  (SELECT COUNT(*) FROM collection_items ci WHERE ci.collection_id = c.id) as item_count
           FROM collections c
           WHERE c.id = ?"#,
    )
    .bind(id.0)
    .fetch_optional(&db.read)
    .await?;

    Ok(row.map(|r| CollectionRow {
        id: CollectionId(r.get("id")),
        name: r.get("name"),
        overview: r.get("overview"),
        poster_id: r.get::<Option<i64>, _>("poster_id").map(ArtworkId),
        backdrop_id: r.get::<Option<i64>, _>("backdrop_id").map(ArtworkId),
        is_smart: r.get::<i64, _>("is_smart") != 0,
        smart_filter: r.get("smart_filter"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
        item_count: r.get("item_count"),
    }))
}

pub async fn find_collection_by_name(db: &Db, name: &str) -> Result<Option<CollectionRow>> {
    let row = sqlx::query(
        r#"SELECT c.id, c.name, c.overview, c.poster_id, c.backdrop_id, c.is_smart, c.smart_filter,
                  c.created_at, c.updated_at,
                  (SELECT COUNT(*) FROM collection_items ci WHERE ci.collection_id = c.id) as item_count
           FROM collections c
           WHERE c.name = ?"#,
    )
    .bind(name)
    .fetch_optional(&db.read)
    .await?;

    Ok(row.map(|r| CollectionRow {
        id: CollectionId(r.get("id")),
        name: r.get("name"),
        overview: r.get("overview"),
        poster_id: r.get::<Option<i64>, _>("poster_id").map(ArtworkId),
        backdrop_id: r.get::<Option<i64>, _>("backdrop_id").map(ArtworkId),
        is_smart: r.get::<i64, _>("is_smart") != 0,
        smart_filter: r.get("smart_filter"),
        created_at: r.get("created_at"),
        updated_at: r.get("updated_at"),
        item_count: r.get("item_count"),
    }))
}

pub async fn list_collections(db: &Db) -> Result<Vec<CollectionRow>> {
    let rows = sqlx::query(
        r#"SELECT c.id, c.name, c.overview, c.poster_id, c.backdrop_id, c.is_smart, c.smart_filter,
                  c.created_at, c.updated_at,
                  (SELECT COUNT(*) FROM collection_items ci WHERE ci.collection_id = c.id) as item_count
           FROM collections c
           ORDER BY c.name COLLATE NOCASE ASC"#,
    )
    .fetch_all(&db.read)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| CollectionRow {
            id: CollectionId(r.get("id")),
            name: r.get("name"),
            overview: r.get("overview"),
            poster_id: r.get::<Option<i64>, _>("poster_id").map(ArtworkId),
            backdrop_id: r.get::<Option<i64>, _>("backdrop_id").map(ArtworkId),
            is_smart: r.get::<i64, _>("is_smart") != 0,
            smart_filter: r.get("smart_filter"),
            created_at: r.get("created_at"),
            updated_at: r.get("updated_at"),
            item_count: r.get("item_count"),
        })
        .collect())
}

pub async fn update_collection(
    db: &Db,
    id: CollectionId,
    name: &str,
    overview: Option<&str>,
) -> Result<bool> {
    let now = now_ms();
    let res =
        sqlx::query("UPDATE collections SET name = ?, overview = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(overview)
            .bind(now)
            .bind(id.0)
            .execute(&db.write)
            .await?;
    Ok(res.rows_affected() > 0)
}

/// New rules for a smart collection.
pub async fn set_collection_smart_filter(
    db: &Db,
    id: CollectionId,
    filter: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE collections SET smart_filter = ?, updated_at = ? WHERE id = ?")
        .bind(filter)
        .bind(now_ms())
        .bind(id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn delete_collection(db: &Db, id: CollectionId) -> Result<bool> {
    let res =
        sqlx::query("DELETE FROM collections WHERE id = ?").bind(id.0).execute(&db.write).await?;
    Ok(res.rows_affected() > 0)
}

pub async fn add_item_to_collection(
    db: &Db,
    collection_id: CollectionId,
    item_id: ItemId,
) -> Result<()> {
    let max_order: Option<i64> =
        sqlx::query_scalar("SELECT MAX(sort_order) FROM collection_items WHERE collection_id = ?")
            .bind(collection_id.0)
            .fetch_optional(&db.read)
            .await?
            .flatten();

    let sort_order = max_order.unwrap_or(0) + 1;
    sqlx::query(
        r#"INSERT OR IGNORE INTO collection_items (collection_id, item_id, sort_order)
           VALUES (?, ?, ?)"#,
    )
    .bind(collection_id.0)
    .bind(item_id.0)
    .bind(sort_order)
    .execute(&db.write)
    .await?;

    Ok(())
}

pub async fn remove_item_from_collection(
    db: &Db,
    collection_id: CollectionId,
    item_id: ItemId,
) -> Result<bool> {
    let res = sqlx::query("DELETE FROM collection_items WHERE collection_id = ? AND item_id = ?")
        .bind(collection_id.0)
        .bind(item_id.0)
        .execute(&db.write)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn get_collection_item_ids(db: &Db, collection_id: CollectionId) -> Result<Vec<ItemId>> {
    let rows = sqlx::query(
        "SELECT item_id FROM collection_items WHERE collection_id = ? ORDER BY sort_order ASC",
    )
    .bind(collection_id.0)
    .fetch_all(&db.read)
    .await?;

    Ok(rows.into_iter().map(|r| ItemId(r.get("item_id"))).collect())
}

/// Number the collection's items 1, 2, … in the order given (items not given keep theirs).
pub async fn set_collection_order(
    db: &Db,
    collection_id: CollectionId,
    items: &[ItemId],
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    for (position, item) in items.iter().enumerate() {
        sqlx::query(
            "UPDATE collection_items SET sort_order = ? WHERE collection_id = ? AND item_id = ?",
        )
        .bind(position as i64 + 1)
        .bind(collection_id.0)
        .bind(item.0)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE collections SET updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(collection_id.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
