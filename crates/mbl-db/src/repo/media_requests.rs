//! Media requests (`media_requests`) and marking them available once in the library.
use mbl_core::{RequestId, Result, UserId, time::now_ms};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use utoipa::ToSchema;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestRow {
    pub id: RequestId,
    pub user_id: UserId,
    pub kind: String,
    pub tmdb_id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub status: String,
    pub arr_id: Option<i64>,
    /// MusicBrainz ID of the artist or release group (music requests).
    pub musicbrainz_id: Option<String>,
    /// Artist name for album requests.
    pub artist: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A new request. Movies and shows use `tmdb_id`; artists and albums use `musicbrainz_id`.
pub struct NewMediaRequest<'a> {
    pub kind: &'a str,
    pub tmdb_id: i64,
    pub title: &'a str,
    pub year: Option<i32>,
    pub musicbrainz_id: Option<&'a str>,
    pub artist: Option<&'a str>,
}

pub async fn create_media_request(
    db: &Db,
    user_id: UserId,
    req: &NewMediaRequest<'_>,
) -> Result<RequestId> {
    let now = now_ms();
    let res = sqlx::query(
        r#"INSERT INTO media_requests
             (user_id, kind, tmdb_id, title, year, musicbrainz_id, artist, status, created_at, updated_at)
           VALUES (?, ?, ?, ?, ?, ?, ?, 'pending', ?, ?)"#,
    )
    .bind(user_id.0)
    .bind(req.kind)
    .bind(req.tmdb_id)
    .bind(req.title)
    .bind(req.year)
    .bind(req.musicbrainz_id)
    .bind(req.artist)
    .bind(now)
    .bind(now)
    .execute(&db.write)
    .await?;

    Ok(RequestId(res.last_insert_rowid()))
}

pub async fn list_media_requests(
    db: &Db,
    user_id: Option<UserId>,
    status: Option<&str>,
) -> Result<Vec<MediaRequestRow>> {
    let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT id, user_id, kind, tmdb_id, title, year, status, arr_id, musicbrainz_id, artist, created_at, updated_at FROM media_requests WHERE 1=1",
    );
    if let Some(uid) = user_id {
        qb.push(" AND user_id = ");
        qb.push_bind(uid.0);
    }
    if let Some(st) = status {
        qb.push(" AND status = ");
        qb.push_bind(st);
    }
    qb.push(" ORDER BY created_at DESC");

    let rows = qb.build().fetch_all(&db.read).await?;
    Ok(rows
        .into_iter()
        .map(|r| MediaRequestRow {
            id: RequestId(r.get("id")),
            user_id: UserId(r.get("user_id")),
            kind: r.get("kind"),
            tmdb_id: r.get("tmdb_id"),
            title: r.get("title"),
            year: r.get("year"),
            status: r.get("status"),
            arr_id: r.get("arr_id"),
            musicbrainz_id: r.get("musicbrainz_id"),
            artist: r.get("artist"),
            created_at: r.get("created_at"),
            updated_at: r.get("updated_at"),
        })
        .collect())
}

pub async fn update_media_request_status(
    db: &Db,
    id: RequestId,
    status: &str,
    arr_id: Option<i64>,
) -> Result<bool> {
    let now = now_ms();
    let res = sqlx::query(
        "UPDATE media_requests SET status = ?, arr_id = COALESCE(?, arr_id), updated_at = ? WHERE id = ?",
    )
    .bind(status)
    .bind(arr_id)
    .bind(now)
    .bind(id.0)
    .execute(&db.write)
    .await?;

    Ok(res.rows_affected() > 0)
}

/// Mark open requests as available when the title is in a library: movies and shows by TMDB ID,
/// artists by name, albums by title and artist name (music items carry no artist/album MBID).
pub async fn mark_requests_available_from_library(db: &Db) -> Result<u64> {
    let res = sqlx::query(
        "UPDATE media_requests SET status = 'available', updated_at = ?
         WHERE status IN ('pending', 'approved')
           AND (
             (kind IN ('movie', 'show') AND EXISTS (
                SELECT 1 FROM media_items i
                WHERE i.tmdb_id = media_requests.tmdb_id AND i.kind = media_requests.kind))
             OR (kind = 'artist' AND EXISTS (
                SELECT 1 FROM media_items i
                WHERE i.kind = 'artist' AND i.title = media_requests.title COLLATE NOCASE))
             OR (kind = 'album' AND EXISTS (
                SELECT 1 FROM media_items i JOIN media_items a ON a.id = i.parent_id
                WHERE i.kind = 'album' AND i.title = media_requests.title COLLATE NOCASE
                  AND a.title = media_requests.artist COLLATE NOCASE))
           )",
    )
    .bind(now_ms())
    .execute(&db.write)
    .await?;
    Ok(res.rows_affected())
}
