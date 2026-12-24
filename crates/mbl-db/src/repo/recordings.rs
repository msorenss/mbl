//! DVR recordings and series rules (`recordings`, `recording_rules`): booking, status, retention.
use mbl_core::ids::{ChannelId, ProgramId, RecordingId, RecordingRuleId, UserId};
use mbl_core::time::now_ms;
use mbl_core::{Error, Result};
use sqlx::{FromRow, Sqlite};

use super::livetv::get_epg_program;
use crate::Db;

#[derive(Debug, Clone, FromRow)]
pub struct RecordingRuleRow {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
    pub channel_id: Option<i64>,
    pub series_only: i64,
    pub season_number: Option<i64>,
    pub new_only: i64,
    pub start_padding_secs: i64,
    pub end_padding_secs: i64,
    pub keep_max: Option<i64>,
    pub auto_delete_watched: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, FromRow)]
pub struct RecordingRow {
    pub id: i64,
    pub item_id: Option<i64>,
    pub rule_id: Option<i64>,
    pub channel_id: Option<i64>,
    pub owner_id: Option<i64>,
    pub library_id: Option<i64>,
    pub content_rating: Option<String>,
    pub program_start_time: i64,
    pub program_end_time: i64,
    pub channel_name: Option<String>,
    pub program_id: Option<i64>,
    pub title: String,
    pub start_time: i64,
    pub end_time: i64,
    pub status: String,
    pub output_path: Option<String>,
    pub size_bytes: Option<i64>,
    pub duration_ms: Option<i64>,
    pub error_message: Option<String>,
    pub created_at: i64,
    pub keep: bool,
}

#[allow(clippy::too_many_arguments)]
pub async fn create_recording_rule(
    db: &Db,
    user_id: UserId,
    title: &str,
    channel_id: Option<ChannelId>,
    series_only: bool,
    season_number: Option<u32>,
    new_only: bool,
    start_padding_secs: u32,
    end_padding_secs: u32,
    keep_max: Option<u32>,
    auto_delete_watched: bool,
) -> Result<RecordingRuleId> {
    let now = now_ms();
    let res = sqlx::query(
        r#"INSERT INTO recording_rules (
               user_id, title, channel_id, series_only, season_number,
               new_only, start_padding_secs, end_padding_secs, keep_max,
               auto_delete_watched, created_at
           )
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
           RETURNING id"#,
    )
    .bind(user_id.0)
    .bind(title)
    .bind(channel_id.map(|c| c.0))
    .bind(if series_only { 1i64 } else { 0i64 })
    .bind(season_number.map(|s| s as i64))
    .bind(if new_only { 1i64 } else { 0i64 })
    .bind(start_padding_secs as i64)
    .bind(end_padding_secs as i64)
    .bind(keep_max.map(|k| k as i64))
    .bind(if auto_delete_watched { 1i64 } else { 0i64 })
    .bind(now)
    .fetch_one(&db.write)
    .await
    .map_err(Error::from)?;

    use sqlx::Row;
    let id: i64 = res.get(0);
    Ok(RecordingRuleId(id))
}

pub async fn list_recording_rules(
    db: &Db,
    user_id: Option<UserId>,
) -> Result<Vec<RecordingRuleRow>> {
    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
        r#"SELECT id, user_id, title, channel_id, series_only, season_number,
                  new_only, start_padding_secs, end_padding_secs, keep_max,
                  auto_delete_watched, created_at
           FROM recording_rules "#,
    );
    if let Some(uid) = user_id {
        qb.push("WHERE user_id = ");
        qb.push_bind(uid.0);
    }
    qb.push(" ORDER BY created_at DESC");
    qb.build_query_as::<RecordingRuleRow>().fetch_all(&db.read).await.map_err(Error::from)
}

pub async fn delete_recording_rule(db: &Db, id: RecordingRuleId) -> Result<bool> {
    let mut tx = db.write.begin().await?;
    sqlx::query("UPDATE recordings SET status='cancelled',deleted_at=?,suppress_auto=0 WHERE rule_id=? AND status='scheduled' AND deleted_at IS NULL")
        .bind(now_ms()).bind(id.0).execute(&mut *tx).await?;
    let res = sqlx::query("DELETE FROM recording_rules WHERE id = ?")
        .bind(id.0)
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;

    tx.commit().await?;
    Ok(res.rows_affected() > 0)
}

