//! Metadata fields an admin has locked against automatic refreshes (`item_metadata_locks`).
use mbl_core::{ItemId, Result};
use sqlx::Row;

use crate::Db;

pub async fn get_locked_fields(db: &Db, item_id: ItemId) -> Result<Vec<String>> {
    let rows =
        sqlx::query("SELECT field FROM item_metadata_locks WHERE item_id = ? ORDER BY field ASC")
            .bind(item_id.0)
            .fetch_all(&db.read)
            .await?;

    Ok(rows.into_iter().map(|r| r.get("field")).collect())
}

pub async fn lock_field(db: &Db, item_id: ItemId, field: &str) -> Result<()> {
    sqlx::query("INSERT OR IGNORE INTO item_metadata_locks (item_id, field) VALUES (?, ?)")
        .bind(item_id.0)
        .bind(field)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn unlock_field(db: &Db, item_id: ItemId, field: &str) -> Result<bool> {
    let res = sqlx::query("DELETE FROM item_metadata_locks WHERE item_id = ? AND field = ?")
        .bind(item_id.0)
        .bind(field)
        .execute(&db.write)
        .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn is_field_locked(db: &Db, item_id: ItemId, field: &str) -> Result<bool> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM item_metadata_locks WHERE item_id = ? AND field = ?",
    )
    .bind(item_id.0)
    .bind(field)
    .fetch_one(&db.read)
    .await?;

    Ok(count > 0)
}
