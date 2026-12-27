//! Each person's Spotify sign-in (`spotify_accounts`), and the library's tracks to compare a
//! Spotify playlist with. Nothing else from Spotify is stored.

use mbl_core::{ItemId, Result, UserId};
use sqlx::{QueryBuilder, Sqlite};

use super::items::ItemFilter;
use crate::Db;
use crate::secrets::place;

const ACCESS: &str = "spotify_accounts.access_token";
const REFRESH: &str = "spotify_accounts.refresh_token";

#[derive(Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SpotifyAccount {
    pub user_id: UserId,
    pub spotify_id: String,
    pub display_name: Option<String>,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub authorized_at: i64,
    /// What the person approved, space-separated.
    pub scopes: String,
}

impl std::fmt::Debug for SpotifyAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpotifyAccount").field("user_id", &self.user_id).finish_non_exhaustive()
    }
}

/// `None` too when the tokens cannot be decrypted: the person has to connect again.
pub async fn account(db: &Db, user: UserId) -> Result<Option<SpotifyAccount>> {
    let row: Option<SpotifyAccount> = sqlx::query_as(
        "SELECT user_id, spotify_id, display_name, access_token, refresh_token, expires_at,
                authorized_at, scopes
         FROM spotify_accounts WHERE user_id = ?",
    )
    .bind(user)
    .fetch_optional(&db.read)
    .await?;
    let secrets = &db.shared.secrets;
    Ok(row.and_then(|mut a| {
        a.access_token = secrets.open_or_missing(&place(ACCESS, user.0), &a.access_token)?;
        a.refresh_token = secrets.open_or_missing(&place(REFRESH, user.0), &a.refresh_token)?;
        Some(a)
    }))
}

pub async fn save_account(db: &Db, a: &SpotifyAccount) -> Result<()> {
    sqlx::query(
        "INSERT INTO spotify_accounts (user_id, spotify_id, display_name, access_token,
            refresh_token, expires_at, authorized_at, scopes) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET spotify_id = excluded.spotify_id,
            display_name = excluded.display_name, access_token = excluded.access_token,
            refresh_token = excluded.refresh_token, expires_at = excluded.expires_at,
            authorized_at = excluded.authorized_at, scopes = excluded.scopes",
    )
    .bind(a.user_id)
    .bind(&a.spotify_id)
    .bind(&a.display_name)
    .bind(db.shared.secrets.seal(&place(ACCESS, a.user_id.0), &a.access_token)?)
    .bind(db.shared.secrets.seal(&place(REFRESH, a.user_id.0), &a.refresh_token)?)
    .bind(a.expires_at)
    .bind(a.authorized_at)
    .bind(&a.scopes)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// Stores renewed tokens; false when the person disconnected meanwhile.
pub async fn renew(db: &Db, user: UserId, access: &str, refresh: &str, until: i64) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE spotify_accounts SET access_token = ?, refresh_token = ?, expires_at = ?
         WHERE user_id = ?",
    )
    .bind(db.shared.secrets.seal(&place(ACCESS, user.0), access)?)
    .bind(db.shared.secrets.seal(&place(REFRESH, user.0), refresh)?)
    .bind(until)
    .bind(user)
    .execute(&db.write)
    .await?;
    Ok(done.rows_affected() > 0)
}

pub async fn delete_account(db: &Db, user: UserId) -> Result<()> {
    sqlx::query("DELETE FROM spotify_accounts WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// Every connection, when the server's Spotify app is changed or removed.
pub async fn delete_all(db: &Db) -> Result<()> {
    sqlx::query("DELETE FROM spotify_accounts").execute(&db.write).await?;
    Ok(())
}

/// A track with what is needed to recognise it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LibraryTrack {
    pub id: ItemId,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
}

/// Every track with a file that the viewer may open.
pub async fn library_tracks(db: &Db, filter: &ItemFilter) -> Result<Vec<LibraryTrack>> {
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT i.id, i.title, ar.title AS artist, al.title AS album,
                COALESCE(i.duration_ms, (SELECT MAX(p.duration_ms) FROM media_parts p
                    JOIN media_versions v ON v.id = p.version_id WHERE v.item_id = i.id))
                    AS duration_ms
         FROM media_items i
         LEFT JOIN media_items al ON al.id = i.parent_id
         LEFT JOIN media_items ar ON ar.id = al.parent_id
         WHERE i.kind = 'track'
           AND EXISTS (SELECT 1 FROM media_parts p JOIN media_versions v ON v.id = p.version_id
                       WHERE v.item_id = i.id AND p.missing_since IS NULL)",
    );
    filter.push_acl(&mut qb);
    qb.push(" ORDER BY i.id");
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}
