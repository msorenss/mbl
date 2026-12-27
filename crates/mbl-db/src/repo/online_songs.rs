//! Songs played from a site (`online_songs`), with their online lyrics cache
//! (`online_lyrics_cache`) and timing shift (`online_lyrics_timing`). Plan K7.

use mbl_core::Result;
use mbl_core::online::OnlineSong;

use crate::Db;
use crate::repo::lyrics::CachedLyrics;

/// Saves (or refreshes) what is known about a song.
pub async fn save_song(db: &Db, song: &OnlineSong, now_ms: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, album, duration_ms, version_of, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET
             title = excluded.title,
             artist = excluded.artist,
             album = excluded.album,
             duration_ms = excluded.duration_ms,
             version_of = excluded.version_of,
             updated_at = excluded.updated_at",
    )
    .bind(&song.key)
    .bind(&song.title)
    .bind(&song.artist)
    .bind(&song.album)
    .bind(song.duration_ms.and_then(|ms| i64::try_from(ms).ok()))
    .bind(&song.version_of)
    .bind(now_ms)
    .execute(&db.write)
    .await?;
    Ok(())
}

type SongRow = (String, String, Option<String>, Option<String>, Option<i64>, Option<String>);

fn read(row: SongRow) -> OnlineSong {
    let (key, title, artist, album, duration_ms, version_of) = row;
    OnlineSong {
        key,
        title,
        artist,
        album,
        duration_ms: duration_ms.and_then(|ms| u64::try_from(ms).ok()),
        version_of,
    }
}

/// The songs a karaoke version can belong to, and whether each has a karaoke file: those with
/// an artist that are not versions themselves.
pub async fn originals(db: &Db) -> Result<Vec<(OnlineSong, bool)>> {
    let songs: Vec<SongRow> = sqlx::query_as(
        "SELECT key, title, artist, album, duration_ms, version_of FROM online_songs
         WHERE artist IS NOT NULL AND version_of IS NULL ORDER BY updated_at",
    )
    .fetch_all(&db.read)
    .await?;
    let files: Vec<String> =
        sqlx::query_scalar("SELECT song_key FROM online_karaoke_files").fetch_all(&db.read).await?;
    let files: std::collections::HashSet<String> = files.into_iter().collect();
    Ok(songs
        .into_iter()
        .map(|row| {
            let has_file = files.contains(&row.0);
            (read(row), has_file)
        })
        .collect())
}

/// The song saved under `key`, if someone has played it.
pub async fn song(db: &Db, key: &str) -> Result<Option<OnlineSong>> {
    let row: Option<SongRow> = sqlx::query_as(
        "SELECT key, title, artist, album, duration_ms, version_of FROM online_songs WHERE key = ?",
    )
    .bind(key)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(read))
}

/// When someone last played the song (Unix ms).
pub async fn last_played(db: &Db, key: &str) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT updated_at FROM online_songs WHERE key = ?")
        .bind(key)
        .fetch_optional(&db.read)
        .await?)
}

/// The song's cached online lyrics, if any.
pub async fn get_cached(db: &Db, key: &str) -> Result<Option<CachedLyrics>> {
    let row: Option<(Option<String>, i64, String, i64)> = sqlx::query_as(
        "SELECT provider, synced, lyrics, fetched_at FROM online_lyrics_cache WHERE song_key = ?",
    )
    .bind(key)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(|(provider, synced, lyrics, fetched_at)| CachedLyrics {
        provider,
        synced: synced != 0,
        lyrics,
        fetched_at,
    }))
}

/// Stores online lyrics for the song (or a remembered miss when `provider` is `None`).
pub async fn save_cached(
    db: &Db,
    key: &str,
    provider: Option<&str>,
    synced: bool,
    lyrics: &str,
    fetched_at: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO online_lyrics_cache (song_key, provider, synced, lyrics, fetched_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(song_key) DO UPDATE SET
             provider = excluded.provider,
             synced = excluded.synced,
             lyrics = excluded.lyrics,
             fetched_at = excluded.fetched_at",
    )
    .bind(key)
    .bind(provider)
    .bind(i64::from(synced))
    .bind(lyrics)
    .bind(fetched_at)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// Forgets the song's cached lyrics, so the next request looks them up again.
pub async fn forget_cached(db: &Db, key: &str) -> Result<()> {
    sqlx::query("DELETE FROM online_lyrics_cache WHERE song_key = ?")
        .bind(key)
        .execute(&db.write)
        .await?;
    Ok(())
}

/// Who set a song's lyrics shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingSource {
    Admin,
    /// Found by matching the karaoke file with the separated voice.
    Auto,
    /// Looked for, but nothing fitted; the shift is 0.
    NotFound,
}

