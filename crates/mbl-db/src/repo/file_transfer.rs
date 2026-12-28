//! What MBL has made or fetched for songs and films, listed for an export to another server.

use mbl_core::{ItemId, PartId, Result};

use crate::Db;

/// A song's fetched lyrics and the shift set for them; one of the two may be missing.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct LyricsRow {
    pub item_id: Option<i64>,
    pub song_key: Option<String>,
    pub provider: Option<String>,
    pub lyrics: Option<String>,
    pub offset_ms: Option<i64>,
    pub transpose: Option<i32>,
    /// `admin`, `auto` or `none`, for an online song.
    pub source: Option<String>,
    pub version_of: Option<String>,
}

/// Lyrics found online and shifts, for tracks and online songs. Remembered misses are not there.
pub async fn lyrics(db: &Db) -> Result<Vec<LyricsRow>> {
    Ok(sqlx::query_as(
        "SELECT i.id AS item_id, NULL AS song_key, c.provider, c.lyrics, t.offset_ms,
                NULL AS transpose, NULL AS source, NULL AS version_of
         FROM media_items i
         LEFT JOIN lyrics_cache c ON c.item_id = i.id AND c.provider IS NOT NULL
         LEFT JOIN lyrics_timing t ON t.item_id = i.id
         WHERE c.item_id IS NOT NULL OR t.item_id IS NOT NULL
         UNION ALL
         SELECT NULL, s.key, c.provider, c.lyrics, t.offset_ms, t.transpose, t.source, s.version_of
         FROM online_songs s
         LEFT JOIN online_lyrics_cache c ON c.song_key = s.key AND c.provider IS NOT NULL
         LEFT JOIN online_lyrics_timing t ON t.song_key = s.key AND t.source <> 'none'
         WHERE c.song_key IS NOT NULL OR t.song_key IS NOT NULL",
    )
    .fetch_all(&db.read)
    .await?)
}

/// How many songs have lyrics or a shift, and how many characters the lyrics are.
pub async fn lyrics_size(db: &Db) -> Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM (SELECT item_id FROM lyrics_cache WHERE provider IS NOT NULL
                                       UNION SELECT item_id FROM lyrics_timing))
              + (SELECT COUNT(*) FROM (SELECT song_key FROM online_lyrics_cache
                                       WHERE provider IS NOT NULL
                                       UNION SELECT song_key FROM online_lyrics_timing
                                       WHERE source <> 'none')),
                (SELECT COALESCE(SUM(LENGTH(lyrics)), 0) FROM lyrics_cache
                 WHERE provider IS NOT NULL)
              + (SELECT COALESCE(SUM(LENGTH(lyrics)), 0) FROM online_lyrics_cache
                 WHERE provider IS NOT NULL)",
    )
    .fetch_one(&db.read)
    .await?)
}

/// A song with a karaoke file on disk.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct KaraokeRow {
    pub item_id: Option<i64>,
    pub song_key: Option<String>,
    /// The track's own file, which the karaoke file belongs to.
    pub path: Option<String>,
    pub usdb_id: Option<i64>,
}

pub async fn karaoke(db: &Db) -> Result<Vec<KaraokeRow>> {
    Ok(sqlx::query_as(
        "SELECT k.item_id, NULL AS song_key, MIN(p.path) AS path, k.usdb_id
         FROM karaoke_tracks k
         JOIN media_versions v ON v.item_id = k.item_id
         JOIN media_parts p ON p.version_id = v.id AND p.part_index = 0
         WHERE k.ultrastar = 1 AND p.missing_since IS NULL
         GROUP BY k.item_id
         UNION ALL
         SELECT NULL, song_key, NULL, usdb_id FROM online_karaoke_files",
    )
    .fetch_all(&db.read)
    .await?)
}

/// A subtitle file beside a film or episode.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SubtitleRow {
    pub item_id: i64,
    pub part_id: i64,
    pub language: Option<String>,
    pub title: Option<String>,
    pub path: String,
}

pub async fn subtitles(db: &Db) -> Result<Vec<SubtitleRow>> {
    Ok(sqlx::query_as(
        "SELECT v.item_id, s.part_id, s.language, s.title, s.external_path AS path
         FROM streams s
         JOIN media_parts p ON p.id = s.part_id
         JOIN media_versions v ON v.id = p.version_id
         JOIN media_items i ON i.id = v.item_id
         WHERE s.kind = 'subtitle' AND LOWER(s.external_path) LIKE '%.srt'
           AND p.missing_since IS NULL AND i.kind IN ('movie', 'episode')
         ORDER BY v.item_id, s.part_id, s.idx",
    )
    .fetch_all(&db.read)
    .await?)
}

/// The languages (and whether for the hard of hearing) a file has subtitle files in.
pub async fn subtitle_languages(db: &Db, part: PartId) -> Result<Vec<(Option<String>, bool)>> {
    Ok(sqlx::query_as(
        "SELECT language, COALESCE(title, '') = 'SDH' FROM streams
         WHERE part_id = ? AND kind = 'subtitle' AND external_path IS NOT NULL",
    )
    .bind(part.0)
    .fetch_all(&db.read)
    .await?)
}

/// Whether the track has fetched lyrics or a shift.
pub async fn has_lyrics(db: &Db, item: ItemId) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM lyrics_cache WHERE item_id = ?1 AND provider IS NOT NULL)
             OR EXISTS (SELECT 1 FROM lyrics_timing WHERE item_id = ?1)",
    )
    .bind(item.0)
    .fetch_one(&db.read)
    .await?)
}

/// The same for an online song.
pub async fn has_online_lyrics(db: &Db, key: &str) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM online_lyrics_cache
                        WHERE song_key = ?1 AND provider IS NOT NULL)
             OR EXISTS (SELECT 1 FROM online_lyrics_timing
                        WHERE song_key = ?1 AND source <> 'none')",
    )
    .bind(key)
    .fetch_one(&db.read)
    .await?)
}
