//! Karaoke recordings: what a singer saved, its song, size and whether it is shared. The sound
//! itself is a file named by the id. Who may read a row is decided by the service.

use mbl_core::{ItemId, Result, UserId};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRecording {
    pub user_id: UserId,
    pub item_id: Option<ItemId>,
    pub song_key: Option<String>,
    pub title: String,
    pub artist: Option<String>,
    pub start_ms: i64,
    pub duration_ms: i64,
    pub size_bytes: i64,
    pub mime_type: String,
    pub with_music: bool,
    /// Semitones above the song's own key.
    pub key: i8,
    pub score: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingRow {
    pub id: i64,
    pub recording: NewRecording,
    pub shared: bool,
    pub owner_name: String,
}

const SELECT: &str = "SELECT r.*, u.display_name AS owner_name
     FROM karaoke_recordings r JOIN users u ON u.id = r.user_id";

fn row(r: &SqliteRow) -> RecordingRow {
    RecordingRow {
        id: r.get("id"),
        recording: NewRecording {
            user_id: UserId(r.get("user_id")),
            item_id: r.get::<Option<i64>, _>("item_id").map(ItemId),
            song_key: r.get("song_key"),
            title: r.get("title"),
            artist: r.get("artist"),
            start_ms: r.get("start_ms"),
            duration_ms: r.get("duration_ms"),
            size_bytes: r.get("size_bytes"),
            mime_type: r.get("mime_type"),
            with_music: r.get("with_music"),
            key: r.get("key_shift"),
            score: r.get("score"),
            created_at: r.get("created_at"),
        },
        shared: r.get("shared"),
        owner_name: r.get("owner_name"),
    }
}

/// An account's recordings, the latest first.
pub async fn of_user(db: &Db, user: UserId) -> Result<Vec<RecordingRow>> {
    let sql = format!("{SELECT} WHERE r.user_id = ? ORDER BY r.id DESC");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(user.0).fetch_all(&db.read).await?;
    Ok(rows.iter().map(row).collect())
}

/// What accounts share, the latest first.
pub async fn shared(db: &Db, limit: i64) -> Result<Vec<RecordingRow>> {
    let sql = format!("{SELECT} WHERE r.shared = 1 ORDER BY r.id DESC LIMIT ?");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(limit).fetch_all(&db.read).await?;
    Ok(rows.iter().map(row).collect())
}

pub async fn get(db: &Db, id: i64) -> Result<Option<RecordingRow>> {
    let sql = format!("{SELECT} WHERE r.id = ?");
    let found = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(id).fetch_optional(&db.read).await?;
    Ok(found.as_ref().map(row))
}

pub async fn used_bytes(db: &Db, user: UserId) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(SUM(size_bytes), 0) FROM karaoke_recordings WHERE user_id = ?",
    )
    .bind(user.0)
    .fetch_one(&db.read)
    .await?)
}

pub async fn insert(db: &Db, new: &NewRecording) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO karaoke_recordings (user_id, item_id, song_key, title, artist, start_ms,
             duration_ms, size_bytes, mime_type, with_music, key_shift, score, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(new.user_id.0)
    .bind(new.item_id.map(|i| i.0))
    .bind(&new.song_key)
    .bind(&new.title)
    .bind(&new.artist)
    .bind(new.start_ms)
    .bind(new.duration_ms)
    .bind(new.size_bytes)
    .bind(&new.mime_type)
    .bind(new.with_music)
    .bind(new.key)
    .bind(new.score)
    .bind(new.created_at)
    .fetch_one(&db.write)
    .await?)
}

pub async fn set_shared(db: &Db, id: i64, shared: bool) -> Result<()> {
    sqlx::query("UPDATE karaoke_recordings SET shared = ? WHERE id = ?")
        .bind(shared)
        .bind(id)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn delete(db: &Db, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM karaoke_recordings WHERE id = ?").bind(id).execute(&db.write).await?;
    Ok(())
}

pub async fn ids(db: &Db) -> Result<std::collections::HashSet<i64>> {
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM karaoke_recordings").fetch_all(&db.read).await?;
    Ok(ids.into_iter().collect())
}
