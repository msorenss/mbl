//! MBL accounts tied to entries in an LDAP directory (`ldap_identities`, migration 0061).

use mbl_core::{Error, LibraryId, Result, UserId};
use sqlx::Row;

use super::users::NewUser;
use crate::{Db, map_unique};

/// An entry in the directory, as MBL remembers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LdapEntry {
    pub subject: String,
    /// The person's user name in the directory.
    pub username: String,
    pub dn: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LdapIdentity {
    pub user_id: UserId,
    /// The user name in MBL, which may differ from the one in the directory.
    pub account: String,
    pub entry: LdapEntry,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
}

const SELECT: &str = "SELECT l.user_id, u.username AS account, l.subject, l.username, l.dn, \
     l.created_at, l.last_login_at FROM ldap_identities l JOIN users u ON u.id = l.user_id";

fn row(r: &sqlx::sqlite::SqliteRow) -> LdapIdentity {
    LdapIdentity {
        user_id: UserId(r.get("user_id")),
        account: r.get("account"),
        entry: LdapEntry {
            subject: r.get("subject"),
            username: r.get("username"),
            dn: r.get("dn"),
        },
        created_at: r.get("created_at"),
        last_login_at: r.get("last_login_at"),
    }
}

pub async fn for_user(db: &Db, user: UserId) -> Result<Option<LdapIdentity>> {
    let found = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE l.user_id = ?")))
        .bind(user.0)
        .fetch_optional(&db.read)
        .await?;
    Ok(found.as_ref().map(row))
}

/// The identity of the MBL account with this user name, if it is tied to the directory.
pub async fn for_account(db: &Db, account: &str) -> Result<Option<LdapIdentity>> {
    let found = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE u.username = ?")))
        .bind(account)
        .fetch_optional(&db.read)
        .await?;
    Ok(found.as_ref().map(row))
}

pub async fn by_subject(db: &Db, subject: &str) -> Result<Option<LdapIdentity>> {
    let found = sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} WHERE l.subject = ?")))
        .bind(subject)
        .fetch_optional(&db.read)
        .await?;
    Ok(found.as_ref().map(row))
}

/// Every tied account, by user name.
pub async fn list(db: &Db) -> Result<Vec<LdapIdentity>> {
    let rows =
        sqlx::query(sqlx::AssertSqlSafe(format!("{SELECT} ORDER BY u.username COLLATE NOCASE")))
            .fetch_all(&db.read)
            .await?;
    Ok(rows.iter().map(row).collect())
}

/// Marks a sign-in and takes over what the directory says now (a renamed or moved entry).
pub async fn signed_in(db: &Db, user: UserId, entry: &LdapEntry, now: i64) -> Result<()> {
    sqlx::query(
        "UPDATE ldap_identities SET subject = ?, username = ?, dn = ?, last_login_at = ?
         WHERE user_id = ?",
    )
    .bind(&entry.subject)
    .bind(&entry.username)
    .bind(&entry.dn)
    .bind(now)
    .bind(user.0)
    .execute(&db.write)
    .await
    .map_err(taken)?;
    Ok(())
}

fn taken(e: sqlx::Error) -> Error {
    map_unique(e, "this account or this person in the directory is already linked")
}

/// Ties an existing MBL account to an entry. Its MBL password stops counting, so an open
/// reset link and a "choose a new password" mark go away. One entry has one MBL account.
pub async fn link(db: &Db, user: UserId, entry: &LdapEntry, now: i64) -> Result<()> {
    let mut tx = db.write.begin().await?;
    insert(&mut tx, user, entry, now).await?;
    sqlx::query("UPDATE users SET must_change_password = 0 WHERE id = ?")
        .bind(user.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM password_resets WHERE user_id = ? AND used_at IS NULL")
        .bind(user.0)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn insert(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    user: UserId,
    entry: &LdapEntry,
    now: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO ldap_identities (user_id, subject, username, dn, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(user.0)
    .bind(&entry.subject)
    .bind(&entry.username)
    .bind(&entry.dn)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(taken)?;
    Ok(())
}

/// Makes an MBL account for an entry, tied to it from the start. All or nothing, so a failure
/// never leaves an account behind that nobody can sign in to. `Conflict` when the user name or
/// the entry is taken.
pub async fn create_account(
    db: &Db,
    user: &NewUser<'_>,
    libraries: &[LibraryId],
    entry: &LdapEntry,
    now: i64,
) -> Result<UserId> {
    let mut tx = db.write.begin().await?;
    let inserted = sqlx::query(
        "INSERT INTO users (username, display_name, password_hash, is_admin, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(user.username)
    .bind(user.display_name)
    .bind(user.password_hash)
    .bind(user.is_admin)
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(|e| map_unique(e, "username already exists"))?;
    let id = UserId(inserted.last_insert_rowid());
    let mut given = 0;
    for library in libraries {
        // A library deleted since the settings were saved is skipped.
        given += sqlx::query(
            "INSERT OR IGNORE INTO user_library_access (user_id, library_id, created_at)
             SELECT ?, id, ? FROM libraries WHERE id = ?",
        )
        .bind(id.0)
        .bind(now)
        .bind(library.0)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    }
    // No rows at all would mean every library, so stop rather than open everything.
    if !libraries.is_empty() && given == 0 {
        return Err(Error::Validation(
            "the libraries chosen for new accounts do not exist any more".into(),
        ));
    }
    insert(&mut tx, id, entry, now).await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn unlink(db: &Db, user: UserId) -> Result<bool> {
    let done = sqlx::query("DELETE FROM ldap_identities WHERE user_id = ?")
        .bind(user.0)
        .execute(&db.write)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Unties every account (the directory was removed from the settings).
pub async fn clear(db: &Db) -> Result<u64> {
    Ok(sqlx::query("DELETE FROM ldap_identities").execute(&db.write).await?.rows_affected())
}

pub async fn count(db: &Db) -> Result<i64> {
    Ok(sqlx::query_scalar("SELECT COUNT(*) FROM ldap_identities").fetch_one(&db.read).await?)
}

/// Whether another administrator than `user` signs in with an MBL password, which works when
/// the directory does not answer.
pub async fn other_local_admin(db: &Db, user: UserId) -> Result<bool> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE is_admin = 1 AND id != ?
         AND id NOT IN (SELECT user_id FROM ldap_identities)",
    )
    .bind(user.0)
    .fetch_one(&db.read)
    .await?;
    Ok(n > 0)
}
