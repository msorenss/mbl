//! Seek-preview sheets per part (`trickplay`).
use mbl_core::{PartId, Result};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::Db;

fn db_err(e: sqlx::Error) -> mbl_core::Error {
    e.into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrickplayRow {
    pub part_id: PartId,
    pub interval_ms: i64,
    pub tile_width: i64,
    pub tile_height: i64,
    pub columns: i64,
    pub rows: i64,
    pub frame_count: i64,
    pub sprite_count: i64,
    pub manifest_json: String,
    pub generated_ms: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct TrickplayRepo {
    db: Db,
}

impl TrickplayRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn get_for_part(&self, part_id: PartId) -> Result<Option<TrickplayRow>> {
        let row = sqlx::query(
            "SELECT part_id, interval_ms, tile_width, tile_height, columns, rows,
                    frame_count, sprite_count, manifest_json, generated_ms, created_at
             FROM trickplay WHERE part_id = ?",
        )
        .bind(part_id.0)
        .fetch_optional(&self.db.read)
        .await
        .map_err(db_err)?;

        Ok(row.map(|r| TrickplayRow {
            part_id: PartId(r.get("part_id")),
            interval_ms: r.get("interval_ms"),
            tile_width: r.get("tile_width"),
            tile_height: r.get("tile_height"),
            columns: r.get("columns"),
            rows: r.get("rows"),
            frame_count: r.get("frame_count"),
            sprite_count: r.get("sprite_count"),
            manifest_json: r.get("manifest_json"),
            generated_ms: r.get("generated_ms"),
            created_at: r.get("created_at"),
        }))
    }

    pub async fn upsert(&self, row: &TrickplayRow) -> Result<()> {
        sqlx::query(
            "INSERT INTO trickplay (
                part_id, interval_ms, tile_width, tile_height, columns, rows,
                frame_count, sprite_count, manifest_json, generated_ms, created_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(part_id) DO UPDATE SET
                interval_ms = excluded.interval_ms,
                tile_width = excluded.tile_width,
                tile_height = excluded.tile_height,
                columns = excluded.columns,
                rows = excluded.rows,
                frame_count = excluded.frame_count,
                sprite_count = excluded.sprite_count,
                manifest_json = excluded.manifest_json,
                generated_ms = excluded.generated_ms,
                created_at = excluded.created_at",
        )
        .bind(row.part_id.0)
        .bind(row.interval_ms)
        .bind(row.tile_width)
        .bind(row.tile_height)
        .bind(row.columns)
        .bind(row.rows)
        .bind(row.frame_count)
        .bind(row.sprite_count)
        .bind(&row.manifest_json)
        .bind(row.generated_ms)
        .bind(row.created_at)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}
