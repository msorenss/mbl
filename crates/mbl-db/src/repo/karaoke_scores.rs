//! Karaoke high scores per song (`karaoke_scores`), the top [`KEEP`] of each.

use mbl_core::{ItemId, Result, UserId};

use crate::Db;

/// How many scores a song keeps.
pub const KEEP: i64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KaraokeScoreRow {
    pub user_id: Option<UserId>,
    pub name: String,
    pub score: i64,
    pub sung_at: i64,
    /// `normal` or `hard`: easy points are not kept.
    pub level: String,
}

/// A singer's points in a finished song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewScore {
    pub user_id: Option<UserId>,
    pub name: String,
    pub score: i64,
    pub level: String,
}

/// The song's best scores, highest first (earlier wins a tie).
pub async fn top(db: &Db, item: ItemId) -> Result<Vec<KaraokeScoreRow>> {
    let rows: Vec<(Option<i64>, String, i64, i64, String)> = sqlx::query_as(
        "SELECT user_id, name, score, sung_at, level FROM karaoke_scores WHERE item_id = ?
         ORDER BY score DESC, sung_at, id LIMIT ?",
    )
    .bind(item.0)
    .bind(KEEP)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(user_id, name, score, sung_at, level)| KaraokeScoreRow {
            user_id: user_id.map(UserId),
            name,
            score,
            sung_at,
            level,
        })
        .collect())
}

/// Saves a song's scores and drops all but the best [`KEEP`]. Returns the best score the song
/// had before.
pub async fn record(
    db: &Db,
    item: ItemId,
    scores: &[NewScore],
    sung_at: i64,
) -> Result<Option<i64>> {
    let mut tx = db.write.begin().await?;
    let best: Option<i64> =
        sqlx::query_scalar("SELECT MAX(score) FROM karaoke_scores WHERE item_id = ?")
            .bind(item.0)
            .fetch_one(&mut *tx)
            .await?;
    for s in scores {
        sqlx::query(
            "INSERT INTO karaoke_scores (item_id, user_id, name, score, sung_at, level)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(item.0)
        .bind(s.user_id.map(|u| u.0))
        .bind(&s.name)
        .bind(s.score)
        .bind(sung_at)
        .bind(&s.level)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "DELETE FROM karaoke_scores WHERE item_id = ?1 AND id NOT IN (
           SELECT id FROM karaoke_scores WHERE item_id = ?1 ORDER BY score DESC, sung_at, id LIMIT ?2)",
    )
    .bind(item.0)
    .bind(KEEP)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(best)
}
