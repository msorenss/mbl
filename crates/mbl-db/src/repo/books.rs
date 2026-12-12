//! Books: their kind and title, and each person's place in them.

use mbl_core::{ItemId, MediaKind, Result, UserId};
use serde::{Deserialize, Serialize};

use crate::Db;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ReadingProgress {
    /// The reader's own position (JSON it understands), at most 2000 characters.
    pub locator: String,
    /// 0..1 through the whole book.
    pub progress: f64,
    pub finished: bool,
    pub updated_at: i64,
}

/// The item's kind and title.
pub async fn kind_and_title(db: &Db, item: ItemId) -> Result<Option<(MediaKind, String)>> {
    Ok(sqlx::query_as("SELECT kind, title FROM media_items WHERE id = ?")
        .bind(item.0)
        .fetch_optional(&db.read)
        .await?)
}

pub async fn progress(db: &Db, user: UserId, item: ItemId) -> Result<Option<ReadingProgress>> {
    Ok(sqlx::query_as(
        "SELECT locator, progress, finished, updated_at FROM reading_progress
         WHERE user_id = ? AND item_id = ?",
    )
    .bind(user.0)
    .bind(item.0)
    .fetch_optional(&db.read)
    .await?)
}

pub async fn save_progress(
    db: &Db,
    user: UserId,
    item: ItemId,
    value: &ReadingProgress,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO reading_progress (user_id, item_id, locator, progress, finished, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (user_id, item_id) DO UPDATE SET locator = excluded.locator,
           progress = excluded.progress, finished = excluded.finished,
           updated_at = excluded.updated_at",
    )
    .bind(user.0)
    .bind(item.0)
    .bind(&value.locator)
    .bind(value.progress)
    .bind(value.finished)
    .bind(value.updated_at)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// `(item, progress, updated_at)` of unfinished books, latest first (at most 100).
pub async fn unfinished(db: &Db, user: UserId) -> Result<Vec<(ItemId, f64, i64)>> {
    let rows: Vec<(i64, f64, i64)> = sqlx::query_as(
        "SELECT item_id, progress, updated_at FROM reading_progress
         WHERE user_id = ? AND finished = 0 ORDER BY updated_at DESC LIMIT 100",
    )
    .bind(user.0)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.into_iter().map(|(i, p, u)| (ItemId(i), p, u)).collect())
}
