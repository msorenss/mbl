//! Radio and mixes from sonic analysis, like Plexamp: tracks that sound like a track, an album
//! or an artist, and a few mixes chosen by how tracks sound (upbeat, calm) or by what the
//! listener played lately.
//!
//! Every track is analysed once in the background (`music.analysis`, [`MusicAnalysisJobHandler`]);
//! radio and mixes read the stored features of the tracks the listener may hear (library access
//! and age limit as everywhere) and pick from the closest ones with some chance, so the same
//! radio differs a little each time, and with variety: never two tracks of one album in a row,
//! and an artist not again within the next two tracks when there is anything else.

use std::collections::HashMap;

use async_trait::async_trait;
use mbl_analysis::sonic::{self, SonicFeatures};
use mbl_core::{Actor, Error, ItemId, LibraryId, LibraryKind, MediaKind, Result};
use mbl_db::Db;
use mbl_db::repo::items::{self, ItemFilter, ItemSummary};
use mbl_db::repo::sonic as repo;
use mbl_jobs::{JobCtx, JobHandler, JobQueue, Priority, kinds};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use crate::stream::StreamService;

pub const DEFAULT_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 200;

/// Tracks to play, in order.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MusicList {
    pub items: Vec<ItemSummary>,
    /// False when the tracks were chosen without sonic analysis (none for the seed yet).
    pub sonic: bool,
}

