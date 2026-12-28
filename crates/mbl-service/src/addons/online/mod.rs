//! Internet title discovery and bounded public-source inspection, independent of private libraries.
mod ahead;
mod dash;
mod details;
pub(crate) mod duckduckgo;
mod hls;
mod http;
mod metadata;
mod mp4_index;
mod probe;
mod saved;
pub(crate) mod search;
pub mod series;
mod session;
pub mod setup;
pub mod songs;
#[cfg(test)]
mod tests;
pub mod versions;

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mbl_core::online::{OnlineAvailability as Availability, OnlineSearchResponse, OnlineSource};
use mbl_core::plugin_api::{
    Capability, OnlineSearchInput, OnlineSearchOutput, PluginErrorCode, WebSearchInput,
};
use mbl_core::{Actor, Error, LibraryAccess, Result};
use mbl_db::{Db, repo::online::OnlineRepo};
use mbl_plugins::CallError;
use reqwest::Url;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, Semaphore};

use self::http::{Fetched, OnlineHttp, PublicHttp};
pub(crate) use self::http::{public_ip, public_url};
use crate::PluginService;

const SEARCH_URL: &str = "https://api.mwmbl.org/api/v2/search/";
const MAX_SAMPLE: usize = 4 * 1024 * 1024;

/// A search hit; the fields are named as in SearXNG's answer.
#[derive(Debug, Clone, Default, Deserialize)]
struct Hit {
    url: String,
    title: String,
    #[serde(default)]
    content: String,
    #[serde(default, rename = "length", deserialize_with = "details::length")]
    duration_ms: Option<u64>,
    #[serde(default, rename = "author", deserialize_with = "details::words")]
    channel: Option<String>,
    #[serde(default, rename = "publishedDate", deserialize_with = "details::date")]
    published_at: Option<i64>,
    #[serde(default, deserialize_with = "details::words")]
    thumbnail: Option<String>,
}
#[derive(Deserialize)]
struct SearchDocument {
    results: Vec<Hit>,
}
/// Brave Search API answer: web results and video results.
#[derive(Deserialize, Default)]
struct BraveDocument {
    #[serde(default)]
    web: BraveSection,
    #[serde(default)]
    videos: BraveSection,
}
#[derive(Deserialize, Default)]
struct BraveSection {
    #[serde(default)]
    results: Vec<BraveResult>,
}
#[derive(Deserialize)]
struct BraveResult {
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default, deserialize_with = "details::date")]
    page_age: Option<i64>,
    #[serde(default)]
    video: BraveVideo,
    #[serde(default)]
    thumbnail: BravePicture,
}
#[derive(Deserialize, Default)]
struct BraveVideo {
    #[serde(default, deserialize_with = "details::length")]
    duration: Option<u64>,
    #[serde(default, deserialize_with = "details::words")]
    creator: Option<String>,
}
#[derive(Deserialize, Default)]
struct BravePicture {
    #[serde(default, deserialize_with = "details::words")]
    src: Option<String>,
}
impl BraveDocument {
    fn hits(self) -> Vec<Hit> {
        self.web
            .results
            .into_iter()
            .chain(self.videos.results)
            .map(|r| Hit {
                url: r.url,
                title: r.title,
                content: r.description,
                duration_ms: r.video.duration,
                channel: r.video.creator,
                published_at: r.page_age,
                thumbnail: r.thumbnail.src,
            })
            .collect()
    }
}
/// A plugin's hits; addresses and texts are checked like any other provider's.
fn plugin_hits(out: OnlineSearchOutput, most: usize) -> Vec<Hit> {
    out.hits
        .into_iter()
        .take(most)
        .map(|h| Hit {
            url: h.url,
            title: h.title,
            content: h.summary.unwrap_or_default(),
            duration_ms: h.duration_ms,
            ..Hit::default()
        })
        .collect()
}

#[derive(Debug, Clone)]
struct CachedSearch {
    query: String,
    at: Instant,
    hits: Vec<Hit>,
}

/// How long a check waits for its turn; with the check's own 18 s it ends before clients give up.
const INSPECTION_WAIT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });

