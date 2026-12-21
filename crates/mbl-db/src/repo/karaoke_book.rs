//! The karaoke song book (karaoke K7 Y6b): library tracks and videos from sites that can be
//! sung, with what each has, where its notes came from and how it was sung. `karaoke_tracks`
//! holds what a sweep found beside the tracks' files; `online_karaoke_files` where a video's
//! karaoke file came from.

use mbl_core::{ItemId, Result};
use sqlx::{QueryBuilder, Row, Sqlite};

use crate::Db;
use crate::repo::items::ItemFilter;

/// Where a karaoke file came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    /// `usdb`, `upload` or `folder`.
    pub source: String,
    pub usdb_id: Option<i64>,
    /// The file's `#EDITION`, e.g. "SingStar 80s".
    pub edition: Option<String>,
    /// The file's `#CREATOR`.
    pub creator: Option<String>,
}

/// A track's first file, for the sweep.
#[derive(Debug, Clone)]
pub struct TrackFile {
    pub item_id: ItemId,
    pub path: String,
}

/// Every track's first file (part 0 of its first version) that is not missing.
pub async fn track_files(db: &Db) -> Result<Vec<TrackFile>> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT i.id, MIN(p.path) FROM media_items i
         JOIN media_versions v ON v.item_id = i.id
         JOIN media_parts p ON p.version_id = v.id AND p.part_index = 0
         WHERE i.kind = 'track' AND p.missing_since IS NULL
         GROUP BY i.id",
    )
    .fetch_all(&db.read)
    .await?;
    Ok(rows.into_iter().map(|(id, path)| TrackFile { item_id: ItemId(id), path }).collect())
}

/// What the sweep found beside one track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub item_id: ItemId,
    pub ultrastar: bool,
    /// `.lrc` lyrics: 0 none, 1 plain text, 2 timed.
    pub lrc: i64,
    pub edition: Option<String>,
    pub creator: Option<String>,
}

