//! Karaoke lists (karaoke K7 Y6c): an account's songs for an evening, tracks and videos mixed,
//! in order. Every function takes the owner, so one account never reads another's lists.

use mbl_core::{ItemId, Result, UserId};
use sqlx::{QueryBuilder, Row, Sqlite};

use crate::Db;
use crate::repo::items::ItemFilter;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListRow {
    pub id: i64,
    pub name: String,
    pub songs: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongRow {
    pub id: i64,
    pub item_id: Option<ItemId>,
    pub song_key: Option<String>,
    pub title: String,
    pub artist: Option<String>,
}

/// A song to add: a track or a video, with its title and artist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSong {
    pub item_id: Option<ItemId>,
    pub song_key: Option<String>,
    pub title: String,
    pub artist: Option<String>,
}

/// The owner's lists, the latest changed first.
pub async fn lists(db: &Db, user: UserId) -> Result<Vec<ListRow>> {
    let rows = sqlx::query(
        "SELECT l.id, l.name, l.updated_at,
                (SELECT COUNT(*) FROM karaoke_list_songs s WHERE s.list_id = l.id) AS songs
         FROM karaoke_lists l WHERE l.user_id = ? ORDER BY l.updated_at DESC, l.id DESC",
    )
    .bind(user.0)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .iter()
        .map(|r| ListRow {
            id: r.get("id"),
            name: r.get("name"),
            songs: r.get("songs"),
            updated_at: r.get("updated_at"),
        })
        .collect())
}

/// One of the owner's lists.
pub async fn list(db: &Db, user: UserId, id: i64) -> Result<Option<ListRow>> {
    Ok(lists(db, user).await?.into_iter().find(|l| l.id == id))
}

/// How many lists the owner has.
pub async fn count(db: &Db, user: UserId) -> Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM karaoke_lists WHERE user_id = ?")
        .bind(user.0)
        .fetch_one(&db.read)
        .await?)
}

pub async fn create(db: &Db, user: UserId, name: &str, now_ms: i64) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO karaoke_lists (user_id, name, created_at, updated_at) VALUES (?, ?, ?, ?)
         RETURNING id",
    )
    .bind(user.0)
    .bind(name)
    .bind(now_ms)
    .bind(now_ms)
    .fetch_one(&db.write)
    .await?)
}

/// Renames the owner's list; false when there is no such list.
pub async fn rename(db: &Db, user: UserId, id: i64, name: &str, now_ms: i64) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE karaoke_lists SET name = ?, updated_at = ? WHERE id = ? AND user_id = ?",
    )
    .bind(name)
    .bind(now_ms)
    .bind(id)
    .bind(user.0)
    .execute(&db.write)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Deletes the owner's list and its songs; false when there is no such list.
pub async fn delete(db: &Db, user: UserId, id: i64) -> Result<bool> {
    let done = sqlx::query("DELETE FROM karaoke_lists WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// The list's songs in order (the caller checked the owner).
pub async fn songs(db: &Db, list: i64) -> Result<Vec<SongRow>> {
    let rows = sqlx::query(
        "SELECT id, item_id, song_key, title, artist FROM karaoke_list_songs
         WHERE list_id = ? ORDER BY position, id",
    )
    .bind(list)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .iter()
        .map(|r| SongRow {
            id: r.get("id"),
            item_id: r.get::<Option<i64>, _>("item_id").map(ItemId),
            song_key: r.get("song_key"),
            title: r.get("title"),
            artist: r.get("artist"),
        })
        .collect())
}

/// Adds a song at the end of the list (the caller checked the owner).
pub async fn add(db: &Db, list: i64, song: &NewSong, now_ms: i64) -> Result<i64> {
    let mut tx = db.write.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO karaoke_list_songs (list_id, item_id, song_key, title, artist, position)
         VALUES (?, ?, ?, ?, ?,
                 (SELECT COALESCE(MAX(position), -1) + 1 FROM karaoke_list_songs WHERE list_id = ?))
         RETURNING id",
    )
    .bind(list)
    .bind(song.item_id.map(|i| i.0))
    .bind(&song.song_key)
    .bind(&song.title)
    .bind(&song.artist)
    .bind(list)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("UPDATE karaoke_lists SET updated_at = ? WHERE id = ?")
        .bind(now_ms)
        .bind(list)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

/// Takes a song off the list; false when it is not on it.
pub async fn remove(db: &Db, list: i64, song: i64, now_ms: i64) -> Result<bool> {
    let done = sqlx::query("DELETE FROM karaoke_list_songs WHERE id = ? AND list_id = ?")
        .bind(song)
        .bind(list)
        .execute(&db.write)
        .await?;
    if done.rows_affected() > 0 {
        touch(db, list, now_ms).await?;
    }
    Ok(done.rows_affected() > 0)
}

/// Puts the songs in this order (ids not on the list are ignored; songs left out keep their
/// place after the others).
pub async fn reorder(db: &Db, list: i64, order: &[i64], now_ms: i64) -> Result<()> {
    let current: Vec<i64> = songs(db, list).await?.into_iter().map(|s| s.id).collect();
    let mut wanted: Vec<i64> = Vec::new();
    for id in order {
        if current.contains(id) && !wanted.contains(id) {
            wanted.push(*id);
        }
    }
    let rest: Vec<i64> = current.iter().copied().filter(|id| !wanted.contains(id)).collect();
    wanted.extend(rest);
    let mut tx = db.write.begin().await?;
    for (position, id) in wanted.iter().enumerate() {
        sqlx::query("UPDATE karaoke_list_songs SET position = ? WHERE id = ? AND list_id = ?")
            .bind(position as i64)
            .bind(id)
            .bind(list)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE karaoke_lists SET updated_at = ? WHERE id = ?")
        .bind(now_ms)
        .bind(list)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn touch(db: &Db, list: i64, now_ms: i64) -> Result<()> {
    sqlx::query("UPDATE karaoke_lists SET updated_at = ? WHERE id = ?")
        .bind(now_ms)
        .bind(list)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// A track's title and artist, when the caller may open it.
pub async fn track_label(
    db: &Db,
    filter: &ItemFilter,
    item: ItemId,
) -> Result<Option<(String, Option<String>)>> {
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT i.title, ar.title AS artist
         FROM media_items i
         LEFT JOIN media_items al ON al.id = i.parent_id
         LEFT JOIN media_items ar ON ar.id = al.parent_id
         WHERE i.kind = 'track' AND i.id = ",
    );
    qb.push_bind(item.0);
    filter.push_acl(&mut qb);
    let row = qb.build().fetch_optional(&db.read).await?;
    Ok(row.map(|r| (r.get("title"), r.get("artist"))))
}
