//! Accounts at OpenID Connect providers linked to MBL accounts (migration 0045).

use mbl_core::{Error, Result, UserId};
use sqlx::Row;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcIdentity {
    pub id: i64,
    pub user_id: UserId,
    pub provider: String,
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
}

fn row(r: &sqlx::sqlite::SqliteRow) -> OidcIdentity {
    OidcIdentity {
        id: r.get("id"),
        user_id: UserId(r.get("user_id")),
        provider: r.get("provider"),
        issuer: r.get("issuer"),
        subject: r.get("subject"),
        email: r.get("email"),
        created_at: r.get("created_at"),
        last_login_at: r.get("last_login_at"),
    }
}

/// The MBL account this provider account signs in to, marking the sign-in.
pub async fn sign_in(
    db: &Db,
    provider: &str,
    subject: &str,
    email: Option<&str>,
    now: i64,
) -> Result<Option<UserId>> {
    let id = sqlx::query_scalar::<_, i64>(
        "UPDATE oidc_identities SET last_login_at = ?, email = COALESCE(?, email)
         WHERE provider = ? AND subject = ? RETURNING user_id",
    )
    .bind(now)
    .bind(email)
    .bind(provider)
    .bind(subject)
    .fetch_optional(&db.write)
    .await?;
    Ok(id.map(UserId))
}

/// Links a provider account to an MBL account. A provider account can belong to one MBL
/// account only.
pub async fn link(
    db: &Db,
    user: UserId,
    provider: &str,
    issuer: &str,
    subject: &str,
    email: Option<&str>,
    now: i64,
) -> Result<i64> {
    let result = sqlx::query(
        "INSERT INTO oidc_identities (user_id, provider, issuer, subject, email, created_at, last_login_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(user.0)
    .bind(provider)
    .bind(issuer)
    .bind(subject)
    .bind(email)
    .bind(now)
    .bind(now)
    .execute(&db.write)
    .await;
    match result {
        Ok(done) => Ok(done.last_insert_rowid()),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Err(Error::Conflict(
            "this account at the provider is already linked to an MBL account".into(),
        )),
        Err(e) => Err(e.into()),
    }
}

pub async fn for_user(db: &Db, user: UserId) -> Result<Vec<OidcIdentity>> {
    let rows = sqlx::query(
        "SELECT id, user_id, provider, issuer, subject, email, created_at, last_login_at
         FROM oidc_identities WHERE user_id = ? ORDER BY created_at",
    )
    .bind(user.0)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.iter().map(row).collect())
}

pub async fn unlink(db: &Db, user: UserId, id: i64) -> Result<bool> {
    let done = sqlx::query("DELETE FROM oidc_identities WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Removes every link to a provider that no longer exists in the settings.
pub async fn forget_provider(db: &Db, provider: &str) -> Result<u64> {
    let done = sqlx::query("DELETE FROM oidc_identities WHERE provider = ?")
        .bind(provider)
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected())
}

/// How many MBL accounts each provider has linked.
pub async fn counts(db: &Db) -> Result<Vec<(String, i64)>> {
    let rows = sqlx::query("SELECT provider, COUNT(*) AS n FROM oidc_identities GROUP BY provider")
        .fetch_all(&db.read)
        .await?;
    Ok(rows.iter().map(|r| (r.get("provider"), r.get("n"))).collect())
}

/// Whether a username is taken (to choose a free one for a new account).
pub async fn username_taken(db: &Db, username: &str) -> Result<bool> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE username = ? COLLATE NOCASE")
        .bind(username)
        .fetch_one(&db.read)
        .await?;
    Ok(n > 0)
}