/// Stores what the sweep found. A file MBL saved keeps its source (USDB, an upload) while it
/// is still there; any other is `folder`.
pub async fn save_found(db: &Db, found: &[Found], now_ms: i64) -> Result<()> {
    for chunk in found.chunks(500) {
        let mut tx = db.write.begin().await?;
        for f in chunk {
            sqlx::query(
                "INSERT INTO karaoke_tracks
                   (item_id, ultrastar, lrc, source, usdb_id, edition, creator, checked_at)
                 VALUES (?, ?, ?, CASE WHEN ? = 1 THEN 'folder' END, NULL, ?, ?, ?)
                 ON CONFLICT(item_id) DO UPDATE SET
                   ultrastar = excluded.ultrastar, lrc = excluded.lrc,
                   source = CASE WHEN excluded.ultrastar = 0 THEN NULL
                                 WHEN karaoke_tracks.source IN ('usdb', 'upload')
                                   THEN karaoke_tracks.source
                                 ELSE 'folder' END,
                   usdb_id = CASE WHEN excluded.ultrastar = 0 THEN NULL
                                  ELSE karaoke_tracks.usdb_id END,
                   edition = excluded.edition, creator = excluded.creator,
                   checked_at = excluded.checked_at",
            )
            .bind(f.item_id.0)
            .bind(i64::from(f.ultrastar))
            .bind(f.lrc)
            .bind(i64::from(f.ultrastar))
            .bind(&f.edition)
            .bind(&f.creator)
            .bind(now_ms)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// A karaoke file was just saved beside the track.
pub async fn save_track_origin(db: &Db, item: ItemId, origin: &Origin, now_ms: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO karaoke_tracks
           (item_id, ultrastar, lrc, source, usdb_id, edition, creator, checked_at)
         VALUES (?, 1, 0, ?, ?, ?, ?, ?)
         ON CONFLICT(item_id) DO UPDATE SET ultrastar = 1, source = excluded.source,
           usdb_id = excluded.usdb_id, edition = excluded.edition, creator = excluded.creator,
           checked_at = excluded.checked_at",
    )
    .bind(item.0)
    .bind(&origin.source)
    .bind(origin.usdb_id)
    .bind(&origin.edition)
    .bind(&origin.creator)
    .bind(now_ms)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// A karaoke file was just saved for the video `key` (which must be in `online_songs`).
pub async fn save_video_origin(db: &Db, key: &str, origin: &Origin, now_ms: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO online_karaoke_files (song_key, source, usdb_id, edition, creator, saved_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(song_key) DO UPDATE SET source = excluded.source,
           usdb_id = excluded.usdb_id, edition = excluded.edition, creator = excluded.creator,
           saved_at = excluded.saved_at",
    )
    .bind(key)
    .bind(&origin.source)
    .bind(origin.usdb_id)
    .bind(&origin.edition)
    .bind(&origin.creator)
    .bind(now_ms)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// `(source, usdb_id, edition, creator)`.
type OriginRow = (String, Option<i64>, Option<String>, Option<String>);

/// Where the video's karaoke file came from, if MBL saved one.
pub async fn video_origin(db: &Db, key: &str) -> Result<Option<Origin>> {
    let row: Option<OriginRow> = sqlx::query_as(
        "SELECT source, usdb_id, edition, creator FROM online_karaoke_files WHERE song_key = ?",
    )
    .bind(key)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(|(source, usdb_id, edition, creator)| Origin { source, usdb_id, edition, creator }))
}

/// How a song was sung: from the kept best scores (the top ten per song).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sung {
    /// Scores kept for the song (at most ten).
    pub scores: i64,
    pub best: Option<i64>,
    pub last_ms: Option<i64>,
}

/// A library track the song book lists.
#[derive(Debug, Clone)]
pub struct BookTrack {
    pub item_id: ItemId,
    pub title: String,
    pub album: Option<String>,
    pub artist: Option<String>,
    pub duration_ms: Option<i64>,
    /// Where its UltraStar file came from; `None` without one.
    pub origin: Option<Origin>,
    /// `.lrc` lyrics: 0 none, 1 plain text, 2 timed.
    pub lrc: i64,
    /// The online lyrics provider (`karalyr`, `lrclib`) when lyrics are cached for it.
    pub provider: Option<String>,
    pub synced: bool,
    pub sung: Sung,
}

fn origin_from(row: &sqlx::sqlite::SqliteRow) -> Option<Origin> {
    row.get::<Option<String>, _>("source").map(|source| Origin {
        source,
        usdb_id: row.get("usdb_id"),
        edition: row.get("edition"),
        creator: row.get("creator"),
    })
}

fn sung_from(row: &sqlx::sqlite::SqliteRow) -> Sung {
    Sung { scores: row.get("scores"), best: row.get("best"), last_ms: row.get("last_sung") }
}

/// Tracks the caller may see that have an UltraStar file, `.lrc` lyrics, cached online lyrics
/// or a karaoke score, and the tracks in `also` (those whose voice is separated).
pub async fn tracks(db: &Db, filter: &ItemFilter, also: &[ItemId]) -> Result<Vec<BookTrack>> {
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT i.id, i.title, al.title AS album, ar.title AS artist, i.duration_ms,
                CASE WHEN kt.ultrastar = 1 THEN COALESCE(kt.source, 'folder') END AS source,
                kt.usdb_id, kt.edition, kt.creator, COALESCE(kt.lrc, 0) AS lrc,
                lc.provider, COALESCE(lc.synced, 0) AS synced,
                (SELECT COUNT(*) FROM karaoke_scores s WHERE s.item_id = i.id) AS scores,
                (SELECT MAX(score) FROM karaoke_scores s WHERE s.item_id = i.id) AS best,
                (SELECT MAX(sung_at) FROM karaoke_scores s WHERE s.item_id = i.id) AS last_sung
         FROM media_items i
         LEFT JOIN media_items al ON al.id = i.parent_id
         LEFT JOIN media_items ar ON ar.id = al.parent_id
         LEFT JOIN karaoke_tracks kt ON kt.item_id = i.id
         LEFT JOIN lyrics_cache lc ON lc.item_id = i.id
         WHERE i.kind = 'track'
           AND (kt.ultrastar = 1 OR kt.lrc > 0 OR lc.provider IS NOT NULL
                OR EXISTS (SELECT 1 FROM karaoke_scores s WHERE s.item_id = i.id)
                OR i.id IN (",
    );
    let mut ids = qb.separated(", ");
    ids.push_bind(-1_i64);
    for id in also {
        ids.push_bind(id.0);
    }
    qb.push("))");
    filter.push_acl(&mut qb);
    let rows = qb.build().fetch_all(&db.read).await?;
    Ok(rows
        .iter()
        .map(|row| BookTrack {
            item_id: ItemId(row.get("id")),
            title: row.get("title"),
            album: row.get("album"),
            artist: row.get("artist"),
            duration_ms: row.get("duration_ms"),
            origin: origin_from(row),
            lrc: row.get("lrc"),
            provider: row.get("provider"),
            synced: row.get::<i64, _>("synced") != 0,
            sung: sung_from(row),
        })
        .collect())
}

/// A video from a site the song book may list (the caller checks its files).
#[derive(Debug, Clone)]
pub struct BookVideo {
    pub key: String,
    pub title: String,
    pub artist: Option<String>,
    pub duration_ms: Option<i64>,
    /// Where MBL's karaoke file for it came from (the caller checks the file is there).
    pub origin: Option<Origin>,
    pub provider: Option<String>,
    pub synced: bool,
    pub sung: Sung,
    pub played_ms: i64,
}

/// Every video someone played, with its cached lyrics, karaoke file and scores.
pub async fn videos(db: &Db) -> Result<Vec<BookVideo>> {
    let rows = sqlx::query(
        "SELECT o.key, o.title, o.artist, o.duration_ms, o.updated_at, lc.provider,
                COALESCE(lc.synced, 0) AS synced,
                f.source, f.usdb_id, f.edition, f.creator,
                (SELECT COUNT(*) FROM online_karaoke_scores s WHERE s.song_key = o.key) AS scores,
                (SELECT MAX(score) FROM online_karaoke_scores s WHERE s.song_key = o.key) AS best,
                (SELECT MAX(sung_at) FROM online_karaoke_scores s WHERE s.song_key = o.key) AS last_sung
         FROM online_songs o
         LEFT JOIN online_lyrics_cache lc ON lc.song_key = o.key
         LEFT JOIN online_karaoke_files f ON f.song_key = o.key",
    )
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .iter()
        .map(|row| BookVideo {
            key: row.get("key"),
            title: row.get("title"),
            artist: row.get("artist"),
            duration_ms: row.get("duration_ms"),
            origin: origin_from(row),
            provider: row.get("provider"),
            synced: row.get::<i64, _>("synced") != 0,
            sung: sung_from(row),
            played_ms: row.get("updated_at"),
        })
        .collect())
}

/// A library track named `artist` – `title` (case does not matter) that the caller may see,
/// with where its karaoke file came from (USDB's lists, Y6e).
pub async fn track_named(
    db: &Db,
    filter: &ItemFilter,
    artist: &str,
    title: &str,
) -> Result<Option<(ItemId, Option<Origin>)>> {
    let mut qb: QueryBuilder<Sqlite> = QueryBuilder::new(
        "SELECT i.id,
                CASE WHEN kt.ultrastar = 1 THEN COALESCE(kt.source, 'folder') END AS source,
                kt.usdb_id, kt.edition, kt.creator
         FROM media_items i
         JOIN media_items al ON al.id = i.parent_id
         JOIN media_items ar ON ar.id = al.parent_id
         LEFT JOIN karaoke_tracks kt ON kt.item_id = i.id
         WHERE i.kind = 'track' AND lower(i.title) = lower(",
    );
    qb.push_bind(title.trim());
    qb.push(") AND lower(ar.title) = lower(");
    qb.push_bind(artist.trim());
    qb.push(")");
    filter.push_acl(&mut qb);
    qb.push(" ORDER BY kt.ultrastar DESC LIMIT 1");
    let row = qb.build().fetch_optional(&db.read).await?;
    Ok(row.map(|row| (ItemId(row.get("id")), origin_from(&row))))
}

/// The video whose karaoke file MBL took from USDB song `usdb_id`, if one is.
pub async fn video_with_usdb(db: &Db, usdb_id: i64) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT song_key FROM online_karaoke_files WHERE source = 'usdb' AND usdb_id = ?
         ORDER BY saved_at DESC LIMIT 1",
    )
    .bind(usdb_id)
    .fetch_optional(&db.read)
    .await?)
}