/// What the log may say about an address: its host. The rest can hold the household's IP
/// address and signatures (YouTube's streams, in the path too) and shows what someone watched.
pub fn host_of(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| "(no address)".to_owned())
}

#[derive(Debug, Clone)]
pub struct OnlineService {
    repo: OnlineRepo,
    http: Arc<dyn OnlineHttp>,
    searches: Arc<Mutex<VecDeque<CachedSearch>>>,
    last_search: Arc<Mutex<Option<Instant>>>,
    inspections: Arc<Semaphore>,
    details: details::Details,
    plugins: PluginService,
    tools: Option<mbl_probe::FfTools>,
    db: Db,
    sessions: Arc<Mutex<std::collections::HashMap<String, session::Session>>>,
    transfers: Arc<Semaphore>,
    plugin_admin: Option<crate::plugin_admin::PluginAdminService>,
    /// The SearXNG MBL runs itself, when it is on.
    searxng: crate::searxng::OwnSearxng,
    seasons: Arc<Mutex<series::SeasonCache>>,
    /// Voice separation for videos (karaoke K7 Y5).
    stems: Option<crate::stems::StemService>,
    /// Karaoke files MBL makes itself.
    made: Option<crate::karaoke_made::KaraokeMadeService>,
    /// Karaoke versions being compared with their original (Y7d).
    matching: versions::Matching,
    /// Videos waiting to be separated before their turn (Y7e).
    ahead: ahead::Ahead,
    /// Karaoke files fetched from USDB when an admin has turned that on.
    usdb: Option<crate::usdb::UsdbService>,
}

impl OnlineService {
    pub fn new(db: Db) -> Self {
        Self {
            db: db.clone(),
            sessions: Arc::new(Mutex::new(std::collections::HashMap::new())),
            transfers: Arc::new(Semaphore::new(4)),
            repo: OnlineRepo::new(db.clone()),
            tools: None,
            plugins: PluginService::new(Arc::new(db)),
            http: Arc::new(PublicHttp),
            searches: Arc::new(Mutex::new(VecDeque::new())),
            last_search: Arc::new(Mutex::new(None)),
            inspections: Arc::new(Semaphore::new(2)),
            details: Default::default(),
            plugin_admin: None,
            searxng: Default::default(),
            seasons: Arc::new(Mutex::new(Default::default())),
            stems: None,
            made: None,
            matching: Default::default(),
            usdb: None,
            ahead: Default::default(),
        }
    }

