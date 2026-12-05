//! Email addresses of accounts and the short codes sent to them (confirming an address,
//! signing in with a code by email).
use mbl_core::{Error, Result, UserId};

use crate::Db;

/// A user's address and its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEmail {
    pub email: Option<String>,
    pub verified: bool,
    pub two_factor: bool,
}

/// What a code is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodePurpose {
    Verify,
    Login,
}

impl CodePurpose {
    fn as_str(self) -> &'static str {
        match self {
            Self::Verify => "verify",
            Self::Login => "login",
        }
    }
}

/// Wrong guesses allowed per code before it stops working.
pub const MAX_ATTEMPTS: i64 = 5;

pub async fn get(db: &Db, user: UserId) -> Result<UserEmail> {
    let row: Option<(Option<String>, i64, i64)> =
        sqlx::query_as("SELECT email, email_verified, email_2fa FROM users WHERE id = ?")
            .bind(user)
            .fetch_optional(&db.read)
            .await?;
    let (email, verified, two_factor) = row.ok_or(Error::NotFound)?;
    Ok(UserEmail { email, verified: verified != 0, two_factor: two_factor != 0 })
}

/// Sets (or with `None` removes) the address. A new address turns off sign-in codes by
/// email until it is confirmed; removing it turns them off too.
pub async fn set(db: &Db, user: UserId, email: Option<&str>, verified: bool) -> Result<()> {
    let taken: Option<i64> = match email {
        Some(address) => {
            sqlx::query_scalar("SELECT id FROM users WHERE lower(email) = lower(?) AND id != ?")
                .bind(address)
                .bind(user)
                .fetch_optional(&db.read)
                .await?
        }
        None => None,
    };
    if taken.is_some() {
        return Err(Error::Conflict("another account already uses this email address".into()));
    }
    let mut tx = db.write.begin().await?;
    sqlx::query(
        "UPDATE users SET email = ?, email_verified = ?,
         email_2fa = CASE WHEN ? THEN email_2fa ELSE 0 END WHERE id = ?",
    )
    .bind(email)
    .bind(i64::from(verified && email.is_some()))
    .bind(verified && email.is_some())
    .bind(user)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM email_codes WHERE user_id = ?").bind(user).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Marks the address confirmed, if it is still the one the code went to.
pub async fn mark_verified(db: &Db, user: UserId, email: &str) -> Result<bool> {
    let res =
        sqlx::query("UPDATE users SET email_verified = 1 WHERE id = ? AND lower(email) = lower(?)")
            .bind(user)
            .bind(email)
            .execute(&db.write)
            .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn set_two_factor(db: &Db, user: UserId, on: bool) -> Result<()> {
    sqlx::query("UPDATE users SET email_2fa = ? WHERE id = ?")
        .bind(i64::from(on))
        .bind(user)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// The account with this confirmed address, if any (case-insensitive).
pub async fn user_by_verified_email(db: &Db, email: &str) -> Result<Option<UserId>> {
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE lower(email) = lower(?) AND email_verified = 1",
    )
    .bind(email.trim())
    .fetch_optional(&db.read)
    .await?;
    Ok(id.map(UserId))
}

/// When the newest code of this kind was made, to space out sending.
pub async fn last_code_at(db: &Db, user: UserId, purpose: CodePurpose) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT MAX(created_at) FROM email_codes WHERE user_id = ? AND purpose = ?",
    )
    .bind(user)
    .bind(purpose.as_str())
    .fetch_one(&db.read)
    .await?)
}

/// Stores a new code (replacing unused ones of the same kind).
pub async fn create_code(
    db: &Db,
    user: UserId,
    purpose: CodePurpose,
    email: &str,
    code_hash: &[u8],
    now: i64,
    expires_at: i64,
) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM email_codes WHERE user_id = ? AND purpose = ? AND used_at IS NULL")
        .bind(user)
        .bind(purpose.as_str())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO email_codes (user_id, purpose, email, code_hash, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(user)
    .bind(purpose.as_str())
    .bind(email)
    .bind(code_hash)
    .bind(now)
    .bind(expires_at)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Uses the open code of this kind if `code_hash` matches: returns the address it went to.
/// A wrong guess counts against the code; after [`MAX_ATTEMPTS`] it no longer works.
pub async fn redeem_code(
    db: &Db,
    user: UserId,
    purpose: CodePurpose,
    code_hash: &[u8],
    now: i64,
) -> Result<Option<String>> {
    let mut tx = db.write.begin().await?;
    let open: Option<(i64, Vec<u8>, String)> = sqlx::query_as(
        "SELECT id, code_hash, email FROM email_codes
         WHERE user_id = ? AND purpose = ? AND used_at IS NULL AND expires_at > ? AND attempts < ?
         ORDER BY id DESC LIMIT 1",
    )
    .bind(user)
    .bind(purpose.as_str())
    .bind(now)
    .bind(MAX_ATTEMPTS)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((id, stored, email)) = open else {
        tx.commit().await?;
        return Ok(None);
    };
    let matches = stored.len() == code_hash.len()
        && stored.iter().zip(code_hash).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    if matches {
        sqlx::query("UPDATE email_codes SET used_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("UPDATE email_codes SET attempts = attempts + 1 WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(matches.then_some(email))
}
