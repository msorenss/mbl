//! What a person saves and comes back to: WebTV videos and searches, and Live TV channels.
use mbl_core::online::{OnlineRecentSearch, OnlineSource};
use mbl_core::{ChannelId, Error, Result, UserId};

use crate::Db;

/// Saved videos per person. A full list refuses more: nothing saved disappears by itself.
pub const MOST_SAVED: i64 = 500;
const MOST_SEARCHES: i64 = 20;
const MOST_CHANNELS: i64 = 12;

/// A saved video, with its site's picture address.
#[derive(Debug, Clone)]
pub struct SavedVideo {
    pub source: OnlineSource,
    pub picture: Option<String>,
    pub saved_at: i64,
}

pub async fn saved(db: &Db, owner: UserId) -> Result<Vec<SavedVideo>> {
    let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT document, picture, saved_at FROM online_saved
         WHERE owner_id = ? ORDER BY saved_at DESC, source_id",
    )
    .bind(owner)
    .fetch_all(&db.read)
    .await?;
    rows.into_iter()
        .map(|(document, picture, saved_at)| {
            let source = serde_json::from_str(&document).map_err(Error::internal)?;
            Ok(SavedVideo { source, picture, saved_at })
        })
        .collect()
}

/// Saves a video; one that is saved already keeps its place in the list.
pub async fn save(
    db: &Db,
    owner: UserId,
    source: &OnlineSource,
    picture: Option<&str>,
    now: i64,
) -> Result<i64> {
    let document = serde_json::to_string(source).map_err(Error::internal)?;
    if document.len() > 64 * 1024 {
        return Err(Error::Validation("Source metadata exceeds its limit".into()));
    }
    let mut tx = db.write.begin().await?;
    let others: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM online_saved WHERE owner_id = ? AND source_id <> ?",
    )
    .bind(owner)
    .bind(&source.id)
    .fetch_one(&mut *tx)
    .await?;
    if others >= MOST_SAVED {
        return Err(Error::Validation(
            "Your list of saved videos is full. Remove some of them first.".into(),
        ));
    }
    let saved_at: i64 = sqlx::query_scalar(
        "INSERT INTO online_saved (owner_id, source_id, document, picture, saved_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (owner_id, source_id) DO UPDATE SET
             document = excluded.document, picture = COALESCE(excluded.picture, picture)
         RETURNING saved_at",
    )
    .bind(owner)
    .bind(&source.id)
    .bind(document)
    .bind(picture)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(saved_at)
}

pub async fn remove_saved(db: &Db, owner: UserId, id: &str) -> Result<bool> {
    let done = sqlx::query("DELETE FROM online_saved WHERE owner_id = ? AND source_id = ?")
        .bind(owner)
        .bind(id)
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected() > 0)
}

pub async fn note_search(db: &Db, owner: UserId, query: &str, now: i64) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "INSERT INTO online_searches (owner_id, query, searched_at) VALUES (?, ?, ?)
         ON CONFLICT (owner_id, query) DO UPDATE SET
             query = excluded.query, searched_at = excluded.searched_at",
    )
    .bind(owner)
    .bind(query)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM online_searches WHERE owner_id = ?1 AND query NOT IN (
             SELECT query FROM online_searches WHERE owner_id = ?1
             ORDER BY searched_at DESC, query LIMIT ?2)",
    )
    .bind(owner)
    .bind(MOST_SEARCHES)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn searches(db: &Db, owner: UserId) -> Result<Vec<OnlineRecentSearch>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT query, searched_at FROM online_searches
         WHERE owner_id = ? ORDER BY searched_at DESC, query",
    )
    .bind(owner)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(query, searched_at)| OnlineRecentSearch { query, searched_at })
        .collect())
}

/// Forgets one search, or all of them.
pub async fn forget_searches(db: &Db, owner: UserId, query: Option<&str>) -> Result<()> {
    sqlx::query("DELETE FROM online_searches WHERE owner_id = ?1 AND (?2 IS NULL OR query = ?2)")
        .bind(owner)
        .bind(query)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn note_channel(db: &Db, owner: UserId, channel: ChannelId, now: i64) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "INSERT INTO channels_recent (owner_id, channel_id, watched_at) VALUES (?, ?, ?)
         ON CONFLICT (owner_id, channel_id) DO UPDATE SET watched_at = excluded.watched_at",
    )
    .bind(owner)
    .bind(channel.0)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM channels_recent WHERE owner_id = ?1 AND channel_id NOT IN (
             SELECT channel_id FROM channels_recent WHERE owner_id = ?1
             ORDER BY watched_at DESC, channel_id LIMIT ?2)",
    )
    .bind(owner)
    .bind(MOST_CHANNELS)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// The channels a person watched last, latest first.
pub async fn channels(db: &Db, owner: UserId) -> Result<Vec<ChannelId>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT channel_id FROM channels_recent
         WHERE owner_id = ? ORDER BY watched_at DESC, channel_id",
    )
    .bind(owner)
    .fetch_all(&db.read)
    .await?;
    Ok(ids.into_iter().map(ChannelId).collect())
}

pub async fn forget_channels(db: &Db, owner: UserId) -> Result<()> {
    sqlx::query("DELETE FROM channels_recent WHERE owner_id = ?")
        .bind(owner)
        .execute(&db.write)
        .await?;
    Ok(())
}
