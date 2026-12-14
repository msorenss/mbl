//! Tuners, channels and the programme guide (`tuners`, `channels`, `epg_programs`).
use mbl_core::ids::{ChannelId, ProgramId, TunerId};
use mbl_core::time::now_ms;
use mbl_core::{Error, Result};
use sqlx::{FromRow, Sqlite};

use super::recordings::RecordingRuleRow;
use crate::Db;

#[derive(Debug, Clone, FromRow)]
pub struct TunerRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub url: String,
    pub status: String,
    pub tuner_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, FromRow)]
pub struct ChannelRow {
    pub id: i64,
    pub tuner_id: Option<i64>,
    pub channel_number: String,
    pub name: String,
    pub callsign: Option<String>,
    pub logo_url: Option<String>,
    pub stream_url: String,
    pub epg_channel_id: Option<String>,
    pub is_favorite: i64,
    pub is_hidden: i64,
    pub is_virtual: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, FromRow)]
pub struct EpgProgramRow {
    pub id: i64,
    pub channel_id: Option<i64>,
    pub epg_channel_id: String,
    pub title: String,
    pub description: Option<String>,
    pub season_number: Option<i64>,
    pub episode_number: Option<i64>,
    pub start_time: i64,
    pub end_time: i64,
    pub icon_url: Option<String>,
    pub rating: Option<String>,
    pub genres: String,
    pub is_new: i64,
}

#[derive(Debug, Clone)]
pub struct EpgProgramInsert {
    pub epg_channel_id: String,
    pub channel_id: Option<ChannelId>,
    pub title: String,
    pub description: Option<String>,
    pub season_number: Option<u32>,
    pub episode_number: Option<u32>,
    pub start_time: i64,
    pub end_time: i64,
    pub icon_url: Option<String>,
    pub rating: Option<String>,
    pub genres: Vec<String>,
    pub is_new: bool,
}

pub async fn list_tuners(db: &Db) -> Result<Vec<TunerRow>> {
    sqlx::query_as::<Sqlite, TunerRow>(
        r#"SELECT id, name, kind, url, status, tuner_count, created_at, updated_at
           FROM tuners
           ORDER BY name ASC"#,
    )
    .fetch_all(&db.read)
    .await
    .map_err(Error::from)
}

pub async fn get_tuner(db: &Db, id: TunerId) -> Result<Option<TunerRow>> {
    sqlx::query_as::<Sqlite, TunerRow>(
        r#"SELECT id, name, kind, url, status, tuner_count, created_at, updated_at
           FROM tuners
           WHERE id = ?"#,
    )
    .bind(id.0)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)
}

pub async fn create_tuner(
    db: &Db,
    name: &str,
    kind: &str,
    url: &str,
    tuner_count: u32,
) -> Result<TunerId> {
    let now = now_ms();
    let res = sqlx::query(
        r#"INSERT INTO tuners (name, kind, url, status, tuner_count, created_at, updated_at)
           VALUES (?, ?, ?, 'online', ?, ?, ?)
           RETURNING id"#,
    )
    .bind(name)
    .bind(kind)
    .bind(url)
    .bind(tuner_count as i64)
    .bind(now)
    .bind(now)
    .fetch_one(&db.write)
    .await
    .map_err(Error::from)?;

    use sqlx::Row;
    let id: i64 = res.get(0);
    Ok(TunerId(id))
}

pub async fn delete_tuner(db: &Db, id: TunerId) -> Result<bool> {
    sqlx::query("DELETE FROM channels WHERE tuner_id = ?")
        .bind(id.0)
        .execute(&db.write)
        .await
        .map_err(Error::from)?;

    let res = sqlx::query("DELETE FROM tuners WHERE id = ?")
        .bind(id.0)
        .execute(&db.write)
        .await
        .map_err(Error::from)?;

    Ok(res.rows_affected() > 0)
}

pub async fn update_tuner_status(db: &Db, id: TunerId, status: &str) -> Result<()> {
    let now = now_ms();
    sqlx::query("UPDATE tuners SET status = ?, updated_at = ? WHERE id = ?")
        .bind(status)
        .bind(now)
        .bind(id.0)
        .execute(&db.write)
        .await
        .map_err(Error::from)?;

    Ok(())
}

