//! Intro and credits markers (`markers`) and which parts have been analysed (`marker_analysis`).
use mbl_core::{ItemId, PartId, Result};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::Db;

fn db_err(e: sqlx::Error) -> mbl_core::Error {
    e.into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MarkerRow {
    pub id: i64,
    pub item_id: ItemId,
    pub part_id: Option<PartId>,
    pub kind: String,
    pub title: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub source: String,
    pub confidence: f64,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct MarkersRepo {
    db: Db,
}

impl MarkersRepo {
    /// Seasons (for episodes) and movies in a library with a local file that has not been
    /// analysed for intro/credits yet. Returns `(item_id, kind)` with kind `season` or `movie`.
    pub async fn pending_marker_analysis(
        &self,
        library_id: mbl_core::LibraryId,
        limit: i64,
    ) -> Result<Vec<(ItemId, String)>> {
        let rows = sqlx::query(
            "SELECT DISTINCT CASE WHEN i.kind = 'episode' THEN i.parent_id ELSE i.id END AS target,
                    CASE WHEN i.kind = 'episode' THEN 'season' ELSE 'movie' END AS target_kind
             FROM media_items i
             JOIN media_versions v ON v.item_id = i.id
             JOIN media_parts p ON p.version_id = v.id
             LEFT JOIN marker_analysis a ON a.item_id = i.id AND a.part_id = p.id
             WHERE i.library_id = ? AND i.kind IN ('episode', 'movie')
               AND (i.kind = 'movie' OR i.parent_id IS NOT NULL)
               AND p.missing_since IS NULL AND p.path NOT LIKE 'mblnode://%'
               AND a.item_id IS NULL
             ORDER BY target
             LIMIT ?",
        )
        .bind(library_id.0)
        .bind(limit)
        .fetch_all(&self.db.read)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .map(|r| (ItemId(r.get::<i64, _>("target")), r.get::<String, _>("target_kind")))
            .collect())
    }

    /// Record that `item_id` was analysed with `part_id`.
    pub async fn mark_analyzed(&self, item_id: ItemId, part_id: PartId, now: i64) -> Result<()> {
        sqlx::query(
            "INSERT INTO marker_analysis (item_id, part_id, analyzed_at) VALUES (?, ?, ?)
             ON CONFLICT(item_id) DO UPDATE SET part_id = excluded.part_id, analyzed_at = excluded.analyzed_at",
        )
        .bind(item_id.0)
        .bind(part_id.0)
        .bind(now)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn list_for_item(&self, item_id: ItemId) -> Result<Vec<MarkerRow>> {
        let rows = sqlx::query(
            "SELECT id, item_id, part_id, kind, title, start_ms, end_ms, source, confidence, created_at
             FROM markers WHERE item_id = ? ORDER BY start_ms ASC",
        )
        .bind(item_id.0)
        .fetch_all(&self.db.read)
        .await
        .map_err(db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| MarkerRow {
                id: r.get("id"),
                item_id: ItemId(r.get("item_id")),
                part_id: r.get::<Option<i64>, _>("part_id").map(PartId),
                kind: r.get("kind"),
                title: r.get("title"),
                start_ms: r.get("start_ms"),
                end_ms: r.get("end_ms"),
                source: r.get("source"),
                confidence: r.get("confidence"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert(
        &self,
        item_id: ItemId,
        part_id: Option<PartId>,
        kind: &str,
        title: Option<&str>,
        start_ms: i64,
        end_ms: i64,
        source: &str,
        confidence: f64,
        now: i64,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO markers (item_id, part_id, kind, title, start_ms, end_ms, source, confidence, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(item_id, kind, start_ms) DO UPDATE SET
               part_id = excluded.part_id,
               title = excluded.title,
               end_ms = excluded.end_ms,
               source = excluded.source,
               confidence = excluded.confidence",
        )
        .bind(item_id.0)
        .bind(part_id.map(|p| p.0))
        .bind(kind)
        .bind(title)
        .bind(start_ms)
        .bind(end_ms)
        .bind(source)
        .bind(confidence)
        .bind(now)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn replace_for_item_kind(
        &self,
        item_id: ItemId,
        part_id: Option<PartId>,
        kind: &str,
        title: Option<&str>,
        start_ms: i64,
        end_ms: i64,
        source: &str,
        confidence: f64,
        now: i64,
    ) -> Result<()> {
        sqlx::query("DELETE FROM markers WHERE item_id = ? AND kind = ?")
            .bind(item_id.0)
            .bind(kind)
            .execute(&self.db.write)
            .await
            .map_err(db_err)?;
        self.upsert(item_id, part_id, kind, title, start_ms, end_ms, source, confidence, now).await
    }

    /// Replace the item's ad breaks with `breaks` (`(start_ms, end_ms, confidence)`).
    pub async fn replace_ads(
        &self,
        item_id: ItemId,
        part_id: PartId,
        breaks: &[(i64, i64, f64)],
        now: i64,
    ) -> Result<()> {
        let mut tx = self.db.write.begin().await?;
        sqlx::query("DELETE FROM markers WHERE item_id = ? AND kind = 'ad'")
            .bind(item_id.0)
            .execute(&mut *tx)
            .await?;
        for (start, end, confidence) in breaks {
            sqlx::query(
                "INSERT INTO markers (item_id, part_id, kind, start_ms, end_ms, source, confidence, created_at)
                 VALUES (?, ?, 'ad', ?, ?, 'heuristic', ?, ?)",
            )
            .bind(item_id.0)
            .bind(part_id.0)
            .bind(start)
            .bind(end)
            .bind(confidence)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
