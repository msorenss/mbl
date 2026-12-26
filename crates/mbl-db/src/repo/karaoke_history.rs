//! What was sung in karaoke rooms (karaoke K7 Y6d), and the top lists read from it: the best
//! singers, the most sung songs and an account's own best per song. A singer is their account
//! when they have one, else the name they gave as a guest.

use mbl_core::{ItemId, Result, UserId};
use sqlx::{QueryBuilder, Row, Sqlite};

use crate::Db;

/// A song a room's host finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSung {
    pub room: String,
    pub room_started_at: i64,
    pub item_id: Option<ItemId>,
    pub song_key: Option<String>,
    pub title: String,
    pub sung_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRow {
    pub user_id: Option<UserId>,
    pub name: String,
    pub score: i64,
    /// The team they sang for (0–3), in a room with teams.
    pub team: Option<i64>,
    /// How strict the points were: `easy`, `normal` or `hard`. Easy is in no top list.
    pub level: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SungRow {
    pub id: i64,
    pub room: String,
    pub room_started_at: i64,
    pub item_id: Option<ItemId>,
    pub song_key: Option<String>,
    pub title: String,
    pub sung_at: i64,
    pub members: Vec<MemberRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingerRow {
    pub user_id: Option<UserId>,
    pub name: String,
    pub songs: i64,
    pub best: i64,
    pub total: i64,
}

/// A song in a top list: the times it was sung (or the caller sang it) and the best score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongRow {
    pub item_id: Option<ItemId>,
    pub song_key: Option<String>,
    pub title: String,
    pub times: i64,
    pub best: i64,
    pub last_sung_at: i64,
}

/// Saves a finished song with everyone who was in the room.
pub async fn record(db: &Db, song: &NewSung, members: &[MemberRow]) -> Result<i64> {
    let mut tx = db.write.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO karaoke_history (room, room_started_at, item_id, song_key, title, sung_at)
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&song.room)
    .bind(song.room_started_at)
    .bind(song.item_id.map(|i| i.0))
    .bind(&song.song_key)
    .bind(&song.title)
    .bind(song.sung_at)
    .fetch_one(&mut *tx)
    .await?;
    for m in members {
        sqlx::query(
            "INSERT INTO karaoke_history_members (history_id, user_id, name, score, team, level)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(m.user_id.map(|u| u.0))
        .bind(&m.name)
        .bind(m.score)
        .bind(m.team)
        .bind(&m.level)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// The songs sung in rooms the account was in, the latest first; `before` is a song id to page
/// from.
pub async fn history(
    db: &Db,
    user: UserId,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<SungRow>> {
    let rows = sqlx::query(
        "SELECT h.id, h.room, h.room_started_at, h.item_id, h.song_key, h.title, h.sung_at
         FROM karaoke_history h
         WHERE EXISTS (SELECT 1 FROM karaoke_history_members m
                       WHERE m.history_id = h.id AND m.user_id = ?1)
           AND (?2 IS NULL OR h.id < ?2)
         ORDER BY h.id DESC LIMIT ?3",
    )
    .bind(user.0)
    .bind(before)
    .bind(limit)
    .fetch_all(&db.read)
    .await?;
    let mut out: Vec<SungRow> = rows
        .iter()
        .map(|r| SungRow {
            id: r.get("id"),
            room: r.get("room"),
            room_started_at: r.get("room_started_at"),
            item_id: r.get::<Option<i64>, _>("item_id").map(ItemId),
            song_key: r.get("song_key"),
            title: r.get("title"),
            sung_at: r.get("sung_at"),
            members: Vec::new(),
        })
        .collect();
    if out.is_empty() {
        return Ok(out);
    }
    let mut q: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT history_id, user_id, name, score, team, level FROM karaoke_history_members
         WHERE history_id IN (",
    );
    let mut ids = q.separated(", ");
    for song in &out {
        ids.push_bind(song.id);
    }
    q.push(") ORDER BY score DESC, name, id");
    let members = q.build().fetch_all(&db.read).await?;
    for m in &members {
        let id: i64 = m.get("history_id");
        if let Some(song) = out.iter_mut().find(|s| s.id == id) {
            song.members.push(MemberRow {
                user_id: m.get::<Option<i64>, _>("user_id").map(UserId),
                name: m.get("name"),
                score: m.get("score"),
                team: m.get("team"),
                level: m.get("level"),
            });
        }
    }
    Ok(out)
}

/// The singers with the best average score since `since`, each counted once per song.
pub async fn top_singers(db: &Db, since: i64, limit: i64) -> Result<Vec<SingerRow>> {
    let rows = sqlx::query(
        "SELECT m.user_id, MAX(m.name) AS name, COUNT(*) AS songs, MAX(m.score) AS best,
                SUM(m.score) AS total
         FROM karaoke_history_members m JOIN karaoke_history h ON h.id = m.history_id
         WHERE m.score > 0 AND m.level <> 'easy' AND h.sung_at >= ?1
         GROUP BY CASE WHEN m.user_id IS NULL THEN 'g:' || m.name ELSE 'u:' || m.user_id END
         ORDER BY CAST(SUM(m.score) AS REAL) / COUNT(*) DESC, COUNT(*) DESC, MAX(m.name)
         LIMIT ?2",
    )
    .bind(since)
    .bind(limit)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .iter()
        .map(|r| SingerRow {
            user_id: r.get::<Option<i64>, _>("user_id").map(UserId),
            name: r.get("name"),
            songs: r.get("songs"),
            best: r.get("best"),
            total: r.get("total"),
        })
        .collect())
}

fn song_rows(rows: &[sqlx::sqlite::SqliteRow]) -> Vec<SongRow> {
    rows.iter()
        .map(|r| SongRow {
            item_id: r.get::<Option<i64>, _>("item_id").map(ItemId),
            song_key: r.get("song_key"),
            title: r.get("title"),
            times: r.get("times"),
            best: r.get("best"),
            last_sung_at: r.get("last_sung_at"),
        })
        .collect()
}

/// The songs sung most often since `since` (songs whose track is gone are left out).
pub async fn top_songs(db: &Db, since: i64, limit: i64) -> Result<Vec<SongRow>> {
    let rows = sqlx::query(
        "SELECT h.item_id, h.song_key, MAX(h.title) AS title, COUNT(*) AS times,
                COALESCE(MAX((SELECT MAX(m.score) FROM karaoke_history_members m
                              WHERE m.history_id = h.id AND m.level <> 'easy')), 0) AS best,
                MAX(h.sung_at) AS last_sung_at
         FROM karaoke_history h
         WHERE h.sung_at >= ?1 AND (h.item_id IS NOT NULL OR h.song_key IS NOT NULL)
         GROUP BY h.item_id, h.song_key
         ORDER BY COUNT(*) DESC, MAX(h.sung_at) DESC LIMIT ?2",
    )
    .bind(since)
    .bind(limit)
    .fetch_all(&db.read)
    .await?;
    Ok(song_rows(&rows))
}

/// The account's own best score per song since `since`, the best first.
pub async fn my_best(db: &Db, user: UserId, since: i64, limit: i64) -> Result<Vec<SongRow>> {
    let rows = sqlx::query(
        "SELECT h.item_id, h.song_key, MAX(h.title) AS title, COUNT(*) AS times,
                MAX(m.score) AS best, MAX(h.sung_at) AS last_sung_at
         FROM karaoke_history_members m JOIN karaoke_history h ON h.id = m.history_id
         WHERE m.user_id = ?1 AND m.score > 0 AND m.level <> 'easy' AND h.sung_at >= ?2
           AND (h.item_id IS NOT NULL OR h.song_key IS NOT NULL)
         GROUP BY h.item_id, h.song_key
         ORDER BY MAX(m.score) DESC, MAX(h.sung_at) DESC LIMIT ?3",
    )
    .bind(user.0)
    .bind(since)
    .bind(limit)
    .fetch_all(&db.read)
    .await?;
    Ok(song_rows(&rows))
}
