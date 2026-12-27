//! TMDB accounts (personal ratings both ways) and MDBList accounts (ratings and watch history
//! sent there).
use std::collections::HashMap;

use mbl_core::{ItemId, Result, UserId};

use crate::Db;
use crate::secrets::place;

const SESSION: &str = "tmdb_accounts.session_id";
const REQUEST: &str = "tmdb_accounts.request_token";
const API_KEY: &str = "mdblist_accounts.api_key";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TmdbAccount {
    pub user_id: UserId,
    pub session_id: Option<String>,
    pub account_id: Option<i64>,
    pub username: Option<String>,
    pub request_token: Option<String>,
    pub request_expires_at: Option<i64>,
    pub connected_at: Option<i64>,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
}

impl TmdbAccount {
    /// An account row that is not connected yet.
    pub fn new(user_id: UserId) -> Self {
        Self {
            user_id,
            session_id: None,
            account_id: None,
            username: None,
            request_token: None,
            request_expires_at: None,
            connected_at: None,
            last_sync_at: None,
            last_error: None,
        }
    }
}

type TmdbRow = (
    i64,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<String>,
);

const TMDB: &str = "SELECT user_id, session_id, account_id, username, request_token, \
    request_expires_at, connected_at, last_sync_at, last_error FROM tmdb_accounts";

fn tmdb(
    db: &Db,
    (user, session, account, name, token, expires, connected, synced, error): TmdbRow,
) -> TmdbAccount {
    let open = |column, value: Option<String>| {
        value.and_then(|v| db.shared.secrets.open_or_missing(&place(column, user), &v))
    };
    TmdbAccount {
        user_id: UserId(user),
        session_id: open(SESSION, session),
        account_id: account,
        username: name,
        request_token: open(REQUEST, token),
        request_expires_at: expires,
        connected_at: connected,
        last_sync_at: synced,
        last_error: error,
    }
}

pub async fn tmdb_account(db: &Db, user: UserId) -> Result<Option<TmdbAccount>> {
    Ok(sqlx::query_as::<_, TmdbRow>(sqlx::AssertSqlSafe(format!("{TMDB} WHERE user_id = ?")))
        .bind(user)
        .fetch_optional(&db.read)
        .await?
        .map(|row| tmdb(db, row)))
}

/// Accounts that finished connecting.
pub async fn tmdb_connected(db: &Db) -> Result<Vec<TmdbAccount>> {
    Ok(sqlx::query_as::<_, TmdbRow>(sqlx::AssertSqlSafe(format!(
        "{TMDB} WHERE session_id IS NOT NULL AND account_id IS NOT NULL"
    )))
    .fetch_all(&db.read)
    .await?
    .into_iter()
    .map(|row| tmdb(db, row))
    .filter(|a| a.session_id.is_some())
    .collect())
}

pub async fn save_tmdb_account(db: &Db, a: &TmdbAccount) -> Result<()> {
    let seal = |column, value: &Option<String>| {
        value.as_deref().map(|v| db.shared.secrets.seal(&place(column, a.user_id.0), v)).transpose()
    };
    sqlx::query(
        "INSERT INTO tmdb_accounts (user_id, session_id, account_id, username, request_token,
           request_expires_at, connected_at, last_sync_at, last_error)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET session_id = excluded.session_id,
           account_id = excluded.account_id, username = excluded.username,
           request_token = excluded.request_token, request_expires_at = excluded.request_expires_at,
           connected_at = excluded.connected_at, last_sync_at = excluded.last_sync_at,
           last_error = excluded.last_error",
    )
    .bind(a.user_id)
    .bind(seal(SESSION, &a.session_id)?)
    .bind(a.account_id)
    .bind(&a.username)
    .bind(seal(REQUEST, &a.request_token)?)
    .bind(a.request_expires_at)
    .bind(a.connected_at)
    .bind(a.last_sync_at)
    .bind(&a.last_error)
    .execute(&db.write)
    .await?;
    Ok(())
}

