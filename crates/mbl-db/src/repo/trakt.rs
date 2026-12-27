//! Trakt accounts, device sign-ins and the rating rows a sync compares.
use mbl_core::{ItemId, Result, UserId};

use crate::Db;
use crate::secrets::place;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraktAccount {
    pub user_id: UserId,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub username: Option<String>,
    pub connected_at: i64,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_at: i64,
    pub interval_secs: i64,
    pub next_poll_at: i64,
}

type AccountRow = (i64, String, String, i64, Option<String>, i64, Option<i64>, Option<String>);

/// `None` when the tokens cannot be decrypted: the person has to connect again.
fn account(
    db: &Db,
    (user, access, refresh, expires, username, connected, synced, error): AccountRow,
) -> Option<TraktAccount> {
    let secrets = &db.shared.secrets;
    Some(TraktAccount {
        user_id: UserId(user),
        access_token: secrets.open_or_missing(&place(ACCESS, user), &access)?,
        refresh_token: secrets.open_or_missing(&place(REFRESH, user), &refresh)?,
        expires_at: expires,
        username,
        connected_at: connected,
        last_sync_at: synced,
        last_error: error,
    })
}

const ACCESS: &str = "trakt_accounts.access_token";
const REFRESH: &str = "trakt_accounts.refresh_token";

const ACCOUNT: &str = "SELECT user_id, access_token, refresh_token, expires_at, username, \
    connected_at, last_sync_at, last_error FROM trakt_accounts";

pub async fn account_for(db: &Db, user: UserId) -> Result<Option<TraktAccount>> {
    Ok(sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(format!("{ACCOUNT} WHERE user_id = ?")))
        .bind(user)
        .fetch_optional(&db.read)
        .await?
        .and_then(|row| account(db, row)))
}

pub async fn all_accounts(db: &Db) -> Result<Vec<TraktAccount>> {
    Ok(sqlx::query_as::<_, AccountRow>(sqlx::AssertSqlSafe(ACCOUNT.to_string()))
        .fetch_all(&db.read)
        .await?
        .into_iter()
        .filter_map(|row| account(db, row))
        .collect())
}

pub async fn save_account(db: &Db, a: &TraktAccount) -> Result<()> {
    sqlx::query(
        "INSERT INTO trakt_accounts (user_id, access_token, refresh_token, expires_at, username,
           connected_at, last_sync_at, last_error) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET access_token = excluded.access_token,
           refresh_token = excluded.refresh_token, expires_at = excluded.expires_at,
           username = excluded.username, last_sync_at = excluded.last_sync_at,
           last_error = excluded.last_error",
    )
    .bind(a.user_id)
    .bind(db.shared.secrets.seal(&place(ACCESS, a.user_id.0), &a.access_token)?)
    .bind(db.shared.secrets.seal(&place(REFRESH, a.user_id.0), &a.refresh_token)?)
    .bind(a.expires_at)
    .bind(&a.username)
    .bind(a.connected_at)
    .bind(a.last_sync_at)
    .bind(&a.last_error)
    .execute(&db.write)
    .await?;
    Ok(())
}