pub async fn retention_rows(db: &Db, rule: i64, owner: i64) -> Result<Vec<(i64, i64, i64)>> {
    Ok(sqlx::query_as("SELECT r.id,r.item_id,CASE WHEN COALESCE(w.view_count,0)>0 AND w.last_viewed_at>=r.created_at THEN 1 ELSE 0 END FROM recordings r LEFT JOIN watch_state w ON w.item_id=r.item_id AND w.user_id=? WHERE r.rule_id=? AND r.owner_id=? AND r.status IN ('completed','partial') AND r.deleted_at IS NULL AND r.keep=0 AND r.item_id IS NOT NULL ORDER BY r.program_start_time DESC,r.id DESC")
        .bind(owner).bind(rule).bind(owner).fetch_all(&db.read).await?)
}

/// Finished recordings that may be removed to make room, in the order they should go: watched by
/// their owner first, then the oldest. `(recording, item, bytes)`.
pub async fn removable_rows(db: &Db) -> Result<Vec<(i64, i64, i64)>> {
    Ok(sqlx::query_as("SELECT r.id,r.item_id,COALESCE(r.size_bytes,0) FROM recordings r LEFT JOIN watch_state w ON w.item_id=r.item_id AND w.user_id=r.owner_id WHERE r.status IN ('completed','partial') AND r.deleted_at IS NULL AND r.keep=0 AND r.item_id IS NOT NULL ORDER BY CASE WHEN COALESCE(w.view_count,0)>0 AND w.last_viewed_at>=r.created_at THEN 0 ELSE 1 END, r.program_start_time, r.id")
        .fetch_all(&db.read).await?)
}

