use mbl_core::{LibraryId, LibraryKind, Result};
use serde::Serialize;

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Library {
    pub id: LibraryId,
    pub name: String,
    pub kind: LibraryKind,
    pub created_at: i64,
    pub paths: Vec<String>,
    pub last_scanned_at: Option<i64>,
    /// How the library uses local NFO files (`libraries.settings.nfoMode`).
    pub nfo_mode: super::metadata::NfoMode,
    /// Anime metadata from AniList for this library (`libraries.settings.animeMetadata`).
    pub anime_metadata: bool,
    /// Series data from TVmaze for this library (`libraries.settings.tvmazeMetadata`).
    pub tvmaze_metadata: bool,
}

/// A setting that is off until someone turns it on.
fn is_on(settings: &str, name: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(settings)
        .ok()
        .and_then(|v| v.get(name)?.as_bool())
        .unwrap_or(false)
}

fn nfo_mode_of(settings: &str) -> super::metadata::NfoMode {
    serde_json::from_str::<serde_json::Value>(settings)
        .ok()
        .and_then(|v| serde_json::from_value(v.get("nfoMode")?.clone()).ok())
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct LibrariesRepo {
    db: Db,
}

impl LibrariesRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn is_dvr(&self, id: LibraryId) -> Result<bool> {
        super::dvr::is_library(&self.db, id).await
    }

    pub async fn insert(
        &self,
        name: &str,
        kind: LibraryKind,
        paths: &[String],
        now: i64,
    ) -> Result<LibraryId> {
        let mut tx = self.db.write.begin().await?;
        let id = sqlx::query_scalar!(
            r#"INSERT INTO libraries (name, kind, created_at) VALUES (?, ?, ?)
               RETURNING id AS "id!: LibraryId""#,
            name,
            kind,
            now
        )
        .fetch_one(&mut *tx)
        .await?;
        for path in paths {
            sqlx::query!("INSERT INTO library_paths (library_id, path) VALUES (?, ?)", id, path)
                .execute(&mut *tx)
                .await
                .map_err(|e| crate::map_unique(e, "path is already used by a library"))?;
        }
        tx.commit().await?;
        Ok(id)
    }

    pub async fn list(&self) -> Result<Vec<Library>> {
        let rows = sqlx::query!(
            r#"SELECT id AS "id: LibraryId", name, kind AS "kind: LibraryKind", created_at
               FROM libraries ORDER BY name COLLATE NOCASE, id"#
        )
        .fetch_all(&self.db.read)
        .await?;
        let paths = self.all_paths().await?;
        let modes: std::collections::HashMap<LibraryId, String> =
            sqlx::query_as::<_, (LibraryId, String)>("SELECT id, settings FROM libraries")
                .fetch_all(&self.db.read)
                .await?
                .into_iter()
                .collect();
        let last_scans: std::collections::HashMap<LibraryId, Option<i64>> =
            sqlx::query_as::<_, (LibraryId, Option<i64>)>(
                "SELECT library_id, MAX(last_scan_at) FROM library_paths GROUP BY library_id",
            )
            .fetch_all(&self.db.read)
            .await?
            .into_iter()
            .collect();
        Ok(rows
            .into_iter()
            .map(|r| {
                let last_scanned_at = last_scans.get(&r.id).copied().flatten();
                Library {
                    paths: paths
                        .iter()
                        .filter(|(lib, _)| *lib == r.id)
                        .map(|(_, p)| p.clone())
                        .collect(),
                    id: r.id,
                    name: r.name,
                    kind: r.kind,
                    created_at: r.created_at,
                    last_scanned_at,
                    nfo_mode: modes.get(&r.id).map(|m| nfo_mode_of(m)).unwrap_or_default(),
                    anime_metadata: modes.get(&r.id).is_some_and(|m| is_on(m, "animeMetadata")),
                    tvmaze_metadata: modes.get(&r.id).is_some_and(|m| is_on(m, "tvmazeMetadata")),
                }
            })
            .collect())
    }

    pub async fn get(&self, id: LibraryId) -> Result<Option<Library>> {
        let Some(r) = sqlx::query!(
            r#"SELECT id AS "id: LibraryId", name, kind AS "kind: LibraryKind", created_at
               FROM libraries WHERE id = ?"#,
            id
        )
        .fetch_optional(&self.db.read)
        .await?
        else {
            return Ok(None);
        };
        let paths = sqlx::query_scalar!(
            "SELECT path FROM library_paths WHERE library_id = ? ORDER BY path",
            id
        )
        .fetch_all(&self.db.read)
        .await?;
        let last_scanned_at: Option<i64> =
            sqlx::query_scalar("SELECT MAX(last_scan_at) FROM library_paths WHERE library_id = ?")
                .bind(id)
                .fetch_one(&self.db.read)
                .await
                .ok()
                .flatten();
        let settings: String = sqlx::query_scalar("SELECT settings FROM libraries WHERE id = ?")
            .bind(id)
            .fetch_one(&self.db.read)
            .await?;
        Ok(Some(Library {
            id: r.id,
            name: r.name,
            kind: r.kind,
            created_at: r.created_at,
            paths,
            last_scanned_at,
            nfo_mode: nfo_mode_of(&settings),
            anime_metadata: is_on(&settings, "animeMetadata"),
            tvmaze_metadata: is_on(&settings, "tvmazeMetadata"),
        }))
    }

    /// Every configured root as `(library, path)`.
    pub async fn all_paths(&self) -> Result<Vec<(LibraryId, String)>> {
        let rows = sqlx::query!(
            r#"SELECT library_id AS "library_id: LibraryId", path FROM library_paths ORDER BY path"#
        )
        .fetch_all(&self.db.read)
        .await?;
        Ok(rows.into_iter().map(|r| (r.library_id, r.path)).collect())
    }

    /// Sets the library's NFO mode, keeping its other settings.
    pub async fn set_nfo_mode(&self, id: LibraryId, mode: super::metadata::NfoMode) -> Result<()> {
        sqlx::query(
            "UPDATE libraries SET settings = json_set(settings, '$.nfoMode', ?) WHERE id = ?",
        )
        .bind(serde_json::to_value(mode).ok().and_then(|v| v.as_str().map(str::to_owned)))
        .bind(id)
        .execute(&self.db.write)
        .await?;
        Ok(())
    }

    pub async fn set_anime_metadata(&self, id: LibraryId, on: bool) -> Result<()> {
        sqlx::query(
            "UPDATE libraries SET settings = json_set(settings, '$.animeMetadata', json(?)) WHERE id = ?",
        )
        .bind(if on { "true" } else { "false" })
        .bind(id)
        .execute(&self.db.write)
        .await?;
        Ok(())
    }

    pub async fn set_tvmaze_metadata(&self, id: LibraryId, on: bool) -> Result<()> {
        sqlx::query(
            "UPDATE libraries SET settings = json_set(settings, '$.tvmazeMetadata', json(?)) WHERE id = ?",
        )
        .bind(if on { "true" } else { "false" })
        .bind(id)
        .execute(&self.db.write)
        .await?;
        Ok(())
    }

    pub async fn update_name(&self, id: LibraryId, name: &str) -> Result<bool> {
        let res = sqlx::query!("UPDATE libraries SET name = ? WHERE id = ?", name, id)
            .execute(&self.db.write)
            .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Replace the set of roots. Roots that remain keep their row (and `last_scan_at`).
    pub async fn replace_paths(&self, id: LibraryId, paths: &[String]) -> Result<()> {
        let mut tx = self.db.write.begin().await?;
        let existing =
            sqlx::query_scalar!("SELECT path FROM library_paths WHERE library_id = ?", id)
                .fetch_all(&mut *tx)
                .await?;
        for old in existing.iter().filter(|p| !paths.contains(p)) {
            sqlx::query!("DELETE FROM library_paths WHERE library_id = ? AND path = ?", id, old)
                .execute(&mut *tx)
                .await?;
        }
        for new in paths.iter().filter(|p| !existing.contains(p)) {
            sqlx::query!("INSERT INTO library_paths (library_id, path) VALUES (?, ?)", id, new)
                .execute(&mut *tx)
                .await
                .map_err(|e| crate::map_unique(e, "path is already used by a library"))?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn delete(&self, id: LibraryId) -> Result<bool> {
        let res =
            sqlx::query!("DELETE FROM libraries WHERE id = ?", id).execute(&self.db.write).await?;
        Ok(res.rows_affected() > 0)
    }
}
