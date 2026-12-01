//! Finding episodes from a show's known episode list: pick the show on TMDB, then ask every
//! source provider (plugins with `online.search`, and MBL's own page reader) for pages with
//! that season, and map the episodes they list onto TMDB's numbering.
//!
//! Nothing here plays anything: sources are verified by `start_online` when played.

use std::collections::{BTreeMap, HashMap};

use futures_util::future::join_all;
use mbl_core::UserId;
use mbl_core::online::{
    OnlineEpisodeSource, OnlinePlayback, OnlineProviderReport, OnlineSeason, OnlineSeasonEpisode,
    OnlineSeriesHit, PlayOnlineEpisode,
};
use mbl_core::plugin_api::{
    Capability, ExternalIds, OnlineResolveInput, OnlineResolveOutput, OnlineSearchInput,
    OnlineSearchOutput, TitleKind, TitleRef,
};
use mbl_metadata::{TmdbClient, TmdbConfig};

use super::*;
use crate::auth::Authenticated;

/// MBL's own page reader as a source provider.
pub const GENERIC_PROVIDER: &str = "mbl.generic-web";
const SEASON_TTL: Duration = Duration::from_secs(30 * 60);
const PAGES_PER_PROVIDER: usize = 3;
const PROVIDER_DEADLINE: Duration = Duration::from_secs(40);

pub(super) type SeasonCache = HashMap<(UserId, i64, u32), (Instant, OnlineSeason)>;

/// The pages and episodes one provider found.
#[derive(Default)]
struct Found {
    pages: u32,
    /// Episode number → (page, direct stream, restriction).
    episodes: BTreeMap<u32, (String, Option<String>, Option<String>)>,
}

impl OnlineService {
    /// Use installed plugins as source providers.
    pub fn with_plugin_admin(mut self, admin: crate::plugin_admin::PluginAdminService) -> Self {
        self.plugin_admin = Some(admin);
        self
    }

    async fn tmdb(&self) -> Result<TmdbClient> {
        let settings = mbl_db::repo::settings::SettingsRepo::new(self.db.clone());
        let key = settings.get("tmdb_api_key").await?.unwrap_or_default().trim().to_owned();
        if key.is_empty() {
            return Err(Error::Validation(
                "Searching by series needs a TMDB API key under Server settings".into(),
            ));
        }
        let mut config = TmdbConfig::new(key, "en-US");
        if let Some(base) = settings.get("tmdb_base_url").await?.filter(|b| !b.is_empty()) {
            config.base_url = base;
        }
        TmdbClient::new(config)
    }

