use mbl_core::online::OnlineSource;
use mbl_core::{Error, Result, UserId};

use crate::Db;

/// One playback in WebTV, for the statistics page (`online_plays`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnlinePlay {
    pub source_id: String,
    /// `video`, `song` or `episode`.
    pub kind: &'static str,
    pub title: String,
    pub parent_title: Option<String>,
    pub site: String,
    /// With the user, what tells one playback from another.
    pub started_at: i64,
    pub played_ms: i64,
    pub duration_ms: i64,
    pub method: &'static str,
    pub device: Option<String>,
    pub network: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct OnlineRepo {
    db: Db,
}

impl OnlineRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn get(&self, owner: UserId, id: &str) -> Result<Option<OnlineSource>> {
        let document: Option<String> =
            sqlx::query_scalar("SELECT document FROM online_sources WHERE owner_id=? AND id=?")
                .bind(owner)
                .bind(id)
                .fetch_optional(&self.db.read)
                .await?;
        document.map(|s| serde_json::from_str(&s).map_err(Error::internal)).transpose()
    }

    pub async fn recent(&self, owner: UserId) -> Result<Vec<OnlineSource>> {
        let documents: Vec<String> = sqlx::query_scalar(
            "SELECT document FROM online_sources WHERE owner_id=? ORDER BY inspected_at DESC, id LIMIT 200",
        )
        .bind(owner)
        .fetch_all(&self.db.read)
        .await?;
        documents.iter().map(|s| serde_json::from_str(s).map_err(Error::internal)).collect()
    }

    pub async fn save(&self, owner: UserId, source: &OnlineSource) -> Result<()> {
        let document = serde_json::to_string(source).map_err(Error::internal)?;
        if document.len() > 64 * 1024 {
            return Err(Error::Validation("Source metadata exceeds its limit".into()));
        }
        let mut tx = self.db.write.begin().await?;
        sqlx::query("INSERT INTO online_sources(owner_id,id,url,document,inspected_at) VALUES(?,?,?,?,?) ON CONFLICT(owner_id,id) DO UPDATE SET url=excluded.url,document=excluded.document,inspected_at=excluded.inspected_at")
            .bind(owner).bind(&source.id).bind(&source.url).bind(document).bind(source.checked_at.unwrap_or_default()).execute(&mut *tx).await?;
        // Bound the derived cache globally; it contains no saved library or watch state.
        sqlx::query("DELETE FROM online_sources WHERE (owner_id,id) IN (SELECT owner_id,id FROM online_sources ORDER BY inspected_at DESC,owner_id,id LIMIT -1 OFFSET 512)")
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

impl OnlineRepo {
    pub async fn position(&self, owner: UserId, source: &OnlineSource) -> Result<f64> {
        let row: Option<(String, f64)> = sqlx::query_as(
            "SELECT document,position FROM online_watch WHERE owner_id=? AND source_id=?",
        )
        .bind(owner)
        .bind(&source.id)
        .fetch_optional(&self.db.read)
        .await?;
        let Some((document, position)) = row else {
            return Ok(0.0);
        };
        let old: OnlineSource = serde_json::from_str(&document).map_err(Error::internal)?;
        if old.title == source.title
            && old.series_title == source.series_title
            && old.season_number == source.season_number
            && old.episode_number == source.episode_number
        {
            Ok(position)
        } else {
            Ok(0.0)
        }
    }
    pub async fn progress(
        &self,
        owner: UserId,
        source: &OnlineSource,
        position: f64,
        duration: f64,
    ) -> Result<()> {
        let document = serde_json::to_string(source).map_err(Error::internal)?;
        if document.len() > 64 * 1024 {
            return Err(Error::Validation("Online history metadata exceeds limit".into()));
        }
        let mut tx = self.db.write.begin().await?;
        sqlx::query("INSERT INTO online_watch(owner_id,source_id,document,position,duration,updated_at) VALUES(?,?,?,?,?,?) ON CONFLICT(owner_id,source_id) DO UPDATE SET document=excluded.document,position=excluded.position,duration=excluded.duration,updated_at=excluded.updated_at")
            .bind(owner).bind(&source.id).bind(document).bind(position).bind(duration).bind(mbl_core::time::now_ms()).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM online_watch WHERE owner_id=? AND source_id IN (SELECT source_id FROM online_watch WHERE owner_id=? ORDER BY updated_at DESC,source_id LIMIT -1 OFFSET 200)")
            .bind(owner).bind(owner).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(())
    }
}

impl OnlineRepo {
    pub async fn history(
        &self,
        owner: UserId,
    ) -> Result<Vec<mbl_core::online::OnlineHistoryEntry>> {
        let rows: Vec<(String,f64,f64,i64)> = sqlx::query_as("SELECT document,position,duration,updated_at FROM online_watch WHERE owner_id=? ORDER BY updated_at DESC,source_id LIMIT 20")
            .bind(owner).fetch_all(&self.db.read).await?;
        rows.into_iter()
            .map(|(document, position, duration, updated_at)| {
                Ok(mbl_core::online::OnlineHistoryEntry {
                    source: serde_json::from_str(&document).map_err(Error::internal)?,
                    position,
                    duration,
                    updated_at,
                })
            })
            .collect()
    }

    /// What a video started by its address was called when it played: the name the statistics
    /// keep, with the artist or the series first. None when only the address is known.
    pub async fn played_title(&self, owner: UserId, source_id: &str) -> Result<Option<String>> {
        let row: Option<(String, Option<String>)> = sqlx::query_as(
            "SELECT title, parent_title FROM online_plays WHERE user_id = ? AND source_id = ? \
             AND title <> '' AND title NOT LIKE 'http://%' AND title NOT LIKE 'https://%' \
             ORDER BY started_at DESC LIMIT 1",
        )
        .bind(owner)
        .bind(source_id)
        .fetch_optional(&self.db.read)
        .await?;
        Ok(row.map(|(title, parent)| match parent.filter(|p| !p.trim().is_empty()) {
            Some(parent) => format!("{parent} – {title}"),
            None => title,
        }))
    }
}

impl OnlineRepo {
    /// Remember the show and episode a viewer played (one row per show; at most 50 kept).
    pub async fn note_series(
        &self,
        owner: UserId,
        series: &mbl_core::online::OnlineSeriesProgress,
    ) -> Result<()> {
        let now = mbl_core::time::now_ms();
        sqlx::query(
            "INSERT INTO online_series_recent (user_id, tmdb_id, title, poster, season, episode, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(user_id, tmdb_id) DO UPDATE SET title = excluded.title, \
             poster = excluded.poster, season = excluded.season, episode = excluded.episode, \
             updated_at = excluded.updated_at",
        )
        .bind(owner)
        .bind(series.tmdb_id)
        .bind(&series.title)
        .bind(&series.poster)
        .bind(i64::from(series.season))
        .bind(i64::from(series.episode))
        .bind(now)
        .execute(&self.db.write)
        .await?;
        sqlx::query(
            "DELETE FROM online_series_recent WHERE user_id = ? AND tmdb_id NOT IN \
             (SELECT tmdb_id FROM online_series_recent WHERE user_id = ? \
              ORDER BY updated_at DESC LIMIT 50)",
        )
        .bind(owner)
        .bind(owner)
        .execute(&self.db.write)
        .await?;
        Ok(())
    }

    /// Shows the viewer watched online, latest first.
    pub async fn recent_series(
        &self,
        owner: UserId,
        limit: u32,
    ) -> Result<Vec<mbl_core::online::OnlineRecentSeries>> {
        let rows: Vec<(i64, String, Option<String>, i64, i64, i64)> = sqlx::query_as(
            "SELECT tmdb_id, title, poster, season, episode, updated_at FROM online_series_recent \
             WHERE user_id = ? ORDER BY updated_at DESC LIMIT ?",
        )
        .bind(owner)
        .bind(i64::from(limit))
        .fetch_all(&self.db.read)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(tmdb_id, title, poster, season, episode, updated_at)| {
                mbl_core::online::OnlineRecentSeries {
                    tmdb_id,
                    title,
                    poster,
                    season: u32::try_from(season).unwrap_or(1),
                    episode: u32::try_from(episode).unwrap_or(1),
                    updated_at,
                }
            })
            .collect())
    }

    /// Take a show off the viewer's row.
    pub async fn forget_series(&self, owner: UserId, tmdb_id: i64) -> Result<bool> {
        let done =
            sqlx::query("DELETE FROM online_series_recent WHERE user_id = ? AND tmdb_id = ?")
                .bind(owner)
                .bind(tmdb_id)
                .execute(&self.db.write)
                .await?;
        Ok(done.rows_affected() > 0)
    }
}

impl OnlineRepo {
    /// Records a playback, or how far it has come since the last time.
    pub async fn record_play(&self, user: UserId, play: &OnlinePlay) -> Result<()> {
        sqlx::query(
            "INSERT INTO online_plays (user_id, source_id, kind, title, parent_title, site, \
             started_at, stopped_at, played_ms, duration_ms, method, device, network) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
             ON CONFLICT(user_id, started_at) DO UPDATE SET stopped_at = excluded.stopped_at, \
             played_ms = excluded.played_ms, duration_ms = excluded.duration_ms",
        )
        .bind(user)
        .bind(&play.source_id)
        .bind(play.kind)
        .bind(&play.title)
        .bind(&play.parent_title)
        .bind(&play.site)
        .bind(play.started_at)
        .bind(mbl_core::time::now_ms())
        .bind(play.played_ms)
        .bind(play.duration_ms)
        .bind(play.method)
        .bind(&play.device)
        .bind(play.network)
        .execute(&self.db.write)
        .await?;
        Ok(())
    }
}
