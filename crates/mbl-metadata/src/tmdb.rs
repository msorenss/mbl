//! TMDB v3 client with rate limiting and an on-disk response cache.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use mbl_core::{Error, Result};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::{Candidate, Credit, MetadataBundle};

const IMAGE_BASE: &str = "https://image.tmdb.org/t/p/original";
const CACHE_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// TMDB allows ~40 requests per 10 seconds.
const BURST: NonZeroU32 = NonZeroU32::MIN.saturating_add(39);
const MAX_CAST: usize = 20;

#[derive(Debug, Clone)]
pub struct TmdbConfig {
    /// v3 API key, or a v4 read access token (sent as a bearer token).
    pub api_key: String,
    pub base_url: String,
    pub language: String,
    /// ISO 3166-1 country whose age rating is used first (`US` falls back after it).
    pub certification_country: String,
    /// Directory for cached responses; `None` disables caching.
    pub cache_dir: Option<PathBuf>,
}

impl TmdbConfig {
    pub fn new(api_key: impl Into<String>, language: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: "https://api.themoviedb.org/3".into(),
            language: language.into(),
            certification_country: "US".into(),
            cache_dir: None,
        }
    }
}

#[derive(Clone)]
pub struct TmdbClient {
    http: reqwest::Client,
    config: Arc<TmdbConfig>,
    limiter: Arc<DefaultDirectRateLimiter>,
}

impl std::fmt::Debug for TmdbClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TmdbClient")
            .field("base_url", &self.config.base_url)
            .finish_non_exhaustive()
    }
}

/// One episode from a TMDB season.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbEpisode {
    pub number: u32,
    pub title: Option<String>,
    pub summary: Option<String>,
    pub air_date: Option<String>,
    pub rating: Option<f64>,
    pub still: Option<String>,
    /// Guest stars, the director and writers of this episode.
    pub people: Vec<Credit>,
}

/// A TV search hit with what a picker needs to tell shows apart.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbTvHit {
    pub tmdb_id: i64,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster: Option<String>,
    pub origin_country: Vec<String>,
    pub original_language: Option<String>,
}

/// Where a title can be watched in one country, from TMDB's watch providers (JustWatch data).
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbWatchProvider {
    pub name: String,
    pub logo: Option<String>,
    /// `flatrate` (subscription), `free`, `ads`, `rent` or `buy`.
    pub kind: String,
}

/// The watch providers of a title in one country, with TMDB's page for them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TmdbWatchProviders {
    pub link: Option<String>,
    pub providers: Vec<TmdbWatchProvider>,
}

