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
    OnlineSeriesHit, OnlineWatchProvider, PlayOnlineEpisode,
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
const PAGES_PER_PROVIDER: usize = 4;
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
        let (results, (watch_on, watch_region, watch_link)) =
            tokio::join!(join_all(runs), self.watch_on(&tmdb, tmdb_id));

        let mut by_episode: BTreeMap<u32, Vec<OnlineEpisodeSource>> = BTreeMap::new();
        // Plugins first, so a video both found keeps the plugin's label; reports keep the
        // providers' order.
        let mut merged: Vec<_> = providers.iter().zip(results).enumerate().collect();
        merged.sort_by_key(|(_, ((id, _), _))| id == GENERIC_PROVIDER);
        let mut reports: Vec<(usize, OnlineProviderReport)> = Vec::new();
        for (order, ((id, name), result)) in merged {
            match result {
                Ok(found) => {
                    reports.push((
                        order,
                        OnlineProviderReport {
                            id: id.clone(),
                            name: name.clone(),
                            pages: found.pages,
                            episodes: found.episodes.len() as u32,
                            error: None,
                        },
                    ));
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
                Err(error) => reports.push((
                    order,
                    OnlineProviderReport {
                        id: id.clone(),
                        name: name.clone(),
                        pages: 0,
                        episodes: 0,
                        error: Some(error.chars().take(300).collect()),
                    },
                )),
            }
        }
        reports.sort_by_key(|(order, _)| *order);
        let reports: Vec<OnlineProviderReport> = reports.into_iter().map(|(_, r)| r).collect();
        // A link that only plays on its own site becomes playable when an extractor plugin
        // handles that site; the extractor resolves it when it is played.
        if let Some(admin) = &self.plugin_admin {
            let mut known: HashMap<String, bool> = HashMap::new();
            for source in by_episode.values_mut().flatten() {
                if source.restriction.is_none() {
                    continue;
                }
                let Some(host) = Url::parse(&source.url)
                    .ok()
                    .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
                else {
                    continue;
                };
                let handled = match known.get(&host) {
                    Some(handled) => *handled,
                    None => {
                        let handled = !admin.host().extractors_for(&host).await.is_empty();
                        known.insert(host, handled);
                        handled
                    }
                };
                if handled {
                    source.restriction = None;
                }
            }
        }
        for sources in by_episode.values_mut() {
            // Direct streams first, restricted sites last, bare search links after providers.
            sources.sort_by_key(|s| {
                (s.restriction.is_some(), s.stream_url.is_none(), s.provider == GENERIC_PROVIDER)
            });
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
            watch_on,
            watch_region,
            watch_link,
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

    /// MBL's own path: a few targeted web searches for the show, episode numbers read from
    /// the hits' titles (as links), and structured episode lists read from the best pages.
    async fn generic_season(
        &self,
        actor: &Actor,
        wanted: &TitleRef,
    ) -> std::result::Result<Found, String> {
        let title = wanted.title.clone().unwrap_or_default();
        let season = wanted.season.unwrap_or(1);
        let names: Vec<String> =
            [Some(title.clone()), wanted.original_title.clone().filter(|o| *o != title)]
                .into_iter()
                .flatten()
                .collect();
        let mut queries = vec![
            (format!("\"{title}\" season {season} episode"), format!("{title} season {season}")),
            (format!("\"{title}\" full episode"), format!("{title} episode")),
        ];
        if let Some(original) = names.get(1) {
            queries.push((format!("\"{original}\" {season}"), original.clone()));
        }
        let mut found = Found::default();
        let mut pages: Vec<OnlineSource> = Vec::new();
        let mut errors = Vec::new();
        let mut answered = false;
        for (searx, plain) in &queries {
            let hits = match self.remote_hits(searx, plain, true).await {
                Ok((_, hits)) => {
                    answered = true;
                    hits
                }
                Err(error) => {
                    errors.push(error.to_string());
                    continue;
                }
            };
            for hit in hits {
                let Ok(url) = public_url(&hit.url) else { continue };
                let mut item = source(url.as_str());
                item.title = metadata::text(&hit.title, 300);
                if search::info_site(&item.url) || !names.iter().any(|n| search::matches(&item, n))
                {
                    continue;
                }
                // A hit titled like one episode ("Full Episode 3 | Show") is a link to it.
                if let Some((s, number)) = search::episode_in_title(&item.title)
                    && s.is_none_or(|s| s == season)
                {
                    found.episodes.entry(number).or_insert((
                        item.url.clone(),
                        None,
                        Some("Found by web search".into()),
                    ));
                }
                if search::looks_like_episodes(&item) && !pages.iter().any(|p| p.url == item.url) {
                    pages.push(item);
                }
            }
        }
        if !answered {
            return Err(errors.into_iter().next().unwrap_or_else(|| "search failed".into()));
        }
        // The viewer's own earlier inspections of this show come first.
        let personal = self.repo.recent(actor.user_id).await.unwrap_or_default();
        let mut candidates: Vec<OnlineSource> = personal
            .into_iter()
            .filter(|s| names.iter().any(|n| search::matches(s, n)))
            .take(2)
            .collect();
        candidates.extend(pages);
        for candidate in candidates.into_iter().take(PAGES_PER_PROVIDER) {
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
                    let entry =
                        found.episodes.entry(number).or_insert((episode.url.clone(), None, None));
                    // A structured listing beats a search-title guess.
                    if entry.2.is_some() {
                        *entry = (episode.url.clone(), None, None);
                    }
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

    /// Where the show can be watched in the configured region, from TMDB. Errors only cost
    /// the "Available on" row.
    async fn watch_on(
        &self,
        tmdb: &TmdbClient,
        tmdb_id: i64,
    ) -> (Vec<OnlineWatchProvider>, Option<String>, Option<String>) {
        let region = self.watch_region().await;
        match tmdb.tv_watch_providers(tmdb_id, &region).await {
            Ok(found) => (
                found
                    .providers
                    .into_iter()
                    .map(|p| OnlineWatchProvider { name: p.name, logo: p.logo, kind: p.kind })
                    .collect(),
                Some(region),
                found.link,
            ),
            Err(error) => {
                tracing::info!(target: "mbl::online", tmdb_id, error = %error, "watch providers unavailable");
                (Vec::new(), Some(region), None)
            }
        }
    }

    /// WebDrama's `watchRegion`, otherwise the server's age-rating country, otherwise US.
    async fn watch_region(&self) -> String {
        let configured = self.plugins.get_config("webdrama").await.ok().and_then(|c| {
            c.settings.get("watchRegion").and_then(|v| v.as_str()).map(str::to_owned)
        });
        let fallback = mbl_db::repo::settings::SettingsRepo::new(self.db.clone())
            .get(mbl_metadata::CERTIFICATION_COUNTRY_KEY)
            .await
            .ok()
            .flatten();
        [configured, fallback]
            .into_iter()
            .flatten()
            .map(|c| c.trim().to_ascii_uppercase())
            .find(|c| c.len() == 2 && c.chars().all(|ch| ch.is_ascii_uppercase()))
            .unwrap_or_else(|| "US".into())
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
                let input = OnlineResolveInput {
                    url: hit.url.clone(),
                    wanted: Some(wanted.clone()),
                    separate_audio: false,
                };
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
        let limit = super::hls::Limit::of(request.profile.as_deref())?;
        // Before the site is asked for anything.
        self.has_room(auth).await?;
        // (stream, separate audio, request headers), best first.
        let mut candidates: Vec<Candidate> = request
            .stream_url
            .iter()
            .map(|url| Candidate { url: url.clone(), ..Default::default() })
            .collect();
        let mut restriction = None;
        // What the provider said the page is, for the song (karaoke K7).
        let mut music: Option<mbl_core::plugin_api::OnlineMusic> = None;
        let mut page_title: Option<String> = None;
        let mut skip: Vec<mbl_core::plugin_api::SkipSegment> = Vec::new();
        // Subtitles the provider's page offers (P5), with the headers its streams need.
        let mut subtitles: Vec<mbl_core::plugin_api::OnlineSubtitle> = Vec::new();
        let mut subtitle_headers: Vec<(&'static str, String)> = Vec::new();
        if request.provider != GENERIC_PROVIDER
            && let Some(admin) = &self.plugin_admin
            && admin
                .host()
                .with_capability(Capability::OnlineResolve)
                .await
                .contains(&request.provider)
        {
            let settings = within(admin.settings_for(&request.provider).await, limit);
            let input =
                OnlineResolveInput { url: request.url.clone(), wanted: None, separate_audio: true };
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
                music = page.music;
                skip = page.skip;
                page_title = page.title.and_then(|t| t.title);
                subtitles = page.subtitles;
                if let Some(first) = page.streams.first() {
                    subtitle_headers = super::http::stream_headers(&first.headers);
                }
                candidates.extend(page.streams.into_iter().map(candidate).take(3));
            }
        }
        let mut last = Error::Unavailable("No playable source was found for this episode".into());
        if let Some(mut playback) =
            self.start_first(auth, &request.url, candidates, limit, &mut last).await
        {
            self.attach_subtitles(&mut playback, &subtitles, &subtitle_headers).await;
            playback.skip = skippable(skip);
            self.note_series(auth, &request).await;
            let title = page_title.as_deref();
            self.note_song(&mut playback, &request, music.as_ref(), title).await;
            self.name_play(&playback, request.series.as_ref(), page_title.as_deref()).await;
            return Ok(playback);
        }
        let host = Url::parse(&request.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default();
        // Extractor plugins for the page's site (for example yt-dlp for YouTube), only when
        // nothing before them played.
        let mut refused = false;
        let mut why_not = None;
        if let Some(admin) = &self.plugin_admin {
            for id in admin.host().extractors_for(&host).await {
                if id == request.provider {
                    continue;
                }
                let settings = within(admin.settings_for(&id).await, limit);
                let input = OnlineResolveInput {
                    url: request.url.clone(),
                    wanted: None,
                    separate_audio: true,
                };
                match admin
                    .host()
                    .call_as::<_, OnlineResolveOutput>(
                        &id,
                        Capability::OnlineResolve,
                        "resolve",
                        settings,
                        &input,
                    )
                    .await
                {
                    Ok(page) if !page.streams.is_empty() => {
                        restriction = None;
                        let headers = super::http::stream_headers(&page.streams[0].headers);
                        let offered = if page.subtitles.is_empty() {
                            subtitles.clone()
                        } else {
                            page.subtitles
                        };
                        let music = page.music.or(music.clone());
                        let page_skip = page.skip;
                        let title = page.title.and_then(|t| t.title).or(page_title.clone());
                        let streams = page.streams.into_iter().map(candidate).take(3).collect();
                        if let Some(mut playback) =
                            self.start_first(auth, &request.url, streams, limit, &mut last).await
                        {
                            self.attach_subtitles(&mut playback, &offered, &headers).await;
                            playback.skip = skippable(page_skip);
                            self.note_series(auth, &request).await;
                            self.note_song(
                                &mut playback,
                                &request,
                                music.as_ref(),
                                title.as_deref(),
                            )
                            .await;
                            self.name_play(&playback, request.series.as_ref(), title.as_deref())
                                .await;
                            return Ok(playback);
                        }
                    }
                    Ok(_) => {}
                    Err(error) => {
                        tracing::info!(target: "mbl::online", plugin = %id, error = %error, "extractor could not resolve the page");
                        if let mbl_plugins::CallError::Plugin(e) = &error {
                            why_not = why_not.or(e.reason.as_deref().and_then(why_not_played));
                        }
                        refused |= matches!(
                            &error,
                            // Paused: it was refused several times in a row.
                            mbl_plugins::CallError::Paused { .. }
                        ) || matches!(
                            &error,
                            mbl_plugins::CallError::Plugin(e)
                                if e.code == mbl_core::plugin_api::PluginErrorCode::Unavailable
                        );
                    }
                }
            }
        }
        // The page itself, when MBL can read media from it.
        if let Some(playback) = self
            .start_first(
                auth,
                &request.url,
                vec![Candidate { url: request.url.clone(), ..Default::default() }],
                limit,
                &mut last,
            )
            .await
        {
            self.note_series(auth, &request).await;
            self.name_play(&playback, request.series.as_ref(), page_title.as_deref()).await;
            return Ok(playback);
        }
        // Another playback took the last place meanwhile: that is why, not the site.
        self.has_room(auth).await?;
        if let Some(why) = restriction {
            return Err(Error::Unavailable(format!(
                "This site only plays on its own website ({why})"
            )));
        }
        // The extractor knows the site; "nothing playable on the page" would hide its answer.
        if let Some(why) = why_not {
            return Err(Error::Unavailable(why.into()));
        }
        if refused {
            return Err(Error::Unavailable(
                "The site refused to play this video right now. Try again in a while, or choose another video.".into(),
            ));
        }
        Err(last)
    }

    /// Remember the show for the viewer's "Online series" row (best effort).
    async fn note_series(&self, auth: &Authenticated, request: &PlayOnlineEpisode) {
        let Some(series) = &request.series else { return };
        let poster_ok = series
            .poster
            .as_deref()
            .is_none_or(|p| p.len() <= 512 && (p.starts_with("https://") || p.starts_with('/')));
        if series.tmdb_id <= 0
            || series.title.trim().is_empty()
            || series.title.len() > 300
            || !poster_ok
        {
            return;
        }
        if let Err(error) = self.repo.note_series(auth.actor.user_id, series).await {
            tracing::warn!(target: "mbl::online", %error, "could not remember the online series");
        }
    }

    /// Shows the viewer watched in WebTV "By series", latest first.
    pub async fn recent_series(
        &self,
        actor: &Actor,
    ) -> Result<Vec<mbl_core::online::OnlineRecentSeries>> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        self.repo.recent_series(actor.user_id, 20).await
    }

    /// Take a show off the viewer's "Online series" row.
    pub async fn forget_series(&self, actor: &Actor, tmdb_id: i64) -> Result<()> {
        Self::authorize(actor)?;
        if !self.repo.forget_series(actor.user_id, tmdb_id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// Starts the first of `streams` (stream, separate audio) that plays; failures are logged
    /// and the latest kept in `last`. Resume and history follow `page`, not the stream address
    /// (which a site like YouTube signs anew for every visit).
    async fn start_first(
        &self,
        auth: &Authenticated,
        page: &str,
        mut streams: Vec<Candidate>,
        limit: Option<super::hls::Limit>,
        last: &mut Error,
    ) -> Option<OnlinePlayback> {
        streams.dedup();
        if let Some(limit) = limit {
            limit.order(&mut streams, |s| s.height);
        }
        for Candidate { url, audio, headers, height } in streams {
            let combined = audio.is_some();
            let started = match audio {
                Some(audio) => self.start_combined(auth, page, &url, &audio, &headers).await,
                None => self.start_online_for(auth, &url, Some(page), &headers, limit).await,
            };
            match started {
                Ok(mut playback) => {
                    playback.height = playback.height.or(height);
                    return Some(playback);
                }
                Err(error) => {
                    tracing::info!(
                        target: "mbl::online",
                        combined,
                        error = %error,
                        "a stream for the episode could not be started"
                    );
                    *last = error;
                }
            }
        }
        None
    }
}

/// A stream to try, with its separate audio and the request headers it needs.
#[derive(Default, PartialEq)]
struct Candidate {
    url: String,
    audio: Option<String>,
    headers: Vec<(&'static str, String)>,
    height: Option<u32>,
}

fn candidate(s: mbl_core::plugin_api::StreamCandidate) -> Candidate {
    let headers = super::http::stream_headers(&s.headers);
    Candidate { url: s.url, audio: s.audio_url, headers, height: s.height }
}

/// A plugin's settings with its `maxHeight` (1080 when unset) lowered to what the Cast receiver
/// takes.
fn within(mut settings: serde_json::Value, limit: Option<super::hls::Limit>) -> serde_json::Value {
    if let (Some(limit), Some(all)) = (limit, settings.as_object_mut()) {
        let own = all.get("maxHeight").and_then(serde_json::Value::as_u64).unwrap_or(1080);
        all.insert("maxHeight".into(), own.min(limit.max_height().into()).into());
    }
    settings
}

/// MBL's page reader result in the resolver's shape.
/// The parts worth skipping: a second or longer, in order.
fn skippable(
    mut parts: Vec<mbl_core::plugin_api::SkipSegment>,
) -> Vec<mbl_core::plugin_api::SkipSegment> {
    parts.retain(|p| p.end_ms >= p.start_ms.saturating_add(1_000));
    parts.sort_by_key(|p| p.start_ms);
    parts.truncate(20);
    parts
}

/// What the viewer hears for an extractor's reason, and what helps.
fn why_not_played(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "signIn" => {
            "The site asks this server to sign in before it plays more videos. Try again in a while. An administrator can give the plugin an account's cookies: see the setup guide under Plugins."
        }
        "ageLimit" => {
            "This video has an age limit, so the site only plays it signed in. Choose another video, or ask an administrator to give the plugin an account's cookies."
        }
        "cookiesRejected" => {
            "The site no longer accepts the plugin's cookies. An administrator needs to export cookies.txt again."
        }
        "busy" => {
            "The site is limiting this server because of many requests. Try again in an hour."
        }
        "private" => "This video is private. Choose another video.",
        "membersOnly" => "This video is only for the channel's members. Choose another video.",
        "region" => "This video is not available in the server's country. Choose another video.",
        "notStarted" => "This video has not started yet. Try again when it has.",
        "removed" => "This video is no longer available. Choose another video.",
        _ => return None,
    })
}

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
                audio_url: None,
                headers: Default::default(),
            })
            .collect(),
        subtitles: Vec::new(),
        restriction: matches!(source.availability, Availability::Restricted)
            .then(|| source.detail.clone()),
        music: None,
        skip: Vec::new(),
    }
}
