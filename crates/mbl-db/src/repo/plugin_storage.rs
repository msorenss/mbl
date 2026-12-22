//! What plugins keep (`plugin_storage`) and when their tasks ran (`plugin_tasks`).
use mbl_core::Result;

use crate::Db;

pub async fn get(db: &Db, plugin_id: &str, key: &str) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT value FROM plugin_storage WHERE plugin_id = ? AND key = ?")
        .bind(plugin_id)
        .bind(key)
        .fetch_optional(&db.read)
        .await?)
}

/// Saves a value (`None` deletes it) unless the plugin would then hold more than `max_bytes`
/// of keys and values together. False when it was refused.
pub async fn set(
    db: &Db,
    plugin_id: &str,
    key: &str,
    value: Option<&str>,
    max_bytes: i64,
) -> Result<bool> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM plugin_storage WHERE plugin_id = ? AND key = ?")
        .bind(plugin_id)
        .bind(key)
        .execute(&mut *tx)
        .await?;
    if let Some(value) = value {
        let used: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(LENGTH(CAST(key AS BLOB)) + LENGTH(CAST(value AS BLOB))), 0)
             FROM plugin_storage WHERE plugin_id = ?",
        )
        .bind(plugin_id)
        .fetch_one(&mut *tx)
        .await?;
        let more = i64::try_from(key.len() + value.len()).unwrap_or(i64::MAX);
        if used.saturating_add(more) > max_bytes {
            return Ok(false); // rolled back: the old value stays
        }
        sqlx::query("INSERT INTO plugin_storage (plugin_id, key, value) VALUES (?, ?, ?)")
            .bind(plugin_id)
            .bind(key)
            .bind(value)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Forgets everything about a removed plugin.
pub async fn forget(db: &Db, plugin_id: &str) -> Result<()> {
    for table in [
        "DELETE FROM plugin_storage WHERE plugin_id = ?",
        "DELETE FROM plugin_tasks WHERE plugin_id = ?",
    ] {
        sqlx::query(table).bind(plugin_id).execute(&db.write).await?;
    }
    Ok(())
}

/// `(last try, last success)` of the plugin's task, in ms since the epoch.
pub async fn task_times(db: &Db, plugin_id: &str) -> Result<Option<(i64, Option<i64>)>> {
    Ok(sqlx::query_as("SELECT last_try_ms, last_success_ms FROM plugin_tasks WHERE plugin_id = ?")
        .bind(plugin_id)
        .fetch_optional(&db.read)
        .await?)
}

pub async fn task_ran(db: &Db, plugin_id: &str, now_ms: i64, success: bool) -> Result<()> {
    sqlx::query(
        "INSERT INTO plugin_tasks (plugin_id, last_try_ms, last_success_ms) VALUES (?, ?, ?)
         ON CONFLICT(plugin_id) DO UPDATE SET
             last_try_ms = excluded.last_try_ms,
             last_success_ms = COALESCE(excluded.last_success_ms, last_success_ms)",
    )
    .bind(plugin_id)
    .bind(now_ms)
    .bind(success.then_some(now_ms))
    .execute(&db.write)
    .await?;
    Ok(())
}
