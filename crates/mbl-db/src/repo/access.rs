//! Per-user library access, managed profiles, PINs, age limits and TOTP secrets; builds the `Actor` for a user.
use mbl_core::{ItemId, LibraryId, Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;
use crate::secrets::totp_context;

/// Current profile policy, shared by authenticated requests and background DVR jobs.
pub async fn actor_for_user(db: &Db, id: UserId) -> Result<Option<mbl_core::Actor>> {
    let Some(user) = super::users::UsersRepo::new(db.clone()).get(id).await? else {
        return Ok(None);
    };
    if user.is_admin {
        return Ok(Some(mbl_core::Actor::admin(id)));
    }
    let Some(profile) = get_user_security_info(db, id).await? else {
        return Ok(None);
    };
    Ok(Some(mbl_core::Actor {
        user_id: id,
        is_admin: false,
        library_access: if profile.library_ids.is_empty() && !profile.is_managed {
            mbl_core::LibraryAccess::All
        } else {
            mbl_core::LibraryAccess::Only(profile.library_ids)
        },
        is_managed: profile.is_managed,
        content_rating_ceiling: profile.content_rating_ceiling,
    }))
}

/// Security and access profile for a user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserSecurityInfo {
    pub user_id: UserId,
    pub is_managed: bool,
    pub has_pin: bool,
    pub content_rating_ceiling: Option<String>,
    pub totp_enabled: bool,
    pub library_ids: Vec<LibraryId>,
}

/// Fetch list of library IDs explicitly granted to a user.
pub async fn get_user_libraries(db: &Db, user_id: UserId) -> Result<Vec<LibraryId>> {
    let rows = sqlx::query(
        "SELECT library_id FROM user_library_access WHERE user_id = ? ORDER BY library_id",
    )
    .bind(user_id.0)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.into_iter().map(|r| LibraryId(r.get("library_id"))).collect())
}

