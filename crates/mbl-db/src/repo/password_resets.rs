//! Administrator password resets: one-time links and the "change your password" flag.
use mbl_core::{Result, UserId};

use crate::Db;

/// Whether the user must choose a new password (an administrator set a temporary one).
pub async fn must_change(db: &Db, user: UserId) -> Result<bool> {
    let flag: Option<i64> =
        sqlx::query_scalar("SELECT must_change_password FROM users WHERE id = ?")
            .bind(user)
            .fetch_optional(&db.read)
            .await?;
    Ok(flag.unwrap_or(0) != 0)
}

/// Sets a new password hash and the must-change flag, signs the user out everywhere and
/// voids open reset links.
pub async fn set_password(db: &Db, user: UserId, hash: &str, must_change: bool) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("UPDATE users SET password_hash = ?, must_change_password = ? WHERE id = ?")
        .bind(hash)
        .bind(i64::from(must_change))
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = ?").bind(user).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM password_resets WHERE user_id = ? AND used_at IS NULL")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Stores a new reset link for `user` (replacing unused ones).
pub async fn create(
    db: &Db,
    user: UserId,
    token_hash: &[u8],
    created_by: UserId,
    now: i64,
    expires_at: i64,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM password_resets WHERE user_id = ? AND used_at IS NULL")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO password_resets (user_id, token_hash, created_by, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(user)
    .bind(token_hash)
    .bind(created_by)
    .bind(now)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// When the user's newest reset link was made (to space out emailed links).
pub async fn last_created_at(db: &Db, user: UserId) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT MAX(created_at) FROM password_resets WHERE user_id = ?")
        .bind(user)
        .fetch_one(&db.read)
        .await?)
}

/// The user an unused, unexpired link belongs to: `(id, username, display name)`.
pub async fn find(
    db: &Db,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<(UserId, String, String)>> {
    Ok(sqlx::query_as::<_, (i64, String, String)>(
        "SELECT u.id, u.username, u.display_name FROM password_resets r
         JOIN users u ON u.id = r.user_id
         WHERE r.token_hash = ? AND r.used_at IS NULL AND r.expires_at > ?",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(&db.read)
    .await?
    .map(|(id, username, name)| (UserId(id), username, name)))
}

/// Uses a link once: sets the password, clears the must-change flag and signs the user out
/// everywhere. Returns the user, or `None` when the link is unknown, used or expired.
pub async fn redeem(db: &Db, token_hash: &[u8], hash: &str, now: i64) -> Result<Option<UserId>> {
    let mut tx = db.write.begin().await?;
    let user: Option<i64> = sqlx::query_scalar(
        "UPDATE password_resets SET used_at = ?
         WHERE token_hash = ? AND used_at IS NULL AND expires_at > ? RETURNING user_id",
    )
    .bind(now)
    .bind(token_hash)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(user) = user else { return Ok(None) };
    sqlx::query("UPDATE users SET password_hash = ?, must_change_password = 0 WHERE id = ?")
        .bind(hash)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = ?").bind(user).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM password_resets WHERE user_id = ? AND used_at IS NULL")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(UserId(user)))
}

/// Changes a user's own password: clears the flag and signs out every other session.
pub async fn change_own(
    db: &Db,
    user: UserId,
    hash: &str,
    keep_session: mbl_core::SessionId,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("UPDATE users SET password_hash = ?, must_change_password = 0 WHERE id = ?")
        .bind(hash)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE user_id = ? AND id != ?")
        .bind(user)
        .bind(keep_session)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM password_resets WHERE user_id = ? AND used_at IS NULL")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
