//! Friend accounts across MBL servers (migration 0044).

use mbl_core::{Result, UserId};
use serde::Serialize;
use sqlx::Row;

use crate::Db;
use crate::secrets::place;

/// A friend from another server, as administrators here see them.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FriendRow {
    pub id: i64,
    pub user_id: UserId,
    pub display_name: String,
    pub server_name: String,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
}

/// A server this account was invited to as a friend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FriendServerRow {
    pub id: i64,
    pub user_id: UserId,
    pub name: String,
    pub url: String,
    pub token: String,
    pub created_at: i64,
}

pub async fn insert_friend(
    db: &Db,
    user: UserId,
    server_name: &str,
    token_hash: &[u8],
    now: i64,
) -> Result<i64> {
    let row = sqlx::query(
        "INSERT INTO friends (user_id, server_name, token_hash, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(user.0)
    .bind(server_name)
    .bind(token_hash)
    .bind(now)
    .execute(&db.write)
    .await?;
    Ok(row.last_insert_rowid())
}

/// The account a friend token belongs to, marking it used.
pub async fn use_token(db: &Db, token_hash: &[u8], now: i64) -> Result<Option<UserId>> {
    let row =
        sqlx::query("UPDATE friends SET last_used_at = ? WHERE token_hash = ? RETURNING user_id")
            .bind(now)
            .bind(token_hash)
            .fetch_optional(&db.write)
            .await?;
    Ok(row.map(|r| UserId(r.get("user_id"))))
}

pub async fn list_friends(db: &Db) -> Result<Vec<FriendRow>> {
    let rows = sqlx::query(
        "SELECT f.id, f.user_id, u.display_name, f.server_name, f.created_at, f.last_used_at
         FROM friends f JOIN users u ON u.id = f.user_id ORDER BY f.created_at DESC",
    )
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| FriendRow {
            id: r.get("id"),
            user_id: UserId(r.get("user_id")),
            display_name: r.get("display_name"),
            server_name: r.get("server_name"),
            created_at: r.get("created_at"),
            last_used_at: r.get("last_used_at"),
        })
        .collect())
}

pub async fn friend_user(db: &Db, id: i64) -> Result<Option<UserId>> {
    let row = sqlx::query("SELECT user_id FROM friends WHERE id = ?")
        .bind(id)
        .fetch_optional(&db.read)
        .await?;
    Ok(row.map(|r| UserId(r.get("user_id"))))
}

/// Whether an account is a friend from another server (it has no password of its own).
pub async fn is_friend(db: &Db, user: UserId) -> Result<bool> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM friends WHERE user_id = ?")
        .bind(user.0)
        .fetch_one(&db.read)
        .await?
        > 0)
}

/// Removes a friend's account (sessions, history and the friend row go with it).
pub async fn delete_friend_account(db: &Db, user: UserId) -> Result<bool> {
    let done =
        sqlx::query("DELETE FROM users WHERE id = ? AND id IN (SELECT user_id FROM friends)")
            .bind(user.0)
            .execute(&db.write)
            .await?;
    Ok(done.rows_affected() > 0)
}

pub async fn save_server(
    db: &Db,
    user: UserId,
    name: &str,
    url: &str,
    token: &str,
    now: i64,
) -> Result<i64> {
    let row = sqlx::query(
        "INSERT INTO friend_servers (user_id, name, url, token, created_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (user_id, url) DO UPDATE SET name = excluded.name, token = excluded.token
         RETURNING id",
    )
    .bind(user.0)
    .bind(name)
    .bind(url)
    .bind(db.shared.secrets.seal(&place(TOKEN, user.0), token)?)
    .bind(now)
    .fetch_one(&db.write)
    .await?;
    Ok(row.get("id"))
}

const TOKEN: &str = "friend_servers.token";

/// `None` when the token cannot be decrypted: the server has to be added again.
fn server_row(db: &Db, r: &sqlx::sqlite::SqliteRow) -> Option<FriendServerRow> {
    let user: i64 = r.get("user_id");
    let token: String = r.get("token");
    Some(FriendServerRow {
        id: r.get("id"),
        user_id: UserId(user),
        name: r.get("name"),
        url: r.get("url"),
        token: db.shared.secrets.open_or_missing(&place(TOKEN, user), &token)?,
        created_at: r.get("created_at"),
    })
}

pub async fn servers(db: &Db, user: UserId) -> Result<Vec<FriendServerRow>> {
    let rows = sqlx::query(
        "SELECT id, user_id, name, url, token, created_at FROM friend_servers
         WHERE user_id = ? ORDER BY name COLLATE NOCASE",
    )
    .bind(user.0)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.iter().filter_map(|r| server_row(db, r)).collect())
}

pub async fn server(db: &Db, user: UserId, id: i64) -> Result<Option<FriendServerRow>> {
    let row = sqlx::query(
        "SELECT id, user_id, name, url, token, created_at FROM friend_servers
         WHERE id = ? AND user_id = ?",
    )
    .bind(id)
    .bind(user.0)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.as_ref().and_then(|r| server_row(db, r)))
}

pub async fn delete_server(db: &Db, user: UserId, id: i64) -> Result<bool> {
    let done = sqlx::query("DELETE FROM friend_servers WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected() > 0)
}