/// Overwrite the library access list for a user.
pub async fn set_user_libraries(db: &Db, user_id: UserId, library_ids: &[LibraryId]) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM user_library_access WHERE user_id = ?")
        .bind(user_id.0)
        .execute(&mut *tx)
        .await?;

    let now = now_ms();
    for id in library_ids {
        sqlx::query(
            "INSERT INTO user_library_access (user_id, library_id, created_at) VALUES (?, ?, ?)",
        )
        .bind(user_id.0)
        .bind(id.0)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Grant access to a single library.
pub async fn grant_library_access(db: &Db, user_id: UserId, library_id: LibraryId) -> Result<()> {
    let now = now_ms();
    sqlx::query(
        "INSERT OR IGNORE INTO user_library_access (user_id, library_id, created_at) VALUES (?, ?, ?)",
    )
    .bind(user_id.0)
    .bind(library_id.0)
    .bind(now)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// Revoke access to a single library.
pub async fn revoke_library_access(db: &Db, user_id: UserId, library_id: LibraryId) -> Result<()> {
    sqlx::query("DELETE FROM user_library_access WHERE user_id = ? AND library_id = ?")
        .bind(user_id.0)
        .bind(library_id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn get_user_security_info(db: &Db, user_id: UserId) -> Result<Option<UserSecurityInfo>> {
    let row = sqlx::query(
        "SELECT is_managed, pin_hash, content_rating_ceiling, totp_enabled FROM users WHERE id = ?",
    )
    .bind(user_id.0)
    .fetch_optional(&db.read)
    .await?;

    let Some(r) = row else { return Ok(None) };
    let is_managed: bool = r.get::<i64, _>("is_managed") != 0;
    let pin_hash: Option<String> = r.get("pin_hash");
    let content_rating_ceiling: Option<String> = r.get("content_rating_ceiling");
    let totp_enabled: bool = r.get::<i64, _>("totp_enabled") != 0;
    let library_ids = get_user_libraries(db, user_id).await?;

    Ok(Some(UserSecurityInfo {
        user_id,
        is_managed,
        has_pin: pin_hash.is_some(),
        content_rating_ceiling,
        totp_enabled,
        library_ids,
    }))
}

pub async fn update_user_permissions(
    db: &Db,
    user_id: UserId,
    is_managed: Option<bool>,
    content_rating_ceiling: Option<Option<String>>,
    library_ids: Option<Vec<LibraryId>>,
) -> Result<()> {
    if is_managed.is_some() || content_rating_ceiling.is_some() {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new("UPDATE users SET ");
        let mut sep = qb.separated(", ");
        if let Some(managed) = is_managed {
            sep.push("is_managed = ");
            sep.push_bind_unseparated(if managed { 1_i64 } else { 0_i64 });
        }
        if let Some(ref ceiling) = content_rating_ceiling {
            sep.push("content_rating_ceiling = ");
            sep.push_bind_unseparated(ceiling.as_deref());
        }
        qb.push(" WHERE id = ");
        qb.push_bind(user_id.0);
        qb.build().execute(&db.write).await?;
    }

    if let Some(libs) = library_ids {
        set_user_libraries(db, user_id, &libs).await?;
    }

    Ok(())
}

pub async fn set_user_pin(db: &Db, user_id: UserId, pin_hash: Option<&str>) -> Result<()> {
    sqlx::query("UPDATE users SET pin_hash = ? WHERE id = ?")
        .bind(pin_hash)
        .bind(user_id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn get_user_pin_hash(db: &Db, user_id: UserId) -> Result<Option<String>> {
    let row = sqlx::query("SELECT pin_hash FROM users WHERE id = ?")
        .bind(user_id.0)
        .fetch_optional(&db.read)
        .await?;
    Ok(row.and_then(|r| r.get("pin_hash")))
}

/// Begin enrollment only while no active factor exists, atomically with the write.
pub async fn begin_user_totp_setup(db: &Db, user_id: UserId, secret: &str) -> Result<bool> {
    let secret = db.shared.secrets.seal(&totp_context(user_id.0), secret)?;
    let result = sqlx::query("UPDATE users SET totp_secret = ? WHERE id = ? AND totp_enabled = 0")
        .bind(secret)
        .bind(user_id.0)
        .execute(&db.write)
        .await?;
    Ok(result.rows_affected() > 0)
}

pub async fn set_user_totp(
    db: &Db,
    user_id: UserId,
    secret: Option<&str>,
    enabled: bool,
) -> Result<()> {
    let secret = secret.map(|s| db.shared.secrets.seal(&totp_context(user_id.0), s)).transpose()?;
    sqlx::query("UPDATE users SET totp_secret = ?, totp_enabled = ? WHERE id = ?")
        .bind(secret)
        .bind(if enabled { 1_i64 } else { 0_i64 })
        .bind(user_id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// Whether an authenticator app is required. Works without the key, unlike [`get_user_totp`].
pub async fn has_user_totp(db: &Db, user_id: UserId) -> Result<bool> {
    let enabled: Option<i64> = sqlx::query_scalar("SELECT totp_enabled FROM users WHERE id = ?")
        .bind(user_id.0)
        .fetch_optional(&db.read)
        .await?;
    Ok(enabled.is_some_and(|e| e != 0))
}

/// The authenticator's secret and whether it is in use. `Unavailable` when it cannot be
/// decrypted.
pub async fn get_user_totp(db: &Db, user_id: UserId) -> Result<Option<(Option<String>, bool)>> {
    let row = sqlx::query("SELECT totp_secret, totp_enabled FROM users WHERE id = ?")
        .bind(user_id.0)
        .fetch_optional(&db.read)
        .await?;
    row.map(|r| {
        let secret: Option<String> = r.get("totp_secret");
        let enabled: bool = r.get::<i64, _>("totp_enabled") != 0;
        let secret =
            secret.map(|s| db.shared.secrets.open(&totp_context(user_id.0), &s)).transpose()?;
        Ok((secret, enabled))
    })
    .transpose()
}

pub async fn get_item_content_rating(db: &Db, item_id: ItemId) -> Result<Option<String>> {
    let row = sqlx::query("SELECT content_rating FROM media_items WHERE id = ?")
        .bind(item_id.0)
        .fetch_optional(&db.read)
        .await?;
    Ok(row.and_then(|r| r.get("content_rating")))
}
