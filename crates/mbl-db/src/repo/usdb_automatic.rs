//! Karaoke files fetched from USDB without anyone choosing them (`usdb_track_files`), and what
//! USDB had no file for.

use mbl_core::{ItemId, Result};

use crate::Db;

/// What USDB had for a track when it was last asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackFile {
    /// The UltraStar file; `None` when nothing fitted.
    pub text: Option<String>,
    pub checked_at: i64,
}

pub async fn track(db: &Db, item: ItemId) -> Result<Option<TrackFile>> {
    let row: Option<(Option<String>, i64)> =
        sqlx::query_as("SELECT text, checked_at FROM usdb_track_files WHERE item_id = ?")
            .bind(item.0)
            .fetch_optional(&db.read)
            .await?;
    Ok(row.map(|(text, checked_at)| TrackFile { text, checked_at }))
}

/// Stores USDB song `file.0`'s text for the track, or that there was none.
pub async fn save_track(
    db: &Db,
    item: ItemId,
    file: Option<(i64, &str)>,
    checked_at: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO usdb_track_files (item_id, usdb_id, text, checked_at) VALUES (?, ?, ?, ?)
         ON CONFLICT(item_id) DO UPDATE SET usdb_id = excluded.usdb_id, text = excluded.text,
           checked_at = excluded.checked_at",
    )
    .bind(item.0)
    .bind(file.map(|f| f.0))
    .bind(file.map(|f| f.1))
    .bind(checked_at)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// The tracks that have a file, for the song book.
pub async fn tracks_with_file(db: &Db) -> Result<Vec<(ItemId, String)>> {
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT item_id, text FROM usdb_track_files WHERE text IS NOT NULL")
            .fetch_all(&db.read)
            .await?;
    Ok(rows.into_iter().map(|(id, text)| (ItemId(id), text)).collect())
}

/// When USDB was last asked for the video in vain.
pub async fn video_miss(db: &Db, key: &str) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT checked_at FROM usdb_video_misses WHERE song_key = ?")
        .bind(key)
        .fetch_optional(&db.read)
        .await?)
}

/// USDB is asked for the video again next time.
pub async fn forget_video_miss(db: &Db, key: &str) -> Result<()> {
    sqlx::query("DELETE FROM usdb_video_misses WHERE song_key = ?")
        .bind(key)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn save_video_miss(db: &Db, key: &str, checked_at: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO usdb_video_misses (song_key, checked_at) VALUES (?, ?)
         ON CONFLICT(song_key) DO UPDATE SET checked_at = excluded.checked_at",
    )
    .bind(key)
    .bind(checked_at)
    .execute(&db.write)
    .await?;
    Ok(())
}
