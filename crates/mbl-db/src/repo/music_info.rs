//! `music_info`: artist and album details from MusicBrainz, and the MusicBrainz ids in
//! `media_items.musicbrainz_id`.

use mbl_core::{ItemId, Result};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use utoipa::ToSchema;

use crate::Db;

/// What MusicBrainz says about an artist or an album.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct MusicInfo {
    /// Artists: `Person`, `Group`, ...; albums: `Album`, `EP`, `Single`, ...
    pub kind: Option<String>,
    /// Albums: `Compilation`, `Live`, `Soundtrack`, ... (comma-separated).
    pub secondary_types: Option<String>,
    /// Artists: ISO 3166-1 country code.
    pub country: Option<String>,
    /// Artists: born or formed.
    pub begin_date: Option<String>,
    /// Artists: died or dissolved.
    pub end_date: Option<String>,
    /// The Wikipedia article the biography was taken from (CC BY-SA).
    pub bio_url: Option<String>,
    /// The MusicBrainz artist or release group id.
    pub musicbrainz_id: Option<String>,
}

pub async fn get(db: &Db, item: ItemId) -> Result<Option<MusicInfo>> {
    Ok(sqlx::query_as(
        r#"SELECT i.kind, i.secondary_types, i.country, i.begin_date, i.end_date, i.bio_url,
                  m.musicbrainz_id
             FROM music_info i JOIN media_items m ON m.id = i.item_id
            WHERE i.item_id = ?"#,
    )
    .bind(item)
    .fetch_optional(&db.read)
    .await?)
}

pub async fn save(
    conn: &mut SqliteConnection,
    item: ItemId,
    info: &MusicInfo,
    now: i64,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO music_info
             (item_id, kind, secondary_types, country, begin_date, end_date, bio_url, checked_at)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?)
           ON CONFLICT(item_id) DO UPDATE SET
             kind = excluded.kind, secondary_types = excluded.secondary_types,
             country = excluded.country, begin_date = excluded.begin_date,
             end_date = excluded.end_date,
             bio_url = COALESCE(excluded.bio_url, music_info.bio_url),
             checked_at = excluded.checked_at"#,
    )
    .bind(item)
    .bind(&info.kind)
    .bind(&info.secondary_types)
    .bind(&info.country)
    .bind(&info.begin_date)
    .bind(&info.end_date)
    .bind(&info.bio_url)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if let Some(id) = &info.musicbrainz_id {
        sqlx::query("UPDATE media_items SET musicbrainz_id = ? WHERE id = ?")
            .bind(id)
            .bind(item)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// The stored MusicBrainz id of an item (from the files' tags or an earlier lookup).
pub async fn musicbrainz_id(db: &Db, item: ItemId) -> Result<Option<String>> {
    Ok(sqlx::query_scalar::<_, Option<String>>(
        "SELECT musicbrainz_id FROM media_items WHERE id = ?",
    )
    .bind(item)
    .fetch_optional(&db.read)
    .await?
    .flatten())
}

/// Whether an item has artwork of `kind` (any source).
pub async fn has_artwork(db: &Db, item: ItemId, kind: &str) -> Result<bool> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM artwork WHERE item_id = ? AND kind = ?")
        .bind(item)
        .bind(kind)
        .fetch_one(&db.read)
        .await?
        > 0)
}

/// Whether an item has any genre.
pub async fn has_genres(db: &Db, item: ItemId) -> Result<bool> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM item_tags it JOIN tags t ON t.id = it.tag_id \
         WHERE it.item_id = ? AND t.kind = 'genre'",
    )
    .bind(item)
    .fetch_one(&db.read)
    .await?
        > 0)
}
