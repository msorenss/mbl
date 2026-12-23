//! Playback statistics (the statistics page) from `watch_history`, for the library, and
//! `online_plays`, for WebTV. Imported history (`method = 'import'`) is left out: it has no
//! real devices, times or methods.

use mbl_core::{ItemId, Result, UserId};
use serde::Serialize;
use utoipa::ToSchema;

use crate::Db;

/// Which plays to count.
#[derive(Debug, Clone, Copy)]
pub struct StatsRange {
    /// Plays that started at or after this time (ms).
    pub since_ms: i64,
    /// One user only, or everyone.
    pub user: Option<UserId>,
    /// The viewer's offset from UTC in minutes, for days and hours.
    pub utc_offset_minutes: i64,
}

/// Seconds of a play: the time actually playing when known, else the time between start and
/// stop (at most the title's length).
const PLAYED: &str = "COALESCE(h.played_ms, MAX(0, MIN(COALESCE(h.stopped_at, h.started_at) - h.started_at, \
     COALESCE(h.duration_ms, COALESCE(h.stopped_at, h.started_at) - h.started_at))))";

/// Every play, from the library and from WebTV.
const PLAYS: &str = "(SELECT user_id, 'i' || item_id AS title_key, started_at, stopped_at, method, \
     COALESCE(device, client) AS device, network, played_ms, duration_ms FROM watch_history \
     UNION ALL \
     SELECT user_id, 'o' || source_id, started_at, stopped_at, method, device, network, played_ms, \
     duration_ms FROM online_plays)";

const WHERE: &str = "h.started_at >= ?1 AND COALESCE(h.method, '') != 'import' \
     AND (?2 IS NULL OR h.user_id = ?2)";

#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsTotals {
    pub plays: i64,
    pub played_ms: i64,
    pub titles: i64,
    pub users: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsDay {
    /// `YYYY-MM-DD` in the viewer's time zone.
    pub day: String,
    pub plays: i64,
    pub played_ms: i64,
}

/// A count for one value (a device, a method, a reason, a network).
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsCount {
    pub key: String,
    pub plays: i64,
    pub played_ms: i64,
}

/// A film, a series (its episodes counted together) or an artist (their tracks).
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsTitle {
    pub item_id: ItemId,
    pub title: String,
    pub kind: String,
    pub plays: i64,
    pub played_ms: i64,
    /// How many different people played it.
    pub users: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsUser {
    pub user_id: UserId,
    pub name: String,
    pub plays: i64,
    pub played_ms: i64,
    pub last_played_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsPlay {
    pub id: i64,
    pub user_id: UserId,
    pub user_name: String,
    pub item_id: ItemId,
    pub title: String,
    /// The series or artist the title belongs to, when it has one.
    pub parent_title: Option<String>,
    pub kind: String,
    pub started_at: i64,
    pub played_ms: i64,
    pub method: Option<String>,
    pub device: Option<String>,
    pub network: Option<String>,
}

/// A video, a song or a series played in WebTV; it has no item in the library.
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsOnlineTitle {
    pub title: String,
    /// The song's artist, when known.
    pub parent_title: Option<String>,
    /// `video`, `song` or `episode` (a series: its episodes counted together).
    pub kind: String,
    /// Where it was played from, e.g. `youtube.com`.
    pub site: String,
    pub plays: i64,
    pub played_ms: i64,
    /// How many different people played it.
    pub users: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatsOnlinePlay {
    pub id: i64,
    pub user_id: UserId,
    pub user_name: String,
    pub title: String,
    /// The song's artist or the episode's series.
    pub parent_title: Option<String>,
    pub kind: String,
    pub site: String,
    pub started_at: i64,
    pub played_ms: i64,
    pub method: String,
    pub device: Option<String>,
    pub network: Option<String>,
}

fn count_rows(rows: Vec<(Option<String>, i64, i64)>, fallback: &str) -> Vec<StatsCount> {
    rows.into_iter()
        .map(|(key, plays, played_ms)| StatsCount {
            key: key.filter(|k| !k.is_empty()).unwrap_or_else(|| fallback.to_owned()),
            plays,
            played_ms,
        })
        .collect()
}

fn user_bind(range: &StatsRange) -> Option<i64> {
    range.user.map(|u| u.0)
}

pub async fn totals(db: &Db, range: &StatsRange) -> Result<StatsTotals> {
    let (plays, played_ms, titles, users): (i64, Option<i64>, i64, i64) =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT COUNT(*), SUM({PLAYED}), COUNT(DISTINCT h.title_key), COUNT(DISTINCT h.user_id)
         FROM {PLAYS} h WHERE {WHERE}"
        )))
        .bind(range.since_ms)
        .bind(user_bind(range))
        .fetch_one(&db.read)
        .await?;
    Ok(StatsTotals { plays, played_ms: played_ms.unwrap_or(0), titles, users })
}

