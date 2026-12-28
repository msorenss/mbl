//! What is needed to recognise a track, film or episode on another server (`media_items`,
//! `media_versions`, `media_parts`). Read all at once: thousands are looked up at a time.

use mbl_core::{ItemId, PartId, Result, VersionId};

use crate::Db;

/// A track, film or episode, with its parent (album, season) and that one's parent (artist,
/// show).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MatchItem {
    pub id: ItemId,
    pub kind: String,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i64>,
    /// An episode's number.
    pub idx: Option<i64>,
    /// An episode's season.
    pub season: Option<i64>,
    pub duration_ms: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub musicbrainz_id: Option<String>,
    /// The album of a track.
    pub parent_title: Option<String>,
    pub parent_musicbrainz_id: Option<String>,
    /// The artist of a track, the show of an episode.
    pub top_title: Option<String>,
    pub top_original_title: Option<String>,
    /// What the show's folder is called, when its metadata has another title.
    pub top_scan_name: Option<String>,
    pub top_year: Option<i64>,
    pub top_tmdb_id: Option<i64>,
    pub top_tvdb_id: Option<i64>,
    pub top_imdb_id: Option<String>,
    pub top_musicbrainz_id: Option<String>,
}

/// A file of an item. One that holds several episodes comes once for each.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MatchFile {
    pub item_id: ItemId,
    pub id: PartId,
    pub version_id: VersionId,
    pub size: i64,
    pub quick_hash: Option<Vec<u8>>,
    pub duration_ms: Option<i64>,
    pub missing: bool,
}

/// JSON for `json_each`, or `None` for the whole library.
fn ids(items: Option<&[ItemId]>) -> Option<String> {
    let items = items?;
    let ids: Vec<String> = items.iter().map(ToString::to_string).collect();
    Some(format!("[{}]", ids.join(",")))
}

/// Tracks, films and episodes: those in `items`, or all.
pub async fn items(db: &Db, items: Option<&[ItemId]>) -> Result<Vec<MatchItem>> {
    let ids = ids(items);
    let only = if ids.is_some() { "AND i.id IN (SELECT value FROM json_each(?))" } else { "" };
    let sql = format!(
        "SELECT i.id, i.kind, i.title, i.original_title, i.year, i.idx,
                CASE i.kind WHEN 'episode' THEN COALESCE(i.parent_idx, p.idx) END AS season,
                i.duration_ms, i.tmdb_id, i.tvdb_id, i.imdb_id, i.musicbrainz_id,
                p.title AS parent_title, p.musicbrainz_id AS parent_musicbrainz_id,
                t.title AS top_title, t.original_title AS top_original_title,
                t.scan_name AS top_scan_name, t.year AS top_year, t.tmdb_id AS top_tmdb_id,
                t.tvdb_id AS top_tvdb_id, t.imdb_id AS top_imdb_id,
                t.musicbrainz_id AS top_musicbrainz_id
         FROM media_items i
         LEFT JOIN media_items p ON p.id = i.parent_id
         LEFT JOIN media_items t ON t.id = p.parent_id
         WHERE i.kind IN ('track', 'movie', 'episode') {only}
         ORDER BY i.id"
    );
    let mut query = sqlx::query_as(sqlx::AssertSqlSafe(sql));
    if let Some(ids) = ids {
        query = query.bind(ids);
    }
    Ok(query.fetch_all(&db.read).await?)
}

/// The files of those items, without the versions MBL made itself, in playing order.
pub async fn files(db: &Db, items: Option<&[ItemId]>) -> Result<Vec<MatchFile>> {
    let ids = ids(items);
    let only = if ids.is_some() { "AND o.item_id IN (SELECT value FROM json_each(?))" } else { "" };
    let sql = format!(
        "SELECT o.item_id, f.id, f.version_id, f.size, f.quick_hash, f.duration_ms,
                f.missing_since IS NOT NULL AS missing
         FROM (SELECT item_id, id AS version_id FROM media_versions
               UNION SELECT item_id, version_id FROM item_versions) o
         JOIN media_versions v ON v.id = o.version_id AND v.is_optimized = 0
         JOIN media_parts f ON f.version_id = o.version_id
         JOIN media_items i ON i.id = o.item_id AND i.kind IN ('track', 'movie', 'episode')
         WHERE 1 = 1 {only}
         ORDER BY o.item_id, f.version_id, f.part_index, f.id"
    );
    let mut query = sqlx::query_as(sqlx::AssertSqlSafe(sql));
    if let Some(ids) = ids {
        query = query.bind(ids);
    }
    Ok(query.fetch_all(&db.read).await?)
}