/// A mix the listener can start.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MixInfo {
    /// `for-you`, `discover`, `upbeat` or `calm`.
    pub id: String,
    pub name: String,
    pub description: String,
    /// A few of its tracks, for the artwork.
    pub preview: Vec<ItemSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MusicAnalysisStatus {
    /// Music tracks the listener may hear.
    pub total: i64,
    pub analyzed: i64,
    pub failed: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mix {
    ForYou,
    Discover,
    Upbeat,
    Calm,
}

impl Mix {
    pub const ALL: [Mix; 4] = [Mix::ForYou, Mix::Discover, Mix::Upbeat, Mix::Calm];

    pub fn id(self) -> &'static str {
        match self {
            Mix::ForYou => "for-you",
            Mix::Discover => "discover",
            Mix::Upbeat => "upbeat",
            Mix::Calm => "calm",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    fn name(self) -> &'static str {
        match self {
            Mix::ForYou => "Your mix",
            Mix::Discover => "Discovery mix",
            Mix::Upbeat => "Upbeat mix",
            Mix::Calm => "Calm mix",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Mix::ForYou => "Tracks that sound like what you played lately",
            Mix::Discover => "Tracks you have not played that sound like your favourites",
            Mix::Upbeat => "Loud, fast tracks with a strong beat",
            Mix::Calm => "Quiet, slow and soft tracks",
        }
    }
}

/// One analysed track in memory.
#[derive(Debug, Clone)]
pub struct Track {
    pub id: i64,
    pub album: Option<i64>,
    pub artist: Option<i64>,
    pub plays: i64,
    pub features: SonicFeatures,
}

impl From<repo::TrackRow> for Track {
    fn from(row: repo::TrackRow) -> Self {
        let f = row.features;
        Self {
            id: row.id,
            album: row.album_id,
            artist: row.artist_id,
            plays: row.view_count,
            features: SonicFeatures {
                bpm: f.bpm,
                energy: f.energy,
                dynamics: f.dynamics,
                brightness: f.brightness,
                rolloff: f.rolloff,
                flatness: f.flatness,
                pulse: f.pulse,
                key: f.musical_key,
                mode: f.mode,
                chroma: sonic::chroma_from_bytes(&f.chroma),
            },
        }
    }
}

/// A small xorshift generator; random enough to vary a radio.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn from_clock(salt: i64) -> Self {
        Self::new(
            (mbl_core::time::now_ms() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ salt as u64,
        )
    }

    fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Picks up to `limit` tracks from `ranked` (best first), the better ones more likely, with
/// variety: not the album of the last pick, not an artist of the last two picks, and at most
/// `per_artist` tracks of `capped_artist`. The rules loosen when nothing else is left.
pub fn pick(
    ranked: &[&Track],
    limit: usize,
    rng: &mut Rng,
    capped_artist: Option<(i64, usize)>,
) -> Vec<i64> {
    let pool_size = ranked.len().min((limit * 3).max(40));
    let mut pool: Vec<(usize, &Track)> = ranked[..pool_size].iter().copied().enumerate().collect();
    let spread = (limit as f64 * 1.2).max(4.0);
    let mut out: Vec<&Track> = Vec::new();
    let mut capped = 0;
    while out.len() < limit && !pool.is_empty() {
        let fits = |t: &Track, strict: bool| {
            if let Some((artist, max)) = capped_artist
                && t.artist == Some(artist)
                && capped >= max
            {
                return false;
            }
            if !strict {
                return true;
            }
            let last = out.last();
            let same_album = last.is_some_and(|l| l.album.is_some() && l.album == t.album);
            let recent_artist =
                out.iter().rev().take(2).any(|l| l.artist.is_some() && l.artist == t.artist);
            !same_album && !recent_artist
        };
        let mut choices: Vec<usize> = (0..pool.len()).filter(|&i| fits(pool[i].1, true)).collect();
        if choices.is_empty() {
            choices = (0..pool.len()).filter(|&i| fits(pool[i].1, false)).collect();
        }
        if choices.is_empty() {
            break;
        }
        let weights: Vec<f64> =
            choices.iter().map(|&i| (-(pool[i].0 as f64) / spread).exp()).collect();
        let total: f64 = weights.iter().sum();
        let mut target = rng.next_f64() * total;
        let mut chosen = choices[choices.len() - 1];
        for (&i, w) in choices.iter().zip(&weights) {
            if target < *w {
                chosen = i;
                break;
            }
            target -= w;
        }
        let (_, track) = pool.remove(chosen);
        if capped_artist.is_some_and(|(a, _)| track.artist == Some(a)) {
            capped += 1;
        }
        out.push(track);
    }
    out.into_iter().map(|t| t.id).collect()
}

/// Tracks ranked by distance to the nearest of `seeds` (closest first), leaving out `skip`.
/// Past the first `keep`, only tracks about as close as the `keep`-th stay, so a radio does not
/// drift to tracks that sound nothing like the seed.
pub fn ranked_by_similarity<'a>(
    tracks: &'a [Track],
    seeds: &[&SonicFeatures],
    keep: usize,
    skip: impl Fn(&Track) -> bool,
) -> Vec<&'a Track> {
    let mut scored: Vec<(f64, &Track)> = tracks
        .iter()
        .filter(|t| !skip(t))
        .map(|t| {
            let d = seeds.iter().map(|s| s.distance(&t.features)).fold(f64::MAX, f64::min);
            (d, t)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    if let Some(edge) = scored.get(keep.saturating_sub(1)).map(|(d, _)| *d) {
        let cutoff = (edge * 1.25).max(edge + 0.1);
        let first = scored.first().map_or(0.0, |(d, _)| *d);
        // Never keep tracks far beyond what the closest ones are.
        let cutoff = cutoff.min(first + 0.9).max(edge);
        scored.retain(|(d, _)| *d <= cutoff);
    }
    scored.into_iter().map(|(_, t)| t).collect()
}

/// The tracks that belong in a mood mix, best first.
pub fn ranked_for_mood(tracks: &[Track], mix: Mix) -> Vec<&Track> {
    let mut scored: Vec<(f64, &Track)> = tracks
        .iter()
        .filter_map(|t| {
            let f = &t.features;
            match mix {
                Mix::Upbeat if f.energy >= 0.55 && f.bpm >= 105.0 => {
                    Some((f.energy + f.pulse + (f.bpm - 105.0) / 200.0, t))
                }
                Mix::Calm if f.energy <= 0.5 && (f.bpm <= 110.0 || f.pulse < 0.3) => {
                    Some(((1.0 - f.energy) + (1.0 - f.brightness) + 0.5 * (1.0 - f.pulse), t))
                }
                _ => None,
            }
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    scored.into_iter().map(|(_, t)| t).collect()
}

const MIN_MIX: usize = 8;

#[derive(Clone)]
pub struct MusicService {
    db: Db,
    stream: StreamService,
    jobs: Option<JobQueue>,
}

impl std::fmt::Debug for MusicService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MusicService").finish_non_exhaustive()
    }
}

impl MusicService {
    pub fn new(db: Db, stream: StreamService, jobs: Option<JobQueue>) -> Self {
        Self { db, stream, jobs }
    }

    async fn tracks(&self, filter: &ItemFilter) -> Result<Vec<Track>> {
        Ok(repo::tracks(&self.db, filter).await?.into_iter().map(Track::from).collect())
    }

    /// Summaries of `ids` in that order.
    async fn in_order(&self, filter: &ItemFilter, ids: &[i64]) -> Result<Vec<ItemSummary>> {
        let wanted: Vec<ItemId> = ids.iter().map(|i| ItemId(*i)).collect();
        let mut found: HashMap<i64, ItemSummary> =
            items::summaries_by_id(&self.db, filter, &wanted)
                .await?
                .into_iter()
                .map(|s| (s.id.0, s))
                .collect();
        Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
    }

    /// A radio from a track, an album or an artist.
    pub async fn radio(&self, actor: &Actor, seed: ItemId, limit: usize) -> Result<MusicList> {
        let limit = limit.clamp(1, MAX_LIMIT);
        let filter = ItemFilter::for_user(actor);
        if items::summaries_by_id(&self.db, &filter, &[seed]).await?.is_empty() {
            return Err(Error::NotFound);
        }
        let (kind, parent) = repo::seed_of(&self.db, seed).await?.ok_or(Error::NotFound)?;
        let tracks = self.tracks(&filter).await?;
        let mut rng = Rng::from_clock(seed.0);
        let s = seed.0;
        let (seed_tracks, first, artist_cap): (Vec<&Track>, Option<i64>, Option<(i64, usize)>) =
            match kind {
                MediaKind::Track => (tracks.iter().filter(|t| t.id == s).collect(), Some(s), None),
                MediaKind::Album => {
                    (tracks.iter().filter(|t| t.album == Some(s)).collect(), None, None)
                }
                MediaKind::Artist => (
                    tracks.iter().filter(|t| t.artist == Some(s)).collect(),
                    None,
                    Some((s, (limit / 4).max(1))),
                ),
                _ => {
                    return Err(Error::Validation(
                        "radio starts from a track, album or artist".into(),
                    ));
                }
            };
        let Some(centre) = SonicFeatures::mean(seed_tracks.iter().map(|t| &t.features)) else {
            return self.radio_without_analysis(&filter, kind, seed, parent, limit).await;
        };
        let ranked = ranked_by_similarity(&tracks, &[&centre], limit, |t| match kind {
            MediaKind::Track => t.id == s,
            MediaKind::Album => t.album == Some(s),
            _ => false,
        });
        let mut ids: Vec<i64> = first.into_iter().collect();
        ids.extend(pick(&ranked, limit - ids.len(), &mut rng, artist_cap));
        Ok(MusicList { items: self.in_order(&filter, &ids).await?, sonic: true })
    }

    /// Before the analysis has reached the seed: the artist's tracks in random order.
    async fn radio_without_analysis(
        &self,
        filter: &ItemFilter,
        kind: MediaKind,
        seed: ItemId,
        parent: Option<i64>,
        limit: usize,
    ) -> Result<MusicList> {
        let artist = match kind {
            MediaKind::Artist => Some(seed.0),
            MediaKind::Album => parent,
            _ => match parent {
                Some(album) => repo::seed_of(&self.db, ItemId(album)).await?.and_then(|(_, a)| a),
                None => None,
            },
        };
        let mut ids: Vec<i64> = if kind == MediaKind::Track { vec![seed.0] } else { Vec::new() };
        if let Some(artist) = artist {
            for id in repo::tracks_of_artist(&self.db, filter, ItemId(artist)).await? {
                if ids.len() >= limit {
                    break;
                }
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        Ok(MusicList { items: self.in_order(filter, &ids).await?, sonic: false })
    }

    async fn mix_ids(
        &self,
        actor: &Actor,
        tracks: &[Track],
        mix: Mix,
        limit: usize,
    ) -> Result<Vec<i64>> {
        let mut rng = Rng::from_clock(mix as i64);
        let ranked: Vec<&Track> = match mix {
            Mix::Upbeat | Mix::Calm => ranked_for_mood(tracks, mix),
            Mix::ForYou | Mix::Discover => {
                let recent = repo::recent_plays(&self.db, actor.user_id, 25).await?;
                let seeds: Vec<&SonicFeatures> =
                    tracks.iter().filter(|t| recent.contains(&t.id)).map(|t| &t.features).collect();
                if seeds.is_empty() {
                    return Ok(Vec::new());
                }
                let discover = mix == Mix::Discover;
                ranked_by_similarity(tracks, &seeds, limit.max(MIN_MIX), |t| {
                    discover && t.plays > 0
                })
            }
        };
        if ranked.len() < MIN_MIX {
            return Ok(Vec::new());
        }
        Ok(pick(&ranked, limit, &mut rng, None))
    }

    /// The mixes there are enough tracks for, each with a few tracks for its artwork.
    pub async fn mixes(&self, actor: &Actor) -> Result<Vec<MixInfo>> {
        let filter = ItemFilter::for_user(actor);
        let tracks = self.tracks(&filter).await?;
        let mut out = Vec::new();
        for mix in Mix::ALL {
            let ids = self.mix_ids(actor, &tracks, mix, MIN_MIX).await?;
            if ids.len() < MIN_MIX {
                continue;
            }
            let ids: Vec<i64> = ids.into_iter().take(4).collect();
            out.push(MixInfo {
                id: mix.id().into(),
                name: mix.name().into(),
                description: mix.description().into(),
                preview: self.in_order(&filter, &ids).await?,
            });
        }
        Ok(out)
    }

    pub async fn mix(&self, actor: &Actor, id: &str, limit: usize) -> Result<MusicList> {
        let mix = Mix::parse(id).ok_or(Error::NotFound)?;
        let filter = ItemFilter::for_user(actor);
        let tracks = self.tracks(&filter).await?;
        let ids = self.mix_ids(actor, &tracks, mix, limit.clamp(1, MAX_LIMIT)).await?;
        if ids.is_empty() {
            return Err(Error::NotFound);
        }
        Ok(MusicList { items: self.in_order(&filter, &ids).await?, sonic: true })
    }

    pub async fn status(&self, actor: &Actor) -> Result<MusicAnalysisStatus> {
        let (total, analyzed, failed) =
            repo::counts(&self.db, &ItemFilter::for_user(actor)).await?;
        Ok(MusicAnalysisStatus { total, analyzed, failed })
    }

    /// Queues analysis of every music library (admins).
    pub async fn analyze_all(&self, actor: &Actor) -> Result<usize> {
        if !actor.is_admin {
            return Err(Error::Forbidden);
        }
        let jobs = self.jobs.as_ref().ok_or_else(|| Error::Unavailable("no job queue".into()))?;
        let libraries = mbl_db::repo::libraries::LibrariesRepo::new(self.db.clone()).list().await?;
        let mut queued = 0;
        for library in libraries.iter().filter(|l| l.kind == LibraryKind::Music) {
            jobs.enqueue(
                kinds::MUSIC_ANALYSIS,
                &json!({ "libraryId": library.id }),
                Priority::Idle,
            )
            .await?;
            queued += 1;
        }
        Ok(queued)
    }

    /// Analyses one track and stores the result (or why it failed).
    pub async fn analyze_track(&self, track: &repo::PendingTrack) -> Result<()> {
        let now = mbl_core::time::now_ms();
        let item = ItemId(track.item_id);
        if crate::stream::is_node_path(&track.path) {
            return repo::save(
                &self.db,
                item,
                sonic::VERSION,
                now,
                Err("stored on a storage node"),
            )
            .await;
        }
        let result = sonic::analyze_file(
            self.stream.ffmpeg_bin(),
            std::path::Path::new(&track.path),
            track.duration_ms,
        )
        .await;
        match result {
            Ok(f) => {
                let stored = repo::StoredFeatures {
                    bpm: f.bpm,
                    energy: f.energy,
                    dynamics: f.dynamics,
                    brightness: f.brightness,
                    rolloff: f.rolloff,
                    flatness: f.flatness,
                    pulse: f.pulse,
                    musical_key: f.key,
                    mode: f.mode,
                    chroma: sonic::chroma_to_bytes(&f.chroma),
                };
                repo::save(&self.db, item, sonic::VERSION, now, Ok(&stored)).await
            }
            Err(error) => {
                tracing::debug!(item_id = track.item_id, %error, "sonic analysis failed");
                repo::save(&self.db, item, sonic::VERSION, now, Err(&error.to_string())).await
            }
        }
    }

    /// Tracks of `library` still to analyse.
    pub async fn pending(&self, library: LibraryId, limit: u32) -> Result<Vec<repo::PendingTrack>> {
        repo::pending(&self.db, library, sonic::VERSION, limit).await
    }
}

/// Background sonic analysis of a music library (`{"libraryId": n}`), queued after scans.
/// Steps aside for playback and heat; analysed tracks are stored, so it continues where it
/// stopped.
pub struct MusicAnalysisJobHandler {
    pub music: MusicService,
    pub playback: crate::PlaybackService,
}

#[async_trait]
impl JobHandler for MusicAnalysisJobHandler {
    fn kind(&self) -> &'static str {
        kinds::MUSIC_ANALYSIS
    }

    async fn run(&self, ctx: JobCtx, payload: serde_json::Value) -> Result<()> {
        let library = LibraryId(
            payload["libraryId"]
                .as_i64()
                .ok_or_else(|| Error::Validation("music analysis without libraryId".into()))?,
        );
        let mut done = 0_u64;
        loop {
            let batch = self.music.pending(library, 20).await?;
            if batch.is_empty() {
                if done > 0 {
                    tracing::info!(library_id = library.0, tracks = done, "music analysed");
                }
                return Ok(());
            }
            for track in batch {
                tokio::select! {
                    () = ctx.cancel.cancelled() => return Ok(()),
                    () = async {
                        loop {
                            if mbl_jobs::ActivityProbe::playback_active(&self.playback)
                                || mbl_jobs::ActivityProbe::thermal_throttled(&self.playback) { break; }
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        }
                    } => return Err(mbl_jobs::yield_to_idle()),
                    result = self.music.analyze_track(&track) => {
                        result?;
                        done += 1;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, album: i64, artist: i64, energy: f64, bpm: f64) -> Track {
        Track {
            id,
            album: Some(album),
            artist: Some(artist),
            plays: 0,
            features: SonicFeatures {
                bpm,
                energy,
                dynamics: 0.3,
                brightness: energy,
                rolloff: 0.3,
                flatness: 0.2,
                pulse: energy,
                key: 0,
                mode: 1,
                chroma: vec![1.0 / 12.0; 12],
            },
        }
    }

    #[test]
    fn a_radio_prefers_tracks_that_sound_alike() {
        let mut tracks = Vec::new();
        for i in 0..30 {
            tracks.push(track(i, i / 3, i / 6, 0.9, 128.0)); // loud and fast
            tracks.push(track(100 + i, 100 + i / 3, 100 + i / 6, 0.15, 70.0)); // quiet and slow
        }
        let seed = track(999, 999, 999, 0.88, 126.0);
        let ranked = ranked_by_similarity(&tracks, &[&seed.features], 20, |_| false);
        let picked = pick(&ranked, 20, &mut Rng::new(7), None);
        assert_eq!(picked.len(), 20);
        assert!(picked.iter().all(|id| *id < 100), "{picked:?}");
    }

    #[test]
    fn picks_vary_albums_and_artists() {
        let tracks: Vec<Track> = (0..40).map(|i| track(i, i % 4, i % 4, 0.5, 120.0)).collect();
        let ranked: Vec<&Track> = tracks.iter().collect();
        let picked = pick(&ranked, 12, &mut Rng::new(3), None);
        let album = |id: i64| id % 4;
        for pair in picked.windows(2) {
            assert_ne!(album(pair[0]), album(pair[1]), "{picked:?}");
        }
        for triple in picked.windows(3) {
            assert_ne!(album(triple[0]), album(triple[2]), "{picked:?}");
        }
        // With one artist only, the rules loosen instead of stopping.
        let single: Vec<Track> = (0..10).map(|i| track(i, 1, 1, 0.5, 120.0)).collect();
        let ranked: Vec<&Track> = single.iter().collect();
        assert_eq!(pick(&ranked, 10, &mut Rng::new(1), None).len(), 10);
    }

    #[test]
    fn an_artist_radio_caps_the_artist() {
        let tracks: Vec<Track> =
            (0..60).map(|i| track(i, i, if i < 30 { 1 } else { i }, 0.5, 120.0)).collect();
        let ranked: Vec<&Track> = tracks.iter().collect();
        let picked = pick(&ranked, 20, &mut Rng::new(9), Some((1, 5)));
        assert!(picked.iter().filter(|id| **id < 30).count() <= 5);
        assert_eq!(picked.len(), 20);
    }

    #[test]
    fn moods_sort_tracks_into_upbeat_and_calm() {
        let tracks =
            vec![track(1, 1, 1, 0.9, 130.0), track(2, 2, 2, 0.1, 70.0), track(3, 3, 3, 0.5, 100.0)];
        let up: Vec<i64> = ranked_for_mood(&tracks, Mix::Upbeat).iter().map(|t| t.id).collect();
        let calm: Vec<i64> = ranked_for_mood(&tracks, Mix::Calm).iter().map(|t| t.id).collect();
        assert_eq!(up, vec![1]);
        assert_eq!(calm.first(), Some(&2));
        assert!(!calm.contains(&1));
        assert_eq!(Mix::parse("calm"), Some(Mix::Calm));
        assert_eq!(Mix::parse("x"), None);
    }
}