    /// Shows matching `query` on TMDB.
    pub async fn find_series(&self, actor: &Actor, query: &str) -> Result<Vec<OnlineSeriesHit>> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
        if !(2..=160).contains(&query.chars().count()) || query.chars().any(char::is_control) {
            return Err(Error::Validation("Search title must contain 2–160 characters".into()));
        }
        let hits = self.tmdb().await?.search_tv_hits(&query).await?;
        Ok(hits
            .into_iter()
            .take(12)
            .map(|h| OnlineSeriesHit {
                tmdb_id: h.tmdb_id,
                title: h.title,
                original_title: h.original_title,
                year: h.year,
                overview: h.overview,
                poster: h.poster,
                origin_country: h.origin_country,
            })
            .collect())
    }

    /// Episodes of one season with the sources every provider found for them.
    pub async fn series_season(
        &self,
        actor: &Actor,
        tmdb_id: i64,
        season: u32,
        refresh: bool,
    ) -> Result<OnlineSeason> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        if !(1..=200).contains(&season) || tmdb_id <= 0 {
            return Err(Error::Validation("Unknown season".into()));
        }
        let key = (actor.user_id, tmdb_id, season);
        if !refresh
            && let Some((at, cached)) = self.seasons.lock().await.get(&key)
            && at.elapsed() < SEASON_TTL
        {
            return Ok(cached.clone());
        }
        let tmdb = self.tmdb().await?;
        let show = tmdb.tv(tmdb_id).await?;
        let overview = tmdb.tv_episodes_overview(tmdb_id).await?;
        let listing = tmdb.season(tmdb_id, season).await?;
        let title = show.title.clone().unwrap_or_default();
        let wanted = TitleRef {
            kind: TitleKind::Season,
            ids: ExternalIds {
                tmdb: Some(tmdb_id),
                imdb: show.imdb_id.clone(),
                tvdb: show.tvdb_id,
                ..ExternalIds::default()
            },
            title: Some(title.clone()),
            original_title: show.original_title.clone(),
            year: show.year,
            season: Some(season),
            episode: None,
            series_ids: None,
            language: None,
        };

        // Every provider runs at the same time; a slow or broken one only costs its own part.
        let mut providers: Vec<(String, String)> =
            vec![(GENERIC_PROVIDER.into(), "Web search".into())];
        if let Some(admin) = &self.plugin_admin {
            let names: HashMap<String, String> = admin
                .host()
                .status()
                .await
                .into_iter()
                .map(|s| (s.manifest.id.clone(), s.manifest.name.clone()))
                .collect();
            for id in admin.host().with_capability(Capability::OnlineSearch).await {
                let name = names.get(&id).cloned().unwrap_or_else(|| id.clone());
                providers.push((id, name));
            }
        }
        let runs = providers.iter().map(|(id, _)| {
            let wanted = wanted.clone();
            async move {
                let work = async {
                    if id == GENERIC_PROVIDER {
                        self.generic_season(actor, &wanted).await
                    } else {
                        self.plugin_season(actor, id, &wanted).await
                    }
                };
                match tokio::time::timeout(PROVIDER_DEADLINE, work).await {
                    Ok(result) => result,
                    Err(_) => Err("timed out".to_string()),
                }
            }
        });
        let results = join_all(runs).await;

        let mut reports = Vec::new();
        let mut by_episode: BTreeMap<u32, Vec<OnlineEpisodeSource>> = BTreeMap::new();
        for ((id, name), result) in providers.iter().zip(results) {
            match result {
                Ok(found) => {
                    reports.push(OnlineProviderReport {
                        id: id.clone(),
                        name: name.clone(),
                        pages: found.pages,
                        episodes: found.episodes.len() as u32,
                        error: None,
                    });
                    for (number, (url, stream_url, restriction)) in found.episodes {
                        let sources = by_episode.entry(number).or_default();
                        if sources.iter().any(|s| s.url == url) {
                            continue;
                        }
                        sources.push(OnlineEpisodeSource {
                            provider: id.clone(),
                            provider_name: name.clone(),
                            url,
                            stream_url,
                            restriction,
                        });
                    }
                }
                Err(error) => reports.push(OnlineProviderReport {
                    id: id.clone(),
                    name: name.clone(),
                    pages: 0,
                    episodes: 0,
                    error: Some(error.chars().take(300).collect()),
                }),
            }
        }
        for sources in by_episode.values_mut() {
            // Direct streams first, restricted sites last.
            sources.sort_by_key(|s| (s.restriction.is_some(), s.stream_url.is_none()));
        }

        let result = OnlineSeason {
            tmdb_id,
            title,
            original_title: show.original_title,
            season,
            seasons: overview.seasons.iter().map(|s| s.number).filter(|n| *n > 0).collect(),
            poster: listing.poster.or_else(|| show.posters.first().cloned()),
            episodes: listing
                .episodes
                .into_iter()
                .map(|e| OnlineSeasonEpisode {
                    sources: by_episode.remove(&e.number).unwrap_or_default(),
                    number: e.number,
                    title: e.title,
                    air_date: e.air_date,
                    still: e.still,
                })
                .collect(),
            providers: reports,
            checked_at: mbl_core::time::now_ms(),
        };
        let mut cache = self.seasons.lock().await;
        cache.retain(|_, (at, _)| at.elapsed() < SEASON_TTL);
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(key, (Instant::now(), result.clone()));
        Ok(result)
    }

    /// MBL's own path: web search for the show, then read structured episode lists from the
    /// best pages (and the viewer's earlier inspections).
    async fn generic_season(
        &self,
        actor: &Actor,
        wanted: &TitleRef,
    ) -> std::result::Result<Found, String> {
        let title = wanted.title.clone().unwrap_or_default();
        let season = wanted.season.unwrap_or(1);
        let mut found = Found::default();
        let response = self
            .search(actor, &format!("{title} season {season}"))
            .await
            .map_err(|e| e.to_string())?;
        let names: Vec<String> =
            [Some(title.clone()), wanted.original_title.clone()].into_iter().flatten().collect();
        let candidates: Vec<OnlineSource> = response
            .indexed
            .into_iter()
            .chain(response.results)
            .filter(|s| names.iter().any(|n| search::matches(s, n)))
            .take(PAGES_PER_PROVIDER)
            .collect();
        for candidate in candidates {
            let page = match self.inspect(actor, &candidate.url).await {
                Ok(page) => page,
                Err(_) => continue,
            };
            found.pages += 1;
            if page.season_number.is_some_and(|s| s != season) {
                continue;
            }
            for episode in &page.episodes {
                if episode.season_number.is_some_and(|s| s != season) {
                    continue;
                }
                if let Some(number) = episode.episode_number {
                    found.episodes.entry(number).or_insert((episode.url.clone(), None, None));
                }
            }
            if page.kind == "episode"
                && let Some(number) = page.episode_number
            {
                let stream = (page.availability == Availability::MediaDetected)
                    .then(|| page.media_url.clone())
                    .flatten();
                found.episodes.insert(number, (page.url.clone(), stream, None));
            }
        }
        Ok(found)
    }

    /// A plugin's path: its own search, then its own resolver (or MBL's page reader).
    async fn plugin_season(
        &self,
        actor: &Actor,
        id: &str,
        wanted: &TitleRef,
    ) -> std::result::Result<Found, String> {
        let admin = self.plugin_admin.as_ref().ok_or("plugins are not available")?;
        let host = admin.host();
        let settings = admin.settings_for(id).await;
        let input = OnlineSearchInput {
            query: None,
            title: Some(wanted.clone()),
            alternative_titles: wanted.original_title.iter().cloned().collect(),
            limit: PAGES_PER_PROVIDER as u32,
        };
        let hits: OnlineSearchOutput = host
            .call_as(id, Capability::OnlineSearch, "search", settings.clone(), &input)
            .await
            .map_err(|e| e.to_string())?;
        let can_resolve =
            host.with_capability(Capability::OnlineResolve).await.iter().any(|p| p.as_str() == id);
        let season = wanted.season.unwrap_or(1);
        let mut found = Found::default();
        for hit in hits.hits.into_iter().take(PAGES_PER_PROVIDER) {
            if public_url(&hit.url).is_err() {
                continue;
            }
            let page: OnlineResolveOutput = if can_resolve {
                let input =
                    OnlineResolveInput { url: hit.url.clone(), wanted: Some(wanted.clone()) };
                match host
                    .call_as(id, Capability::OnlineResolve, "resolve", settings.clone(), &input)
                    .await
                {
                    Ok(page) => page,
                    Err(_) => continue,
                }
            } else {
                match self.inspect(actor, &hit.url).await {
                    Ok(source) => resolve_from_source(&source),
                    Err(_) => continue,
                }
            };
            found.pages += 1;
            for episode in page.episodes {
                if episode.season.is_some_and(|s| s != season) || public_url(&episode.url).is_err()
                {
                    continue;
                }
                if let Some(number) = episode.episode {
                    found.episodes.entry(number).or_insert((
                        episode.url,
                        None,
                        page.restriction.clone(),
                    ));
                }
            }
            // A page that is itself one episode, with streams.
            if let Some(title) = &page.title
                && title.kind == TitleKind::Episode
                && title.season.is_none_or(|s| s == season)
                && let Some(number) = title.episode
            {
                let stream =
                    page.streams.iter().find(|s| public_url(&s.url).is_ok()).map(|s| s.url.clone());
                found.episodes.insert(number, (hit.url.clone(), stream, page.restriction.clone()));
            }
        }
        Ok(found)
    }

    /// Play one episode source: a direct stream when the provider gave one, otherwise the
    /// provider resolves the page (or MBL reads it). Every address is verified as usual.
    pub async fn play_episode(
        &self,
        auth: &Authenticated,
        request: PlayOnlineEpisode,
    ) -> Result<OnlinePlayback> {
        Self::authorize(&auth.actor)?;
        self.require_enabled().await?;
        let mut candidates: Vec<String> = request.stream_url.iter().cloned().collect();
        let mut restriction = None;
        if request.provider != GENERIC_PROVIDER
            && let Some(admin) = &self.plugin_admin
            && admin
                .host()
                .with_capability(Capability::OnlineResolve)
                .await
                .contains(&request.provider)
        {
            let settings = admin.settings_for(&request.provider).await;
            let input = OnlineResolveInput { url: request.url.clone(), wanted: None };
            if let Ok(page) = admin
                .host()
                .call_as::<_, OnlineResolveOutput>(
                    &request.provider,
                    Capability::OnlineResolve,
                    "resolve",
                    settings,
                    &input,
                )
                .await
            {
                restriction = page.restriction.clone();
                candidates.extend(page.streams.into_iter().map(|s| s.url).take(3));
            }
        }
        candidates.push(request.url.clone());
        candidates.dedup();
        let mut last = Error::Unavailable("No playable source was found for this episode".into());
        for url in candidates {
            match self.start_online(auth, &url).await {
                Ok(playback) => return Ok(playback),
                Err(error) => last = error,
            }
        }
        if let Some(why) = restriction {
            return Err(Error::Unavailable(format!(
                "This site only plays on its own website ({why})"
            )));
        }
        Err(last)
    }
}

