//! Movie-night sessions: members, guests and votes (`matchmaker_*`).
use mbl_core::{Error, ItemId, Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MatchmakerSessionRow {
    pub id: String,
    pub created_by: UserId,
    pub filter_config: String,
    pub status: String,
    pub matched_item_id: Option<ItemId>,
    pub created_at: i64,
    /// People who have joined, including the creator and guests.
    #[serde(default)]
    pub member_count: i64,
    /// Planned start: voting closes then and the most liked title wins.
    #[serde(default)]
    pub starts_at: Option<i64>,
}

/// Create a session with its creator and any invited users as members.
pub async fn create_matchmaker_session(
    db: &Db,
    id: &str,
    created_by: UserId,
    filter_config: &str,
    starts_at: Option<i64>,
    invited: &[UserId],
) -> Result<()> {
    let now = now_ms();
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "INSERT INTO matchmaker_sessions (id, created_by, filter_config, status, created_at, starts_at) VALUES (?, ?, ?, 'active', ?, ?)",
    )
    .bind(id)
    .bind(created_by.0)
    .bind(filter_config)
    .bind(now)
    .bind(starts_at)
    .execute(&mut *tx)
    .await?;

    for user in std::iter::once(created_by).chain(invited.iter().copied()) {
        sqlx::query(
            "INSERT OR IGNORE INTO matchmaker_members (session_id, user_id, joined_at) VALUES (?, ?, ?)",
        )
        .bind(id)
        .bind(user.0)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn get_matchmaker_session(db: &Db, id: &str) -> Result<Option<MatchmakerSessionRow>> {
    let row = sqlx::query(
        "SELECT id, created_by, filter_config, status, matched_item_id, created_at, starts_at, \
         (SELECT COUNT(*) FROM matchmaker_members m WHERE m.session_id = s.id) \
         + (SELECT COUNT(*) FROM matchmaker_guests g WHERE g.session_id = s.id) AS member_count \
         FROM matchmaker_sessions s WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(&db.read)
    .await?;

    Ok(row.map(|r| MatchmakerSessionRow {
        id: r.get("id"),
        created_by: UserId(r.get("created_by")),
        filter_config: r.get("filter_config"),
        status: r.get("status"),
        matched_item_id: r.get::<Option<i64>, _>("matched_item_id").map(ItemId),
        created_at: r.get("created_at"),
        member_count: r.get("member_count"),
        starts_at: r.get("starts_at"),
    }))
}

pub async fn record_matchmaker_vote(
    db: &Db,
    session_id: &str,
    user_name: &str,
    item_id: ItemId,
    vote: i32,
) -> Result<()> {
    sqlx::query(
        r#"INSERT INTO matchmaker_votes (session_id, user_name, item_id, vote)
           VALUES (?, ?, ?, ?)
           ON CONFLICT(session_id, user_name, item_id) DO UPDATE SET vote = excluded.vote"#,
    )
    .bind(session_id)
    .bind(user_name)
    .bind(item_id.0)
    .bind(vote)
    .execute(&db.write)
    .await?;

    Ok(())
}

pub async fn check_matchmaker_matches(
    db: &Db,
    session_id: &str,
    required_participants: usize,
) -> Result<Option<ItemId>> {
    if required_participants == 0 {
        return Ok(None);
    }

    // Find any item where positive votes (vote = 1) equals or exceeds required participants
    let item: Option<i64> = sqlx::query_scalar(
        r#"SELECT item_id
           FROM matchmaker_votes
           WHERE session_id = ? AND vote = 1
           GROUP BY item_id
           HAVING COUNT(DISTINCT user_name) >= ?
           LIMIT 1"#,
    )
    .bind(session_id)
    .bind(required_participants as i64)
    .fetch_optional(&db.read)
    .await?;

    Ok(item.map(ItemId))
}

pub async fn complete_matchmaker_session(
    db: &Db,
    session_id: &str,
    matched_item_id: ItemId,
) -> Result<()> {
    sqlx::query(
        "UPDATE matchmaker_sessions SET status = 'matched', matched_item_id = ? WHERE id = ?",
    )
    .bind(matched_item_id.0)
    .bind(session_id)
    .execute(&db.write)
    .await?;

    Ok(())
}

/// Joining requires the unguessable session link and an active authenticated identity.
pub async fn join_matchmaker(db: &Db, id: &str, user: UserId) -> Result<()> {
    let mut tx = db.write.begin().await?;
    let now = now_ms();
    // Open: active, and planned for later or started without a time less than a day ago.
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM matchmaker_sessions WHERE id = ? AND status = 'active' AND ((starts_at IS NULL AND created_at > ?) OR starts_at > ?))",
    )
    .bind(id)
    .bind(now - 86_400_000)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    if !active {
        return Err(Error::NotFound);
    }
    let count: i64 =
        sqlx::query_scalar(PEOPLE_IN_SESSION).bind(id).bind(id).fetch_one(&mut *tx).await?;
    if count >= MAX_PEOPLE {
        return Err(Error::Conflict("matchmaker lobby is full".into()));
    }
    sqlx::query("INSERT OR IGNORE INTO matchmaker_members (session_id, user_id, joined_at) VALUES (?, ?, ?)")
        .bind(id).bind(user.0).bind(now_ms()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn is_matchmaker_member(db: &Db, id: &str, user: UserId) -> Result<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM matchmaker_members WHERE session_id = ? AND user_id = ?)",
    )
    .bind(id)
    .bind(user.0)
    .fetch_one(&db.read)
    .await
    .map_err(Error::from)
}