pub async fn by_day(db: &Db, range: &StatsRange) -> Result<Vec<StatsDay>> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT date(h.started_at / 1000 + ?3 * 60, 'unixepoch') AS day, COUNT(*), SUM({PLAYED})
         FROM {PLAYS} h WHERE {WHERE} GROUP BY day ORDER BY day"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .bind(range.utc_offset_minutes)
    .fetch_all(&db.read)
    .await?;
    Ok(rows.into_iter().map(|(day, plays, played_ms)| StatsDay { day, plays, played_ms }).collect())
}

/// Plays per hour of the day (24 values, local time).
pub async fn by_hour(db: &Db, range: &StatsRange) -> Result<Vec<i64>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT CAST(strftime('%H', h.started_at / 1000 + ?3 * 60, 'unixepoch') AS INTEGER) AS hr,
                COUNT(*)
         FROM {PLAYS} h WHERE {WHERE} GROUP BY hr"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .bind(range.utc_offset_minutes)
    .fetch_all(&db.read)
    .await?;
    let mut hours = vec![0; 24];
    for (hour, plays) in rows {
        if let Some(slot) = usize::try_from(hour).ok().and_then(|h| hours.get_mut(h)) {
            *slot = plays;
        }
    }
    Ok(hours)
}

/// Plays per day of the week (7 values, Monday first, local time).
pub async fn by_weekday(db: &Db, range: &StatsRange) -> Result<Vec<i64>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT CAST(strftime('%w', h.started_at / 1000 + ?3 * 60, 'unixepoch') AS INTEGER) AS wd,
                COUNT(*)
         FROM {PLAYS} h WHERE {WHERE} GROUP BY wd"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .bind(range.utc_offset_minutes)
    .fetch_all(&db.read)
    .await?;
    let mut days = vec![0; 7];
    for (sunday_first, plays) in rows {
        // SQLite counts Sunday as 0.
        let monday_first = (sunday_first + 6) % 7;
        if let Some(slot) = usize::try_from(monday_first).ok().and_then(|d| days.get_mut(d)) {
            *slot = plays;
        }
    }
    Ok(days)
}

/// The most played titles: episodes count for their series, tracks for their artist.
pub async fn top_titles(db: &Db, range: &StatsRange, limit: u32) -> Result<Vec<StatsTitle>> {
    let rows: Vec<(i64, String, String, i64, i64, i64)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT g.id, g.title, g.kind, COUNT(*) AS plays, SUM({PLAYED}), COUNT(DISTINCT h.user_id)
         FROM watch_history h
         JOIN media_items i ON i.id = h.item_id
         LEFT JOIN media_items p ON p.id = i.parent_id
         LEFT JOIN media_items gp ON gp.id = p.parent_id
         JOIN media_items g ON g.id = CASE
             WHEN i.kind = 'episode' AND gp.kind = 'show' THEN gp.id
             WHEN i.kind = 'track' AND gp.kind = 'artist' THEN gp.id
             WHEN i.kind = 'track' AND p.kind = 'artist' THEN p.id
             ELSE i.id END
         WHERE {WHERE}
         GROUP BY g.id ORDER BY plays DESC, SUM({PLAYED}) DESC, g.sort_title LIMIT ?3"
    )))
        .bind(range.since_ms)
        .bind(user_bind(range))
        .bind(i64::from(limit))
        .fetch_all(&db.read)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, title, kind, plays, played_ms, users)| StatsTitle {
            item_id: ItemId(id),
            title,
            kind,
            plays,
            played_ms,
            users,
        })
        .collect())
}

pub async fn top_users(db: &Db, range: &StatsRange) -> Result<Vec<StatsUser>> {
    let rows: Vec<(i64, String, i64, i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT h.user_id, u.display_name, COUNT(*) AS plays, SUM({PLAYED}), MAX(h.started_at)
         FROM {PLAYS} h JOIN users u ON u.id = h.user_id
         WHERE {WHERE} GROUP BY h.user_id ORDER BY plays DESC, u.display_name"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, plays, played_ms, last)| StatsUser {
            user_id: UserId(id),
            name,
            plays,
            played_ms,
            last_played_at: last,
        })
        .collect())
}

/// Plays grouped by a column of [`PLAYS`] (`device`, `method`, `network`).
async fn grouped(
    db: &Db,
    range: &StatsRange,
    expr: &str,
) -> Result<Vec<(Option<String>, i64, i64)>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {expr} AS k, COUNT(*) AS plays, SUM({PLAYED}) FROM {PLAYS} h
         WHERE {WHERE} GROUP BY k ORDER BY plays DESC LIMIT 20"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .fetch_all(&db.read)
    .await?)
}

