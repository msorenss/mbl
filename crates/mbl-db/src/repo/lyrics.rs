//! Cached online lyrics and track lookup metadata for Karalyr/LRCLIB.

use mbl_core::{ItemId, Result};

use crate::Db;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedLyrics {
    /// `"karalyr"`, `"lrclib"`, or `None` for a negative cache entry (no lyrics found).
    pub provider: Option<String>,
    pub synced: bool,
    pub lyrics: String,
    pub fetched_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LyricsCacheCounts {
    pub cached_tracks: i64,
    pub cache_misses: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackLookupMeta {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_secs: Option<u64>,
    /// How long the video is, when the song is one: it is compared with what is found, and not
    /// asked for, as few videos are as long as the record.
    pub video_secs: Option<u64>,
}

/// Returns the cached online lyrics row for a track, if any.
pub async fn get_cached(db: &Db, item_id: ItemId) -> Result<Option<CachedLyrics>> {
    let row: Option<(Option<String>, i64, String, i64)> = sqlx::query_as(
        "SELECT provider, synced, lyrics, fetched_at FROM lyrics_cache WHERE item_id = ?",
    )
    .bind(item_id.0)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(|(provider, synced, lyrics, fetched_at)| CachedLyrics {
        provider,
        synced: synced != 0,
        lyrics,
        fetched_at,
    }))
}

/// Inserts or replaces cached online lyrics (or a negative cache entry when `provider` is `None`).
pub async fn save_cached(
    db: &Db,
    item_id: ItemId,
    provider: Option<&str>,
    synced: bool,
    lyrics: &str,
    fetched_at: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO lyrics_cache (item_id, provider, synced, lyrics, fetched_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(item_id) DO UPDATE SET
             provider = excluded.provider,
             synced = excluded.synced,
             lyrics = excluded.lyrics,
             fetched_at = excluded.fetched_at",
    )
    .bind(item_id.0)
    .bind(provider)
    .bind(i64::from(synced))
    .bind(lyrics)
    .bind(fetched_at)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// Deletes every cached online lyrics entry, for tracks and online songs.
pub async fn clear_cache(db: &Db) -> Result<()> {
    sqlx::query("DELETE FROM lyrics_cache").execute(&db.write).await?;
    sqlx::query("DELETE FROM online_lyrics_cache").execute(&db.write).await?;
    Ok(())
}

/// Forgets which songs had no lyrics, so a new source is asked about them.
pub async fn forget_misses(db: &Db) -> Result<()> {
    sqlx::query("DELETE FROM lyrics_cache WHERE provider IS NULL").execute(&db.write).await?;
    sqlx::query("DELETE FROM online_lyrics_cache WHERE provider IS NULL")
        .execute(&db.write)
        .await?;
    Ok(())
}

/// Counts positive hits and negative cache entries.
pub async fn cache_counts(db: &Db) -> Result<LyricsCacheCounts> {
    let (cached_tracks, cache_misses): (i64, i64) = sqlx::query_as(
        "SELECT
             COALESCE(SUM(CASE WHEN provider IS NOT NULL THEN 1 ELSE 0 END), 0),
             COALESCE(SUM(CASE WHEN provider IS NULL THEN 1 ELSE 0 END), 0)
         FROM lyrics_cache",
    )
    .fetch_one(&db.read)
    .await?;
    Ok(LyricsCacheCounts { cached_tracks, cache_misses })
}

/// Title, artist, album and length in milliseconds as read from the database.
type LookupRow = (String, Option<String>, Option<String>, Option<i64>);

/// Track title, album, artist and duration for online lyrics lookup (no ACL check).
pub async fn track_lookup_meta(db: &Db, item_id: ItemId) -> Result<Option<TrackLookupMeta>> {
    let row: Option<LookupRow> = sqlx::query_as(
        "SELECT
             t.title,
             CASE
                 WHEN p.kind = 'artist' THEN p.title
                 WHEN gp.kind = 'artist' THEN gp.title
                 ELSE NULL
             END AS artist,
             CASE
                 WHEN p.kind = 'album' THEN p.title
                 ELSE NULL
             END AS album,
             COALESCE(
                 t.duration_ms,
                 (SELECT mp.duration_ms FROM media_versions mv
                  JOIN media_parts mp ON mp.version_id = mv.id
                  WHERE mv.item_id = t.id
                  ORDER BY mp.part_index LIMIT 1)
             ) AS duration_ms
         FROM media_items t
         LEFT JOIN media_items p ON p.id = t.parent_id
         LEFT JOIN media_items gp ON gp.id = p.parent_id
         WHERE t.id = ? AND t.kind = 'track'",
    )
    .bind(item_id.0)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(|(title, artist, album, duration_ms)| TrackLookupMeta {
        title,
        artist,
        album,
        duration_secs: duration_ms.and_then(|ms| u64::try_from(ms / 1000).ok()).filter(|&s| s > 0),
        video_secs: None,
    }))
}

/// The track's lyrics shift in milliseconds (0 when none is set).
pub async fn timing_offset(db: &Db, item_id: ItemId) -> Result<i64> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT offset_ms FROM lyrics_timing WHERE item_id = ?")
            .bind(item_id.0)
            .fetch_optional(&db.read)
            .await?;
    Ok(row.map_or(0, |(ms,)| ms))
}

/// Stores the track's lyrics shift; 0 removes it.
pub async fn set_timing_offset(db: &Db, item_id: ItemId, offset_ms: i64) -> Result<()> {
    if offset_ms == 0 {
        sqlx::query("DELETE FROM lyrics_timing WHERE item_id = ?")
            .bind(item_id.0)
            .execute(&db.write)
            .await?;
    } else {
        sqlx::query(
            "INSERT INTO lyrics_timing (item_id, offset_ms) VALUES (?, ?) \
             ON CONFLICT(item_id) DO UPDATE SET offset_ms = excluded.offset_ms",
        )
        .bind(item_id.0)
        .bind(offset_ms)
        .execute(&db.write)
        .await?;
    }
    Ok(())
}
