//! Database upkeep: statistics, optimize/checkpoint/vacuum, backups, old jobs and media items
//! whose files are gone.

use mbl_core::{LibraryId, Result};
use sqlx::Row;

use crate::Db;

/// Path of the main database file, if it is a file.
pub async fn db_file(db: &Db) -> Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'")
        .fetch_optional(&db.read)
        .await?
        .filter(|f: &String| !f.is_empty()))
}

/// Database size and unused space, in bytes.
pub async fn size(db: &Db) -> Result<(i64, i64)> {
    let pages: i64 = sqlx::query_scalar("PRAGMA page_count").fetch_one(&db.write).await?;
    let free: i64 = sqlx::query_scalar("PRAGMA freelist_count").fetch_one(&db.write).await?;
    let page_size: i64 = sqlx::query_scalar("PRAGMA page_size").fetch_one(&db.write).await?;
    Ok((pages * page_size, free * page_size))
}

/// `PRAGMA optimize`, then fold the write-ahead log back into the database file.
pub async fn optimize(db: &Db) -> Result<()> {
    sqlx::query("PRAGMA optimize").execute(&db.write).await?;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&db.write).await?;
    Ok(())
}

/// Rebuild the file without unused pages.
pub async fn vacuum(db: &Db) -> Result<()> {
    sqlx::query("VACUUM").execute(&db.write).await?;
    Ok(())
}

/// Copy the database to `target` (a consistent snapshot).
pub async fn backup_into(db: &Db, target: &str) -> Result<()> {
    sqlx::query("VACUUM INTO ?").bind(target).execute(&db.write).await?;
    crate::restrict_to_owner(std::path::Path::new(target));
    Ok(())
}

/// Finished or failed jobs last changed before `before` (count, or delete when `apply`).
pub async fn old_jobs(db: &Db, before: i64, apply: bool) -> Result<i64> {
    if apply {
        let done = sqlx::query(
            "DELETE FROM jobs WHERE status IN ('done', 'failed', 'cancelled') AND updated_at < ?",
        )
        .bind(before)
        .execute(&db.write)
        .await?;
        return Ok(done.rows_affected() as i64);
    }
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM jobs WHERE status IN ('done', 'failed', 'cancelled') AND updated_at < ?",
    )
    .bind(before)
    .fetch_one(&db.read)
    .await?)
}

/// A media item whose files are gone.
#[derive(Debug, Clone, PartialEq)]
pub struct GoneItem {
    pub id: i64,
    pub title: String,
    pub library_id: LibraryId,
}

/// Items in `libraries` that have files, all of them missing since before `before`, none of them
/// on a storage node.
pub async fn gone_items(db: &Db, libraries: &[LibraryId], before: i64) -> Result<Vec<GoneItem>> {
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT i.id, i.title, i.library_id FROM media_items i \
         WHERE EXISTS (SELECT 1 FROM media_versions v JOIN media_parts p ON p.version_id = v.id \
                       WHERE v.item_id = i.id) \
           AND NOT EXISTS (SELECT 1 FROM media_versions v JOIN media_parts p ON p.version_id = v.id \
                       WHERE v.item_id = i.id AND (p.missing_since IS NULL OR p.missing_since >= ",
    );
    qb.push_bind(before);
    qb.push(" OR p.path LIKE 'mblnode://%')) AND i.library_id IN (");
    let mut list = qb.separated(", ");
    for lib in libraries {
        list.push_bind(lib.0);
    }
    qb.push(") ORDER BY i.id");
    let rows = qb.build().fetch_all(&db.read).await?;
    Ok(rows
        .into_iter()
        .map(|r| GoneItem {
            id: r.get("id"),
            title: r.get("title"),
            library_id: LibraryId(r.get("library_id")),
        })
        .collect())
}

/// Seasons, shows, albums and artists in `libraries` with nothing left in them (and no files of
/// their own).
pub async fn empty_containers(db: &Db, libraries: &[LibraryId]) -> Result<Vec<GoneItem>> {
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
        "SELECT i.id, i.title, i.library_id FROM media_items i \
         WHERE i.kind IN ('show', 'season', 'artist', 'album') \
           AND NOT EXISTS (SELECT 1 FROM media_items c WHERE c.parent_id = i.id) \
           AND NOT EXISTS (SELECT 1 FROM media_versions v WHERE v.item_id = i.id) \
           AND i.library_id IN (",
    );
    let mut list = qb.separated(", ");
    for lib in libraries {
        list.push_bind(lib.0);
    }
    qb.push(") ORDER BY i.id");
    let rows = qb.build().fetch_all(&db.read).await?;
    Ok(rows
        .into_iter()
        .map(|r| GoneItem {
            id: r.get("id"),
            title: r.get("title"),
            library_id: LibraryId(r.get("library_id")),
        })
        .collect())
}

/// Remove items (and everything that belongs to them).
pub async fn delete_items(db: &Db, ids: &[i64]) -> Result<u64> {
    let mut removed = 0;
    for chunk in ids.chunks(200) {
        let mut qb =
            sqlx::QueryBuilder::<sqlx::Sqlite>::new("DELETE FROM media_items WHERE id IN (");
        let mut list = qb.separated(", ");
        for id in chunk {
            list.push_bind(*id);
        }
        qb.push(")");
        removed += qb.build().execute(&db.write).await?.rows_affected();
    }
    Ok(removed)
}