/// A song's lyrics shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    pub offset_ms: i64,
    /// A karaoke version played in another key: how many semitones higher than the original.
    pub transpose: i32,
    pub source: TimingSource,
}

/// The song's lyrics shift and who set it; `None` when nobody has.
pub async fn timing(db: &Db, key: &str) -> Result<Option<Timing>> {
    let row: Option<(i64, i32, String)> = sqlx::query_as(
        "SELECT offset_ms, transpose, source FROM online_lyrics_timing WHERE song_key = ?",
    )
    .bind(key)
    .fetch_optional(&db.read)
    .await?;
    Ok(row.map(|(offset_ms, transpose, source)| {
        let source = match source.as_str() {
            "auto" => TimingSource::Auto,
            "none" => TimingSource::NotFound,
            _ => TimingSource::Admin,
        };
        Timing { offset_ms, transpose, source }
    }))
}

/// Stores the song's lyrics shift.
pub async fn set_timing(db: &Db, key: &str, timing: Timing) -> Result<()> {
    let source = match timing.source {
        TimingSource::Admin => "admin",
        TimingSource::Auto => "auto",
        TimingSource::NotFound => "none",
    };
    sqlx::query(
        "INSERT INTO online_lyrics_timing (song_key, offset_ms, transpose, source) VALUES (?, ?, ?, ?) \
         ON CONFLICT(song_key) DO UPDATE SET offset_ms = excluded.offset_ms, \
         transpose = excluded.transpose, \
         source = excluded.source",
    )
    .bind(key)
    .bind(timing.offset_ms)
    .bind(timing.transpose)
    .bind(source)
    .execute(&db.write)
    .await?;
    Ok(())
}

/// The song's best karaoke scores, highest first (earlier wins a tie).
pub async fn top_scores(
    db: &Db,
    key: &str,
) -> Result<Vec<crate::repo::karaoke_scores::KaraokeScoreRow>> {
    let rows: Vec<(Option<i64>, String, i64, i64, String)> = sqlx::query_as(
        "SELECT user_id, name, score, sung_at, level FROM online_karaoke_scores WHERE song_key = ?
         ORDER BY score DESC, sung_at, id LIMIT ?",
    )
    .bind(key)
    .bind(crate::repo::karaoke_scores::KEEP)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(user_id, name, score, sung_at, level)| {
            crate::repo::karaoke_scores::KaraokeScoreRow {
                user_id: user_id.map(mbl_core::UserId),
                name,
                score,
                sung_at,
                level,
            }
        })
        .collect())
}

/// Saves a song's karaoke scores and keeps the best ten. Returns the best score it had before.
pub async fn record_scores(
    db: &Db,
    key: &str,
    scores: &[crate::repo::karaoke_scores::NewScore],
    sung_at: i64,
) -> Result<Option<i64>> {
    let mut tx = db.write.begin().await?;
    let best: Option<i64> =
        sqlx::query_scalar("SELECT MAX(score) FROM online_karaoke_scores WHERE song_key = ?")
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
    for s in scores {
        sqlx::query(
            "INSERT INTO online_karaoke_scores (song_key, user_id, name, score, sung_at, level)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(key)
        .bind(s.user_id.map(|u| u.0))
        .bind(&s.name)
        .bind(s.score)
        .bind(sung_at)
        .bind(&s.level)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "DELETE FROM online_karaoke_scores WHERE song_key = ?1 AND id NOT IN (
           SELECT id FROM online_karaoke_scores WHERE song_key = ?1
           ORDER BY score DESC, sung_at, id LIMIT ?2)",
    )
    .bind(key)
    .bind(crate::repo::karaoke_scores::KEEP)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(best)
}