/// A season as listed on a show.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbSeasonSummary {
    pub number: u32,
    pub episode_count: u32,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TmdbShowOverview {
    pub seasons: Vec<TmdbSeasonSummary>,
    /// Season and episode of the latest aired episode.
    pub last_aired: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TmdbCollectionPart {
    pub tmdb_id: i64,
    pub title: String,
    pub release_date: Option<String>,
    pub poster: Option<String>,
}

/// One of TMDB's other orders for a series ("episode groups": absolute, DVD, digital …).
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbEpisodeGroup {
    pub id: String,
    pub name: String,
    /// TMDB's type: 1 original air date, 2 absolute, 3 DVD, 4 digital, 5 story arc,
    /// 6 production, 7 TV.
    pub kind: u8,
    pub episode_count: u32,
    pub group_count: u32,
}

/// A season in an episode group, with the aired season and episode of each of its episodes
/// in the group's order.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbGroupSeason {
    pub name: String,
    pub order: i64,
    /// `(aired season, aired episode)` in this season's order.
    pub episodes: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TmdbSeason {
    pub summary: Option<String>,
    pub poster: Option<String>,
    pub episodes: Vec<TmdbEpisode>,
}

impl TmdbClient {
    pub fn new(config: TmdbConfig) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(Error::internal)?;
        let quota = Quota::with_period(Duration::from_millis(250))
            .unwrap_or_else(|| Quota::per_second(NonZeroU32::MIN))
            .allow_burst(BURST);
        Ok(Self { http, config: Arc::new(config), limiter: Arc::new(RateLimiter::direct(quota)) })
    }

    pub async fn search_movie(&self, title: &str, year: Option<i32>) -> Result<Vec<Candidate>> {
        let mut query = vec![("query", title.to_owned())];
        if let Some(y) = year {
            query.push(("year", y.to_string()));
        }
        let res: SearchResults = self.get("/search/movie", &query).await?;
        Ok(res.results.into_iter().map(|r| r.candidate()).collect())
    }

    pub async fn search_tv(&self, title: &str, year: Option<i32>) -> Result<Vec<Candidate>> {
        let mut query = vec![("query", title.to_owned())];
        if let Some(y) = year {
            query.push(("first_air_date_year", y.to_string()));
        }
        let res: SearchResults = self.get("/search/tv", &query).await?;
        Ok(res.results.into_iter().map(|r| r.candidate()).collect())
    }

    /// TV search with posters and overviews, for choosing a show by hand.
    pub async fn search_tv_hits(&self, title: &str) -> Result<Vec<TmdbTvHit>> {
        let res: SearchResults = self.get("/search/tv", &[("query", title.to_owned())]).await?;
        Ok(res
            .results
            .into_iter()
            .map(|r| TmdbTvHit {
                tmdb_id: r.id,
                title: r.name.clone().or(r.title.clone()).unwrap_or_default(),
                original_title: r.original_name.clone().or(r.original_title.clone()),
                year: year_of(r.first_air_date.as_deref().or(r.release_date.as_deref())),
                overview: non_empty(r.overview),
                poster: image(r.poster_path),
                origin_country: r.origin_country,
                original_language: r.original_language,
            })
            .collect())
    }

    pub async fn movie(&self, id: i64) -> Result<MetadataBundle> {
        self.details("movie", id, "credits,release_dates,keywords,videos,images").await
    }

    pub async fn tv(&self, id: i64) -> Result<MetadataBundle> {
        self.details("tv", id, "credits,external_ids,content_ratings,keywords,videos,images").await
    }

    /// Images and videos in the metadata language first, then English, then without one.
    fn media_languages(&self) -> String {
        let lang = self.config.language.split('-').next().unwrap_or("en").to_ascii_lowercase();
        if lang == "en" { "en,null".into() } else { format!("{lang},en,null") }
    }

    fn english(&self) -> bool {
        self.config.language.to_ascii_lowercase().starts_with("en")
    }

    async fn details(&self, kind: &str, id: i64, append: &str) -> Result<MetadataBundle> {
        let langs = self.media_languages();
        let query = [
            ("append_to_response", append.to_owned()),
            ("include_image_language", langs.clone()),
            ("include_video_language", langs),
        ];
        let d: Details = self.get(&format!("/{kind}/{id}"), &query).await?;
        let mut bundle = d.bundle(id, &self.config.certification_country, &self.config.language);
        // TMDB leaves text empty when nobody translated it: fall back to English.
        if !self.english() && (bundle.summary.is_none() || bundle.tagline.is_none()) {
            let en: Details = self.get_in(&format!("/{kind}/{id}"), &[], "en-US").await?;
            bundle.summary = bundle.summary.or(non_empty(en.overview));
            bundle.tagline = bundle.tagline.or(non_empty(en.tagline));
        }
        Ok(bundle)
    }

    /// Where a show can be watched in `country` (ISO 3166-1 alpha-2). Each service is listed
    /// once, under its cheapest kind (free before ads before subscription before rent/buy).
    pub async fn tv_watch_providers(&self, id: i64, country: &str) -> Result<TmdbWatchProviders> {
        let v: serde_json::Value = self.get(&format!("/tv/{id}/watch/providers"), &[]).await?;
        let entry = &v["results"][country.to_ascii_uppercase()];
        let mut providers: Vec<TmdbWatchProvider> = Vec::new();
        for kind in ["free", "ads", "flatrate", "rent", "buy"] {
            for p in entry[kind].as_array().into_iter().flatten() {
                let Some(name) =
                    p["provider_name"].as_str().map(str::trim).filter(|n| !n.is_empty())
                else {
                    continue;
                };
                if providers.iter().any(|x| x.name == name) || providers.len() >= 24 {
                    continue;
                }
                providers.push(TmdbWatchProvider {
                    name: name.to_owned(),
                    logo: p["logo_path"]
                        .as_str()
                        .map(|l| format!("https://image.tmdb.org/t/p/w92{l}")),
                    kind: kind.to_owned(),
                });
            }
        }
        let link = entry["link"]
            .as_str()
            .filter(|l| l.starts_with("https://www.themoviedb.org/"))
            .map(str::to_owned);
        Ok(TmdbWatchProviders { link, providers })
    }

    /// A show's seasons and the latest episode that has aired, for finding missing episodes.
    pub async fn tv_episodes_overview(&self, id: i64) -> Result<TmdbShowOverview> {
        let v: serde_json::Value = self.get(&format!("/tv/{id}"), &[]).await?;
        let seasons = v["seasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                Some(TmdbSeasonSummary {
                    number: u32::try_from(s["season_number"].as_u64()?).ok()?,
                    episode_count: u32::try_from(s["episode_count"].as_u64().unwrap_or(0)).ok()?,
                    name: s["name"].as_str().map(str::to_owned),
                })
            })
            .collect();
        let last = &v["last_episode_to_air"];
        let last_aired = match (last["season_number"].as_u64(), last["episode_number"].as_u64()) {
            (Some(s), Some(e)) => {
                Some((u32::try_from(s).unwrap_or(0), u32::try_from(e).unwrap_or(0)))
            }
            _ => None,
        };
        Ok(TmdbShowOverview { seasons, last_aired })
    }

    /// The collection a movie belongs to (for example a trilogy), if any: its ID and name.
    pub async fn movie_collection(&self, id: i64) -> Result<Option<(i64, String)>> {
        let v: serde_json::Value = self.get(&format!("/movie/{id}"), &[]).await?;
        let c = &v["belongs_to_collection"];
        Ok(c["id"].as_i64().map(|cid| (cid, c["name"].as_str().unwrap_or_default().to_owned())))
    }

    /// Movies in a collection, with release dates.
    pub async fn collection_parts(&self, id: i64) -> Result<Vec<TmdbCollectionPart>> {
        let v: serde_json::Value = self.get(&format!("/collection/{id}"), &[]).await?;
        Ok(v["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                Some(TmdbCollectionPart {
                    tmdb_id: p["id"].as_i64()?,
                    title: p["title"].as_str()?.to_owned(),
                    release_date: p["release_date"]
                        .as_str()
                        .filter(|d| !d.is_empty())
                        .map(str::to_owned),
                    poster: image(p["poster_path"].as_str().map(str::to_owned)),
                })
            })
            .collect())
    }

    /// The other orders TMDB has for a series.
    pub async fn episode_groups(&self, tv_id: i64) -> Result<Vec<TmdbEpisodeGroup>> {
        let v: serde_json::Value = self.get(&format!("/tv/{tv_id}/episode_groups"), &[]).await?;
        Ok(v["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| {
                let num = |k: &str| g[k].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
                Some(TmdbEpisodeGroup {
                    id: g["id"].as_str()?.to_owned(),
                    name: g["name"].as_str().unwrap_or("").to_owned(),
                    kind: g["type"].as_u64().and_then(|n| u8::try_from(n).ok()).unwrap_or(0),
                    episode_count: num("episode_count"),
                    group_count: num("group_count"),
                })
            })
            .collect())
    }

    /// The seasons of one episode group, in order.
    pub async fn episode_group(&self, group_id: &str) -> Result<Vec<TmdbGroupSeason>> {
        if group_id.is_empty() || !group_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::Validation("invalid episode group".into()));
        }
        let v: serde_json::Value = self.get(&format!("/tv/episode_group/{group_id}"), &[]).await?;
        let mut seasons: Vec<TmdbGroupSeason> = v["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| {
                let mut eps: Vec<(i64, u32, u32)> = g["episodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| {
                        let n = |k: &str| e[k].as_u64().and_then(|n| u32::try_from(n).ok());
                        Some((
                            e["order"].as_i64().unwrap_or(0),
                            n("season_number")?,
                            n("episode_number")?,
                        ))
                    })
                    .collect();
                eps.sort_by_key(|(order, _, _)| *order);
                TmdbGroupSeason {
                    name: g["name"].as_str().unwrap_or("").to_owned(),
                    order: g["order"].as_i64().unwrap_or(0),
                    episodes: eps.into_iter().map(|(_, s, e)| (s, e)).collect(),
                }
            })
            .collect();
        seasons.sort_by_key(|s| s.order);
        Ok(seasons)
    }

    pub async fn season(&self, tv_id: i64, season: u32) -> Result<TmdbSeason> {
        let path = format!("/tv/{tv_id}/season/{season}");
        let s: Season = self.get(&path, &[]).await?;
        let mut out = TmdbSeason {
            summary: non_empty(s.overview),
            poster: image(s.poster_path),
            episodes: s
                .episodes
                .into_iter()
                .map(|e| {
                    let mut people: Vec<Credit> = e
                        .guest_stars
                        .into_iter()
                        .take(MAX_CAST)
                        .map(|p| p.credit("actor"))
                        .collect();
                    people.extend(e.crew.into_iter().filter_map(|p| {
                        let role = crew_role(p.job.as_deref())?;
                        Some(p.credit(role))
                    }));
                    TmdbEpisode {
                        number: e.episode_number,
                        title: non_empty(e.name),
                        summary: non_empty(e.overview),
                        air_date: non_empty(e.air_date),
                        rating: e.vote_average.filter(|r| *r > 0.0),
                        still: image(e.still_path),
                        people,
                    }
                })
                .collect(),
        };
        // Untranslated season and episode text falls back to English.
        let missing = out.summary.is_none() || out.episodes.iter().any(|e| e.summary.is_none());
        if !self.english() && missing {
            let en: Season = self.get_in(&path, &[], "en-US").await?;
            out.summary = out.summary.or(non_empty(en.overview));
            for e in &mut out.episodes {
                if let Some(src) = en.episodes.iter().find(|x| x.episode_number == e.number) {
                    e.summary = e.summary.take().or(non_empty(src.overview.clone()));
                    e.title = e.title.take().or(non_empty(src.name.clone()));
                }
            }
        }
        Ok(out)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, String)]) -> Result<T> {
        self.get_in(path, query, &self.config.language.clone()).await
    }

    async fn get_in<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        language: &str,
    ) -> Result<T> {
        let mut params: Vec<(&str, String)> = query.to_vec();
        params.push(("language", language.to_owned()));
        let cache_key = format!("{path}?{}", serde_json::to_string(&params).unwrap_or_default());

        if let Some(body) = self.cache_read(&cache_key)
            && let Ok(v) = serde_json::from_slice(&body)
        {
            return Ok(v);
        }

        // v4 read access tokens are JWTs; v3 keys are 32 hex chars.
        let bearer = self.config.api_key.len() > 40;
        if !bearer {
            params.push(("api_key", self.config.api_key.clone()));
        }
        let url = format!("{}{path}", self.config.base_url.trim_end_matches('/'));
        let mut attempt = 0u32;
        let body = loop {
            self.limiter.until_ready().await;
            let mut req = self.http.get(&url).query(&params);
            if bearer {
                req = req.bearer_auth(&self.config.api_key);
            }
            let res = req.send().await.map_err(|e| {
                Error::External(format!("TMDB request failed: {}", e.without_url()))
            })?;
            let status = res.status();
            if status.as_u16() == 429 || status.is_server_error() {
                attempt += 1;
                if attempt > 3 {
                    return Err(Error::External(format!("TMDB returned {status}")));
                }
                tokio::time::sleep(Duration::from_millis(500 * 2u64.pow(attempt))).await;
                continue;
            }
            if status.as_u16() == 404 {
                return Err(Error::NotFound);
            }
            if status.as_u16() == 401 {
                return Err(Error::External("TMDB rejected the API key".into()));
            }
            if !status.is_success() {
                return Err(Error::External(format!("TMDB returned {status}")));
            }
            break res.bytes().await.map_err(|e| Error::External(e.without_url().to_string()))?;
        };
        let parsed = serde_json::from_slice(&body)
            .map_err(|e| Error::External(format!("unexpected TMDB response: {e}")))?;
        self.cache_write(&cache_key, &body);
        Ok(parsed)
    }

    fn cache_path(&self, key: &str) -> Option<PathBuf> {
        let dir = self.config.cache_dir.as_ref()?;
        let hash = Sha256::digest(key.as_bytes());
        let name: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        Some(dir.join(format!("{name}.json")))
    }

    fn cache_read(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.cache_path(key)?;
        let age = std::fs::metadata(&path).ok()?.modified().ok()?;
        (SystemTime::now().duration_since(age).unwrap_or_default() < CACHE_TTL)
            .then(|| std::fs::read(&path).ok())
            .flatten()
    }

    fn cache_write(&self, key: &str, body: &[u8]) {
        let Some(path) = self.cache_path(key) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, body) {
            tracing::debug!(error = %e, "could not write TMDB cache");
        }
    }
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn image(path: Option<String>) -> Option<String> {
    non_empty(path).map(|p| format!("{IMAGE_BASE}{p}"))
}