pub async fn delete_account(db: &Db, user: UserId) -> Result<()> {
    sqlx::query("DELETE FROM trakt_accounts WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    sqlx::query("DELETE FROM trakt_device_codes WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    // Another Trakt account may be connected later; what this one had says nothing about it.
    sqlx::query("DELETE FROM trakt_watched WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn device_code(db: &Db, user: UserId) -> Result<Option<DeviceCode>> {
    Ok(sqlx::query_as::<_, (String, String, String, i64, i64, i64)>(
        "SELECT device_code, user_code, verification_url, expires_at, interval_secs, next_poll_at
         FROM trakt_device_codes WHERE user_id = ?",
    )
    .bind(user)
    .fetch_optional(&db.read)
    .await?
    .map(
        |(device_code, user_code, verification_url, expires_at, interval_secs, next_poll_at)| {
            DeviceCode {
                device_code,
                user_code,
                verification_url,
                expires_at,
                interval_secs,
                next_poll_at,
            }
        },
    ))
}

pub async fn save_device_code(db: &Db, user: UserId, c: &DeviceCode) -> Result<()> {
    sqlx::query(
        "INSERT INTO trakt_device_codes (user_id, device_code, user_code, verification_url,
           expires_at, interval_secs, next_poll_at) VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET device_code = excluded.device_code,
           user_code = excluded.user_code, verification_url = excluded.verification_url,
           expires_at = excluded.expires_at, interval_secs = excluded.interval_secs,
           next_poll_at = excluded.next_poll_at",
    )
    .bind(user)
    .bind(&c.device_code)
    .bind(&c.user_code)
    .bind(&c.verification_url)
    .bind(c.expires_at)
    .bind(c.interval_secs)
    .bind(c.next_poll_at)
    .execute(&db.write)
    .await?;
    Ok(())
}

pub async fn delete_device_code(db: &Db, user: UserId) -> Result<()> {
    sqlx::query("DELETE FROM trakt_device_codes WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// What a title is on Trakt: a film or show by its TMDB/IMDb id, or an episode of a show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraktRef {
    Movie { tmdb: Option<i64>, imdb: Option<String> },
    Show { tmdb: Option<i64>, imdb: Option<String> },
    Episode { show_tmdb: i64, season: i64, number: i64 },
}

/// A user's own rating with the ids Trakt knows the title by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalRating {
    pub item_id: ItemId,
    pub rating: i64,
    pub rated_at: i64,
    pub title: TraktRef,
}

type RatingRow =
    (i64, i64, i64, String, Option<i64>, Option<String>, Option<i64>, Option<i64>, Option<i64>);

fn local_ref(
    kind: &str,
    tmdb: Option<i64>,
    imdb: Option<String>,
    show_tmdb: Option<i64>,
    season: Option<i64>,
    number: Option<i64>,
) -> Option<TraktRef> {
    match kind {
        "movie" if tmdb.is_some() || imdb.is_some() => Some(TraktRef::Movie { tmdb, imdb }),
        "show" if tmdb.is_some() || imdb.is_some() => Some(TraktRef::Show { tmdb, imdb }),
        "episode" => {
            Some(TraktRef::Episode { show_tmdb: show_tmdb?, season: season?, number: number? })
        }
        _ => None,
    }
}

const RATED: &str = "SELECT i.id, {value}, {at}, i.kind, i.tmdb_id, i.imdb_id, \
       show.tmdb_id, season.idx, i.idx \
     FROM {table} r JOIN media_items i ON i.id = r.item_id \
     LEFT JOIN media_items season ON i.kind = 'episode' AND season.id = i.parent_id \
     LEFT JOIN media_items show ON show.id = season.parent_id \
     WHERE r.user_id = ? AND i.kind IN ('movie', 'show', 'episode')";

/// A user's ratings of films, shows and episodes Trakt can identify.
pub async fn local_ratings(db: &Db, user: UserId) -> Result<Vec<LocalRating>> {
    let sql = RATED
        .replace("{value}", "r.rating")
        .replace("{at}", "r.rated_at")
        .replace("{table}", "user_ratings");
    let rows: Vec<RatingRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user).fetch_all(&db.read).await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, rating, at, kind, tmdb, imdb, show, season, number)| {
            Some(LocalRating {
                item_id: ItemId(id),
                rating,
                rated_at: at,
                title: local_ref(&kind, tmdb, imdb, show, season, number)?,
            })
        })
        .collect())
}

/// Ratings the user removed (`rating` is 0), with the time of removal.
pub async fn local_removals(db: &Db, user: UserId) -> Result<Vec<LocalRating>> {
    let sql = RATED
        .replace("{value}", "0")
        .replace("{at}", "r.removed_at")
        .replace("{table}", "user_rating_removals");
    let rows: Vec<RatingRow> =
        sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user).fetch_all(&db.read).await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, rating, at, kind, tmdb, imdb, show, season, number)| {
            Some(LocalRating {
                item_id: ItemId(id),
                rating,
                rated_at: at,
                title: local_ref(&kind, tmdb, imdb, show, season, number)?,
            })
        })
        .collect())
}

/// The library title a Trakt rating is about, if MBL has it.
pub async fn find_title(db: &Db, title: &TraktRef) -> Result<Option<ItemId>> {
    let id: Option<i64> = match title {
        TraktRef::Movie { tmdb, imdb } | TraktRef::Show { tmdb, imdb } => {
            let kind = if matches!(title, TraktRef::Movie { .. }) { "movie" } else { "show" };
            sqlx::query_scalar(
                "SELECT id FROM media_items WHERE kind = ? AND parent_id IS NULL
                   AND ((? IS NOT NULL AND tmdb_id = ?) OR (? IS NOT NULL AND imdb_id = ?))
                 ORDER BY id LIMIT 1",
            )
            .bind(kind)
            .bind(tmdb)
            .bind(tmdb)
            .bind(imdb)
            .bind(imdb)
            .fetch_optional(&db.read)
            .await?
        }
        TraktRef::Episode { show_tmdb, season, number } => {
            sqlx::query_scalar(
                "SELECT e.id FROM media_items e
                 JOIN media_items s ON s.id = e.parent_id AND s.kind = 'season'
                 JOIN media_items sh ON sh.id = s.parent_id AND sh.kind = 'show'
                 WHERE e.kind = 'episode' AND sh.tmdb_id = ? AND s.idx = ? AND e.idx = ?
                 ORDER BY e.id LIMIT 1",
            )
            .bind(show_tmdb)
            .bind(season)
            .bind(number)
            .fetch_optional(&db.read)
            .await?
        }
    };
    Ok(id.map(ItemId))
}

