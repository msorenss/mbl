//! Rules for pre-transcoded versions (`optimization_rules`) and the versions they make.
use mbl_core::{ItemId, LibraryId, PartId, Result, VersionId};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::Db;

fn db_err(e: sqlx::Error) -> mbl_core::Error {
    e.into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OptimizationRuleRow {
    pub id: i64,
    pub library_id: Option<LibraryId>,
    pub item_id: Option<ItemId>,
    pub profile: String,
    pub night_window_only: bool,
    pub status: String,
    pub version_id: Option<VersionId>,
    pub output_path: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct OptimizationRepo {
    db: Db,
}

impl OptimizationRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn create_rule(
        &self,
        library_id: Option<LibraryId>,
        item_id: Option<ItemId>,
        profile: &str,
        night_window_only: bool,
        now: i64,
    ) -> Result<i64> {
        let res = sqlx::query(
            "INSERT INTO optimization_rules (library_id, item_id, profile, night_window_only, status, created_at, updated_at)
             VALUES (?, ?, ?, ?, 'queued', ?, ?)",
        )
        .bind(library_id.map(|l| l.0))
        .bind(item_id.map(|i| i.0))
        .bind(profile)
        .bind(i64::from(night_window_only))
        .bind(now)
        .bind(now)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(res.last_insert_rowid())
    }

    pub async fn update_rule_completed(
        &self,
        rule_id: i64,
        version_id: VersionId,
        output_path: &str,
        now: i64,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE optimization_rules SET status = 'completed', version_id = ?, output_path = ?, updated_at = ? WHERE id = ?",
        )
        .bind(version_id.0)
        .bind(output_path)
        .bind(now)
        .bind(rule_id)
        .execute(&self.db.write)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn list_for_item(&self, item_id: ItemId) -> Result<Vec<OptimizationRuleRow>> {
        let rows = sqlx::query(
            "SELECT id, library_id, item_id, profile, night_window_only, status, version_id, output_path, created_at, updated_at
             FROM optimization_rules WHERE item_id = ? ORDER BY id DESC",
        )
        .bind(item_id.0)
        .fetch_all(&self.db.read)
        .await
        .map_err(db_err)?;

        Ok(rows
            .into_iter()
            .map(|r| OptimizationRuleRow {
                id: r.get("id"),
                library_id: r.get::<Option<i64>, _>("library_id").map(LibraryId),
                item_id: r.get::<Option<i64>, _>("item_id").map(ItemId),
                profile: r.get("profile"),
                night_window_only: r.get::<i64, _>("night_window_only") != 0,
                status: r.get("status"),
                version_id: r.get::<Option<i64>, _>("version_id").map(VersionId),
                output_path: r.get("output_path"),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            })
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_optimized_version_and_part(
        &self,
        item_id: ItemId,
        profile_name: &str,
        opt_path_str: &str,
        size: i64,
        mtime: i64,
        duration_ms: i64,
        width: i64,
        height: i64,
        bitrate: i64,
        probe_json: &str,
    ) -> Result<(VersionId, PartId)> {
        use crate::repo::media::{
            NewPart, NewStream, VersionSummary, insert_part, insert_version, replace_streams,
        };

        let edition = format!("Optimized ({profile_name})");
        let mut tx = self.db.write.begin().await.map_err(db_err)?;
        let version_id = insert_version(
            &mut tx,
            item_id,
            &VersionSummary {
                edition: Some(&edition),
                container: Some("mp4"),
                bitrate: Some(bitrate),
                width: Some(width),
                height: Some(height),
                video_codec: Some("h264"),
                video_profile: Some("high"),
                bit_depth: Some(8),
                hdr: None,
                audio_codec: Some("aac"),
                audio_channels: Some(2),
            },
        )
        .await?;

        sqlx::query(
            "UPDATE media_versions SET is_optimized = 1, optimized_profile = ? WHERE id = ?",
        )
        .bind(profile_name)
        .bind(version_id.0)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;

        let part_id = insert_part(
            &mut tx,
            &NewPart {
                version_id,
                path: opt_path_str,
                size,
                mtime,
                quick_hash: None,
                duration_ms: Some(duration_ms),
                probe: probe_json,
                chapters: "[]",
                part_index: 0,
            },
        )
        .await?;

        replace_streams(
            &mut tx,
            part_id,
            &[
                NewStream {
                    idx: 0,
                    kind: "video",
                    codec: "h264",
                    profile: Some("High"),
                    language: Some("und"),
                    title: None,
                    is_default: true,
                    is_forced: false,
                    external_path: None,
                    width: Some(width),
                    height: Some(height),
                    bit_depth: Some(8),
                    hdr: None,
                    channels: None,
                    channel_layout: None,
                },
                NewStream {
                    idx: 1,
                    kind: "audio",
                    codec: "aac",
                    profile: Some("LC"),
                    language: Some("eng"),
                    title: Some("Stereo"),
                    is_default: true,
                    is_forced: false,
                    external_path: None,
                    width: None,
                    height: None,
                    bit_depth: None,
                    hdr: None,
                    channels: Some(2),
                    channel_layout: Some("stereo"),
                },
            ],
        )
        .await?;

        tx.commit().await.map_err(db_err)?;
        Ok((version_id, part_id))
    }
}