    pub fn with_tools(mut self, tools: Option<mbl_probe::FfTools>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_searxng(mut self, own: crate::searxng::OwnSearxng) -> Self {
        self.searxng = own;
        self
    }

    fn authorize(actor: &Actor) -> Result<()> {
        // Public web results have no trustworthy parental rating or local-library ACL.
        if actor.is_admin
            || (!actor.is_managed
                && actor.content_rating_ceiling.is_none()
                && actor.library_access == LibraryAccess::All)
        {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }

    pub async fn search(&self, actor: &Actor, raw: &str) -> Result<OnlineSearchResponse> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let query = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if !(2..=160).contains(&query.chars().count()) || query.chars().any(char::is_control) {
            return Err(Error::Validation("Search title must contain 2–160 characters".into()));
        }
        let mut personal: Vec<_> = self
            .repo
            .recent(actor.user_id)
            .await?
            .into_iter()
            .filter(|s| search::matches(s, &query))
            .map(fresh)
            .collect();
        personal.sort_by_key(|s| std::cmp::Reverse(search::rank(s, &query)));
        let web_query = format!("{query} watch online");
        let (remote, sites) =
            tokio::join!(self.remote_hits(&web_query, &query, false), self.site_hits(&query));
        let (mut provider, mut hits, warning) = match remote {
            Ok((provider, hits)) => (provider, hits, None),
            Err(error) if !personal.is_empty() || !sites.is_empty() => {
                tracing::warn!(target: "mbl::online", error = %error, "remote search failed; showing indexed personal sources and plugins' hits");
                let shown = if sites.is_empty() { "your indexed sources" } else { "other sources" };
                let warning = format!("Internet search unavailable: {error}. Showing {shown}.");
                (String::new(), Vec::new(), Some(warning))
            }
            Err(error) => return Err(error),
        };
        for (name, found) in sites {
            if !provider.is_empty() {
                provider.push_str(" + ");
            }
            provider.push_str(&name);
            hits.extend(found);
        }
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for hit in hits {
            let Ok(url) = public_url(&hit.url) else {
                continue;
            };
            if !seen.insert(url.to_string()) {
                continue;
            }
            let mut item = source(url.as_str());
            item.title = metadata::text(&hit.title, 300);
            if item.title.is_empty() {
                item.title = url.host_str().unwrap_or("Source").into();
            }
            item.summary = (!hit.content.is_empty()).then(|| metadata::text(&hit.content, 1000));
            self.remember_details(&item.id, &hit).await;
            if let Some(indexed) = self.repo.get(actor.user_id, &item.id).await? {
                item = fresh(indexed);
            }
            self.add_details(&mut item).await;
            results.push(item);
        }
        results.sort_by_key(|s| std::cmp::Reverse(search::rank(s, &query)));
        results.truncate(20);
        let visible: HashSet<_> = results.iter().map(|s| s.id.as_str()).collect();
        let mut indexed: Vec<_> =
            personal.into_iter().filter(|s| !visible.contains(s.id.as_str())).take(20).collect();
        for source in &mut indexed {
            self.add_details(source).await;
        }
        self.require_enabled().await?;
        Ok(OnlineSearchResponse { query, provider, results, indexed, warning })
    }

    /// Hits from the first search provider that answers. `searx_query` is sent to real search
    /// engines (SearXNG, Brave, DuckDuckGo: they understand quotes and extra words), `plain` to
    /// Mwmbl. `wait` waits for the
    /// one-second gate instead of refusing, for MBL's own series searches.
    async fn remote_hits(
        &self,
        searx_query: &str,
        plain: &str,
        wait: bool,
    ) -> Result<(String, Vec<Hit>)> {
        let config = self.plugins.get_config("webdrama").await?;
        let settings = self.searxng.over(config.settings);
        let providers = search::with_plugins(
            search::providers(&settings)?,
            &self.running_plugins(Capability::WebSearch).await,
            search::automatic(&settings),
        );
        let mut last = Error::Unavailable("Internet search provider is unavailable".into());
        // The engine a plugin has already had an answer from, which would be the same again.
        let mut refused = String::new();
        // Going on to the next engine waits for its turn instead of failing the whole search.
        let mut wait = wait;
        for provider in providers {
            if provider.plugin.is_none() && provider.name == refused {
                continue;
            }
            // Real search engines understand quotes and extra words; Mwmbl gets the bare title.
            let query = if provider.name != "Mwmbl" { searx_query } else { plain };
            let key = format!("{} {}", provider.url, query.to_lowercase());
            let cached = self
                .searches
                .lock()
                .await
                .iter()
                .find(|c| c.query == key && c.at.elapsed() < Duration::from_secs(600))
                .map(|c| c.hits.clone());
            if let Some(hits) = cached {
                tracing::debug!(target: "mbl::online", hits = hits.len(), "returning cached search results");
                return Ok((provider.name, hits));
            }
            let answer = match &provider.plugin {
                Some(id) => match self.ask_search_plugin(id, query, wait).await {
                    Err((error, true)) => {
                        refused.clone_from(&provider.name);
                        Err(error)
                    }
                    Err((error, false)) => Err(error),
                    Ok(hits) => Ok(hits),
                },
                None => self.query_provider(&provider, query, wait).await,
            };
            wait |= !provider.local && !matches!(answer, Err(Error::RateLimited { .. }));
            match answer {
                Ok(hits) => {
                    let mut cache = self.searches.lock().await;
                    cache.push_front(CachedSearch {
                        query: key,
                        at: Instant::now(),
                        hits: hits.clone(),
                    });
                    cache.truncate(64);
                    return Ok((provider.name, hits));
                }
                Err(error @ Error::RateLimited { .. }) if !provider.local => return Err(error),
                Err(error) => {
                    tracing::info!(target: "mbl::online", provider = %provider.name, error = %error, "search provider failed; trying the next");
                    last = error;
                }
            }
        }
        Err(last)
    }

    /// Public search engines get at most one request a second from this server.
    async fn one_a_second(&self, wait: bool) -> Result<()> {
        loop {
            let mut gate = self.last_search.lock().await;
            match *gate {
                Some(last) if last.elapsed() < Duration::from_secs(1) => {
                    if !wait {
                        tracing::warn!(target: "mbl::online", "search rate limit reached (1s throttle)");
                        return Err(Error::RateLimited { retry_after_secs: 1 });
                    }
                    let left = Duration::from_secs(1).saturating_sub(last.elapsed());
                    drop(gate);
                    tokio::time::sleep(left).await;
                }
                _ => {
                    *gate = Some(Instant::now());
                    return Ok(());
                }
            }
        }
    }

    /// `(id, name)` of the running plugins with a capability.
    async fn running_plugins(&self, capability: Capability) -> Vec<(String, String)> {
        let Some(admin) = &self.plugin_admin else { return Vec::new() };
        let status = admin.host().status().await;
        status
            .into_iter()
            .filter(|p| p.manifest.capabilities.contains(&capability))
            .map(|p| (p.manifest.id, p.manifest.name))
            .collect()
    }

    /// Hits from a `web.search` plugin. An error says whether the engine itself answered
    /// (`true`: a bot check, a limit) or the plugin could not be used (`false`).
    async fn ask_search_plugin(
        &self,
        id: &str,
        query: &str,
        wait: bool,
    ) -> std::result::Result<Vec<Hit>, (Error, bool)> {
        let Some(admin) = &self.plugin_admin else { return Err((Error::NotFound, false)) };
        self.one_a_second(wait).await.map_err(|e| (e, false))?;
        let input = WebSearchInput { query: query.to_owned(), limit: 40 };
        let settings = admin.settings_for(id).await;
        let answer = admin
            .host()
            .call_as::<_, OnlineSearchOutput>(id, Capability::WebSearch, "search", settings, &input)
            .await;
        match answer {
            Ok(out) => Ok(plugin_hits(out, 40)),
            Err(CallError::Plugin(e)) if e.code == PluginErrorCode::NotFound => Ok(Vec::new()),
            Err(CallError::Plugin(e)) => Err((Error::Unavailable(e.message), true)),
            Err(error) => Err((Error::Unavailable(error.to_string()), false)),
        }
    }

    /// What plugins that know a site of their own (`online.search`) find for a free search,
    /// all asked at once, and YouTube's own search. One that fails or is slow only costs its
    /// own hits.
    async fn site_hits(&self, query: &str) -> Vec<(String, Vec<Hit>)> {
        let Some(admin) = &self.plugin_admin else { return Vec::new() };
        let plugins = self.running_plugins(Capability::OnlineSearch).await;
        let input = OnlineSearchInput {
            query: Some(query.to_owned()),
            title: None,
            alternative_titles: Vec::new(),
            limit: 10,
        };
        let asking = plugins.into_iter().map(|(id, name)| {
            let input = &input;
            async move {
                let settings = admin.settings_for(&id).await;
                let call = admin.host().call_as::<_, OnlineSearchOutput>(
                    &id,
                    Capability::OnlineSearch,
                    "search",
                    settings,
                    input,
                );
                let hits = tokio::time::timeout(Duration::from_secs(8), call).await.ok()?.ok()?;
                let hits = plugin_hits(hits, 10);
                (!hits.is_empty()).then_some((name, hits))
            }
        });
        let youtube = async {
            let hits = self.youtube_hits(query, 10, Duration::from_secs(8)).await?;
            (!hits.is_empty()).then(|| ("YouTube".to_owned(), hits))
        };
        let (sites, youtube) = tokio::join!(futures_util::future::join_all(asking), youtube);
        sites.into_iter().flatten().chain(youtube).collect()
    }

    async fn query_provider(
        &self,
        provider: &search::Provider,
        query: &str,
        wait: bool,
    ) -> Result<Vec<Hit>> {
        if !provider.local {
            self.one_a_second(wait).await?;
        }
        let mut url = provider.url.clone();
        if provider.name == "SearXNG" {
            url.query_pairs_mut()
                .append_pair("q", query)
                .append_pair("format", "json")
                .append_pair("categories", "general,videos");
        } else if provider.key.is_some() {
            url.query_pairs_mut().append_pair("q", query).append_pair("count", "20");
        } else {
            url.query_pairs_mut().append_pair("q", query);
        }
        tracing::info!(target: "mbl::online", provider = %provider.name, "querying search provider");
        let started = Instant::now();
        let fetch = async {
            if provider.local {
                local_fetch(url, 2 * 1024 * 1024).await
            } else if let Some(key) = &provider.key {
                let headers = [
                    ("Accept", "application/json".to_owned()),
                    ("X-Subscription-Token", key.clone()),
                ];
                self.http.fetch_with(url, 2 * 1024 * 1024, &headers).await
            } else {
                self.http.fetch(url, 1024 * 1024, false).await
            }
        };
        let response = match tokio::time::timeout(Duration::from_secs(12), fetch).await {
            Ok(Ok(res)) => res,
            Ok(Err(e)) => {
                tracing::warn!(target: "mbl::online", provider = %provider.name, error = %e, elapsed_ms = started.elapsed().as_millis(), "search provider request failed");
                return Err(e);
            }
            Err(_) => {
                tracing::warn!(target: "mbl::online", provider = %provider.name, elapsed_ms = started.elapsed().as_millis(), "search provider request timed out");
                return Err(Error::Unavailable("Internet search timed out".into()));
            }
        };
        if response.status == 429 {
            return Err(Error::RateLimited { retry_after_secs: 60 });
        }
        if provider.name == search::DUCKDUCKGO {
            let html = String::from_utf8_lossy(&response.body);
            if duckduckgo::asks_for_bot_check(response.status, &html) {
                tracing::warn!(target: "mbl::online", provider = %provider.name, status = response.status, "DuckDuckGo asked for a bot check");
                return Err(Error::Unavailable(
                    "DuckDuckGo asked for a bot check; try again later".into(),
                ));
            }
            let hits: Vec<_> = duckduckgo::parse(&html)
                .into_iter()
                .map(|f| Hit { url: f.url, title: f.title, content: f.snippet, ..Hit::default() })
                .collect();
            tracing::info!(target: "mbl::online", provider = %provider.name, hits = hits.len(), elapsed_ms = started.elapsed().as_millis(), "received hits from search provider");
            return Ok(hits);
        }
        if provider.key.is_some() && matches!(response.status, 401 | 403 | 422) {
            tracing::warn!(target: "mbl::online", provider = %provider.name, status = response.status, "search API refused the key");
            return Err(Error::Unavailable(format!(
                "{} refused the API key (HTTP {})",
                provider.name, response.status
            )));
        }
        if response.status != 200 {
            tracing::warn!(target: "mbl::online", provider = %provider.name, status = response.status, "search provider returned non-200 status");
            return Err(Error::Unavailable("Internet search provider is unavailable".into()));
        }
        if provider.key.is_some() {
            let doc: BraveDocument = serde_json::from_slice(&response.body).map_err(|e| {
                tracing::warn!(target: "mbl::online", provider = %provider.name, error = %e, "search API returned invalid JSON");
                Error::Unavailable("Search provider returned an invalid response".into())
            })?;
            let hits: Vec<_> = doc.hits().into_iter().take(40).collect();
            tracing::info!(target: "mbl::online", provider = %provider.name, hits = hits.len(), elapsed_ms = started.elapsed().as_millis(), "received hits from search provider");
            return Ok(hits);
        }
        let doc: SearchDocument = serde_json::from_slice(&response.body).map_err(|e| {
            tracing::warn!(target: "mbl::online", provider = %provider.name, error = %e, "search provider returned invalid JSON response");
            Error::Unavailable("Search provider returned an invalid response".into())
        })?;
        let hits: Vec<_> = doc.results.into_iter().take(40).collect();
        tracing::info!(target: "mbl::online", provider = %provider.name, hits = hits.len(), elapsed_ms = started.elapsed().as_millis(), "received hits from search provider");
        Ok(hits)
    }

    pub async fn inspect(&self, actor: &Actor, raw_url: &str) -> Result<OnlineSource> {
        self.inspect_with(actor, raw_url, &[]).await
    }

    /// The fetcher for a stream that needs extra request headers (or the plain one).
    fn http_with(&self, headers: &[(&'static str, String)]) -> Arc<dyn OnlineHttp> {
        if headers.is_empty() {
            self.http.clone()
        } else {
            Arc::new(http::WithHeaders { inner: self.http.clone(), headers: headers.to_vec() })
        }
    }

    /// [`Self::inspect`] sending `headers` with every request.
    async fn inspect_with(
        &self,
        actor: &Actor,
        raw_url: &str,
        headers: &[(&'static str, String)],
    ) -> Result<OnlineSource> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let url = public_url(raw_url)?;
        let _permit = self.inspection_turn().await?;
        let mut source = source(url.as_str());
        source.checked_at = Some(mbl_core::time::now_ms());
        tracing::info!(target: "mbl::online", host = %host_of(url.as_str()), "starting online source inspection");
        let start = Instant::now();
        let http = self.http_with(headers);
        match tokio::time::timeout(
            Duration::from_secs(18),
            self.inspect_source(http.as_ref(), &mut source, url),
        )
        .await
        {
            Ok(Err(error @ Error::Validation(_))) => return Err(error),
            Ok(Err(error)) => {
                tracing::warn!(target: "mbl::online", host = %host_of(&source.url), error = %error, elapsed_ms = start.elapsed().as_millis(), "inspection failed with error");
                source.availability = Availability::Unavailable;
                source.detail = "The public source could not be checked. Try again later.".into();
            }
            Err(_) => {
                tracing::warn!(target: "mbl::online", host = %host_of(&source.url), elapsed_ms = start.elapsed().as_millis(), "inspection timed out (18s)");
                source.availability = Availability::Unknown;
                source.detail =
                    "The source check timed out. Playback has not been verified.".into();
            }
            Ok(Ok(())) => {
                tracing::info!(
                    target: "mbl::online",
                    host = %host_of(&source.url),
                    availability = ?source.availability,
                    has_media = source.media_url.is_some(),
                    elapsed_ms = start.elapsed().as_millis(),
                    "inspection completed successfully"
                );
            }
        }
        self.require_enabled().await?;
        while !source.episodes.is_empty()
            && serde_json::to_vec(&source).map_err(Error::internal)?.len() > 64 * 1024
        {
            source.episodes.pop();
        }
        self.add_details(&mut source).await;
        self.repo.save(actor.user_id, &source).await?;
        Ok(source)
    }

    /// A place among the few checks that run at once. An app checks several results of a search
    /// at the same time, so the rest wait for their turn instead of being refused.
    async fn inspection_turn(&self) -> Result<tokio::sync::SemaphorePermit<'_>> {
        match tokio::time::timeout(INSPECTION_WAIT, self.inspections.acquire()).await {
            Ok(Ok(permit)) => Ok(permit),
            _ => Err(Error::RateLimited { retry_after_secs: 5 }),
        }
    }

    async fn require_enabled(&self) -> Result<()> {
        if self.plugins.get_config("webdrama").await?.enabled {
            Ok(())
        } else {
            Err(Error::Unavailable(
                "Enable WebDrama before searching or checking public sources".into(),
            ))
        }
    }

    async fn inspect_source(
        &self,
        http: &dyn OnlineHttp,
        source: &mut OnlineSource,
        url: Url,
    ) -> Result<()> {
        let response = http.fetch(url, MAX_SAMPLE, true).await?;
        if !status(source, &response) {
            return Ok(());
        }
        if is_html(&response) {
            let html = String::from_utf8_lossy(&response.body);
            source.availability = Availability::ExternalPage;
            source.detail = "Page found. No directly verifiable video source was exposed; open the website to continue.".into();
            if let Some(media) = metadata::extract(source, &response.url, &html) {
                let media = http.fetch(public_url(&media)?, MAX_SAMPLE, true).await?;
                return self.check_media(http, source, media).await;
            }
            if matches!(source.kind.as_str(), "video" | "episode" | "movie")
                || html.contains("og:video")
                || html.contains("__initialState")
            {
                source.has_video = Some(true);
                source.detail = "Video player detected on website. The source uses client-side playback or protection; open the website to stream.".into();
            }
            Ok(())
        } else {
            self.check_media(http, source, response).await
        }
    }

    async fn check_media(
        &self,
        http: &dyn OnlineHttp,
        source: &mut OnlineSource,
        response: Fetched,
    ) -> Result<()> {
        if !status(source, &response) {
            return Ok(());
        }
        if response.body.starts_with(b"#EXTM3U") || response.content_type.contains("mpegurl") {
            source.availability = Availability::ExternalPlayer;
            source.detail = "An HLS source was found. The online player can check supported unencrypted VOD before relaying it.".into();
        } else if is_html(&response) {
            source.availability = Availability::ExternalPage;
            source.detail =
                "The video link returned a web page, not verified media. Open the source website."
                    .into();
        } else {
            let joined = mp4_index::sample(http, &response).await;
            let sample = joined.as_deref().unwrap_or(&response.body);
            match probe::media_sample(sample, self.tools.as_ref()).await {
                Ok(has_video) => {
                    if source.kind == "page" {
                        source.kind = if has_video { "video" } else { "audio" }.into();
                    }
                    source.availability = Availability::MediaDetected;
                    source.media_url = Some(response.url.to_string());
                    source.has_video = Some(has_video);
                    source.detail = "A short media sample decoded successfully. Preview tests whether this browser can play it.".into();
                }
                Err(error) => {
                    source.availability = Availability::Unknown;
                    source.detail = match error { Error::Unavailable(message) => message, _ => "The limited sample could not confirm playable video or audio. Open the website or retry.".into() };
                }
            }
        }
        Ok(())
    }
}

fn status(source: &mut OnlineSource, response: &Fetched) -> bool {
    if response.status == 401 || response.status == 403 {
        source.availability = Availability::Restricted;
        source.detail =
            "The website denied automated access or requires sign-in. Open it directly.".into();
        false
    } else if !(200..300).contains(&response.status) {
        source.availability = Availability::Unavailable;
        source.detail =
            format!("Source returned HTTP {}. No playback was verified.", response.status);
        false
    } else {
        true
    }
}
/// A fetch from an admin-configured local search instance: no proxy, no redirects, bounded.
async fn local_fetch(url: Url, limit: usize) -> Result<Fetched> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(2))
        .user_agent("MBL/1.5 search")
        .build()
        .map_err(Error::internal)?;
    let mut response = client
        .get(url.clone())
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| Error::Unavailable("The local search instance did not respond".into()))?;
    let status = response.status().as_u16();
    let mut body = Vec::new();
    while let Some(chunk) =
        response.chunk().await.map_err(|_| Error::Unavailable("Search transfer failed".into()))?
    {
        if body.len() + chunk.len() > limit {
            return Err(Error::Unavailable("Search answer exceeds transfer limit".into()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Fetched { url, status, content_type: "application/json".into(), body })
}

fn is_html(response: &Fetched) -> bool {
    response.content_type.contains("html")
        || response.body.iter().position(|b| !b.is_ascii_whitespace()).is_some_and(|p| {
            response.body[p..].starts_with(b"<!DOCTYPE")
                || response.body[p..].starts_with(b"<!doctype")
                || response.body[p..].starts_with(b"<html")
        })
}
fn source(url: &str) -> OnlineSource {
    OnlineSource {
        id: Sha256::digest(url.as_bytes()).iter().map(|b| format!("{b:02x}")).collect(),
        url: url.into(),
        title: url.into(),
        summary: None,
        kind: "page".into(),
        series_title: None,
        season_number: None,
        episode_number: None,
        episodes: Vec::new(),
        availability: Availability::Unchecked,
        checked_at: None,
        media_url: None,
        has_video: None,
        detail: "Search result; playback has not been checked.".into(),
        duration_ms: None,
        channel: None,
        published_at: None,
        thumbnail: None,
        can_play: false,
    }
}
fn fresh(mut source: OnlineSource) -> OnlineSource {
    let age = source.checked_at.map(|at| mbl_core::time::now_ms().saturating_sub(at));
    if !age.is_some_and(|age| (0..=300_000).contains(&age)) {
        source.availability = Availability::Unchecked;
        source.media_url = None;
        source.has_video = None;
        source.detail = "This source needs a fresh playback check.".into();
    }
    source
}