/// Members and guests of a session (binds the session ID twice).
const PEOPLE_IN_SESSION: &str = "SELECT (SELECT COUNT(*) FROM matchmaker_members WHERE session_id = ?) \
     + (SELECT COUNT(*) FROM matchmaker_guests WHERE session_id = ?)";

/// Most people in one movie night, members and guests together.
const MAX_PEOPLE: i64 = 16;

/// Everyone who votes in a session: members and guests.
pub async fn matchmaker_member_count(db: &Db, id: &str) -> Result<usize> {
    let count: i64 =
        sqlx::query_scalar(PEOPLE_IN_SESSION).bind(id).bind(id).fetch_one(&db.read).await?;
    Ok(count as usize)
}

/// Planned sessions whose time has come and that have not been decided yet.
pub async fn due_matchmaker_sessions(db: &Db, now: i64) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM matchmaker_sessions WHERE status = 'active' AND starts_at IS NOT NULL AND starts_at <= ? LIMIT 100",
    )
    .bind(now)
    .fetch_all(&db.read)
    .await?)
}

/// Close voting on a planned session whose time has come: the title with the most likes wins
/// (the first one liked on a tie), or nothing when no one liked anything. Returns `None` when the
/// session was not due (or already decided), otherwise the winner.
pub async fn decide_matchmaker_session(
    db: &Db,
    id: &str,
    now: i64,
) -> Result<Option<Option<ItemId>>> {
    let mut tx = db.write.begin().await?;
    let due: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM matchmaker_sessions WHERE id = ? AND status = 'active' AND starts_at IS NOT NULL AND starts_at <= ?)",
    )
    .bind(id)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    if !due {
        return Ok(None);
    }
    let winner: Option<i64> = sqlx::query_scalar(
        "SELECT item_id FROM matchmaker_votes WHERE session_id = ? AND vote = 1 \
         GROUP BY item_id ORDER BY COUNT(DISTINCT user_name) DESC, MIN(rowid) LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query("UPDATE matchmaker_sessions SET status = ?, matched_item_id = ? WHERE id = ?")
        .bind(if winner.is_some() { "matched" } else { "closed" })
        .bind(winner)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(winner.map(ItemId)))
}

/// Account members of a session (not guests).
pub async fn matchmaker_member_ids(db: &Db, id: &str) -> Result<Vec<UserId>> {
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT user_id FROM matchmaker_members WHERE session_id = ? ORDER BY user_id",
    )
    .bind(id)
    .fetch_all(&db.read)
    .await?;
    Ok(ids.into_iter().map(UserId).collect())
}

/// The session's guest link code, if guests are allowed.
pub async fn matchmaker_guest_code(db: &Db, id: &str) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT guest_code FROM matchmaker_sessions WHERE id = ?")
        .bind(id)
        .fetch_optional(&db.read)
        .await?
        .flatten())
}

/// Allow guests with `code`, or stop allowing them (`None`), which also removes the guests and
/// their votes.
pub async fn set_matchmaker_guest_code(db: &Db, id: &str, code: Option<&str>) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("UPDATE matchmaker_sessions SET guest_code = ? WHERE id = ?")
        .bind(code)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if code.is_none() {
        sqlx::query(
            "DELETE FROM matchmaker_votes WHERE session_id = ? AND user_name LIKE 'guest:%'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM matchmaker_guests WHERE session_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// A guest at a movie night.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchmakerGuest {
    pub id: i64,
    pub session_id: String,
    pub name: String,
}

/// Join the active session that has this guest code. Fails with `NotFound` for an unknown or
/// expired code and `Conflict` when the session is full.
pub async fn join_matchmaker_guest(
    db: &Db,
    code: &str,
    name: &str,
    token_hash: &[u8],
) -> Result<MatchmakerGuest> {
    let mut tx = db.write.begin().await?;
    let now = now_ms();
    // Same open window as joining with an account.
    let session: Option<String> = sqlx::query_scalar(
        "SELECT id FROM matchmaker_sessions WHERE guest_code = ? AND status = 'active' AND ((starts_at IS NULL AND created_at > ?) OR starts_at > ?)",
    )
    .bind(code)
    .bind(now - 86_400_000)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(session_id) = session else { return Err(Error::NotFound) };
    let count: i64 = sqlx::query_scalar(PEOPLE_IN_SESSION)
        .bind(&session_id)
        .bind(&session_id)
        .fetch_one(&mut *tx)
        .await?;
    if count >= MAX_PEOPLE {
        return Err(Error::Conflict("this movie night is full".into()));
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO matchmaker_guests (session_id, name, token_hash, joined_at) VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(&session_id)
    .bind(name)
    .bind(token_hash)
    .bind(now_ms())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(MatchmakerGuest { id, session_id, name: name.to_owned() })
}

/// The guest a token belongs to.
pub async fn matchmaker_guest_by_token(
    db: &Db,
    token_hash: &[u8],
) -> Result<Option<MatchmakerGuest>> {
    let row =
        sqlx::query("SELECT id, session_id, name FROM matchmaker_guests WHERE token_hash = ?")
            .bind(token_hash)
            .fetch_optional(&db.read)
            .await?;
    Ok(row.map(|r| MatchmakerGuest {
        id: r.get("id"),
        session_id: r.get("session_id"),
        name: r.get("name"),
    }))
}
