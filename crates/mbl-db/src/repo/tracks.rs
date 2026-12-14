//! Music track details: MusicBrainz ids, ReplayGain, loudness and lyrics.
use mbl_core::{ItemId, Result};
use serde::{Deserialize, Serialize};

use crate::Db;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrackAudioDetails {
    pub musicbrainz_id: Option<String>,
    pub disc_number: Option<i64>,
    pub track_number: Option<i64>,
    pub replaygain_track_gain: Option<f64>,
    pub replaygain_track_peak: Option<f64>,
    pub replaygain_album_gain: Option<f64>,
    pub replaygain_album_peak: Option<f64>,
    pub loudness_lufs: Option<f64>,
    pub loudness_range: Option<f64>,
    pub true_peak: Option<f64>,
    pub lyrics: Option<String>,
}

pub async fn update_track_details(
    db: &Db,
    item_id: ItemId,
    details: &TrackAudioDetails,
) -> Result<()> {
    sqlx::query(
        r#"UPDATE media_items SET
             musicbrainz_id = COALESCE(?, musicbrainz_id),
             disc_number = COALESCE(?, disc_number),
             track_number = COALESCE(?, track_number),
             replaygain_track_gain = COALESCE(?, replaygain_track_gain),
             replaygain_track_peak = COALESCE(?, replaygain_track_peak),
             replaygain_album_gain = COALESCE(?, replaygain_album_gain),
             replaygain_album_peak = COALESCE(?, replaygain_album_peak),
             loudness_lufs = COALESCE(?, loudness_lufs),
             loudness_range = COALESCE(?, loudness_range),
             true_peak = COALESCE(?, true_peak),
             lyrics = COALESCE(?, lyrics)
           WHERE id = ?"#,
    )
    .bind(&details.musicbrainz_id)
    .bind(details.disc_number)
    .bind(details.track_number)
    .bind(details.replaygain_track_gain)
    .bind(details.replaygain_track_peak)
    .bind(details.replaygain_album_gain)
    .bind(details.replaygain_album_peak)
    .bind(details.loudness_lufs)
    .bind(details.loudness_range)
    .bind(details.true_peak)
    .bind(&details.lyrics)
    .bind(item_id.0)
    .execute(&db.write)
    .await?;

    Ok(())
}
