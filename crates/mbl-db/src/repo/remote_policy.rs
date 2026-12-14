//! Remote access settings (`remote_settings`).
use std::collections::HashMap;

use mbl_core::{Result, time::now_ms};
use sqlx::Row;

use crate::Db;

pub async fn get_remote_setting(db: &Db, key: &str) -> Result<Option<String>> {
    let row = sqlx::query("SELECT value FROM remote_settings WHERE key = ?")
        .bind(key)
        .fetch_optional(&db.read)
        .await?;
    Ok(row.and_then(|r| r.get("value")))
}

pub async fn set_remote_setting(db: &Db, key: &str, value: &str) -> Result<()> {
    let now = now_ms();
    sqlx::query(
        r#"INSERT INTO remote_settings (key, value, updated_at) VALUES (?, ?, ?)
           ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at"#,
    )
    .bind(key)
    .bind(value)
    .bind(now)
    .execute(&db.write)
    .await?;
    Ok(())
}

pub async fn list_remote_settings(db: &Db) -> Result<HashMap<String, String>> {
    let rows = sqlx::query("SELECT key, value FROM remote_settings").fetch_all(&db.read).await?;
    let mut map = HashMap::new();
    for r in rows {
        map.insert(r.get("key"), r.get("value"));
    }
    Ok(map)
}