fn year_of(date: Option<&str>) -> Option<i32> {
    date?.get(..4)?.parse().ok()
}

#[derive(Deserialize)]
struct SearchResults {
    #[serde(default)]
    results: Vec<SearchResult>,
}

#[derive(Deserialize)]
struct SearchResult {
    id: i64,
    title: Option<String>,
    name: Option<String>,
    original_title: Option<String>,
    original_name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    #[serde(default)]
    overview: Option<String>,
    #[serde(default)]
    poster_path: Option<String>,
    #[serde(default)]
    origin_country: Vec<String>,
    #[serde(default)]
    original_language: Option<String>,
}

impl SearchResult {
    fn candidate(self) -> Candidate {
        Candidate {
            tmdb_id: self.id,
            title: self.title.or(self.name).unwrap_or_default(),
            original_title: self.original_title.or(self.original_name),
            year: year_of(self.release_date.as_deref().or(self.first_air_date.as_deref())),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Named {
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Details {
    title: Option<String>,
    name: Option<String>,
    original_title: Option<String>,
    original_name: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    vote_average: Option<f64>,
    genres: Vec<Named>,
    production_companies: Vec<Named>,
    networks: Vec<Named>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    imdb_id: Option<String>,
    external_ids: ExternalIds,
    credits: Credits,
    release_dates: Results<CountryReleases>,
    content_ratings: Results<CountryRating>,
    keywords: Keywords,
    videos: Results<Video>,
    images: Images,
    belongs_to_collection: Option<Collection>,
    production_countries: Vec<Country>,
    origin_country: Vec<String>,
    status: Option<String>,
    original_language: Option<String>,
}

/// Films list keywords under `keywords`, shows under `results`.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Keywords {
    keywords: Vec<Named>,
    results: Vec<Named>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Video {
    site: String,
    key: String,
    #[serde(rename = "type")]
    kind: String,
    iso_639_1: Option<String>,
    official: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Images {
    logos: Vec<ImageInfo>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ImageInfo {
    file_path: Option<String>,
    iso_639_1: Option<String>,
    vote_average: f64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Collection {
    id: i64,
    name: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Country {
    iso_3166_1: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(default)]
struct Results<T> {
    results: Vec<T>,
}

impl<T> Default for Results<T> {
    fn default() -> Self {
        Self { results: Vec::new() }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CountryReleases {
    iso_3166_1: String,
    release_dates: Vec<ReleaseDate>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReleaseDate {
    certification: String,
    #[serde(rename = "type")]
    kind: u8,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CountryRating {
    iso_3166_1: String,
    rating: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ExternalIds {
    imdb_id: Option<String>,
    tvdb_id: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Credits {
    cast: Vec<Person>,
    crew: Vec<Person>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Person {
    id: i64,
    name: String,
    character: Option<String>,
    job: Option<String>,
    profile_path: Option<String>,
}

impl Person {
    fn credit(self, role: &str) -> Credit {
        Credit {
            name: self.name,
            tmdb_id: Some(self.id),
            thumb_url: image(self.profile_path),
            role: role.into(),
            character: non_empty(self.character),
        }
    }
}

/// Release types in order of preference: theatrical, limited, digital, physical,
/// premiere, TV.
const RELEASE_TYPE_ORDER: [u8; 6] = [3, 2, 4, 5, 1, 6];

impl Details {
    /// The age rating for `country`, otherwise the US one. Films prefer the
    /// theatrical release; empty certifications are skipped.
    fn certification(&self, country: &str) -> Option<String> {
        let mut countries = vec![country.to_ascii_uppercase()];
        if !countries[0].eq("US") {
            countries.push("US".into());
        }
        countries.iter().find_map(|c| {
            let film = self
                .release_dates
                .results
                .iter()
                .filter(|r| r.iso_3166_1.eq_ignore_ascii_case(c))
                .flat_map(|r| &r.release_dates)
                .filter_map(|d| {
                    let rank = RELEASE_TYPE_ORDER.iter().position(|t| *t == d.kind)?;
                    Some((rank, mbl_core::actor::clean_content_rating(&d.certification)?))
                })
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, label)| label);
            film.or_else(|| {
                self.content_ratings
                    .results
                    .iter()
                    .filter(|r| r.iso_3166_1.eq_ignore_ascii_case(c))
                    .find_map(|r| mbl_core::actor::clean_content_rating(&r.rating))
            })
        })
    }

    fn bundle(self, id: i64, country: &str, language: &str) -> MetadataBundle {
        let content_rating = self.certification(country);
        let date = non_empty(self.release_date.or(self.first_air_date));
        let mut people: Vec<Credit> =
            self.credits.cast.into_iter().take(MAX_CAST).map(|p| p.credit("actor")).collect();
        for p in self.credits.crew {
            let Some(role) = crew_role(p.job.as_deref()) else { continue };
            people.push(p.credit(role));
        }
        let lang = language.split('-').next().unwrap_or("en").to_ascii_lowercase();
        // Rank by language: the metadata language, then English, then none.
        let rank = |iso: Option<&str>| match iso {
            Some(l) if l.eq_ignore_ascii_case(&lang) => 0,
            Some("en") => 1,
            None => 2,
            Some(_) => 3,
        };
        let mut trailers: Vec<&Video> = self
            .videos
            .results
            .iter()
            .filter(|v| v.kind == "Trailer" && matches!(v.site.as_str(), "YouTube" | "Vimeo"))
            .filter(|v| v.key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
            .filter(|v| !v.key.is_empty())
            .collect();
        trailers.sort_by_key(|v| (rank(v.iso_639_1.as_deref()), !v.official));
        let trailer = trailers.first().map(|v| match v.site.as_str() {
            "Vimeo" => format!("https://vimeo.com/{}", v.key),
            _ => format!("https://www.youtube.com/watch?v={}", v.key),
        });
        let mut logos: Vec<&ImageInfo> =
            self.images.logos.iter().filter(|l| l.file_path.is_some()).collect();
        logos.sort_by(|a, b| {
            rank(a.iso_639_1.as_deref())
                .cmp(&rank(b.iso_639_1.as_deref()))
                .then(b.vote_average.total_cmp(&a.vote_average))
        });
        let logos: Vec<String> =
            logos.into_iter().filter_map(|l| image(l.file_path.clone())).take(3).collect();
        let keywords: Vec<String> = self
            .keywords
            .keywords
            .into_iter()
            .chain(self.keywords.results)
            .map(|k| k.name)
            .filter(|k| !k.is_empty())
            .take(30)
            .collect();
        let mut countries: Vec<String> = self
            .production_countries
            .iter()
            .map(|c| if c.name.is_empty() { c.iso_3166_1.clone() } else { c.name.clone() })
            .filter(|c| !c.is_empty())
            .collect();
        for code in &self.origin_country {
            if !self.production_countries.iter().any(|c| &c.iso_3166_1 == code) {
                countries.push(code.clone());
            }
        }
        let collection = self.belongs_to_collection.and_then(|c| {
            Some(crate::CollectionRef {
                name: non_empty(c.name)?,
                overview: None,
                tmdb_id: Some(c.id),
            })
        });
        let studios: Vec<String> = self
            .production_companies
            .into_iter()
            .chain(self.networks)
            .map(|n| n.name)
            .filter(|n| !n.is_empty())
            .fold(Vec::new(), |mut all, n| {
                if !all.contains(&n) {
                    all.push(n);
                }
                all
            });
        MetadataBundle {
            title: non_empty(self.title.or(self.name)),
            original_title: non_empty(self.original_title.or(self.original_name)),
            summary: non_empty(self.overview),
            tagline: non_empty(self.tagline),
            year: year_of(date.as_deref()),
            release_date: date,
            rating: self.vote_average.filter(|r| *r > 0.0),
            content_rating,
            studio: studios.first().cloned(),
            studios,
            genres: self.genres.into_iter().map(|g| g.name).filter(|g| !g.is_empty()).collect(),
            people,
            posters: image(self.poster_path).into_iter().collect(),
            backdrops: image(self.backdrop_path).into_iter().collect(),
            tmdb_id: Some(id),
            tvdb_id: self.external_ids.tvdb_id,
            imdb_id: non_empty(self.imdb_id.or(self.external_ids.imdb_id)),
            keywords,
            countries,
            collection,
            trailer,
            logos,
            status: non_empty(self.status),
            original_language: non_empty(self.original_language),
            ..Default::default()
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Season {
    overview: Option<String>,
    poster_path: Option<String>,
    episodes: Vec<Episode>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Episode {
    episode_number: u32,
    name: Option<String>,
    overview: Option<String>,
    air_date: Option<String>,
    vote_average: Option<f64>,
    still_path: Option<String>,
    crew: Vec<Person>,
    guest_stars: Vec<Person>,
}

/// MBL's role for a TMDB crew job, or `None` for jobs MBL does not list.
fn crew_role(job: Option<&str>) -> Option<&'static str> {
    match job? {
        "Director" => Some("director"),
        "Screenplay" | "Writer" | "Teleplay" => Some("writer"),
        _ => None,
    }
}
