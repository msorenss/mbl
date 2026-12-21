//! Songs played from a site (`online_songs`), with their online lyrics cache
//! (`online_lyrics_cache`) and timing shift (`online_lyrics_timing`). Plan K7.

use mbl_core::Result;
use mbl_core::online::OnlineSong;

use crate::Db;
use crate::repo::lyrics::CachedLyrics;

/// Saves (or refreshes) what is known about a song.
pub async fn save_song(db: &Db, song: &OnlineSong, now_ms: i64) -> Result<()> {
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, album, duration_ms, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET
             title = excluded.title,
             artist = excluded.artist,
             album = excluded.album,
             duration_ms = excluded.duration_ms,
             updated_at = excluded.updated_at",
    )
    .bind(&song.key)
    .bind(&song.title)
    .bind(&song.artist)
    .bind(&song.album)
    .bind(song.duration_ms.and_then(|ms| i64::try_from(ms).ok()))
    .bind(now_ms)
    .execute(&db.write)
    .await?;
    Ok(())
}

type SongRow = (String, String, Option<String>, Option<String>, Option<i64>);

/// The song saved under `key`, if someone has played it.
pub async fn song(db: &Db, key: &str) -> Result<Option<OnlineSong>> {
    let row: Option<SongRow> =
        sqlx::query_as(
            "SELECT key, title, artist, album, duration_ms FROM online_songs WHERE key = ?",
        )
        .bind(key)
        .fetch_optional(&db.read)
        .await?;
    Ok(row.map(|(key, title, artist, album, duration_ms)| OnlineSong {
        key,
        title,
        artist,
        album,
        duration_ms: duration_ms.and_then(|ms| u64::try_from(ms).ok()),
    }))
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

/// The song's lyrics shift in milliseconds (0 when none is set).
pub async fn timing_offset(db: &Db, key: &str) -> Result<i64> {
    let row: Option<(i64,)> =
        sqlx::query_as("SELECT offset_ms FROM online_lyrics_timing WHERE song_key = ?")
            .bind(key)
            .fetch_optional(&db.read)
            .await?;
    Ok(row.map_or(0, |(ms,)| ms))
}

/// Stores the song's lyrics shift; 0 removes it.
pub async fn set_timing_offset(db: &Db, key: &str, offset_ms: i64) -> Result<()> {
    if offset_ms == 0 {
        sqlx::query("DELETE FROM online_lyrics_timing WHERE song_key = ?")
            .bind(key)
            .execute(&db.write)
            .await?;
    } else {
        sqlx::query(
            "INSERT INTO online_lyrics_timing (song_key, offset_ms) VALUES (?, ?) \
             ON CONFLICT(song_key) DO UPDATE SET offset_ms = excluded.offset_ms",
        )
        .bind(key)
        .bind(offset_ms)
        .execute(&db.write)
        .await?;
    }
    Ok(())
}

/// The song's best karaoke scores, highest first (earlier wins a tie).
pub async fn top_scores(
    db: &Db,
    key: &str,
) -> Result<Vec<crate::repo::karaoke_scores::KaraokeScoreRow>> {
    let rows: Vec<(Option<i64>, String, i64, i64)> = sqlx::query_as(
        "SELECT user_id, name, score, sung_at FROM online_karaoke_scores WHERE song_key = ?
         ORDER BY score DESC, sung_at, id LIMIT ?",
    )
    .bind(key)
    .bind(crate::repo::karaoke_scores::KEEP)
    .fetch_all(&db.read)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(user_id, name, score, sung_at)| crate::repo::karaoke_scores::KaraokeScoreRow {
            user_id: user_id.map(mbl_core::UserId),
            name,
            score,
            sung_at,
        })
        .collect())
}

/// Saves a song's karaoke scores and keeps the best ten. Returns the best score it had before.
pub async fn record_scores(
    db: &Db,
    key: &str,
    scores: &[(Option<mbl_core::UserId>, String, i64)],
    sung_at: i64,
) -> Result<Option<i64>> {
    let mut tx = db.write.begin().await?;
    let best: Option<i64> =
        sqlx::query_scalar("SELECT MAX(score) FROM online_karaoke_scores WHERE song_key = ?")
            .bind(key)
            .fetch_one(&mut *tx)
            .await?;
    for (user, name, score) in scores {
        sqlx::query(
            "INSERT INTO online_karaoke_scores (song_key, user_id, name, score, sung_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(key)
        .bind(user.map(|u| u.0))
        .bind(name)
        .bind(score)
        .bind(sung_at)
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