/// What the cache may keep: media part ids, image hashes in use, and finished download files.
pub async fn cache_references(
    db: &Db,
) -> Result<(
    std::collections::HashSet<i64>,
    std::collections::HashSet<String>,
    std::collections::HashSet<String>,
)> {
    let parts: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM media_parts").fetch_all(&db.read).await?;
    let hashes: Vec<String> = sqlx::query_scalar(
        "SELECT local_hash FROM artwork WHERE local_hash IS NOT NULL
             UNION SELECT photo_hash FROM people WHERE photo_hash IS NOT NULL",
    )
    .fetch_all(&db.read)
    .await?;
    let downloads: Vec<String> =
        sqlx::query_scalar("SELECT file_path FROM downloads WHERE file_path IS NOT NULL")
            .fetch_all(&db.read)
            .await?;
    Ok((parts.into_iter().collect(), hashes.into_iter().collect(), downloads.into_iter().collect()))
}

/// An item and everything under it (seasons, episodes, extras), as `(id, kind)`, the item first.
pub async fn subtree(db: &Db, root: i64) -> Result<Vec<(i64, String)>> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE t(id, kind, depth) AS ( \
             SELECT id, kind, 0 FROM media_items WHERE id = ? \
             UNION ALL \
             SELECT c.id, c.kind, t.depth + 1 FROM media_items c JOIN t ON c.parent_id = t.id) \
         SELECT id, kind FROM t ORDER BY depth, id",
    )
    .bind(root)
    .fetch_all(&db.read)
    .await?)
}

/// The media files of `ids` and the subtitle files stored next to them.
pub async fn item_files(db: &Db, ids: &[i64]) -> Result<(Vec<String>, Vec<String>)> {
    let mut parts = Vec::new();
    let mut sidecars = Vec::new();
    for chunk in ids.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT p.path, s.external_path FROM media_versions v \
             JOIN media_parts p ON p.version_id = v.id \
             LEFT JOIN streams s ON s.part_id = p.id AND s.external_path IS NOT NULL \
             WHERE v.item_id IN (",
        );
        let mut list = qb.separated(", ");
        for id in chunk {
            list.push_bind(*id);
        }
        qb.push(")");
        for row in qb.build().fetch_all(&db.read).await? {
            let path: String = row.get("path");
            if !parts.contains(&path) {
                parts.push(path);
            }
            if let Some(side) = row.get::<Option<String>, _>("external_path")
                && !sidecars.contains(&side)
            {
                sidecars.push(side);
            }
        }
    }
    Ok((parts, sidecars))
}

/// Every media file path of a library.
pub async fn library_part_paths(db: &Db, library: LibraryId) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT p.path FROM media_parts p JOIN media_versions v ON v.id = p.version_id \
         JOIN media_items i ON i.id = v.item_id WHERE i.library_id = ?",
    )
    .bind(library.0)
    .fetch_all(&db.read)
    .await?)
}

/// Remove `parent` and its ancestors while they have no children and no files of their own
/// (a season after its last episode went, then the show). Returns how many went.
pub async fn prune_empty_ancestors(db: &Db, mut parent: Option<i64>) -> Result<u64> {
    let mut removed = 0;
    while let Some(id) = parent {
        let next: Option<Option<i64>> =
            sqlx::query_scalar("SELECT parent_id FROM media_items WHERE id = ?")
                .bind(id)
                .fetch_optional(&db.read)
                .await?;
        let Some(next) = next else { break };
        let deleted = sqlx::query(
            "DELETE FROM media_items WHERE id = ? \
               AND NOT EXISTS (SELECT 1 FROM media_items c WHERE c.parent_id = ?) \
               AND NOT EXISTS (SELECT 1 FROM media_versions v WHERE v.item_id = ?)",
        )
        .bind(id)
        .bind(id)
        .bind(id)
        .execute(&db.write)
        .await?
        .rows_affected();
        if deleted == 0 {
            break;
        }
        removed += deleted;
        parent = next;
    }
    Ok(removed)
}

/// An item's title, kind, library and parent.
pub async fn item_head(db: &Db, id: i64) -> Result<Option<(String, String, i64, Option<i64>)>> {
    Ok(sqlx::query_as("SELECT title, kind, library_id, parent_id FROM media_items WHERE id = ?")
        .bind(id)
        .fetch_optional(&db.read)
        .await?)
}

/// What a download service needs to find an item: its kind, its own and its show's TMDB/TVDB
/// ids, and season and episode numbers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArrIdentity {
    pub kind: String,
    pub tmdb: Option<i64>,
    pub tvdb: Option<i64>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
}

pub async fn arr_identity(db: &Db, id: i64) -> Result<Option<ArrIdentity>> {
    let row = sqlx::query(
        "SELECT i.kind, i.idx, i.parent_idx, i.tmdb_id, i.tvdb_id, p.idx AS p_idx, \
                p.tmdb_id AS p_tmdb, p.tvdb_id AS p_tvdb, g.tmdb_id AS g_tmdb, g.tvdb_id AS g_tvdb \
         FROM media_items i LEFT JOIN media_items p ON p.id = i.parent_id \
         LEFT JOIN media_items g ON g.id = p.parent_id WHERE i.id = ?",
    )
    .bind(id)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(|r| {
        let kind: String = r.get("kind");
        let idx: Option<i64> = r.get("idx");
        let (tmdb, tvdb, season, episode) = match kind.as_str() {
            "season" => (r.get("p_tmdb"), r.get("p_tvdb"), idx, None),
            "episode" => (
                r.get("g_tmdb"),
                r.get("g_tvdb"),
                r.get::<Option<i64>, _>("parent_idx").or(r.get("p_idx")),
                idx,
            ),
            _ => (r.get("tmdb_id"), r.get("tvdb_id"), None, None),
        };
        ArrIdentity { kind, tmdb, tvdb, season, episode }
    }))
}
