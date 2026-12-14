//! Virtual 24/7 channels (`virtual_channels`) and the titles they can air.
use mbl_core::ids::{ChannelId, ItemId, VirtualChannelId};
use mbl_core::time::now_ms;
use mbl_core::{Error, Result, VirtualChannelItem};
use sqlx::{FromRow, Sqlite};

use crate::Db;

#[derive(Debug, Clone, FromRow)]
pub struct VirtualChannelRow {
    pub id: i64,
    pub channel_id: i64,
    pub name: String,
    pub mode: String,
    pub items: String,
    pub insert_commercials: i64,
    pub total_duration_ms: i64,
    pub created_at: i64,
    /// Rules the items came from (JSON of `SmartRules`), when the channel fills itself.
    #[sqlx(default)]
    pub source: Option<String>,
}

pub async fn create_virtual_channel(
    db: &Db,
    channel_id: ChannelId,
    name: &str,
    mode: &str,
    items: &[VirtualChannelItem],
    insert_commercials: bool,
    source: Option<&str>,
) -> Result<VirtualChannelId> {
    let now = now_ms();
    let items_json = serde_json::to_string(items).unwrap_or_else(|_| "[]".into());
    let total_duration_ms: u64 = items.iter().map(|i| i.duration_ms).sum();

    let res = sqlx::query(
        r#"INSERT INTO virtual_channels (
               channel_id, name, mode, items, insert_commercials,
               total_duration_ms, created_at, source
           )
           VALUES (?, ?, ?, ?, ?, ?, ?, ?)
           RETURNING id"#,
    )
    .bind(channel_id.0)
    .bind(name)
    .bind(mode)
    .bind(items_json)
    .bind(if insert_commercials { 1i64 } else { 0i64 })
    .bind(total_duration_ms as i64)
    .bind(now)
    .bind(source)
    .fetch_one(&db.write)
    .await
    .map_err(Error::from)?;

    use sqlx::Row;
    let id: i64 = res.get(0);
    Ok(VirtualChannelId(id))
}

pub async fn get_virtual_channel(
    db: &Db,
    id: VirtualChannelId,
) -> Result<Option<VirtualChannelRow>> {
    sqlx::query_as::<Sqlite, VirtualChannelRow>(
        r#"SELECT id, channel_id, name, mode, items, insert_commercials,
                  total_duration_ms, created_at, source
           FROM virtual_channels
           WHERE id = ?"#,
    )
    .bind(id.0)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)
}

pub async fn get_virtual_channel_by_channel_id(
    db: &Db,
    channel_id: ChannelId,
) -> Result<Option<VirtualChannelRow>> {
    sqlx::query_as::<Sqlite, VirtualChannelRow>(
        r#"SELECT id, channel_id, name, mode, items, insert_commercials,
                  total_duration_ms, created_at, source
           FROM virtual_channels
           WHERE channel_id = ?"#,
    )
    .bind(channel_id.0)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)
}

pub async fn list_virtual_channels(db: &Db) -> Result<Vec<VirtualChannelRow>> {
    sqlx::query_as::<Sqlite, VirtualChannelRow>(
        r#"SELECT id, channel_id, name, mode, items, insert_commercials,
                  total_duration_ms, created_at, source
           FROM virtual_channels
           ORDER BY name ASC"#,
    )
    .fetch_all(&db.read)
    .await
    .map_err(Error::from)
}

/// New items for a channel that fills itself from rules.
pub async fn set_virtual_channel_items(
    db: &Db,
    id: VirtualChannelId,
    items: &[VirtualChannelItem],
) -> Result<bool> {
    let items_json = serde_json::to_string(items).unwrap_or_else(|_| "[]".into());
    let total_duration_ms: u64 = items.iter().map(|i| i.duration_ms).sum();
    let res =
        sqlx::query("UPDATE virtual_channels SET items = ?, total_duration_ms = ? WHERE id = ?")
            .bind(items_json)
            .bind(total_duration_ms as i64)
            .bind(id.0)
            .execute(&db.write)
            .await
            .map_err(Error::from)?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_virtual_channel(db: &Db, id: VirtualChannelId) -> Result<bool> {
    let res = sqlx::query("DELETE FROM virtual_channels WHERE id = ?")
        .bind(id.0)
        .execute(&db.write)
        .await
        .map_err(Error::from)?;

    Ok(res.rows_affected() > 0)
}

/// The titles a channel airs for one library title: a film or episode itself, a show's or
/// season's episodes in order.
pub async fn airable_items(db: &Db, item_id: ItemId) -> Result<Vec<ItemId>> {
    let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM media_items WHERE id = ?")
        .bind(item_id.0)
        .fetch_optional(&db.read)
        .await
        .map_err(Error::from)?;
    let ids: Vec<i64> = match kind.as_deref() {
        Some("show") => sqlx::query_scalar(
            "SELECT e.id FROM media_items s JOIN media_items e ON e.parent_id = s.id \
             WHERE s.parent_id = ? AND e.kind = 'episode' \
             ORDER BY COALESCE(s.idx, 0), COALESCE(e.idx, 0), e.id",
        )
        .bind(item_id.0)
        .fetch_all(&db.read)
        .await
        .map_err(Error::from)?,
        Some("season") => sqlx::query_scalar(
            "SELECT id FROM media_items WHERE parent_id = ? AND kind = 'episode' \
             ORDER BY COALESCE(idx, 0), id",
        )
        .bind(item_id.0)
        .fetch_all(&db.read)
        .await
        .map_err(Error::from)?,
        Some(_) => vec![item_id.0],
        None => Vec::new(),
    };
    Ok(ids.into_iter().map(ItemId).collect())
}

pub async fn get_item_media_info(
    db: &Db,
    item_id: ItemId,
) -> Result<Option<(String, Option<i64>, Option<String>)>> {
    let row: Option<(String, Option<i64>, Option<String>)> = sqlx::query_as(
        r#"SELECT mi.title, mp.duration_ms, mp.path
           FROM media_items mi
           LEFT JOIN media_versions mv ON mv.item_id = mi.id
           LEFT JOIN media_parts mp ON mp.version_id = mv.id
           WHERE mi.id = ?
           LIMIT 1"#,
    )
    .bind(item_id.0)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)?;

    Ok(row)
}