/// MBL's page reader result in the resolver's shape.
fn resolve_from_source(source: &OnlineSource) -> OnlineResolveOutput {
    let kind = match source.kind.as_str() {
        "episode" => TitleKind::Episode,
        "season" => TitleKind::Season,
        "movie" => TitleKind::Movie,
        _ => TitleKind::Series,
    };
    OnlineResolveOutput {
        title: Some(TitleRef {
            kind,
            ids: ExternalIds::default(),
            title: source.series_title.clone().or(Some(source.title.clone())),
            original_title: None,
            year: None,
            season: source.season_number,
            episode: source.episode_number,
            series_ids: None,
            language: None,
        }),
        episodes: source
            .episodes
            .iter()
            .map(|e| mbl_core::plugin_api::OnlineEpisode {
                url: e.url.clone(),
                season: e.season_number,
                episode: e.episode_number,
                title: Some(e.title.clone()),
            })
            .collect(),
        streams: source
            .media_url
            .iter()
            .filter(|_| source.availability == Availability::MediaDetected)
            .map(|url| mbl_core::plugin_api::StreamCandidate {
                url: url.clone(),
                format: mbl_core::plugin_api::StreamFormat::Mp4,
                height: None,
                language: None,
                headers: Default::default(),
            })
            .collect(),
        subtitles: Vec::new(),
        restriction: matches!(source.availability, Availability::Restricted)
            .then(|| source.detail.clone()),
    }
}
