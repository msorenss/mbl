//! YouTube videos named on USDB song pages (`usdb_song_videos`, karaoke K7 Y4).

use mbl_core::Result;

use crate::Db;

/// The videos stored for a USDB song and when its page was read, if it was.
pub async fn get(db: &Db, usdb_id: i64) -> Result<Option<(Vec<String>, i64)>> {
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT videos, fetched_at FROM usdb_song_videos WHERE usdb_id = ?")
            .bind(usdb_id)
            .fetch_optional(&db.read)
            .await?;
    Ok(row.map(|(videos, at)| (videos.split_whitespace().map(str::to_owned).collect(), at)))
}

/// Remembers the videos a USDB song's page names (none is remembered too).
pub async fn save(db: &Db, usdb_id: i64, videos: &[String], fetched_at: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO usdb_song_videos (usdb_id, videos, fetched_at) VALUES (?, ?, ?)
         ON CONFLICT(usdb_id) DO UPDATE SET videos = excluded.videos, fetched_at = excluded.fetched_at",
    )
    .bind(usdb_id)
    .bind(videos.join(" "))
    .bind(fetched_at)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// USDB songs whose page names `video_id`, the most recently read first.
pub async fn songs_with(db: &Db, video_id: &str) -> Result<Vec<i64>> {
    let pattern = format!("%{video_id}%");
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT usdb_id, videos FROM usdb_song_videos WHERE videos LIKE ? ORDER BY fetched_at DESC",
    )
    .bind(pattern)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, videos)| videos.split_whitespace().any(|v| v == video_id))
        .map(|(id, _)| id)
        .collect())
}
