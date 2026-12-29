//! Karaoke files MBL made itself (`karaoke_made`).

use std::collections::HashSet;

use mbl_core::{ItemId, Result};

use crate::Db;

/// The song a file is for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Song {
    Item(ItemId),
    /// `youtube:<id>` (must be in `online_songs`).
    Online(String),
}

impl Song {
    fn item(&self) -> Option<i64> {
        match self {
            Self::Item(id) => Some(id.0),
            Self::Online(_) => None,
        }
    }

    fn key(&self) -> Option<&str> {
        match self {
            Self::Item(_) => None,
            Self::Online(key) => Some(key),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub method: u32,
    pub made_from: String,
    /// The lines as JSON; `None` when no good file could be made.
    pub lines: Option<String>,
    pub rejected: bool,
    /// The lyrics timing it was matched at.
    pub placed_ms: Option<i64>,
}

pub async fn get(db: &Db, song: &Song) -> Result<Option<Made>> {
    let row: Option<(u32, String, Option<String>, bool, Option<i64>)> = sqlx::query_as(
        "SELECT method, made_from, lines, rejected, placed_ms FROM karaoke_made
         WHERE item_id = ? OR song_key = ?",
    )
    .bind(song.item())
    .bind(song.key())
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(|(method, made_from, lines, rejected, placed_ms)| Made {
        method,
        made_from,
        lines,
        rejected,
        placed_ms,
    }))
}

/// The video a karaoke version borrows its lyrics and notes from.
pub async fn original_of(db: &Db, key: &str) -> Result<Option<String>> {
    let original: Option<Option<String>> =
        sqlx::query_scalar("SELECT version_of FROM online_songs WHERE key = ?")
            .bind(key)
            .fetch_optional(&db.read)
            .await?;
    Ok(original.flatten())
}

/// Stores what was made, in place of what there was.
pub async fn save(db: &Db, song: &Song, made: &Made, now_ms: i64) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM karaoke_made WHERE item_id = ? OR song_key = ?")
        .bind(song.item())
        .bind(song.key())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO karaoke_made (item_id, song_key, method, made_from, lines, rejected, made_at,
             placed_ms)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(song.item())
    .bind(song.key())
    .bind(made.method)
    .bind(&made.made_from)
    .bind(&made.lines)
    .bind(made.rejected)
    .bind(now_ms)
    .bind(made.placed_ms)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Takes the file away and keeps that it is not wanted. False when there is none.
pub async fn reject(db: &Db, song: &Song) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE karaoke_made SET rejected = 1, lines = NULL
         WHERE (item_id = ? OR song_key = ?) AND lines IS NOT NULL",
    )
    .bind(song.item())
    .bind(song.key())
    .execute(&db.write)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Forgets the song's row: another file has taken its place, or it may be made again.
pub async fn forget(db: &Db, song: &Song) -> Result<bool> {
    let done = sqlx::query("DELETE FROM karaoke_made WHERE item_id = ? OR song_key = ?")
        .bind(song.item())
        .bind(song.key())
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// The tracks and videos that have a made file.
pub async fn songs(db: &Db) -> Result<(HashSet<ItemId>, HashSet<String>)> {
    let rows: Vec<(Option<i64>, Option<String>)> =
        sqlx::query_as("SELECT item_id, song_key FROM karaoke_made WHERE lines IS NOT NULL")
            .fetch_all(&db.read)
            .await?;
    let (mut items, mut keys) = (HashSet::new(), HashSet::new());
    for (item, key) in rows {
        items.extend(item.map(ItemId));
        keys.extend(key);
    }
    Ok((items, keys))
}
