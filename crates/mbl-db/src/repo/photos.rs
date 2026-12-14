//! Photo EXIF details, the timeline by month and paged photo lists.
use mbl_core::{Error, ItemId, LibraryId, Result};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PhotoExifDetails {
    pub exif_date: Option<i64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

pub async fn update_photo_exif(db: &Db, item_id: ItemId, exif: &PhotoExifDetails) -> Result<()> {
    sqlx::query(
        r#"UPDATE media_items SET
             exif_date = COALESCE(?, exif_date),
             camera_make = COALESCE(?, camera_make),
             camera_model = COALESCE(?, camera_model),
             latitude = COALESCE(?, latitude),
             longitude = COALESCE(?, longitude)
           WHERE id = ?"#,
    )
    .bind(exif.exif_date)
    .bind(&exif.camera_make)
    .bind(&exif.camera_model)
    .bind(exif.latitude)
    .bind(exif.longitude)
    .bind(item_id.0)
    .execute(&db.write)
    .await?;

    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoTimelineBucket {
    pub year: i32,
    pub month: i32,
    pub count: i64,
}

pub async fn get_photo_timeline(
    db: &Db,
    library_id: LibraryId,
    filter: &super::items::ItemFilter,
) -> Result<Vec<PhotoTimelineBucket>> {
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT CAST(strftime('%Y', COALESCE(i.exif_date, i.added_at) / 1000, 'unixepoch') AS INTEGER) AS year, CAST(strftime('%m', COALESCE(i.exif_date, i.added_at) / 1000, 'unixepoch') AS INTEGER) AS month, COUNT(*) AS count FROM media_items i WHERE i.kind = 'photo' AND i.library_id = ",
    );
    query.push_bind(library_id.0);
    filter.push_acl(&mut query);
    query.push(" GROUP BY year, month ORDER BY year DESC, month DESC");
    let rows = query.build().fetch_all(&db.read).await?;

    Ok(rows
        .into_iter()
        .map(|r| PhotoTimelineBucket {
            year: r.get::<Option<i32>, _>("year").unwrap_or(1970),
            month: r.get::<Option<i32>, _>("month").unwrap_or(1),
            count: r.get("count"),
        })
        .collect())
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PhotoSummary {
    pub id: ItemId,
    pub title: String,
    pub taken_at: i64,
    pub part_id: Option<mbl_core::PartId>,
}

pub async fn list_photos(
    db: &Db,
    library: LibraryId,
    filter: &super::items::ItemFilter,
    year: Option<i32>,
    month: Option<u32>,
    cursor: Option<&str>,
    limit: u32,
) -> Result<mbl_core::Paginated<PhotoSummary>> {
    if year.is_some() != month.is_some()
        || year.is_some_and(|n| !(1..=9999).contains(&n))
        || month.is_some_and(|n| !(1..=12).contains(&n))
    {
        return Err(Error::Validation("year and month must be a valid pair".into()));
    }
    let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT i.id, i.title, COALESCE(i.exif_date, i.added_at) AS taken_at, (SELECT p.id FROM media_versions v JOIN media_parts p ON p.version_id = v.id WHERE v.item_id = i.id AND p.missing_since IS NULL ORDER BY v.id, p.part_index LIMIT 1) AS part_id FROM media_items i WHERE i.kind = 'photo' AND i.library_id = ",
    );
    query.push_bind(library.0);
    filter.push_acl(&mut query);
    if let (Some(year), Some(month)) = (year, month) {
        query.push(
            " AND strftime('%Y-%m', COALESCE(i.exif_date, i.added_at) / 1000, 'unixepoch') = ",
        );
        query.push_bind(format!("{year:04}-{month:02}"));
    }
    if let Some(cursor) = cursor {
        let (date, id) = cursor
            .split_once(':')
            .ok_or_else(|| Error::Validation("invalid photo cursor".into()))?;
        let date: i64 =
            date.parse().map_err(|_| Error::Validation("invalid photo cursor".into()))?;
        let id: i64 = id.parse().map_err(|_| Error::Validation("invalid photo cursor".into()))?;
        query
            .push(" AND (COALESCE(i.exif_date, i.added_at) < ")
            .push_bind(date)
            .push(" OR (COALESCE(i.exif_date, i.added_at) = ")
            .push_bind(date)
            .push(" AND i.id < ")
            .push_bind(id)
            .push("))");
    }
    let limit = limit.clamp(1, 100) as usize;
    query.push(" ORDER BY taken_at DESC, i.id DESC LIMIT ").push_bind((limit + 1) as i64);
    let mut items = query.build_query_as::<PhotoSummary>().fetch_all(&db.read).await?;
    let more = items.len() > limit;
    items.truncate(limit);
    let next_cursor = if more {
        items.last().map(|item| mbl_core::Cursor(format!("{}:{}", item.taken_at, item.id.0)))
    } else {
        None
    };
    Ok(mbl_core::Paginated { items, next_cursor, total: None })
}
