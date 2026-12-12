//! Stored sonic analysis of music tracks (`track_features`), and the tracks a viewer may hear
//! with their features, for radio and mixes.

use mbl_core::{ItemId, LibraryId, MediaKind, Result, UserId};
use sqlx::{QueryBuilder, Sqlite};

use super::items::ItemFilter;
use crate::Db;

/// A track waiting for analysis: its file and length.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PendingTrack {
    pub item_id: i64,
    pub path: String,
    pub duration_ms: Option<i64>,
}

/// The features as stored; `chroma` is 12 little-endian f32 values.
#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct StoredFeatures {
    pub bpm: f64,
    pub energy: f64,
    pub dynamics: f64,
    pub brightness: f64,
    pub rolloff: f64,
    pub flatness: f64,
    pub pulse: f64,
    pub musical_key: i64,
    pub mode: i64,
    pub chroma: Vec<u8>,
}

/// A track the viewer may hear, with what is needed to choose and vary a radio.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct TrackRow {
    pub id: i64,
    pub album_id: Option<i64>,
    pub artist_id: Option<i64>,
    pub view_count: i64,
    pub last_viewed_at: Option<i64>,
    #[sqlx(flatten)]
    pub features: StoredFeatures,
}

/// Tracks in `library` with a file and no analysis of `version` yet, oldest first.
pub async fn pending(
    db: &Db,
    library: LibraryId,
    version: i64,
    limit: u32,
) -> Result<Vec<PendingTrack>> {
    Ok(sqlx::query_as(
        "SELECT i.id AS item_id, p.path, p.duration_ms
         FROM media_items i
         JOIN media_versions v ON v.item_id = i.id
         JOIN media_parts p ON p.version_id = v.id AND p.missing_since IS NULL
         LEFT JOIN track_features f ON f.item_id = i.id
         WHERE i.kind = 'track' AND i.library_id = ?
           AND (f.item_id IS NULL OR f.version < ?)
           AND p.id = (SELECT MIN(p2.id) FROM media_parts p2
                       JOIN media_versions v2 ON v2.id = p2.version_id
                       WHERE v2.item_id = i.id AND p2.missing_since IS NULL)
         ORDER BY i.id
         LIMIT ?",
    )
    .bind(library.0)
    .bind(version)
    .bind(i64::from(limit))
    .fetch_all(&db.read)
    .await?)
}

/// Stores the features of a track, or why it could not be analysed.
pub async fn save(
    db: &Db,
    item: ItemId,
    version: i64,
    now: i64,
    result: std::result::Result<&StoredFeatures, &str>,
) -> Result<()> {
    let mut q = sqlx::query(
        "INSERT INTO track_features (item_id, version, analyzed_at, error, bpm, energy, dynamics,
            brightness, rolloff, flatness, pulse, musical_key, mode, chroma)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(item_id) DO UPDATE SET version = excluded.version,
            analyzed_at = excluded.analyzed_at, error = excluded.error, bpm = excluded.bpm,
            energy = excluded.energy, dynamics = excluded.dynamics,
            brightness = excluded.brightness, rolloff = excluded.rolloff,
            flatness = excluded.flatness, pulse = excluded.pulse,
            musical_key = excluded.musical_key, mode = excluded.mode, chroma = excluded.chroma",
    )
    .bind(item.0)
    .bind(version)
    .bind(now);
    match result {
        Ok(f) => {
            q = q
                .bind(None::<String>)
                .bind(f.bpm)
                .bind(f.energy)
                .bind(f.dynamics)
                .bind(f.brightness)
                .bind(f.rolloff)
                .bind(f.flatness)
                .bind(f.pulse)
                .bind(f.musical_key)
                .bind(f.mode)
                .bind(&f.chroma);
        }
        Err(error) => {
            let error: String = error.chars().take(300).collect();
            q = q
                .bind(Some(error))
                .bind(None::<f64>)
                .bind(None::<f64>)
                .bind(None::<f64>)
                .bind(None::<f64>)
                .bind(None::<f64>)
                .bind(None::<f64>)
                .bind(None::<f64>)
                .bind(None::<i64>)
                .bind(None::<i64>)
                .bind(None::<Vec<u8>>);
        }
    }
    q.execute(&db.write).await?;
    Ok(())
}

/// How many tracks the viewer may hear, how many are analysed and how many failed.
pub async fn counts(db: &Db, filter: &ItemFilter) -> Result<(i64, i64, i64)> {
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN f.item_id IS NOT NULL AND f.error IS NULL THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN f.error IS NOT NULL THEN 1 ELSE 0 END), 0)
         FROM media_items i LEFT JOIN track_features f ON f.item_id = i.id
         WHERE i.kind = 'track' AND i.library_id IN
               (SELECT id FROM libraries WHERE kind = 'music')",
    );
    filter.push_acl(&mut qb);
    Ok(qb.build_query_as().fetch_one(&db.read).await?)
}

/// Every analysed music track the viewer may hear, with its album, artist and play count.
pub async fn tracks(db: &Db, filter: &ItemFilter) -> Result<Vec<TrackRow>> {
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT i.id, i.parent_id AS album_id,
                (SELECT a.parent_id FROM media_items a WHERE a.id = i.parent_id) AS artist_id,
                COALESCE(w.view_count, 0) AS view_count, w.last_viewed_at,
                f.bpm, f.energy, f.dynamics, f.brightness, f.rolloff, f.flatness, f.pulse,
                f.musical_key, f.mode, f.chroma
         FROM media_items i
         JOIN track_features f ON f.item_id = i.id AND f.error IS NULL
         LEFT JOIN watch_state w ON w.item_id = i.id AND w.user_id = ",
    );
    qb.push_bind(filter.user_id.0);
    qb.push(
        " WHERE i.kind = 'track' AND i.library_id IN \
          (SELECT id FROM libraries WHERE kind = 'music')",
    );
    filter.push_acl(&mut qb);
    Ok(qb.build_query_as().fetch_all(&db.read).await?)
}

/// The kind, album and artist of an item, to know what a radio starts from.
pub async fn seed_of(db: &Db, item: ItemId) -> Result<Option<(MediaKind, Option<i64>)>> {
    Ok(sqlx::query_as("SELECT kind, parent_id FROM media_items WHERE id = ?")
        .bind(item.0)
        .fetch_optional(&db.read)
        .await?)
}

/// Tracks of an artist (any of their albums), for a radio without analysis.
pub async fn tracks_of_artist(db: &Db, filter: &ItemFilter, artist: ItemId) -> Result<Vec<i64>> {
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT i.id FROM media_items i JOIN media_items a ON a.id = i.parent_id
         WHERE i.kind = 'track' AND a.parent_id = ",
    );
    qb.push_bind(artist.0);
    filter.push_acl(&mut qb);
    qb.push(" ORDER BY RANDOM() LIMIT 500");
    Ok(qb.build_query_scalar().fetch_all(&db.read).await?)
}

/// The music tracks `user` played most recently.
pub async fn recent_plays(db: &Db, user: UserId, limit: u32) -> Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT w.item_id FROM watch_state w JOIN media_items i ON i.id = w.item_id
         WHERE w.user_id = ? AND i.kind = 'track' AND w.last_viewed_at IS NOT NULL
         ORDER BY w.last_viewed_at DESC LIMIT ?",
    )
    .bind(user.0)
    .bind(i64::from(limit))
    .fetch_all(&db.read)
    .await?)
}
