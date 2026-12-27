//! Stored plugin settings and approvals (`plugin_configs`).
use mbl_core::ids::PluginId;
use mbl_core::time::now_ms;
use mbl_core::{Error, Result};
use sqlx::{FromRow, Sqlite};

use crate::Db;
use crate::secrets::place;

const SETTINGS: &str = "plugin_configs.settings";

/// The row with its settings decrypted, or `None` when they cannot be: the plugin then counts as
/// not set up.
fn opened(db: &Db, mut row: PluginConfigRow) -> Option<PluginConfigRow> {
    row.settings =
        db.shared.secrets.open_or_missing(&place(SETTINGS, &row.plugin_id), &row.settings)?;
    Some(row)
}

#[derive(Debug, Clone, FromRow)]
pub struct PluginConfigRow {
    pub id: i64,
    pub plugin_id: String,
    pub name: String,
    pub enabled: i64,
    pub settings: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub async fn upsert_plugin_config(
    db: &Db,
    plugin_id: &str,
    name: &str,
    enabled: bool,
    settings: &serde_json::Value,
) -> Result<PluginId> {
    let now = now_ms();
    // Whole: they hold what a person typed for the plugin, such as a key, and its access token.
    let settings_str =
        db.shared.secrets.seal(&place(SETTINGS, plugin_id), &settings.to_string())?;

    let res = sqlx::query(
        r#"INSERT INTO plugin_configs (plugin_id, name, enabled, settings, created_at, updated_at)
           VALUES (?, ?, ?, ?, ?, ?)
           ON CONFLICT(plugin_id) DO UPDATE SET
               name = excluded.name,
               enabled = excluded.enabled,
               settings = excluded.settings,
               updated_at = excluded.updated_at
           RETURNING id"#,
    )
    .bind(plugin_id)
    .bind(name)
    .bind(if enabled { 1i64 } else { 0i64 })
    .bind(settings_str)
    .bind(now)
    .bind(now)
    .fetch_one(&db.write)
    .await
    .map_err(Error::from)?;

    use sqlx::Row;
    let id: i64 = res.get(0);
    Ok(PluginId(id))
}

pub async fn delete_plugin_config(db: &Db, plugin_id: &str) -> Result<bool> {
    let res = sqlx::query("DELETE FROM plugin_configs WHERE plugin_id = ?")
        .bind(plugin_id)
        .execute(&db.write)
        .await
        .map_err(Error::from)?;
    Ok(res.rows_affected() > 0)
}

pub async fn list_plugin_configs(db: &Db) -> Result<Vec<PluginConfigRow>> {
    sqlx::query_as::<Sqlite, PluginConfigRow>(
        r#"SELECT id, plugin_id, name, enabled, settings, created_at, updated_at
           FROM plugin_configs
           ORDER BY name ASC"#,
    )
    .fetch_all(&db.read)
    .await
    .map(|rows| rows.into_iter().filter_map(|row| opened(db, row)).collect())
    .map_err(Error::from)
}

pub async fn get_plugin_config(db: &Db, plugin_id: &str) -> Result<Option<PluginConfigRow>> {
    sqlx::query_as::<Sqlite, PluginConfigRow>(
        r#"SELECT id, plugin_id, name, enabled, settings, created_at, updated_at
           FROM plugin_configs
           WHERE plugin_id = ?"#,
    )
    .bind(plugin_id)
    .fetch_optional(&db.read)
    .await
    .map(|row| row.and_then(|row| opened(db, row)))
    .map_err(Error::from)
}