/// Takes a rating from Trakt without recording it as a local change.
pub async fn store_remote_rating(
    db: &Db,
    user: UserId,
    item: ItemId,
    rating: Option<i64>,
    at: i64,
) -> Result<()> {
    match rating {
        Some(rating) => {
            sqlx::query(
                "INSERT INTO user_ratings (user_id, item_id, rating, rated_at) VALUES (?, ?, ?, ?)
                 ON CONFLICT(user_id, item_id) DO UPDATE SET rating = excluded.rating,
                   rated_at = excluded.rated_at",
            )
            .bind(user)
            .bind(item)
            .bind(rating)
            .bind(at)
            .execute(&db.write)
            .await?;
        }
        None => {
            sqlx::query("DELETE FROM user_ratings WHERE user_id = ? AND item_id = ?")
                .bind(user)
                .bind(item)
                .execute(&db.write)
                .await?;
        }
    }
    sqlx::query("DELETE FROM user_rating_removals WHERE user_id = ? AND item_id = ?")
        .bind(user)
        .bind(item)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// Forgets removals once Trakt has them too.
pub async fn clear_removals(db: &Db, user: UserId, items: &[ItemId]) -> Result<()> {
    for item in items {
        sqlx::query("DELETE FROM user_rating_removals WHERE user_id = ? AND item_id = ?")
            .bind(user)
            .bind(item)
            .execute(&db.write)
            .await?;
    }
    Ok(())
}

/// What a user chose to sync beyond ratings: `(sync_history, scrobble)`.
pub async fn options(db: &Db, user: UserId) -> Result<(bool, bool)> {
    let row: Option<(bool, bool)> =
        sqlx::query_as("SELECT sync_history, scrobble FROM trakt_accounts WHERE user_id = ?")
            .bind(user)
            .fetch_optional(&db.read)
            .await?;
    Ok(row.unwrap_or((false, false)))
}

pub async fn set_options(db: &Db, user: UserId, sync_history: bool, scrobble: bool) -> Result<()> {
    sqlx::query("UPDATE trakt_accounts SET sync_history = ?, scrobble = ? WHERE user_id = ?")
        .bind(sync_history)
        .bind(scrobble)
        .bind(user)
        .execute(&db.write)
        .await?;
    Ok(())
}

const TITLE: &str = "SELECT i.id, i.kind, i.tmdb_id, i.imdb_id, show.tmdb_id, season.idx, i.idx, \
       i.duration_ms \
     FROM media_items i \
     LEFT JOIN media_items season ON i.kind = 'episode' AND season.id = i.parent_id \
     LEFT JOIN media_items show ON show.id = season.parent_id";

type TitleRow =
    (i64, String, Option<i64>, Option<String>, Option<i64>, Option<i64>, Option<i64>, Option<i64>);

/// How Trakt (and TMDB) know a film, show or episode, and its length (for scrobble progress).
pub async fn title_ref(db: &Db, item: ItemId) -> Result<Option<(TraktRef, Option<i64>)>> {
    let row: Option<TitleRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{TITLE} WHERE i.id = ? AND i.kind IN ('movie', 'show', 'episode')"
    )))
    .bind(item)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.and_then(|(_, kind, tmdb, imdb, show, season, number, duration)| {
        Some((local_ref(&kind, tmdb, imdb, show, season, number)?, duration))
    }))
}

/// A film or episode the user has watched in MBL, with when and how Trakt knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalWatched {
    pub item_id: ItemId,
    pub watched_at: i64,
    pub title: TraktRef,
}

/// The user's watched films and episodes that Trakt can identify.
pub async fn local_watched(db: &Db, user: UserId) -> Result<Vec<LocalWatched>> {
    type Row =
        (i64, i64, String, Option<i64>, Option<String>, Option<i64>, Option<i64>, Option<i64>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT i.id, COALESCE(w.last_viewed_at, 0), i.kind, i.tmdb_id, i.imdb_id,
                    show.tmdb_id, season.idx, i.idx
             FROM watch_state w JOIN media_items i ON i.id = w.item_id
             LEFT JOIN media_items season ON i.kind = 'episode' AND season.id = i.parent_id
             LEFT JOIN media_items show ON show.id = season.parent_id
             WHERE w.user_id = ? AND w.view_count > 0 AND i.kind IN ('movie', 'episode')",
    )
    .bind(user)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, at, kind, tmdb, imdb, show, season, number)| {
            Some(LocalWatched {
                item_id: ItemId(id),
                watched_at: at,
                title: local_ref(&kind, tmdb, imdb, show, season, number)?,
            })
        })
        .collect())
}

/// Titles both sides had as watched after the last sync.
pub async fn synced_watched(db: &Db, user: UserId) -> Result<Vec<ItemId>> {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT item_id FROM trakt_watched WHERE user_id = ?")
        .bind(user)
        .fetch_all(&db.read)
        .await?;
    Ok(ids.into_iter().map(ItemId).collect())
}

/// Replaces the set of titles both sides have as watched.
pub async fn set_synced_watched(db: &Db, user: UserId, items: &[ItemId]) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM trakt_watched WHERE user_id = ?").bind(user).execute(&mut *tx).await?;
    for item in items {
        sqlx::query("INSERT OR IGNORE INTO trakt_watched (user_id, item_id) VALUES (?, ?)")
            .bind(user)
            .bind(item)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}
