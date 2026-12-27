//! Karaoke files fetched from USDB without anyone choosing them (`usdb_track_files`), what
//! USDB had no file for, and the files an administrator took away.

use mbl_core::{ItemId, Result};

use crate::Db;

/// What USDB had for a track when it was last asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackFile {
    /// The USDB song the file is from.
    pub usdb_id: Option<i64>,
    /// The UltraStar file; `None` when nothing fitted.
    pub text: Option<String>,
    pub checked_at: i64,
}

pub async fn track(db: &Db, item: ItemId) -> Result<Option<TrackFile>> {
    let row: Option<(Option<i64>, Option<String>, i64)> =
        sqlx::query_as("SELECT usdb_id, text, checked_at FROM usdb_track_files WHERE item_id = ?")
            .bind(item.0)
            .fetch_optional(&db.read)
            .await?;
    Ok(row.map(|(usdb_id, text, checked_at)| TrackFile { usdb_id, text, checked_at }))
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

/// The USDB songs whose files were taken away from the track.
pub async fn rejected_for_track(db: &Db, item: ItemId) -> Result<Vec<i64>> {
    Ok(sqlx::query_scalar("SELECT usdb_id FROM usdb_track_rejections WHERE item_id = ?")
        .bind(item.0)
        .fetch_all(&db.read)
        .await?)
}

/// The same for a video.
pub async fn rejected_for_video(db: &Db, key: &str) -> Result<Vec<i64>> {
    Ok(sqlx::query_scalar("SELECT usdb_id FROM usdb_video_rejections WHERE song_key = ?")
        .bind(key)
        .fetch_all(&db.read)
        .await?)
}

/// Takes USDB song `usdb_id`'s file away from the track, with the lyrics shift that was set for
/// it. False when the track does not have that file.
pub async fn reject_track(db: &Db, item: ItemId, usdb_id: i64, now_ms: i64) -> Result<bool> {
    let mut tx = db.write.begin().await?;
    let gone = sqlx::query(
        "DELETE FROM usdb_track_files WHERE item_id = ? AND usdb_id = ? AND text IS NOT NULL",
    )
    .bind(item.0)
    .bind(usdb_id)
    .execute(&mut *tx)
    .await?;
    if gone.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO usdb_track_rejections (item_id, usdb_id, rejected_at) VALUES (?, ?, ?)
         ON CONFLICT DO NOTHING",
    )
    .bind(item.0)
    .bind(usdb_id)
    .bind(now_ms)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE karaoke_tracks SET ultrastar = 0, source = NULL, usdb_id = NULL, edition = NULL,
           creator = NULL WHERE item_id = ?",
    )
    .bind(item.0)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM lyrics_timing WHERE item_id = ?")
        .bind(item.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// The same for a video; its file is the caller's to remove.
pub async fn reject_video(db: &Db, key: &str, usdb_id: i64, now_ms: i64) -> Result<bool> {
    let mut tx = db.write.begin().await?;
    let gone = sqlx::query(
        "DELETE FROM online_karaoke_files WHERE song_key = ? AND source = 'usdb' AND usdb_id = ?",
    )
    .bind(key)
    .bind(usdb_id)
    .execute(&mut *tx)
    .await?;
    if gone.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO usdb_video_rejections (song_key, usdb_id, rejected_at) VALUES (?, ?, ?)
         ON CONFLICT DO NOTHING",
    )
    .bind(key)
    .bind(usdb_id)
    .bind(now_ms)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM online_lyrics_timing WHERE song_key = ?")
        .bind(key)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}
