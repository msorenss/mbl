//! Scene descriptions and embeddings for scene search (`scene_embeddings`).
use mbl_core::{ItemId, PartId, Result};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::Db;

fn db_err(e: sqlx::Error) -> mbl_core::Error {
    e.into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SceneEmbeddingRow {
    pub id: i64,
    pub item_id: ItemId,
    pub part_id: Option<PartId>,
    pub timestamp_ms: i64,
    pub tags: Vec<String>,
    pub caption: String,
    pub embedding: Vec<f32>,
    pub backend: String,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct SceneEmbeddingsRepo {
    db: Db,
}

impl SceneEmbeddingsRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Movies and episodes in `library_id` with a local file and no indexed scenes yet.
    pub async fn items_without_scenes(
        &self,
        library_id: mbl_core::LibraryId,
        limit: i64,
    ) -> Result<Vec<ItemId>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT DISTINCT i.id FROM media_items i
             JOIN media_versions v ON v.item_id = i.id
             JOIN media_parts p ON p.version_id = v.id
             WHERE i.library_id = ? AND i.kind IN ('episode', 'movie')
               AND p.missing_since IS NULL AND p.path NOT LIKE 'mblnode://%'
               AND NOT EXISTS (SELECT 1 FROM scene_embeddings s WHERE s.item_id = i.id)
             ORDER BY i.id
             LIMIT ?",
        )
        .bind(library_id.0)
        .bind(limit)
        .fetch_all(&self.db.read)
        .await
        .map_err(db_err)?;
        Ok(ids.into_iter().map(ItemId).collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert(
        &self,
        item_id: ItemId,
        part_id: Option<PartId>,
        timestamp_ms: i64,
        tags: &[String],
        caption: &str,
        embedding: &[f32],
        backend: &str,
        now: i64,
    ) -> Result<()> {
        let tags_json = serde_json::to_string(tags).unwrap_or_else(|_| "[]".into());
        let emb_json = serde_json::to_string(embedding).unwrap_or_else(|_| "[]".into());
        sqlx::query(
            "INSERT INTO scene_embeddings (item_id, part_id, timestamp_ms, tags, caption, embedding_json, backend, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(item_id, timestamp_ms) DO UPDATE SET
                part_id = excluded.part_id,
                tags = excluded.tags,
                caption = excluded.caption,
                embedding_json = excluded.embedding_json,
                backend = excluded.backend,
                created_at = excluded.created_at",
        )
        .bind(item_id.0)
        .bind(part_id.map(|p| p.0))
        .bind(timestamp_ms)
        .bind(tags_json)
        .bind(caption)
        .bind(emb_json)
        .bind(backend)
        .bind(now)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn list_for_item(&self, item_id: ItemId) -> Result<Vec<SceneEmbeddingRow>> {
        let rows = sqlx::query(
            "SELECT id, item_id, part_id, timestamp_ms, tags, caption, embedding_json, backend, created_at
             FROM scene_embeddings WHERE item_id = ? ORDER BY timestamp_ms ASC",
        )
        .bind(item_id.0)
        .fetch_all(&self.db.read)
        .await
        .map_err(db_err)?;

        Ok(rows.into_iter().map(parse_scene_row).collect())
    }

    pub async fn list_all(&self) -> Result<Vec<SceneEmbeddingRow>> {
        let rows = sqlx::query(
            "SELECT id, item_id, part_id, timestamp_ms, tags, caption, embedding_json, backend, created_at
             FROM scene_embeddings ORDER BY item_id ASC, timestamp_ms ASC",
        )
        .fetch_all(&self.db.read)
        .await
        .map_err(db_err)?;

        Ok(rows.into_iter().map(parse_scene_row).collect())
    }
}

fn parse_scene_row(r: sqlx::sqlite::SqliteRow) -> SceneEmbeddingRow {
    let tags_str: String = r.get("tags");
    let emb_str: String = r.get("embedding_json");
    SceneEmbeddingRow {
        id: r.get("id"),
        item_id: ItemId(r.get("item_id")),
        part_id: r.get::<Option<i64>, _>("part_id").map(PartId),
        timestamp_ms: r.get("timestamp_ms"),
        tags: serde_json::from_str(&tags_str).unwrap_or_default(),
        caption: r.get("caption"),
        embedding: serde_json::from_str(&emb_str).unwrap_or_default(),
        backend: r.get("backend"),
        created_at: r.get("created_at"),
    }
}