/// Whether the recording is kept when room is made; false when it does not exist.
pub async fn set_keep(db: &Db, id: RecordingId, keep: bool) -> Result<bool> {
    let result = sqlx::query("UPDATE recordings SET keep=? WHERE id=? AND deleted_at IS NULL")
        .bind(keep)
        .bind(id.0)
        .execute(&db.write)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// The file an ongoing capture writes, when it is not the usual `<id>.ts`.
pub async fn set_capture_path(db: &Db, id: RecordingId, path: &str) -> Result<()> {
    sqlx::query("UPDATE recordings SET output_path=? WHERE id=? AND status='recording'")
        .bind(path)
        .bind(id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// Finished recordings whose captions and ad breaks have not been looked for, newest first.
pub async fn unprocessed(db: &Db, limit: i64) -> Result<Vec<(i64, i64, Option<String>)>> {
    Ok(sqlx::query_as("SELECT id,item_id,output_path FROM recordings WHERE processed_at IS NULL AND deleted_at IS NULL AND item_id IS NOT NULL AND status IN ('completed','partial') ORDER BY id DESC LIMIT ?")
        .bind(limit).fetch_all(&db.read).await?)
}

pub async fn mark_processed(db: &Db, id: RecordingId, now: i64) -> Result<()> {
    sqlx::query("UPDATE recordings SET processed_at=? WHERE id=?")
        .bind(now)
        .bind(id.0)
        .execute(&db.write)
        .await?;
    Ok(())
}

pub struct NewRecording<'a> {
    pub retry_of: Option<RecordingId>,
    pub owner_id: Option<UserId>,
    pub library_id: Option<mbl_core::LibraryId>,
    pub rule_id: Option<RecordingRuleId>,
    pub channel_id: ChannelId,
    pub program_id: Option<ProgramId>,
    pub title: &'a str,
    pub start_time: i64,
    pub end_time: i64,
    pub program_start_time: i64,
    pub program_end_time: i64,
}

#[derive(FromRow)]
struct RetrySource {
    owner_id: Option<i64>,
    rule_id: Option<i64>,
    channel_id: Option<i64>,
    status: String,
}

pub async fn existing_owned_recording(
    db: &Db,
    owner: UserId,
    channel: ChannelId,
    start: i64,
) -> Result<Option<RecordingId>> {
    Ok(sqlx::query_scalar::<_,i64>("SELECT id FROM recordings WHERE owner_id=? AND channel_id=? AND program_start_time=? AND deleted_at IS NULL AND status IN ('scheduled','recording','completed') ORDER BY id DESC LIMIT 1")
        .bind(owner.0).bind(channel.0).bind(start).fetch_optional(&db.read).await?.map(RecordingId))
}

/// System/legacy helper; application adapters use the actor-authorized service.
pub async fn schedule_recording(
    db: &Db,
    rule_id: Option<RecordingRuleId>,
    channel_id: ChannelId,
    program_id: Option<ProgramId>,
    title: &str,
    start_time: i64,
    end_time: i64,
) -> Result<RecordingId> {
    let program = match program_id {
        Some(id) => get_epg_program(db, id).await?,
        None => None,
    };
    schedule_owned_recording(
        db,
        &NewRecording {
            retry_of: None,
            owner_id: None,
            library_id: None,
            rule_id,
            channel_id,
            program_id,
            title,
            start_time,
            end_time,
            program_start_time: program.as_ref().map_or(start_time, |p| p.start_time),
            program_end_time: program.as_ref().map_or(end_time, |p| p.end_time),
        },
        false,
    )
    .await
}

/// Deduplicate before admission. Tombstones suppress only automatic matching;
/// an explicit user request may retry the same occurrence with a new file id.
pub async fn schedule_owned_recording(
    db: &Db,
    r: &NewRecording<'_>,
    automatic: bool,
) -> Result<RecordingId> {
    let mut tx = db.write.begin().await?;
    if let Some(id) = r.retry_of {
        let source:Option<RetrySource>=sqlx::query_as("SELECT owner_id,rule_id,channel_id,status FROM recordings WHERE id=? AND deleted_at IS NULL")
            .bind(id.0).fetch_optional(&mut *tx).await?;
        let RetrySource { owner_id: owner, rule_id: rule, channel_id: channel, status } =
            source.ok_or(Error::NotFound)?;
        if owner != r.owner_id.map(|u| u.0)
            || rule != r.rule_id.map(|i| i.0)
            || channel != Some(r.channel_id.0)
            || !matches!(status.as_str(), "failed" | "partial")
        {
            return Err(Error::Conflict("Recording changed; preview the retry again".into()));
        }
    }
    if let (Some(rule), Some(expected_owner)) = (r.rule_id, r.owner_id) {
        let owner: Option<i64> =
            sqlx::query_scalar("SELECT user_id FROM recording_rules WHERE id=?")
                .bind(rule.0)
                .fetch_optional(&mut *tx)
                .await?;
        if owner != Some(expected_owner.0) {
            return Err(Error::Conflict("Recording rule changed; preview again".into()));
        }
    }
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM recordings WHERE owner_id IS ? AND channel_id=? AND program_start_time=? AND ((? AND (deleted_at IS NULL OR suppress_auto=1)) OR (deleted_at IS NULL AND status IN ('scheduled','recording','completed'))) ORDER BY id DESC LIMIT 1")
        .bind(r.owner_id.map(|u|u.0)).bind(r.channel_id.0).bind(r.program_start_time).bind(automatic)
        .fetch_optional(&mut *tx).await?;
    if let Some(id) = existing {
        return Ok(RecordingId(id));
    }
    let capacity: Option<i64> = sqlx::query_scalar(
        "SELECT t.tuner_count FROM channels c JOIN tuners t ON t.id=c.tuner_id WHERE c.id=?",
    )
    .bind(r.channel_id.0)
    .fetch_optional(&mut *tx)
    .await?;
    let conflict = match capacity {
        Some(capacity) => {
            overlapping_on(&mut tx, r.channel_id, r.start_time, r.end_time).await? >= capacity
        }
        None => false,
    };
    if conflict && !automatic {
        return Err(Error::Conflict(
            "all tuners are already reserved during this recording".into(),
        ));
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO recordings (owner_id,library_id,rule_id,channel_id,program_id,title,start_time,end_time,program_start_time,program_end_time,status,error_message,created_at,recorded_channel_name,content_rating,summary) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,(SELECT name FROM channels WHERE id=?),(SELECT rating FROM epg_programs WHERE id=?),(SELECT description FROM epg_programs WHERE id=?)) RETURNING id")
        .bind(r.owner_id.map(|u|u.0)).bind(r.library_id.map(|l|l.0)).bind(r.rule_id.map(|i|i.0))
        .bind(r.channel_id.0).bind(r.program_id.map(|p|p.0)).bind(r.title).bind(r.start_time).bind(r.end_time)
        .bind(r.program_start_time).bind(r.program_end_time)
        .bind(if conflict {"failed"} else {"scheduled"})
        .bind(conflict.then_some("Tuner conflict: all tuners are already reserved"))
        .bind(now_ms()).bind(r.channel_id.0).bind(r.program_id.map(|p|p.0)).bind(r.program_id.map(|p|p.0))
        .fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok(RecordingId(id))
}

pub async fn list_recordings(db: &Db, status: Option<&str>) -> Result<Vec<RecordingRow>> {
    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
        r#"SELECT r.id, r.item_id, r.rule_id, r.channel_id, COALESCE(c.name,r.recorded_channel_name) as channel_name,
                  r.owner_id, r.library_id, r.content_rating, r.program_start_time, r.program_end_time,
                  r.program_id, r.title, r.start_time, r.end_time,
                  r.status, r.output_path, r.size_bytes, r.duration_ms,
                  r.error_message, r.created_at, r.keep
           FROM recordings r
           LEFT JOIN channels c ON c.id = r.channel_id WHERE r.deleted_at IS NULL "#,
    );
    if let Some(st) = status {
        qb.push(" AND r.status = ");
        qb.push_bind(st);
    }
    qb.push(" ORDER BY r.start_time DESC");
    qb.build_query_as::<RecordingRow>().fetch_all(&db.read).await.map_err(Error::from)
}

pub async fn get_recording(db: &Db, id: RecordingId) -> Result<Option<RecordingRow>> {
    sqlx::query_as::<Sqlite, RecordingRow>(
        r#"SELECT r.id, r.item_id, r.rule_id, r.channel_id, COALESCE(c.name,r.recorded_channel_name) as channel_name,
                  r.owner_id, r.library_id, r.content_rating, r.program_start_time, r.program_end_time,
                  r.program_id, r.title, r.start_time, r.end_time,
                  r.status, r.output_path, r.size_bytes, r.duration_ms,
                  r.error_message, r.created_at, r.keep
           FROM recordings r
           LEFT JOIN channels c ON c.id = r.channel_id
           WHERE r.id = ? AND r.deleted_at IS NULL"#,
    )
    .bind(id.0)
    .fetch_optional(&db.read)
    .await
    .map_err(Error::from)
}

pub async fn update_recording_status(
    db: &Db,
    id: RecordingId,
    status: &str,
    output_path: Option<&str>,
    size_bytes: Option<u64>,
    duration_ms: Option<u64>,
    error_message: Option<&str>,
) -> Result<()> {
    sqlx::query(
        r#"UPDATE recordings
           SET status = ?, output_path = COALESCE(?, output_path),
               size_bytes = COALESCE(?, size_bytes), duration_ms = COALESCE(?, duration_ms),
               error_message = ?
           WHERE id = ? AND deleted_at IS NULL"#,
    )
    .bind(status)
    .bind(output_path)
    .bind(size_bytes.map(|s| s as i64))
    .bind(duration_ms.map(|d| d as i64))
    .bind(error_message)
    .bind(id.0)
    .execute(&db.write)
    .await
    .map_err(Error::from)?;

    Ok(())
}

pub async fn delete_recording(db: &Db, id: RecordingId) -> Result<bool> {
    let mut tx = db.write.begin().await?;
    sqlx::query("DELETE FROM media_items WHERE id=(SELECT item_id FROM recordings WHERE id=?)")
        .bind(id.0)
        .execute(&mut *tx)
        .await?;
    let res = sqlx::query("UPDATE recordings SET status='cancelled', deleted_at=?,suppress_auto=1 WHERE id=? AND deleted_at IS NULL")
        .bind(now_ms()).bind(id.0)
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;

    tx.commit().await?;
    Ok(res.rows_affected() > 0)
}

pub async fn count_overlapping_recordings(
    db: &Db,
    channel_id: ChannelId,
    start_time: i64,
    end_time: i64,
) -> Result<i64> {
    let mut connection = db.read.acquire().await?;
    overlapping_on(&mut connection, channel_id, start_time, end_time).await
}

async fn overlapping_on(
    connection: &mut sqlx::SqliteConnection,
    channel_id: ChannelId,
    start_time: i64,
    end_time: i64,
) -> Result<i64> {
    // Count peak concurrent reservations across all channels of the same tuner.
    // Group equal timestamps so one recording ending as another begins is not a conflict.
    let row = sqlx::query(
        r#"WITH overlaps AS (
             SELECT MAX(r.start_time, ?) AS starts, MIN(r.end_time, ?) AS ends
             FROM recordings r JOIN channels c ON c.id = r.channel_id
             WHERE c.tuner_id = (SELECT tuner_id FROM channels WHERE id = ?)
               AND r.deleted_at IS NULL AND r.status IN ('scheduled', 'recording')
               AND r.end_time > ? AND r.start_time < ?
           ), events AS (
             SELECT starts AS ts, 1 AS delta FROM overlaps
             UNION ALL SELECT ends AS ts, -1 AS delta FROM overlaps
           ), totals AS (
             SELECT SUM(SUM(delta)) OVER (ORDER BY ts) AS active FROM events GROUP BY ts
           ) SELECT COALESCE(MAX(active), 0) FROM totals"#,
    )
    .bind(start_time)
    .bind(end_time)
    .bind(channel_id.0)
    .bind(start_time)
    .bind(end_time)
    .fetch_one(connection)
    .await
    .map_err(Error::from)?;

    use sqlx::Row;
    let count: i64 = row.get(0);
    Ok(count)
}

