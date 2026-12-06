//! Browser push subscriptions (web push): where to send a user's notices when no tab is open.
use mbl_core::{Result, UserId};

use crate::Db;

/// A browser subscription.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct PushSubscription {
    pub id: i64,
    pub user_id: UserId,
    pub endpoint: String,
    pub p256dh: Vec<u8>,
    pub auth: Vec<u8>,
    pub device: Option<String>,
    pub created_at: i64,
}

/// At most this many subscriptions per user; the oldest go first.
pub const MAX_PER_USER: i64 = 20;

/// Save a subscription for `user`. The same endpoint moves to this user and gets the new keys.
pub async fn upsert(
    db: &Db,
    user: UserId,
    endpoint: &str,
    p256dh: &[u8],
    auth: &[u8],
    device: Option<&str>,
    now: i64,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, device, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(endpoint) DO UPDATE SET user_id = excluded.user_id, p256dh = excluded.p256dh,
           auth = excluded.auth, device = excluded.device, created_at = excluded.created_at,
           failures = 0",
    )
    .bind(user)
    .bind(endpoint)
    .bind(p256dh)
    .bind(auth)
    .bind(device)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM push_subscriptions WHERE user_id = ? AND id NOT IN (
           SELECT id FROM push_subscriptions WHERE user_id = ? ORDER BY created_at DESC, id DESC
           LIMIT ?)",
    )
    .bind(user)
    .bind(user)
    .bind(MAX_PER_USER)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Remove `user`'s subscription with this endpoint. True when one was removed.
pub async fn remove(db: &Db, user: UserId, endpoint: &str) -> Result<bool> {
    let done = sqlx::query("DELETE FROM push_subscriptions WHERE user_id = ? AND endpoint = ?")
        .bind(user)
        .bind(endpoint)
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Remove a subscription the push service says is gone.
pub async fn remove_id(db: &Db, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM push_subscriptions WHERE id = ?").bind(id).execute(&db.write).await?;
    Ok(())
}

/// Remove every subscription (used when the server's push key changes).
pub async fn remove_all(db: &Db) -> Result<()> {
    sqlx::query("DELETE FROM push_subscriptions").execute(&db.write).await?;
    Ok(())
}

pub async fn for_user(db: &Db, user: UserId) -> Result<Vec<PushSubscription>> {
    Ok(sqlx::query_as(
        "SELECT id, user_id, endpoint, p256dh, auth, device, created_at
         FROM push_subscriptions WHERE user_id = ? ORDER BY created_at DESC, id DESC",
    )
    .bind(user)
    .fetch_all(&db.read)
    .await?)
}

/// A delivery worked: clear the failure count.
pub async fn mark_sent(db: &Db, id: i64, now: i64) -> Result<()> {
    sqlx::query("UPDATE push_subscriptions SET last_sent_at = ?, failures = 0 WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// A delivery failed for a passing reason; returns the failures in a row.
pub async fn mark_failed(db: &Db, id: i64) -> Result<i64> {
    let row: Option<(i64,)> = sqlx::query_as(
        "UPDATE push_subscriptions SET failures = failures + 1 WHERE id = ? RETURNING failures",
    )
    .bind(id)
    .fetch_optional(&db.write)
    .await?;
    Ok(row.map_or(0, |r| r.0))
}