/// By device (or, for older plays, the playback profile).
pub async fn by_device(db: &Db, range: &StatsRange) -> Result<Vec<StatsCount>> {
    Ok(count_rows(grouped(db, range, "h.device").await?, "unknown"))
}

/// By method: `directPlay`, `directStream` or `transcode`.
pub async fn by_method(db: &Db, range: &StatsRange) -> Result<Vec<StatsCount>> {
    Ok(count_rows(grouped(db, range, "h.method").await?, "unknown"))
}

/// By network: `lan`, `tailnet` or `wan`.
pub async fn by_network(db: &Db, range: &StatsRange) -> Result<Vec<StatsCount>> {
    Ok(count_rows(grouped(db, range, "h.network").await?, "unknown"))
}

/// Why plays were converted (reason codes), most common first.
pub async fn by_reason(db: &Db, range: &StatsRange) -> Result<Vec<StatsCount>> {
    let rows: Vec<(Option<String>, i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT j.value AS k, COUNT(*) AS plays, SUM({PLAYED})
         FROM watch_history h, json_each(CASE WHEN json_valid(h.reasons) THEN h.reasons ELSE '[]' END) j
         WHERE {WHERE} GROUP BY k ORDER BY plays DESC LIMIT 20"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .fetch_all(&db.read)
    .await?;
    Ok(count_rows(rows, "unknown"))
}

/// The latest plays, newest first.
pub async fn recent(db: &Db, range: &StatsRange, limit: u32) -> Result<Vec<StatsPlay>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        i64,
        i64,
        String,
        i64,
        String,
        Option<String>,
        String,
        i64,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT h.id, h.user_id, u.display_name, i.id, i.title,
                CASE WHEN i.kind = 'episode' THEN gp.title
                     WHEN i.kind = 'track' THEN COALESCE(gp.title, p.title) END,
                i.kind, h.started_at, {PLAYED}, h.method, COALESCE(h.device, h.client), h.network
         FROM watch_history h
         JOIN users u ON u.id = h.user_id
         JOIN media_items i ON i.id = h.item_id
         LEFT JOIN media_items p ON p.id = i.parent_id
         LEFT JOIN media_items gp ON gp.id = p.parent_id
         WHERE {WHERE} ORDER BY h.started_at DESC, h.id DESC LIMIT ?3"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .bind(i64::from(limit))
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| StatsPlay {
            id: r.0,
            user_id: UserId(r.1),
            user_name: r.2,
            item_id: ItemId(r.3),
            title: r.4,
            parent_title: r.5,
            kind: r.6,
            started_at: r.7,
            played_ms: r.8,
            method: r.9,
            device: r.10,
            network: r.11,
        })
        .collect())
}

/// The most played in WebTV: episodes count for their series, others by page.
pub async fn top_online(db: &Db, range: &StatsRange, limit: u32) -> Result<Vec<StatsOnlineTitle>> {
    // SQLite takes the bare columns from the row with MAX(started_at): the latest title.
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT CASE WHEN kind = 'episode' THEN parent_title ELSE title END AS title,
                CASE WHEN kind = 'episode' THEN NULL ELSE parent_title END AS parent_title,
                kind, site, plays, played_ms, users
         FROM (SELECT h.kind, h.title, h.parent_title, h.site, COUNT(*) AS plays,
                      SUM(h.played_ms) AS played_ms, COUNT(DISTINCT h.user_id) AS users,
                      MAX(h.started_at)
               FROM online_plays h WHERE {WHERE}
               GROUP BY CASE WHEN h.kind = 'episode' THEN 'e' || h.parent_title
                             ELSE 'p' || h.source_id END)
         ORDER BY plays DESC, played_ms DESC, title LIMIT ?3"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .bind(i64::from(limit))
    .fetch_all(&db.read)
    .await?)
}

/// The latest plays in WebTV, newest first.
pub async fn recent_online(
    db: &Db,
    range: &StatsRange,
    limit: u32,
) -> Result<Vec<StatsOnlinePlay>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT h.id, h.user_id, u.display_name AS user_name, h.title, h.parent_title, h.kind,
                h.site, h.started_at, h.played_ms, h.method, h.device, h.network
         FROM online_plays h JOIN users u ON u.id = h.user_id
         WHERE {WHERE} ORDER BY h.started_at DESC, h.id DESC LIMIT ?3"
    )))
    .bind(range.since_ms)
    .bind(user_bind(range))
    .bind(i64::from(limit))
    .fetch_all(&db.read)
    .await?)
}
