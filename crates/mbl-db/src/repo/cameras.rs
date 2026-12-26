//! Who may see the home's cameras.
use mbl_core::{Result, UserId};

use crate::Db;

pub async fn viewers(db: &Db) -> Result<Vec<UserId>> {
    Ok(sqlx::query_scalar("SELECT user_id FROM camera_viewers ORDER BY user_id")
        .fetch_all(&db.read)
        .await?)
}

pub async fn is_viewer(db: &Db, user: UserId) -> Result<bool> {
    let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM camera_viewers WHERE user_id = ?")
        .bind(user)
        .fetch_optional(&db.read)
        .await?;
    Ok(found.is_some())
}

/// Replaces the list. Accounts that are gone are left out.
pub async fn set_viewers(db: &Db, users: &[UserId]) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM camera_viewers").execute(&mut *tx).await?;
    for user in users {
        sqlx::query("INSERT OR IGNORE INTO camera_viewers SELECT id FROM users WHERE id = ?")
            .bind(user)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