pub async fn list_channels(db: &Db, include_hidden: bool) -> Result<Vec<ChannelRow>> {
    let sql = if include_hidden {
        r#"SELECT id, tuner_id, channel_number, name, callsign, logo_url,
                  stream_url, epg_channel_id, is_favorite, is_hidden, is_virtual,
                  created_at, updated_at
           FROM channels
           ORDER BY CAST(channel_number AS REAL) ASC, channel_number ASC"#
    } else {
        r#"SELECT id, tuner_id, channel_number, name, callsign, logo_url,
                  stream_url, epg_channel_id, is_favorite, is_hidden, is_virtual,
                  created_at, updated_at
           FROM channels
           WHERE is_hidden = 0
           ORDER BY CAST(channel_number AS REAL) ASC, channel_number ASC"#
    };

    sqlx::query_as::<Sqlite, ChannelRow>(sql).fetch_all(&db.read).await.map_err(Error::from)
}

pub async fn get_channel(db: &Db, id: ChannelId) -> Result<Option<ChannelRow>> {
    sqlx::query_as::<Sqlite, ChannelRow>(
        r#"SELECT id, tuner_id, channel_number, name, callsign, logo_url,
                  stream_url, epg_channel_id, is_favorite, is_hidden, is_virtual,
                  created_at, updated_at
           FROM channels
           WHERE id = ?"#,
    )
    .bind(id.0)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)
}

#[allow(clippy::too_many_arguments)]
pub async fn upsert_channel(
    db: &Db,
    tuner_id: Option<TunerId>,
    channel_number: &str,
    name: &str,
    callsign: Option<&str>,
    logo_url: Option<&str>,
    stream_url: &str,
    epg_channel_id: Option<&str>,
    is_virtual: bool,
) -> Result<ChannelId> {
    let now = now_ms();
    let res = sqlx::query(
        r#"INSERT INTO channels (
               tuner_id, channel_number, name, callsign, logo_url,
               stream_url, epg_channel_id, is_virtual, created_at, updated_at
           )
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
           RETURNING id"#,
    )
    .bind(tuner_id.map(|t| t.0))
    .bind(channel_number)
    .bind(name)
    .bind(callsign)
    .bind(logo_url)
    .bind(stream_url)
    .bind(epg_channel_id)
    .bind(if is_virtual { 1i64 } else { 0i64 })
    .bind(now)
    .bind(now)
    .fetch_one(&db.write)
    .await
    .map_err(Error::from)?;

    use sqlx::Row;
    let id: i64 = res.get(0);
    Ok(ChannelId(id))
}

pub async fn update_channel(
    db: &Db,
    id: ChannelId,
    name: Option<&str>,
    channel_number: Option<&str>,
    epg_channel_id: Option<Option<&str>>,
    is_favorite: Option<bool>,
    is_hidden: Option<bool>,
) -> Result<bool> {
    let mut qb = sqlx::QueryBuilder::<Sqlite>::new("UPDATE channels SET updated_at = ");
    qb.push_bind(now_ms());

    if let Some(n) = name {
        qb.push(", name = ");
        qb.push_bind(n);
    }
    if let Some(cn) = channel_number {
        qb.push(", channel_number = ");
        qb.push_bind(cn);
    }
    if let Some(epg) = epg_channel_id {
        qb.push(", epg_channel_id = ");
        qb.push_bind(epg);
    }
    if let Some(fav) = is_favorite {
        qb.push(", is_favorite = ");
        qb.push_bind(if fav { 1i64 } else { 0i64 });
    }
    if let Some(hid) = is_hidden {
        qb.push(", is_hidden = ");
        qb.push_bind(if hid { 1i64 } else { 0i64 });
    }

    qb.push(" WHERE id = ");
    qb.push_bind(id.0);

    let res = qb.build().execute(&db.write).await.map_err(Error::from)?;
    Ok(res.rows_affected() > 0)
}

pub async fn delete_channel(db: &Db, id: ChannelId) -> Result<bool> {
    let res = sqlx::query("DELETE FROM channels WHERE id = ?")
        .bind(id.0)
        .execute(&db.write)
        .await
        .map_err(Error::from)?;

    Ok(res.rows_affected() > 0)
}

pub async fn auto_map_channels_to_epg(db: &Db) -> Result<u32> {
    let res = sqlx::query(
        r#"UPDATE channels
           SET epg_channel_id = (
               SELECT epg_channel_id FROM epg_programs
               WHERE epg_programs.epg_channel_id = channels.channel_number
                  OR LOWER(epg_programs.epg_channel_id) = LOWER(channels.name)
               LIMIT 1
           )
           WHERE epg_channel_id IS NULL"#,
    )
    .execute(&db.write)
    .await
    .map_err(Error::from)?;

    Ok(res.rows_affected() as u32)
}