pub async fn delete_tmdb_account(db: &Db, user: UserId) -> Result<()> {
    sqlx::query("DELETE FROM tmdb_accounts WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    sqlx::query("DELETE FROM tmdb_synced_ratings WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub async fn tmdb_synced(db: &Db, user: UserId) -> Result<HashMap<ItemId, i64>> {
    let rows: Vec<(i64, i64)> =
        sqlx::query_as("SELECT item_id, rating FROM tmdb_synced_ratings WHERE user_id = ?")
            .bind(user)
            .fetch_all(&db.read)
            .await?;
    Ok(rows.into_iter().map(|(i, r)| (ItemId(i), r)).collect())
}

pub async fn set_tmdb_synced(db: &Db, user: UserId, ratings: &HashMap<ItemId, i64>) -> Result<()> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM tmdb_synced_ratings WHERE user_id = ?")
        .bind(user)
        .execute(&mut *tx)
        .await?;
    for (item, rating) in ratings {
        sqlx::query("INSERT INTO tmdb_synced_ratings (user_id, item_id, rating) VALUES (?, ?, ?)")
            .bind(user)
            .bind(item)
            .bind(rating)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdbListAccount {
    pub user_id: UserId,
    pub api_key: String,
    pub username: Option<String>,
    pub sync_history: bool,
    pub scrobble: bool,
    pub connected_at: i64,
    pub last_sync_at: Option<i64>,
    pub last_error: Option<String>,
}

type MdbRow = (i64, String, Option<String>, bool, bool, i64, Option<i64>, Option<String>);

const MDB: &str = "SELECT user_id, api_key, username, sync_history, scrobble, connected_at, \
    last_sync_at, last_error FROM mdblist_accounts";

/// `None` when the key cannot be decrypted: the person has to connect again.
fn mdb(
    db: &Db,
    (user, key, name, history, scrobble, connected, synced, error): MdbRow,
) -> Option<MdbListAccount> {
    Some(MdbListAccount {
        user_id: UserId(user),
        api_key: db.shared.secrets.open_or_missing(&place(API_KEY, user), &key)?,
        username: name,
        sync_history: history,
        scrobble,
        connected_at: connected,
        last_sync_at: synced,
        last_error: error,
    })
}

pub async fn mdblist_account(db: &Db, user: UserId) -> Result<Option<MdbListAccount>> {
    Ok(sqlx::query_as::<_, MdbRow>(sqlx::AssertSqlSafe(format!("{MDB} WHERE user_id = ?")))
        .bind(user)
        .fetch_optional(&db.read)
        .await?
        .and_then(|row| mdb(db, row)))
}

pub async fn mdblist_accounts(db: &Db) -> Result<Vec<MdbListAccount>> {
    Ok(sqlx::query_as::<_, MdbRow>(sqlx::AssertSqlSafe(MDB.to_string()))
        .fetch_all(&db.read)
        .await?
        .into_iter()
        .filter_map(|row| mdb(db, row))
        .collect())
}

pub async fn save_mdblist_account(db: &Db, a: &MdbListAccount) -> Result<()> {
    sqlx::query(
        "INSERT INTO mdblist_accounts (user_id, api_key, username, sync_history, scrobble,
           connected_at, last_sync_at, last_error) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET api_key = excluded.api_key,
           username = excluded.username, sync_history = excluded.sync_history,
           scrobble = excluded.scrobble, last_sync_at = excluded.last_sync_at,
           last_error = excluded.last_error",
    )
    .bind(a.user_id)
    .bind(db.shared.secrets.seal(&place(API_KEY, a.user_id.0), &a.api_key)?)
    .bind(&a.username)
    .bind(a.sync_history)
    .bind(a.scrobble)
    .bind(a.connected_at)
    .bind(a.last_sync_at)
    .bind(&a.last_error)
    .execute(&db.write)
    .await?;
    Ok(())
}

pub async fn delete_mdblist_account(db: &Db, user: UserId) -> Result<()> {
    sqlx::query("DELETE FROM mdblist_accounts WHERE user_id = ?")
        .bind(user)
        .execute(&db.write)
        .await?;
    sqlx::query("DELETE FROM mdblist_sent WHERE user_id = ?").bind(user).execute(&db.write).await?;
    Ok(())
}

/// What was last sent of `kind` (`rating` or `watched`): item → value.
pub async fn mdblist_sent(db: &Db, user: UserId, kind: &str) -> Result<HashMap<ItemId, i64>> {
    let rows: Vec<(i64, i64)> =
        sqlx::query_as("SELECT item_id, value FROM mdblist_sent WHERE user_id = ? AND kind = ?")
            .bind(user)
            .bind(kind)
            .fetch_all(&db.read)
            .await?;
    Ok(rows.into_iter().map(|(i, v)| (ItemId(i), v)).collect())
}

pub async fn mark_mdblist_sent(
    db: &Db,
    user: UserId,
    kind: &str,
    item: ItemId,
    value: Option<i64>,
) -> Result<()> {
    match value {
        Some(value) => {
            sqlx::query(
                "INSERT INTO mdblist_sent (user_id, item_id, kind, value) VALUES (?, ?, ?, ?)
                 ON CONFLICT(user_id, item_id, kind) DO UPDATE SET value = excluded.value",
            )
            .bind(user)
            .bind(item)
            .bind(kind)
            .bind(value)
            .execute(&db.write)
            .await?;
        }
        None => {
            sqlx::query("DELETE FROM mdblist_sent WHERE user_id = ? AND item_id = ? AND kind = ?")
                .bind(user)
                .bind(item)
                .bind(kind)
                .execute(&db.write)
                .await?;
        }
    }
    Ok(())
}

/// Episodes of shows with an IMDb id: (show's IMDb id, season, number, episode).
pub async fn imdb_episode_keys(db: &Db) -> Result<Vec<(String, i64, i64, ItemId)>> {
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT sh.imdb_id, s.idx, e.idx, e.id FROM media_items e
         JOIN media_items s ON s.id = e.parent_id AND s.kind = 'season'
         JOIN media_items sh ON sh.id = s.parent_id AND sh.kind = 'show'
         WHERE e.kind = 'episode' AND sh.imdb_id IS NOT NULL AND sh.imdb_id != ''
           AND s.idx IS NOT NULL AND e.idx IS NOT NULL",
    )
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(show, season, number, id)| (show, season, number, ItemId(id)))
        .collect())
}

/// Gives an episode its IMDb id when it has none.
pub async fn set_imdb_id_if_missing(
    conn: &mut sqlx::SqliteConnection,
    item: ItemId,
    imdb_id: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE media_items SET imdb_id = ? WHERE id = ? AND (imdb_id IS NULL OR imdb_id = '')",
    )
    .bind(imdb_id)
    .bind(item)
    .execute(conn)
    .await?;
    Ok(())
}
