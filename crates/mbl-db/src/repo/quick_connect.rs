//! Quick Connect codes for signing in a device (`quick_connect_codes`).
use mbl_core::{Result, UserId};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::Db;

fn db_err(e: sqlx::Error) -> mbl_core::Error {
    e.into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickConnectRow {
    pub code: String,
    pub secret: String,
    pub device_name: String,
    pub client_name: String,
    pub user_id: Option<UserId>,
    pub session_token: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone)]
pub struct QuickConnectRepo {
    db: Db,
}

impl QuickConnectRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn insert(
        &self,
        code: &str,
        secret: &str,
        device_name: &str,
        client_name: &str,
        now: i64,
        expires_at: i64,
    ) -> Result<bool> {
        sqlx::query("DELETE FROM quick_connect_codes WHERE expires_at <= ?")
            .bind(now)
            .execute(&self.db.write)
            .await
            .map_err(db_err)?;

        let inserted = sqlx::query(
            "INSERT INTO quick_connect_codes (code, secret, device_name, client_name, created_at, expires_at)
             VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT(code) DO NOTHING",
        )
        .bind(code)
        .bind(secret)
        .bind(device_name)
        .bind(client_name)
        .bind(now)
        .bind(expires_at)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(inserted.rows_affected() > 0)
    }

    pub async fn get_by_code(&self, code: &str, now: i64) -> Result<Option<QuickConnectRow>> {
        let row = sqlx::query(
            "SELECT code, secret, device_name, client_name, user_id, session_token, created_at, expires_at
             FROM quick_connect_codes WHERE code = ? AND expires_at > ?",
        )
        .bind(code)
        .bind(now)
        .fetch_optional(&self.db.read)
        .await
        .map_err(db_err)?;

        Ok(row.map(|r| QuickConnectRow {
            code: r.get("code"),
            secret: r.get("secret"),
            device_name: r.get("device_name"),
            client_name: r.get("client_name"),
            user_id: r.get::<Option<i64>, _>("user_id").map(UserId),
            session_token: r.get("session_token"),
            created_at: r.get("created_at"),
            expires_at: r.get("expires_at"),
        }))
    }

    /// Number of codes waiting for approval (limits unauthenticated code creation).
    pub async fn count_pending(&self, now: i64) -> Result<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM quick_connect_codes WHERE expires_at > ? AND user_id IS NULL",
        )
        .bind(now)
        .fetch_one(&self.db.read)
        .await
        .map_err(db_err)
    }

    /// Reserve a pending code for `user_id`. Returns `false` when it is unknown, expired or
    /// already taken, so at most one approval creates a session.
    pub async fn claim(&self, code: &str, user_id: UserId, now: i64) -> Result<bool> {
        let res = sqlx::query(
            "UPDATE quick_connect_codes SET user_id = ?
             WHERE code = ? AND expires_at > ? AND user_id IS NULL",
        )
        .bind(user_id.0)
        .bind(code)
        .bind(now)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(res.rows_affected() > 0)
    }

    /// Attach the session token after a successful claim.
    pub async fn set_token(&self, code: &str, user_id: UserId, session_token: &str) -> Result<()> {
        sqlx::query(
            "UPDATE quick_connect_codes SET session_token = ?
             WHERE code = ? AND user_id = ? AND session_token IS NULL",
        )
        .bind(session_token)
        .bind(code)
        .bind(user_id.0)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Release a claim whose session could not be created.
    pub async fn release(&self, code: &str, user_id: UserId) -> Result<()> {
        sqlx::query(
            "UPDATE quick_connect_codes SET user_id = NULL
             WHERE code = ? AND user_id = ? AND session_token IS NULL",
        )
        .bind(code)
        .bind(user_id.0)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Whether a code's device has been approved, without handing out the token (Jellyfin's
    /// `QuickConnect/Connect`, which clients call over and over before they sign in).
    pub async fn approved_by_secret(&self, secret: &str, now: i64) -> Result<Option<bool>> {
        let row: Option<i64> = sqlx::query_scalar(
            "SELECT session_token IS NOT NULL FROM quick_connect_codes
             WHERE secret = ? AND expires_at > ?",
        )
        .bind(secret)
        .bind(now)
        .fetch_optional(&self.db.read)
        .await
        .map_err(db_err)?;
        Ok(row.map(|v| v != 0))
    }

    /// Poll by secret. A row with a token is deleted in the same statement, so the token is
    /// handed out exactly once.
    pub async fn poll_by_secret(&self, secret: &str, now: i64) -> Result<Option<QuickConnectRow>> {
        let delivered = sqlx::query(
            "DELETE FROM quick_connect_codes
             WHERE secret = ? AND expires_at > ? AND session_token IS NOT NULL
             RETURNING code, secret, device_name, client_name, user_id, session_token, created_at, expires_at",
        )
        .bind(secret)
        .bind(now)
        .fetch_optional(&self.db.write)
        .await
        .map_err(db_err)?;
        let row = match delivered {
            Some(row) => Some(row),
            None => sqlx::query(
                "SELECT code, secret, device_name, client_name, user_id, session_token, created_at, expires_at
                 FROM quick_connect_codes WHERE secret = ? AND expires_at > ?",
            )
            .bind(secret)
            .bind(now)
            .fetch_optional(&self.db.read)
            .await
            .map_err(db_err)?,
        };
        Ok(row.map(|r| QuickConnectRow {
            code: r.get("code"),
            secret: r.get("secret"),
            device_name: r.get("device_name"),
            client_name: r.get("client_name"),
            user_id: r.get::<Option<i64>, _>("user_id").map(UserId),
            session_token: r.get("session_token"),
            created_at: r.get("created_at"),
            expires_at: r.get("expires_at"),
        }))
    }
}
