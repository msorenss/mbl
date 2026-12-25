//! Matching items against local NFO files and TMDB, and the `metadata.*` jobs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use mbl_core::events::{Event, EventBus};
use mbl_core::{Error, ItemId, LibraryId, MediaKind, Result, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::metadata::{self, MatchTarget, MetadataUpdate, NfoMode, PersonCredit};
use mbl_jobs::{JobCtx, JobHandler, JobQueue, Priority, kinds};
use serde_json::json;

use crate::episode_order::{EpisodeOrder, absolute_map, group_map};
use crate::nfo::{
    find_episode_thumbs, find_local_artwork, find_season_posters, is_season_folder, read_first_nfo,
    read_nfo_text,
};
use crate::tvmaze::MazeEpisodes;
use crate::{Candidate, MetadataBundle, TmdbClient, TmdbSeason, score};

use std::sync::Arc;
use tokio::sync::RwLock;

/// Minimum confidence for automatically accepting a search result.
pub const ACCEPT: f64 = 0.85;

pub use mbl_core::actor::{CERTIFICATION_COUNTRY_KEY, valid_country};

#[derive(Debug, Clone)]
pub struct Matcher {
    pub(crate) db: Db,
    tmdb: Arc<RwLock<Option<(String, TmdbClient)>>>,
    pub(crate) events: EventBus,
}

impl Matcher {
    pub fn new(db: Db, tmdb: Option<TmdbClient>, events: EventBus) -> Self {
        if tmdb.is_none() {
            tracing::warn!("no TMDB API key configured: only local NFO metadata will be used");
        }
        Self { db, tmdb: Arc::new(RwLock::new(tmdb.map(|client| (String::new(), client)))), events }
    }

    /// The preferred age-rating country (setting, default `US`).
    pub async fn certification_country(&self) -> String {
        let repo = mbl_db::repo::settings::SettingsRepo::new(self.db.clone());
        repo.get(CERTIFICATION_COUNTRY_KEY)
            .await
            .ok()
            .flatten()
            .and_then(|c| valid_country(&c))
            .unwrap_or_else(|| "US".into())
    }

    pub async fn get_tmdb(&self) -> Option<TmdbClient> {
        let repo = mbl_db::repo::settings::SettingsRepo::new(self.db.clone());
        let current_key = repo.get("tmdb_api_key").await.ok().flatten().unwrap_or_default();
        let trimmed = current_key.trim();
        let country = self.certification_country().await;
        let language = repo
            .get(mbl_core::actor::METADATA_LANGUAGE_KEY)
            .await
            .ok()
            .flatten()
            .and_then(|l| mbl_core::actor::valid_language(&l))
            .unwrap_or_else(|| "en-US".into());
        // The cached client is rebuilt when the key, country or language changes. A client
        // injected without a saved key (`new`, `set_tmdb`) has the empty cache key.
        let cache_key = if trimmed.is_empty() {
            String::new()
        } else {
            format!("{trimmed}|{country}|{language}")
        };
        {
            let lock = self.tmdb.read().await;
            if let Some((ref cached_key, ref client)) = *lock
                && cached_key == &cache_key
            {
                return Some(client.clone());
            }
        }

        if trimmed.is_empty() {
            let mut lock = self.tmdb.write().await;
            *lock = None;
            return None;
        }

        let mut config = crate::TmdbConfig::new(trimmed, language);
        config.certification_country = country;
        if let Ok(client) = TmdbClient::new(config) {
            let mut lock = self.tmdb.write().await;
            *lock = Some((cache_key, client.clone()));
            Some(client)
        } else {
            None
        }
    }

    pub async fn set_tmdb(&self, client: Option<TmdbClient>) {
        let mut lock = self.tmdb.write().await;
        *lock = client.map(|c| (String::new(), c));
    }

    /// Match one top-level item (movie or show) and store the result.
    pub async fn match_item(&self, id: ItemId) -> Result<()> {
        let target = metadata::match_target(&self.db, id).await?.ok_or(Error::NotFound)?;
        let mode = metadata::nfo_mode(&self.db, id).await?;
        match target.kind {
            MediaKind::Movie => self.match_movie(&target, mode).await,
            MediaKind::Show => self.match_show(&target, mode).await,
            // An artist and its albums (MusicBrainz, Cover Art Archive, Wikipedia).
            MediaKind::Artist => self.match_artist(&target, mode).await,
            _ => Ok(()),
        }
    }

    async fn local(&self, id: ItemId, show: bool, mode: NfoMode) -> Result<MetadataBundle> {
        let Some(file) = metadata::first_file(&self.db, id).await? else {
            return Ok(MetadataBundle::default());
        };
        let country = self.certification_country().await;
        let read_nfo = mode != NfoMode::Ignore;
        tokio::task::spawn_blocking(move || {
            local_metadata(Path::new(&file), show, &country, read_nfo)
        })
        .await
        .map_err(Error::internal)
    }

    /// TMDB, unless the library uses only its NFO files.
    async fn online(&self, mode: NfoMode) -> Option<TmdbClient> {
        if mode == NfoMode::Only { None } else { self.get_tmdb().await }
    }

    async fn match_movie(&self, t: &MatchTarget, mode: NfoMode) -> Result<()> {
        let local = self.local(t.id, false, mode).await?;
        let tmdb = self.online(mode).await;
        let (online, confidence) = match &tmdb {
            None => (MetadataBundle::default(), None),
            Some(c) => match local.tmdb_id.or(t.tmdb_id) {
                Some(id) => (c.movie(id).await?, Some(1.0)),
                None => {
                    let title = local.title.clone().unwrap_or_else(|| t.title.clone());
                    let year = local.year.or(t.year.and_then(|y| i32::try_from(y).ok()));
                    let found = c.search_movie(&title, year).await?;
                    match best(&title, year, &found) {
                        Some((cand, s)) if s >= ACCEPT => (c.movie(cand.tmdb_id).await?, Some(s)),
                        other => (MetadataBundle::default(), Some(other.map_or(0.0, |(_, s)| s))),
                    }
                }
            },
        };
        let bundle = self.with_anilist(t, local.or(online), true).await;
        self.store(t, bundle, confidence).await
    }

    /// For anime libraries: AniList fills what TMDB and the NFO left empty and adds its score.
    /// Failures are logged and leave the bundle as it was.
    async fn with_anilist(
        &self,
        t: &MatchTarget,
        mut b: MetadataBundle,
        film: bool,
    ) -> MetadataBundle {
        if !metadata::anime_metadata(&self.db, t.id).await.unwrap_or(false) {
            return b;
        }
        let url = mbl_db::repo::settings::SettingsRepo::new(self.db.clone())
            .get("anilist_base_url")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| crate::anilist::ANILIST_URL.to_owned());
        let Ok(client) = crate::anilist::AniListClient::new(url) else { return b };
        let known = match b.anilist_id {
            Some(id) => Some(id),
            None => metadata::anilist_id(&self.db, t.id).await.ok().flatten(),
        };
        let found = match known {
            Some(id) => client.get(id).await,
            None => {
                let title = b.title.clone().unwrap_or_else(|| t.title.clone());
                let year = b.year.or(t.year.and_then(|y| i32::try_from(y).ok()));
                // TMDB's original title is often the romaji one AniList knows best.
                match client.find(&title, year, film).await {
                    Ok(None) => match b.original_title.clone() {
                        Some(original) => client.find(&original, year, film).await,
                        None => Ok(None),
                    },
                    other => other,
                }
            }
        };
        let m = match found {
            Ok(Some(m)) => m,
            Ok(None) => return b,
            Err(e) => {
                tracing::warn!(item = t.id.0, error = %e, "AniList lookup failed");
                return b;
            }
        };
        if let Err(e) = metadata::set_anilist_id(&self.db, t.id, m.id).await {
            tracing::warn!(item = t.id.0, error = %e, "could not store the AniList id");
        }
        b.anilist_id = Some(m.id);
        if b.title.is_none() {
            b.title = m.title_english.clone().or(m.title_romaji.clone());
        }
        if b.original_title.is_none() {
            b.original_title = m.title_native.clone().or(m.title_romaji.clone());
        }
        if b.summary.is_none() {
            b.summary = m.description.clone();
        }
        if b.year.is_none() {
            b.year = m.year;
        }
        if b.genres.is_empty() {
            b.genres = m.genres.clone();
        }
        b.posters.extend(m.cover.clone());
        b.banners.extend(m.banner.clone());
        if let Some(score) = m.average_score
            && !b.ratings.iter().any(|r| r.source == "anilist")
        {
            b.ratings.push(crate::SourceRating {
                source: "anilist".into(),
                value: score,
                max: 100.0,
                votes: m.votes,
                url: Some(format!("https://anilist.co/anime/{}", m.id)),
            });
        }
        b
    }

    /// For libraries with TVmaze turned on: it fills what TMDB and the NFO left empty and adds
    /// its score. Returns its episodes for [`Self::match_episodes`]. Failures are logged and
    /// leave the bundle as it was.
    async fn with_tvmaze(
        &self,
        t: &MatchTarget,
        mut b: MetadataBundle,
        mode: NfoMode,
    ) -> (MetadataBundle, MazeEpisodes) {
        let none = MazeEpisodes::new();
        if mode == NfoMode::Only
            || !metadata::tvmaze_metadata(&self.db, t.id).await.unwrap_or(false)
        {
            return (b, none);
        }
        let url = mbl_db::repo::settings::SettingsRepo::new(self.db.clone())
            .get("tvmaze_base_url")
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| crate::tvmaze::TVMAZE_URL.to_owned());
        let Ok(client) = crate::tvmaze::TvMazeClient::new(url) else { return (b, none) };
        let title = b.title.clone().unwrap_or_else(|| t.title.clone());
        let year = b.year.or(t.year.and_then(|y| i32::try_from(y).ok()));
        let mut found = client.find(b.tvdb_id, b.imdb_id.as_deref(), &title, year).await;
        // TVmaze knows a series by its original title or its English one.
        if let (Ok(None), Some(original)) = (&found, &b.original_title) {
            found = client.find(None, None, original, year).await;
        }
        let show = match found {
            Ok(Some(show)) => show,
            Ok(None) => return (b, none),
            Err(e) => {
                tracing::warn!(item = t.id.0, error = %e, "TVmaze lookup failed");
                return (b, none);
            }
        };
        let episodes = client.episodes(show.id).await.unwrap_or_else(|e| {
            tracing::warn!(item = t.id.0, error = %e, "could not get the episodes from TVmaze");
            none
        });
        show.fill(&mut b);
        (b, episodes)
    }

    async fn match_show(&self, t: &MatchTarget, mode: NfoMode) -> Result<()> {
        let local = self.local(t.id, true, mode).await?;
        let tmdb = self.online(mode).await;
        let Some(client) = tmdb.as_ref() else {
            let local = self.with_anilist(t, local, false).await;
            let (local, maze) = self.with_tvmaze(t, local, mode).await;
            self.store(t, local, None).await?;
            return self.match_episodes(None, t.id, None, mode, &maze).await;
        };
        let (online, confidence) = match local.tmdb_id.or(t.tmdb_id) {
            Some(id) => (client.tv(id).await?, Some(1.0)),
            None => {
                let title = local.title.clone().unwrap_or_else(|| t.title.clone());
                let year = local.year.or(t.year.and_then(|y| i32::try_from(y).ok()));
                let found = client.search_tv(&title, year).await?;
                match best(&title, year, &found) {
                    Some((cand, s)) if s >= ACCEPT => (client.tv(cand.tmdb_id).await?, Some(s)),
                    other => (MetadataBundle::default(), Some(other.map_or(0.0, |(_, s)| s))),
                }
            }
        };
        let tmdb_id = online.tmdb_id;
        let bundle = self.with_anilist(t, local.or(online), false).await;
        let (bundle, maze) = self.with_tvmaze(t, bundle, mode).await;
        self.store(t, bundle, confidence).await?;
        self.match_episodes(Some(client), t.id, tmdb_id, mode, &maze).await
    }

    /// Seasons and episodes: TMDB (when the show is matched there), with each episode's NFO
    /// (`<stem>.nfo`, `<episodedetails>`) and the season folder's `season.nfo` winning per field.
    async fn match_episodes(
        &self,
        client: Option<&TmdbClient>,
        show: ItemId,
        tv_id: Option<i64>,
        mode: NfoMode,
        maze: &MazeEpisodes,
    ) -> Result<()> {
        let country = self.certification_country().await;
        // Another episode order (absolute, DVD, a TMDB group): local number → aired number.
        let order_map = match (client, tv_id) {
            (Some(client), Some(tv_id)) => self.episode_order_map(client, show, tv_id).await?,
            _ => None,
        };
        // Aired seasons fetched so far (another order can need several for one local season).
        let mut aired: HashMap<u32, Option<TmdbSeason>> = HashMap::new();
        for season in metadata::children(&self.db, show).await? {
            let number = season.idx.and_then(|n| u32::try_from(n).ok());
            let episodes = metadata::children(&self.db, season.id).await?;
            // Which aired (season, episode) each local episode is.
            let targets: Vec<Option<(u32, u32)>> = episodes
                .iter()
                .map(|e| {
                    let local = (number?, u32::try_from(e.idx?).ok()?);
                    match &order_map {
                        Some(map) => map.get(&local).copied(),
                        None => Some(local),
                    }
                })
                .collect();
            if let (Some(client), Some(tv_id)) = (client, tv_id) {
                let mut wanted: Vec<u32> = targets.iter().flatten().map(|(s, _)| *s).collect();
                if order_map.is_none() {
                    wanted.extend(number);
                }
                wanted.sort_unstable();
                wanted.dedup();
                for n in wanted {
                    if aired.contains_key(&n) {
                        continue;
                    }
                    let data = match client.season(tv_id, n).await {
                        Ok(d) => Some(d),
                        Err(Error::NotFound) => None,
                        Err(e) => return Err(e),
                    };
                    aired.insert(n, data);
                }
            }
            // A season's own text and poster only when the order is TMDB's own.
            let online = match (&order_map, number) {
                (None, Some(n)) => aired.get(&n).cloned().flatten(),
                _ => None,
            };
            let any_online = targets.iter().flatten().any(|target| {
                aired.get(&target.0).is_some_and(Option::is_some) || maze.contains_key(target)
            });
            // Local files: season.nfo in the season folder and one NFO per episode file.
            let mut files = Vec::with_capacity(episodes.len());
            for ep in &episodes {
                files.push(metadata::first_file(&self.db, ep.id).await?);
            }
            let local = {
                let indexes: Vec<(Option<i64>, Option<i64>)> =
                    episodes.iter().map(|e| (season.idx, e.idx)).collect();
                let files = files.clone();
                let country = country.clone();
                let read_nfo = mode != NfoMode::Ignore;
                tokio::task::spawn_blocking(move || {
                    local_episodes(&files, &indexes, &country, read_nfo)
                })
                .await
                .map_err(Error::internal)?
            };
            let LocalSeason {
                nfo: season_nfo,
                posters: season_posters,
                episodes: episode_nfos,
                thumbs,
            } = local;
            if online.is_none()
                && !any_online
                && season_nfo.is_none()
                && season_posters.is_empty()
                && episode_nfos.iter().all(Option::is_none)
                && thumbs.iter().all(Vec::is_empty)
            {
                continue;
            }
            let now = now_ms();
            let mut tx = self.db.write.begin().await?;
            let online_season = MetadataUpdate {
                summary: online.as_ref().and_then(|d| d.summary.clone()),
                ..Default::default()
            };
            let season_update = merge_update(season_nfo.as_ref(), online_season);
            metadata::apply(
                &mut tx,
                season.id,
                &season_update.without_locked(&season.locked_fields),
                now,
            )
            .await?;
            // Local season posters first, then TMDB's.
            let posters: Vec<String> = season_posters
                .iter()
                .cloned()
                .chain(online.as_ref().and_then(|d| d.poster.clone()))
                .collect();
            if !posters.is_empty() && !metadata::is_locked(&season.locked_fields, "poster") {
                metadata::replace_artwork_urls(&mut tx, season.id, "poster", &posters).await?;
            }
            for (((ep, local), local_thumbs), target) in
                episodes.iter().zip(&episode_nfos).zip(&thumbs).zip(&targets)
            {
                let src = target.and_then(|(s, e)| {
                    aired.get(&s)?.as_ref()?.episodes.iter().find(|x| x.number == e)
                });
                // TVmaze for what TMDB lacks; another date means that the two count differently.
                let maze = target.and_then(|t| maze.get(&t)).filter(|m| {
                    match (src.and_then(|s| s.air_date.as_ref()), &m.air_date) {
                        (Some(a), Some(b)) => a == b,
                        _ => true,
                    }
                });
                if src.is_none() && maze.is_none() && local.is_none() && local_thumbs.is_empty() {
                    continue;
                }
                let from_online = MetadataUpdate {
                    title: src
                        .and_then(|s| s.title.clone())
                        .or_else(|| maze.and_then(|m| m.title.clone())),
                    summary: src
                        .and_then(|s| s.summary.clone())
                        .or_else(|| maze.and_then(|m| m.summary.clone())),
                    originally_available_at: src
                        .and_then(|s| s.air_date.clone())
                        .or_else(|| maze.and_then(|m| m.air_date.clone())),
                    rating: src.and_then(|s| s.rating).or_else(|| maze.and_then(|m| m.rating)),
                    ..Default::default()
                };
                let update = merge_update(local.as_ref(), from_online);
                metadata::apply(&mut tx, ep.id, &update.without_locked(&ep.locked_fields), now)
                    .await?;
                if let Some(local) = local {
                    self.store_extras(&mut tx, ep, local, now).await?;
                }
                // An episode NFO's people win; otherwise TMDB's guest stars and crew.
                let people: Vec<PersonCredit> = match local {
                    Some(l) if !l.people.is_empty() => l.people.iter().map(Into::into).collect(),
                    _ => src.map(|s| s.people.iter().map(Into::into).collect()).unwrap_or_default(),
                };
                if !people.is_empty() {
                    metadata::replace_people(&mut tx, ep.id, &people).await?;
                }
                let still = src
                    .and_then(|s| s.still.clone())
                    .or_else(|| maze.and_then(|m| m.still.clone()));
                let stills: Vec<String> = local_thumbs.iter().cloned().chain(still).collect();
                if !stills.is_empty() && !metadata::is_locked(&ep.locked_fields, "thumb") {
                    metadata::replace_artwork_urls(&mut tx, ep.id, "thumb", &stills).await?;
                }
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// The series' chosen episode order as a map from local to aired numbers, or `None` for
    /// TMDB's own order (also when the chosen order is not found at TMDB).
    async fn episode_order_map(
        &self,
        client: &TmdbClient,
        show: ItemId,
        tv_id: i64,
    ) -> Result<Option<HashMap<(u32, u32), (u32, u32)>>> {
        let stored = metadata::episode_order(&self.db, show).await?;
        let order = stored.as_deref().and_then(EpisodeOrder::parse).unwrap_or(EpisodeOrder::Aired);
        if order == EpisodeOrder::Aired {
            return Ok(None);
        }
        let groups = match order {
            EpisodeOrder::Group(_) => Vec::new(),
            _ => client.episode_groups(tv_id).await.unwrap_or_default(),
        };
        if let Some(id) = order.group_id(&groups) {
            match client.episode_group(id).await {
                Ok(seasons) if !seasons.is_empty() => return Ok(Some(group_map(&seasons))),
                Ok(_) | Err(Error::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        if order == EpisodeOrder::Absolute {
            let overview = client.tv_episodes_overview(tv_id).await?;
            return Ok(Some(absolute_map(&overview.seasons)));
        }
        tracing::warn!(show = show.0, order = order.as_str(), "episode order not found at TMDB");
        Ok(None)
    }

    async fn store(
        &self,
        t: &MatchTarget,
        b: MetadataBundle,
        confidence: Option<f64>,
    ) -> Result<()> {
        let update = MetadataUpdate {
            title: b.title.clone(),
            original_title: b.original_title.clone(),
            summary: b.summary.clone(),
            tagline: b.tagline.clone(),
            year: b.year.map(i64::from),
            originally_available_at: b.release_date.clone(),
            content_rating: b.content_rating.clone(),
            studio: b.studio.clone(),
            rating: b.rating,
            tmdb_id: b.tmdb_id,
            tvdb_id: b.tvdb_id,
            imdb_id: b.imdb_id.clone(),
            match_confidence: confidence,
            needs_review: confidence.map(|c| c < ACCEPT),
        }
        .without_locked(&t.locked_fields);

        let mut tx = self.db.write.begin().await?;
        metadata::apply(&mut tx, t.id, &update, now_ms()).await?;
        if !b.people.is_empty() {
            let people: Vec<PersonCredit> = b.people.iter().map(Into::into).collect();
            metadata::replace_people(&mut tx, t.id, &people).await?;
        }
        // Genres and artwork chosen by an administrator are locked like the text fields.
        let locked = |field: &str| metadata::is_locked(&t.locked_fields, field);
        if !b.genres.is_empty() && !locked("genres") {
            metadata::replace_tags(&mut tx, t.id, "genre", &b.genres).await?;
        }
        self.store_extras(&mut tx, t, &b, now_ms()).await?;
        if !b.posters.is_empty() && !locked("poster") {
            metadata::replace_artwork_urls(&mut tx, t.id, "poster", &b.posters).await?;
        }
        if !b.backdrops.is_empty() && !locked("backdrop") {
            metadata::replace_artwork_urls(&mut tx, t.id, "backdrop", &b.backdrops).await?;
        }
        for (kind, urls) in
            [("logo", &b.logos), ("banner", &b.banners), ("landscape", &b.landscapes)]
        {
            if !urls.is_empty() && !locked(kind) {
                metadata::replace_artwork_urls(&mut tx, t.id, kind, urls).await?;
            }
        }
        if t.kind == MediaKind::Show {
            metadata::inherit_content_rating(&mut tx, t.id).await?;
        }
        tx.commit().await?;
        tracing::debug!(item_id = %t.id, ?confidence, "metadata stored");
        self.events.publish(Event::ItemUpdated { item_id: t.id });
        Ok(())
    }
}

impl Matcher {
    /// Tags, studios, countries, collection, trailer, ratings and NFO locks.
    async fn store_extras(
        &self,
        tx: &mut sqlx::SqliteConnection,
        t: &MatchTarget,
        b: &MetadataBundle,
        now: i64,
    ) -> Result<()> {
        let locked = |field: &str| metadata::is_locked(&t.locked_fields, field);
        if !b.tags.is_empty() && !locked("tags") {
            metadata::replace_tags(tx, t.id, "tag", &b.tags).await?;
        }
        if !b.studios.is_empty() && !locked("studio") {
            metadata::replace_tags(tx, t.id, "studio", &b.studios).await?;
        }
        if !b.countries.is_empty() {
            metadata::replace_tags(tx, t.id, "country", &b.countries).await?;
        }
        if !b.keywords.is_empty() && !locked("tags") {
            metadata::replace_tags(tx, t.id, "keyword", &b.keywords).await?;
        }
        if b.status.is_some() || b.original_language.is_some() {
            metadata::set_details(tx, t.id, b.status.as_deref(), b.original_language.as_deref())
                .await?;
        }
        if let Some(c) = &b.collection
            && !locked("collection")
        {
            let source = if c.tmdb_id.is_some() { "tmdb" } else { "nfo" };
            metadata::join_auto_collection(
                tx,
                t.id,
                source,
                &c.name,
                c.overview.as_deref(),
                c.tmdb_id,
                now,
            )
            .await?;
        }
        if let Some(trailer) = &b.trailer
            && !locked("trailer")
        {
            metadata::set_trailer(tx, t.id, trailer).await?;
        }
        // AniList's and TVmaze's scores are kept apart from the NFO's, so each source replaces
        // only its own.
        let provider_of = |r: &crate::SourceRating| match r.source.as_str() {
            "anilist" => "anilist",
            "tvmaze" => "tvmaze",
            _ => "nfo",
        };
        for provider in ["nfo", "anilist", "tvmaze"] {
            let ratings: Vec<metadata::ItemRating> = b
                .ratings
                .iter()
                .filter(|r| provider_of(r) == provider)
                .map(|r| metadata::ItemRating {
                    source: r.source.clone(),
                    value: r.value,
                    max: r.max,
                    votes: r.votes,
                    url: r.url.clone(),
                    provider: provider.into(),
                })
                .collect();
            if !ratings.is_empty() {
                metadata::replace_ratings(tx, t.id, provider, &ratings, now).await?;
            }
        }
        metadata::add_locks(tx, t.id, &b.lock).await?;
        Ok(())
    }
}

/// A local bundle's values over online ones, field by field.
fn merge_update(local: Option<&MetadataBundle>, online: MetadataUpdate) -> MetadataUpdate {
    let Some(l) = local else { return online };
    MetadataUpdate {
        title: l.title.clone().or(online.title),
        original_title: l.original_title.clone().or(online.original_title),
        summary: l.summary.clone().or(online.summary),
        tagline: l.tagline.clone().or(online.tagline),
        year: l.year.map(i64::from).or(online.year),
        originally_available_at: l.release_date.clone().or(online.originally_available_at),
        content_rating: l.content_rating.clone().or(online.content_rating),
        studio: l.studio.clone().or(online.studio),
        rating: l.rating.or(online.rating),
        ..online
    }
}

/// What a season's folder holds locally.
struct LocalSeason {
    nfo: Option<MetadataBundle>,
    posters: Vec<String>,
    episodes: Vec<Option<MetadataBundle>>,
    thumbs: Vec<Vec<String>>,
}

/// `season.nfo`, season posters, and each episode file's NFO and still. NFOs are read only
/// with `read_nfo` (library NFO mode other than `ignore`).
fn local_episodes(
    files: &[Option<String>],
    indexes: &[(Option<i64>, Option<i64>)],
    country: &str,
    read_nfo: bool,
) -> LocalSeason {
    let folder = files.iter().flatten().find_map(|f| Path::new(f).parent());
    // Episodes in a `Season 1` folder: the show folder is above it; otherwise they sit in the
    // show folder itself.
    let (show_dir, season_dir) = match folder {
        Some(dir) if dir.file_name().and_then(|n| n.to_str()).is_some_and(is_season_folder) => {
            (dir.parent(), Some(dir))
        }
        other => (other, None),
    };
    let number = indexes.first().and_then(|(s, _)| *s);
    let posters = match (show_dir, number) {
        (Some(show), Some(n)) => find_season_posters(show, season_dir, n),
        _ => Vec::new(),
    };
    let nfo = season_dir
        .filter(|_| read_nfo)
        .and_then(|d| read_first_nfo(&[d.join("season.nfo")], country));
    let episodes = files
        .iter()
        .zip(indexes)
        .map(|(file, (season, episode))| {
            if !read_nfo {
                return None;
            }
            let path = Path::new(file.as_ref()?).with_extension("nfo");
            let text = read_nfo_text(&path)?;
            crate::nfo::parse_episode_nfo(&text, *season, *episode, country)
        })
        .collect();
    let thumbs = files
        .iter()
        .map(|f| f.as_deref().map(|f| find_episode_thumbs(Path::new(f))).unwrap_or_default())
        .collect();
    LocalSeason { nfo, posters, episodes, thumbs }
}

fn best<'a>(
    title: &str,
    year: Option<i32>,
    found: &'a [Candidate],
) -> Option<(&'a Candidate, f64)> {
    found.iter().map(|c| (c, score(title, year, c))).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Local files first, then the NFO's own image addresses.
fn add_local_art(b: &mut MetadataBundle, art: crate::LocalArtwork) {
    b.posters = [art.posters, std::mem::take(&mut b.posters)].concat();
    b.backdrops = [art.backdrops, std::mem::take(&mut b.backdrops)].concat();
    b.logos = [art.logos, std::mem::take(&mut b.logos)].concat();
    b.banners = [art.banners, std::mem::take(&mut b.banners)].concat();
    b.landscapes = [art.landscapes, std::mem::take(&mut b.landscapes)].concat();
}

/// NFO + local artwork for a movie file, or for the show folder above an episode file.
/// With `read_nfo` false (library NFO mode `ignore`) only artwork is read.
fn local_metadata(file: &Path, show: bool, country: &str, read_nfo: bool) -> MetadataBundle {
    let read_first_nfo = |paths: &[PathBuf], country: &str| {
        if read_nfo { read_first_nfo(paths, country) } else { None }
    };
    let Some(dir) = file.parent() else { return MetadataBundle::default() };
    let stem = file.file_stem().and_then(|s| s.to_str());
    if !show {
        let nfos: Vec<PathBuf> = stem
            .map(|s| dir.join(format!("{s}.nfo")))
            .into_iter()
            .chain([dir.join("movie.nfo")])
            .collect();
        let mut b = read_first_nfo(&nfos, country).unwrap_or_default();
        let art = find_local_artwork(dir, stem);
        add_local_art(&mut b, art);
        return b;
    }
    // Episode file → season folder → show folder; use the first level that has a tvshow.nfo or art.
    for level in dir.ancestors().take(3) {
        let nfo = read_first_nfo(&[level.join("tvshow.nfo")], country);
        let art = find_local_artwork(level, None);
        if nfo.is_some() || !art.is_empty() {
            let mut b = nfo.unwrap_or_default();
            add_local_art(&mut b, art);
            return b;
        }
    }
    MetadataBundle::default()
}

/// `metadata.match` job: payload `{"itemId": n}`. Queues `artwork.fetch` afterwards.
pub struct MatchHandler {
    pub matcher: Matcher,
    pub jobs: Option<JobQueue>,
}

#[async_trait]
impl JobHandler for MatchHandler {
    fn kind(&self) -> &'static str {
        kinds::METADATA_MATCH
    }

    fn concurrency(&self, _: mbl_platform::PlatformProfile) -> usize {
        2
    }

    async fn run(&self, _ctx: JobCtx, payload: serde_json::Value) -> Result<()> {
        let id = payload["itemId"]
            .as_i64()
            .map(ItemId)
            .ok_or_else(|| Error::Validation("metadata.match without itemId".into()))?;
        match self.matcher.match_item(id).await {
            // The item was removed since the job was queued.
            Err(Error::NotFound) => Ok(()),
            Err(e) => Err(e),
            Ok(()) => {
                // A show that now has a TMDB id may be the same series as another show.
                if let Ok(Some(library)) =
                    mbl_db::repo::media::top_item_library(&self.matcher.db, id).await
                    && let Err(error) =
                        mbl_db::repo::media::merge_duplicate_shows(&self.matcher.db, library).await
                {
                    tracing::warn!(%error, "could not merge duplicate shows");
                }
                if let Some(jobs) = &self.jobs {
                    jobs.enqueue(kinds::ARTWORK_FETCH, &json!({ "itemId": id }), Priority::Idle)
                        .await?;
                }
                Ok(())
            }
        }
    }
}

/// `metadata.refresh` job: payload `{"libraryId": n}` or `{"itemId": n}`; re-queues matching.
pub struct RefreshHandler {
    pub db: Db,
    pub jobs: JobQueue,
}

#[async_trait]
impl JobHandler for RefreshHandler {
    fn kind(&self) -> &'static str {
        kinds::METADATA_REFRESH
    }

    async fn run(&self, _ctx: JobCtx, payload: serde_json::Value) -> Result<()> {
        let ids = match (payload["itemId"].as_i64(), payload["libraryId"].as_i64()) {
            (Some(item), _) => vec![ItemId(item)],
            (None, Some(lib)) => metadata::top_level_items(&self.db, LibraryId(lib)).await?,
            _ => {
                return Err(Error::Validation("metadata.refresh needs itemId or libraryId".into()));
            }
        };
        for id in ids {
            self.jobs
                .enqueue(kinds::METADATA_MATCH, &json!({ "itemId": id }), Priority::Normal)
                .await?;
        }
        Ok(())
    }
}