pub async fn batch_upsert_epg_programs(db: &Db, programs: &[EpgProgramInsert]) -> Result<u32> {
    if programs.is_empty() {
        return Ok(0);
    }

    let mut count = 0;
    for chunk in programs.chunks(50) {
        let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
            r#"INSERT INTO epg_programs (
                   channel_id, epg_channel_id, title, description,
                   season_number, episode_number, start_time, end_time,
                   icon_url, rating, genres, is_new
               ) "#,
        );

        qb.push_values(chunk, |mut b, p| {
            let genres_json = serde_json::to_string(&p.genres).unwrap_or_else(|_| "[]".into());
            b.push_bind(p.channel_id.map(|c| c.0))
                .push_bind(&p.epg_channel_id)
                .push_bind(&p.title)
                .push_bind(&p.description)
                .push_bind(p.season_number.map(|s| s as i64))
                .push_bind(p.episode_number.map(|e| e as i64))
                .push_bind(p.start_time)
                .push_bind(p.end_time)
                .push_bind(&p.icon_url)
                .push_bind(&p.rating)
                .push_bind(genres_json)
                .push_bind(if p.is_new { 1i64 } else { 0i64 });
        });

        qb.push(" ON CONFLICT(epg_channel_id,start_time) DO UPDATE SET channel_id=COALESCE(excluded.channel_id,epg_programs.channel_id), title=excluded.title, description=excluded.description, season_number=excluded.season_number, episode_number=excluded.episode_number, end_time=excluded.end_time, icon_url=excluded.icon_url, rating=excluded.rating, genres=excluded.genres, is_new=excluded.is_new");
        let res = qb.build().execute(&db.write).await.map_err(Error::from)?;
        count += res.rows_affected();
    }

    // Link unassigned epg programs to matching channels by epg_channel_id
    let _ = sqlx::query(
        r#"UPDATE epg_programs
           SET channel_id = (
               SELECT id FROM channels
               WHERE channels.epg_channel_id = epg_programs.epg_channel_id
                  OR channels.channel_number = epg_programs.epg_channel_id
               LIMIT 1
           )
           WHERE channel_id IS NULL"#,
    )
    .execute(&db.write)
    .await;

    Ok(count as u32)
}

pub async fn get_programs_for_channel(
    db: &Db,
    channel_id: ChannelId,
    start_time: i64,
    end_time: i64,
) -> Result<Vec<EpgProgramRow>> {
    sqlx::query_as::<Sqlite, EpgProgramRow>(
        r#"SELECT id, channel_id, epg_channel_id, title, description,
                  season_number, episode_number, start_time, end_time,
                  icon_url, rating, genres, is_new
           FROM epg_programs
           WHERE (channel_id = ?1 OR (channel_id IS NULL AND epg_channel_id = (SELECT epg_channel_id FROM channels WHERE id = ?1)))
             AND end_time > ?2
             AND start_time < ?3
           ORDER BY start_time ASC"#,
    )
    .bind(channel_id.0)
    .bind(start_time)
    .bind(end_time)
    .fetch_all(&db.read)
    .await
    .map_err(Error::from)
}

pub async fn get_epg_program(db: &Db, id: ProgramId) -> Result<Option<EpgProgramRow>> {
    Ok(sqlx::query_as("SELECT * FROM epg_programs WHERE id=?")
        .bind(id.0)
        .fetch_optional(&db.read)
        .await?)
}

pub async fn get_epg_program_at(
    db: &Db,
    channel: i64,
    starts: i64,
) -> Result<Option<EpgProgramRow>> {
    Ok(sqlx::query_as(
        "SELECT * FROM epg_programs WHERE channel_id=? AND start_time=? ORDER BY id DESC LIMIT 1",
    )
    .bind(channel)
    .bind(starts)
    .fetch_optional(&db.read)
    .await?)
}

