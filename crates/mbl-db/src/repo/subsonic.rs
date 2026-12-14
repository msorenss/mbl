//! Subsonic credentials stored per user.
use mbl_core::{Result, UserId};
use sqlx::Row;

use crate::Db;

pub async fn set_subsonic_credentials(
    db: &Db,
    user_id: UserId,
    salt: &str,
    token: &str,
) -> Result<()> {
    sqlx::query("UPDATE users SET subsonic_salt = ?, subsonic_token = ? WHERE id = ?")
        .bind(salt)
        .bind(token)
        .bind(user_id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn get_subsonic_credentials(
    db: &Db,
    username: &str,
) -> Result<Option<(UserId, Option<String>, Option<String>, String)>> {
    // Returns (user_id, subsonic_salt, subsonic_token, password_hash)
    let row = sqlx::query(
        "SELECT id, subsonic_salt, subsonic_token, password_hash FROM users WHERE username = ? COLLATE NOCASE",
    )
    .bind(username)
    .fetch_optional(&db.read)
    .await?;

    Ok(row.map(|r| {
        (
            UserId(r.get("id")),
            r.get("subsonic_salt"),
            r.get("subsonic_token"),
            r.get("password_hash"),
        )
    }))
}
