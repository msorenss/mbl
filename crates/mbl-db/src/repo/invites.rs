//! One-time sharing invitations (`invites`) and signing up with one.
use mbl_core::{LibraryId, Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

/// Invitation to register with pre-assigned permissions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InviteRow {
    pub id: i64,
    pub code: String,
    pub created_by: UserId,
    pub library_ids: Vec<LibraryId>,
    pub content_rating_ceiling: Option<String>,
    pub expires_at: i64,
    pub used_at: Option<i64>,
    pub used_by: Option<UserId>,
    pub created_at: i64,
}

pub async fn create_invite(
    db: &Db,
    code: &str,
    created_by: UserId,
    library_ids: &[LibraryId],
    content_rating_ceiling: Option<&str>,
    expires_at: i64,
) -> Result<InviteRow> {
    let now = now_ms();
    let libs_json = serde_json::to_string(library_ids).map_err(mbl_core::Error::internal)?;

    let id = sqlx::query(
        r#"INSERT INTO invites (code, created_by, library_ids, content_rating_ceiling, expires_at, created_at)
           VALUES (?, ?, ?, ?, ?, ?) RETURNING id"#,
    )
    .bind(code)
    .bind(created_by.0)
    .bind(libs_json)
    .bind(content_rating_ceiling)
    .bind(expires_at)
    .bind(now)
    .fetch_one(&db.write)
    .await?
    .get::<i64, _>("id");

    Ok(InviteRow {
        id,
        code: code.to_string(),
        created_by,
        library_ids: library_ids.to_vec(),
        content_rating_ceiling: content_rating_ceiling.map(|s| s.to_string()),
        expires_at,
        used_at: None,
        used_by: None,
        created_at: now,
    })
}

pub async fn get_invite_by_code(db: &Db, code: &str) -> Result<Option<InviteRow>> {
    let row = sqlx::query(
        r#"SELECT id, code, created_by, library_ids, content_rating_ceiling, expires_at, used_at, used_by, created_at
           FROM invites WHERE code = ?"#,
    )
    .bind(code)
    .fetch_optional(&db.read)
    .await?;

    let Some(r) = row else { return Ok(None) };
    let libs_str: String = r.get("library_ids");
    let library_ids: Vec<LibraryId> = serde_json::from_str(&libs_str).unwrap_or_default();

    Ok(Some(InviteRow {
        id: r.get("id"),
        code: r.get("code"),
        created_by: UserId(r.get("created_by")),
        library_ids,
        content_rating_ceiling: r.get("content_rating_ceiling"),
        expires_at: r.get("expires_at"),
        used_at: r.get("used_at"),
        used_by: r.get::<Option<i64>, _>("used_by").map(UserId),
        created_at: r.get("created_at"),
    }))
}

pub async fn list_invites(db: &Db) -> Result<Vec<InviteRow>> {
    let rows = sqlx::query(
        r#"SELECT id, code, created_by, library_ids, content_rating_ceiling, expires_at, used_at, used_by, created_at
           FROM invites ORDER BY created_at DESC"#,
    )
    .fetch_all(&db.read)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let libs_str: String = r.get("library_ids");
        let library_ids: Vec<LibraryId> = serde_json::from_str(&libs_str).unwrap_or_default();
        out.push(InviteRow {
            id: r.get("id"),
            code: r.get("code"),
            created_by: UserId(r.get("created_by")),
            library_ids,
            content_rating_ceiling: r.get("content_rating_ceiling"),
            expires_at: r.get("expires_at"),
            used_at: r.get("used_at"),
            used_by: r.get::<Option<i64>, _>("used_by").map(UserId),
            created_at: r.get("created_at"),
        });
    }
    Ok(out)
}

pub async fn mark_invite_used(db: &Db, code: &str, used_by: UserId, now: i64) -> Result<bool> {
    let res = sqlx::query(
        "UPDATE invites SET used_at = ?, used_by = ? WHERE code = ? AND used_at IS NULL AND expires_at > ?",
    )
    .bind(now)
    .bind(used_by.0)
    .bind(code)
    .bind(now)
    .execute(&db.write)
    .await?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_invite(db: &Db, id: i64) -> Result<bool> {
    let res = sqlx::query("DELETE FROM invites WHERE id = ?").bind(id).execute(&db.write).await?;
    Ok(res.rows_affected() > 0)
}

/// Create the account, inherit permissions and consume its invitation atomically.
pub async fn register_with_invite(
    db: &Db,
    code: &str,
    user: &super::users::NewUser<'_>,
    now: i64,
) -> Result<UserId> {
    let mut tx = db.write.begin().await?;
    let now = now.max(now_ms());
    let row = sqlx::query("SELECT library_ids, content_rating_ceiling FROM invites WHERE code = ? AND used_at IS NULL AND expires_at > ?")
        .bind(code).bind(now).fetch_optional(&mut *tx).await?.ok_or(mbl_core::Error::NotFound)?;
    let libraries: Vec<LibraryId> = serde_json::from_str(row.get::<&str, _>("library_ids"))
        .map_err(mbl_core::Error::internal)?;
    let ceiling: Option<String> = row.get("content_rating_ceiling");
    let inserted = sqlx::query("INSERT INTO users (username, display_name, password_hash, is_admin, created_at, content_rating_ceiling) VALUES (?, ?, ?, 0, ?, ?)")
        .bind(user.username).bind(user.display_name).bind(user.password_hash).bind(now).bind(ceiling).execute(&mut *tx).await.map_err(|error| crate::map_unique(error, "username already exists"))?;
    let id = UserId(inserted.last_insert_rowid());
    for library in libraries {
        sqlx::query(
            "INSERT INTO user_library_access (user_id, library_id, created_at) VALUES (?, ?, ?)",
        )
        .bind(id.0)
        .bind(library.0)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    let consumed = sqlx::query("UPDATE invites SET used_at = ?, used_by = ? WHERE code = ? AND used_at IS NULL AND expires_at > ?")
        .bind(now).bind(id.0).bind(code).bind(now).execute(&mut *tx).await?;
    if consumed.rows_affected() != 1 {
        return Err(mbl_core::Error::NotFound);
    }
    tx.commit().await?;
    Ok(id)
}