/// Keyset paging avoids losing matches beyond the old 100-programme search cap.
pub async fn matching_rule_programs(
    db: &Db,
    rule: &RecordingRuleRow,
    now: i64,
    after: (i64, i64),
) -> Result<Vec<EpgProgramRow>> {
    Ok(sqlx::query_as("SELECT * FROM epg_programs WHERE title=? COLLATE NOCASE AND (? IS NULL OR channel_id=?) AND (?=0 OR episode_number IS NOT NULL) AND (? IS NULL OR season_number=?) AND (?=0 OR is_new=1) AND start_time>=? AND start_time<? AND (start_time>? OR (start_time=? AND id>?)) AND NOT EXISTS (SELECT 1 FROM recordings r WHERE r.owner_id=? AND r.channel_id=epg_programs.channel_id AND r.program_start_time=epg_programs.start_time AND (r.deleted_at IS NULL OR r.suppress_auto=1)) ORDER BY start_time,id LIMIT 200")
        .bind(&rule.title).bind(rule.channel_id).bind(rule.channel_id).bind(rule.series_only)
        .bind(rule.season_number).bind(rule.season_number).bind(rule.new_only)
        .bind(now).bind(now.saturating_add(14*86_400_000)).bind(after.0).bind(after.0).bind(after.1).bind(rule.user_id)
        .fetch_all(&db.read).await?)
}

pub async fn get_current_and_next_program(
    db: &Db,
    channel_id: ChannelId,
    now: i64,
) -> Result<(Option<EpgProgramRow>, Option<EpgProgramRow>)> {
    let current = sqlx::query_as::<Sqlite, EpgProgramRow>(
        r#"SELECT id, channel_id, epg_channel_id, title, description,
                  season_number, episode_number, start_time, end_time,
                  icon_url, rating, genres, is_new
           FROM epg_programs
           WHERE channel_id = ?
             AND start_time <= ?
             AND end_time > ?
           ORDER BY start_time DESC
           LIMIT 1"#,
    )
    .bind(channel_id.0)
    .bind(now)
    .bind(now)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)?;

    let next = sqlx::query_as::<Sqlite, EpgProgramRow>(
        r#"SELECT id, channel_id, epg_channel_id, title, description,
                  season_number, episode_number, start_time, end_time,
                  icon_url, rating, genres, is_new
           FROM epg_programs
           WHERE channel_id = ?
             AND start_time > ?
           ORDER BY start_time ASC
           LIMIT 1"#,
    )
    .bind(channel_id.0)
    .bind(now)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)?;

    Ok((current, next))
}

pub async fn search_epg(
    db: &Db,
    query: &str,
    start_time: Option<i64>,
    end_time: Option<i64>,
    limit: u32,
) -> Result<Vec<EpgProgramRow>> {
    let pattern = format!("%{query}%");
    let start = start_time.unwrap_or(0);
    let end = end_time.unwrap_or(i64::MAX);

    sqlx::query_as::<Sqlite, EpgProgramRow>(
        r#"SELECT id, channel_id, epg_channel_id, title, description,
                  season_number, episode_number, start_time, end_time,
                  icon_url, rating, genres, is_new
           FROM epg_programs
           WHERE (title LIKE ? OR description LIKE ?)
             AND end_time > ?
             AND start_time < ?
           ORDER BY start_time ASC
           LIMIT ?"#,
    )
    .bind(&pattern)
    .bind(&pattern)
    .bind(start)
    .bind(end)
    .bind(limit as i64)
    .fetch_all(&db.read)
    .await
    .map_err(Error::from)
}

pub async fn prune_expired_epg(db: &Db, before_ms: i64) -> Result<u64> {
    let res = sqlx::query("DELETE FROM epg_programs WHERE end_time < ?")
        .bind(before_ms)
        .execute(&db.write)
        .await
        .map_err(Error::from)?;

    Ok(res.rows_affected())
}

/// Page before profile filtering so hidden hits cannot consume the caller's limit.
pub async fn search_epg_page(
    db: &Db,
    query: &str,
    start: Option<i64>,
    end: Option<i64>,
    after: (i64, i64),
) -> Result<Vec<EpgProgramRow>> {
    let pattern = format!("%{query}%");
    Ok(sqlx::query_as("SELECT * FROM epg_programs WHERE (title LIKE ? OR description LIKE ?) AND end_time>? AND start_time<? AND (start_time>? OR (start_time=? AND id>?)) ORDER BY start_time,id LIMIT 200")
        .bind(&pattern).bind(&pattern).bind(start.unwrap_or(0)).bind(end.unwrap_or(i64::MAX)).bind(after.0).bind(after.0).bind(after.1)
        .fetch_all(&db.read).await?)
}