/// Atomically claim a due reservation; only one recorder can own it.
pub async fn claim_recording(db: &Db, id: RecordingId, now: i64) -> Result<bool> {
    let result = sqlx::query("UPDATE recordings SET status = 'recording', error_message = NULL WHERE id = ? AND deleted_at IS NULL AND status = 'scheduled' AND start_time <= ? AND end_time > ?")
        .bind(id.0).bind(now).bind(now).execute(&db.write).await?;
    Ok(result.rows_affected() == 1)
}

/// Preserve cancellation if it races with FFmpeg exiting.
#[allow(clippy::too_many_arguments)]
pub async fn finish_recording(
    db: &Db,
    id: RecordingId,
    completed: bool,
    path: &str,
    bytes: u64,
    duration_ms: u64,
    error: Option<&str>,
) -> Result<()> {
    sqlx::query("UPDATE recordings SET status = ?, output_path = ?, size_bytes = ?, duration_ms = ?, error_message = ? WHERE id = ? AND status = 'recording'")
        .bind(if completed { "completed" } else { "failed" }).bind(path).bind(bytes as i64).bind(duration_ms as i64).bind(error).bind(id.0).execute(&db.write).await?;
    Ok(())
}

pub async fn recover_interrupted_recordings(db: &Db, now: i64) -> Result<()> {
    sqlx::query("UPDATE recordings SET status = 'failed', error_message = 'Recording interrupted by server restart' WHERE status = 'recording'")
        .execute(&db.write).await?;
    sqlx::query("UPDATE recordings SET status = 'failed', error_message = 'Recording window missed while server was offline' WHERE status = 'scheduled' AND end_time <= ?")
        .bind(now).execute(&db.write).await?;
    Ok(())
}

/// Past deleted occurrences no longer suppress any future guide match.
pub async fn prune_deleted_recording(db: &Db, id: RecordingId, now: i64) -> Result<()> {
    sqlx::query(
        "DELETE FROM recordings WHERE id=? AND deleted_at IS NOT NULL AND MAX(program_end_time,end_time)<?",
    )
    .bind(id.0)
    .bind(now.saturating_sub(86_400_000))
    .execute(&db.write)
    .await?;
    Ok(())
}

pub async fn deleted_recording_files(db: &Db, after: i64) -> Result<Vec<(i64, Option<String>)>> {
    Ok(sqlx::query_as("SELECT id,output_path FROM recordings WHERE deleted_at IS NOT NULL AND id>? ORDER BY id LIMIT 200")
        .bind(after).fetch_all(&db.read).await?)
}
