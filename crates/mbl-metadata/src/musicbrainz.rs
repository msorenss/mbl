//! Free music metadata without keys: MusicBrainz (artists, release groups, labels, genres),
//! the Cover Art Archive (album covers) and Wikidata/Wikipedia (artist pictures and
//! biographies, reached through MusicBrainz's URL relations).
//!
//! MusicBrainz allows one request per second per client and asks for a User-Agent that
//! names the program; every MusicBrainz request here waits for one process-wide limiter.
//! The other services are asked once per artist or album.

use std::num::NonZeroU32;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use governor::clock::DefaultClock;
use governor::state::{InMemoryState, NotKeyed};
use governor::{Quota, RateLimiter};
use mbl_core::{Error, Result};
use reqwest::header::{ACCEPT, HeaderMap, HeaderValue};
use serde::Deserialize;
use serde_json::Value;

use crate::normalize_title;

pub const MUSICBRAINZ_URL: &str = "https://musicbrainz.org/ws/2";
pub const COVER_ART_URL: &str = "https://coverartarchive.org";
pub const WIKIDATA_URL: &str = "https://www.wikidata.org";
/// `{lang}` is replaced by the language code (`en`, `sv`, ...).
pub const WIKIPEDIA_URL: &str = "https://{lang}.wikipedia.org";
pub const COMMONS_URL: &str = "https://commons.wikimedia.org";

/// Responses larger than this are refused (a release group with many releases is ~200 KB).
const MAX_BODY: usize = 2 * 1024 * 1024;
/// MusicBrainz tries before a busy answer counts as a failure.
const MB_ATTEMPTS: usize = 4;
/// The longest `Retry-After` honoured (seconds).
const MAX_RETRY_WAIT_SECS: u64 = 10;

enum Fetched {
    Done(Option<Value>),
    Busy(Duration),
}

/// Search hits below this MusicBrainz score are not considered.
const MIN_SCORE: u32 = 80;

type Limiter = RateLimiter<NotKeyed, InMemoryState, DefaultClock>;

fn limiter() -> &'static Arc<Limiter> {
    static LIMITER: OnceLock<Arc<Limiter>> = OnceLock::new();
    LIMITER.get_or_init(|| {
        let quota = Quota::with_period(Duration::from_secs(1))
            .unwrap_or_else(|| Quota::per_second(NonZeroU32::MIN))
            .allow_burst(NonZeroU32::MIN);
        Arc::new(RateLimiter::direct(quota))
    })
}

/// Where the services live; tests point these at a fake server.
#[derive(Debug, Clone)]
pub struct MusicSources {
    pub musicbrainz: String,
    pub cover_art: String,
    pub wikidata: String,
    pub wikipedia: String,
    pub commons: String,
}

impl Default for MusicSources {
    fn default() -> Self {
        Self {
            musicbrainz: MUSICBRAINZ_URL.into(),
            cover_art: COVER_ART_URL.into(),
            wikidata: WIKIDATA_URL.into(),
            wikipedia: WIKIPEDIA_URL.into(),
            commons: COMMONS_URL.into(),
        }
    }
}

/// An artist as MusicBrainz knows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MbArtist {
    pub id: String,
    pub name: String,
    /// `Person`, `Group`, `Orchestra`, `Choir`, `Character` or `Other`.
    pub kind: Option<String>,
    /// ISO 3166-1 code.
    pub country: Option<String>,
    /// Born or formed (`YYYY`, `YYYY-MM` or `YYYY-MM-DD`).
    pub begin: Option<String>,
    /// Died or dissolved.
    pub end: Option<String>,
    /// Genres by votes, most first.
    pub genres: Vec<String>,
    pub wikidata: Option<String>,
    /// A Wikipedia article linked directly (older entries; newer ones go through Wikidata).
    pub wikipedia: Option<String>,
}

/// An album (release group) as MusicBrainz knows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MbAlbum {
    pub id: String,
    pub title: String,
    /// `Album`, `EP`, `Single`, `Broadcast` or `Other`.
    pub primary_type: Option<String>,
    /// `Compilation`, `Live`, `Soundtrack`, `Remix`, ...
    pub secondary_types: Vec<String>,
    pub first_release_date: Option<String>,
}

/// A Wikipedia summary with where it came from (shown as attribution).
#[derive(Debug, Clone, PartialEq)]
pub struct Biography {
    pub text: String,
    pub url: String,
}

#[derive(Clone)]
pub struct MusicBrainz {
    http: reqwest::Client,
    sources: MusicSources,
}

impl MusicBrainz {
    pub fn new(sources: MusicSources) -> Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let http = reqwest::Client::builder()
            .user_agent(concat!(
                "MBL/",
                env!("CARGO_PKG_VERSION"),
                " ( https://github.com/msorenss/mbl )"
            ))
            .default_headers(headers)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .map_err(Error::internal)?;
        Ok(Self { http, sources })
    }

    /// GET a JSON document; `None` for 404.
    async fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        match self.fetch(url, query).await? {
            Fetched::Busy(_) => {
                Err(Error::External(format!("{} answered 503 Service Unavailable", host_of(url))))
            }
            Fetched::Done(v) => Ok(v),
        }
    }

    async fn fetch(&self, url: &str, query: &[(&str, &str)]) -> Result<Fetched> {
        let mut res = self
            .http
            .get(url)
            .query(query)
            .send()
            .await
            .map_err(|e| Error::External(format!("{}: {e}", host_of(url))))?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Fetched::Done(None));
        }
        if matches!(
            res.status(),
            reqwest::StatusCode::SERVICE_UNAVAILABLE | reqwest::StatusCode::TOO_MANY_REQUESTS
        ) {
            let wait = res
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(2);
            return Ok(Fetched::Busy(Duration::from_secs(wait.clamp(1, MAX_RETRY_WAIT_SECS))));
        }
        if !res.status().is_success() {
            return Err(Error::External(format!("{} answered {}", host_of(url), res.status())));
        }
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| Error::External(e.to_string()))? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BODY {
                return Err(Error::External(format!("{}: answer too large", host_of(url))));
            }
        }
        serde_json::from_slice(&body)
            .map(|v| Fetched::Done(Some(v)))
            .map_err(|e| Error::External(format!("{}: {e}", host_of(url))))
    }

    /// A MusicBrainz request at most once a second. When MusicBrainz is busy (503 with
    /// `Retry-After`, which its search sheds under load) it waits that long and tries again,
    /// up to four times.
    async fn mb(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        let mut q = query.to_vec();
        q.push(("fmt", "json"));
        let url = format!("{}/{path}", self.sources.musicbrainz.trim_end_matches('/'));
        for _ in 0..MB_ATTEMPTS {
            limiter().until_ready().await;
            match self.fetch(&url, &q).await? {
                Fetched::Done(v) => return Ok(v),
                Fetched::Busy(wait) => {
                    tracing::debug!(?wait, "MusicBrainz is busy; waiting");
                    tokio::time::sleep(wait).await;
                }
            }
        }
        Err(Error::External("musicbrainz.org is busy (503); try again later".into()))
    }

    /// The artist named `name`: the best search hit whose name (or an alias) is the same
    /// after normalising, with a score of at least 80.
    pub async fn find_artist(&self, name: &str) -> Result<Option<String>> {
        let query = format!("artist:\"{}\"", phrase(name));
        let Some(found) = self.mb("artist", &[("query", &query), ("limit", "10")]).await? else {
            return Ok(None);
        };
        let want = normalize_title(name);
        let hits = found["artists"].as_array().cloned().unwrap_or_default();
        Ok(hits
            .iter()
            .filter(|a| a["score"].as_u64().unwrap_or(0) >= u64::from(MIN_SCORE))
            .find(|a| {
                let names = std::iter::once(&a["name"])
                    .chain(a["aliases"].as_array().into_iter().flatten().map(|al| &al["name"]));
                names.filter_map(Value::as_str).any(|n| normalize_title(n) == want)
            })
            .and_then(|a| a["id"].as_str())
            .map(str::to_owned))
    }

    /// Details of an artist, with genres and Wikidata/Wikipedia links.
    pub async fn artist(&self, id: &str) -> Result<Option<MbArtist>> {
        if !is_mbid(id) {
            return Ok(None);
        }
        let Some(a) = self.mb(&format!("artist/{id}"), &[("inc", "url-rels+genres")]).await? else {
            return Ok(None);
        };
        let link = |kind: &str| {
            a["relations"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| r["type"].as_str() == Some(kind))
                .and_then(|r| r["url"]["resource"].as_str())
                .map(str::to_owned)
        };
        Ok(Some(MbArtist {
            id: id.to_owned(),
            name: text(&a["name"]).unwrap_or_default(),
            kind: text(&a["type"]),
            country: text(&a["country"]),
            begin: text(&a["life-span"]["begin"]),
            end: text(&a["life-span"]["end"]),
            genres: genres(&a["genres"]),
            wikidata: link("wikidata"),
            wikipedia: link("wikipedia"),
        }))
    }

    /// The release group of `artist` titled `title`: same title after normalising, the year
    /// (when known) closest to `year`, albums before singles.
    pub async fn find_album(
        &self,
        artist: &str,
        title: &str,
        year: Option<i64>,
    ) -> Result<Option<MbAlbum>> {
        if !is_mbid(artist) {
            return Ok(None);
        }
        let query = format!("releasegroup:\"{}\" AND arid:{artist}", phrase(title));
        let Some(found) = self.mb("release-group", &[("query", &query), ("limit", "10")]).await?
        else {
            return Ok(None);
        };
        let want = normalize_title(title);
        let mut hits: Vec<MbAlbum> = found["release-groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|g| g["score"].as_u64().unwrap_or(0) >= u64::from(MIN_SCORE))
            .filter(|g| g["title"].as_str().is_some_and(|t| normalize_title(t) == want))
            .filter_map(album)
            .collect();
        let distance = |a: &MbAlbum| match (year, release_year(a.first_release_date.as_deref())) {
            (Some(y), Some(r)) => (y - r).abs(),
            _ => 50,
        };
        let rank = |a: &MbAlbum| match a.primary_type.as_deref() {
            Some("Album") => 0,
            Some("EP") => 1,
            _ => 2,
        };
        hits.sort_by_key(|a| (distance(a), rank(a)));
        Ok(hits.into_iter().next())
    }

    /// A release group by id (from a file's MusicBrainz tags).
    pub async fn album(&self, id: &str) -> Result<Option<MbAlbum>> {
        if !is_mbid(id) {
            return Ok(None);
        }
        Ok(self.mb(&format!("release-group/{id}"), &[]).await?.as_ref().and_then(album))
    }

    /// Genres of a release group, most votes first.
    pub async fn album_genres(&self, id: &str) -> Result<Vec<String>> {
        if !is_mbid(id) {
            return Ok(Vec::new());
        }
        Ok(self
            .mb(&format!("release-group/{id}"), &[("inc", "genres")])
            .await?
            .map(|g| genres(&g["genres"]))
            .unwrap_or_default())
    }

    /// The label of the earliest official release of a release group; among releases of
    /// the same date, the one from `home` (the artist's country) first.
    pub async fn album_label(&self, id: &str, home: Option<&str>) -> Result<Option<String>> {
        if !is_mbid(id) {
            return Ok(None);
        }
        let Some(found) = self
            .mb("release", &[("release-group", id), ("inc", "labels"), ("limit", "100")])
            .await?
        else {
            return Ok(None);
        };
        Ok(earliest_label(&found, home))
    }

    /// The front cover of a release group from the Cover Art Archive (a 500 px picture).
    pub async fn front_cover(&self, release_group: &str) -> Result<Option<String>> {
        if !is_mbid(release_group) {
            return Ok(None);
        }
        let url = format!(
            "{}/release-group/{release_group}",
            self.sources.cover_art.trim_end_matches('/')
        );
        let Some(found) = self.get(&url, &[]).await? else { return Ok(None) };
        let images = found["images"].as_array().cloned().unwrap_or_default();
        let front = images.iter().find(|i| i["front"].as_bool() == Some(true));
        Ok(front
            .and_then(|i| {
                i["thumbnails"]["500"]
                    .as_str()
                    .or_else(|| i["thumbnails"]["large"].as_str())
                    .or_else(|| i["image"].as_str())
            })
            .map(|u| u.replacen("http://", "https://", 1)))
    }

    /// Picture (on Wikimedia Commons) and Wikipedia article title of a Wikidata entity, in
    /// the first of `languages` that has one.
    pub async fn wikidata(
        &self,
        entity_url: &str,
        languages: &[&str],
    ) -> Result<(Option<String>, Option<(String, String)>)> {
        let Some(qid) = entity_url.rsplit('/').next().filter(|q| is_qid(q)) else {
            return Ok((None, None));
        };
        let url = format!(
            "{}/wiki/Special:EntityData/{qid}.json",
            self.sources.wikidata.trim_end_matches('/')
        );
        let Some(found) = self.get(&url, &[]).await? else { return Ok((None, None)) };
        let entity = &found["entities"][qid];
        let picture = entity["claims"]["P18"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|c| c["mainsnak"]["datavalue"]["value"].as_str())
            .map(|file| self.commons_picture(file));
        let article = languages.iter().find_map(|lang| {
            text(&entity["sitelinks"][format!("{lang}wiki")]["title"])
                .map(|title| ((*lang).to_owned(), title))
        });
        Ok((picture, article))
    }

    /// A 600 px rendering of a Commons file.
    fn commons_picture(&self, file: &str) -> String {
        let file = file.replace(' ', "_");
        format!(
            "{}/wiki/Special:FilePath/{}?width=600",
            self.sources.commons.trim_end_matches('/'),
            encode_segment(&file)
        )
    }

    /// The lead section of a Wikipedia article (plain text), or `None` for disambiguation
    /// pages and missing articles.
    pub async fn wikipedia_summary(&self, lang: &str, title: &str) -> Result<Option<Biography>> {
        if !lang.chars().all(|c| c.is_ascii_lowercase() || c == '-') || lang.is_empty() {
            return Ok(None);
        }
        let base = self.sources.wikipedia.replace("{lang}", lang);
        let url = format!(
            "{}/api/rest_v1/page/summary/{}",
            base.trim_end_matches('/'),
            encode_segment(&title.replace(' ', "_"))
        );
        let Some(page) = self.get(&url, &[]).await? else { return Ok(None) };
        if page["type"].as_str() == Some("disambiguation") {
            return Ok(None);
        }
        let Some(extract) = text(&page["extract"]) else { return Ok(None) };
        let url = text(&page["content_urls"]["desktop"]["page"]).unwrap_or_else(|| {
            format!("https://{lang}.wikipedia.org/wiki/{}", title.replace(' ', "_"))
        });
        Ok(Some(Biography { text: extract, url }))
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Genre names by votes, most first, at most 8.
fn genres(v: &Value) -> Vec<String> {
    #[derive(Deserialize)]
    struct G {
        name: String,
        #[serde(default)]
        count: i64,
    }
    let mut list: Vec<G> = serde_json::from_value(v.clone()).unwrap_or_default();
    list.sort_by_key(|g| std::cmp::Reverse(g.count));
    list.into_iter().map(|g| g.name).take(8).collect()
}

fn album(g: &Value) -> Option<MbAlbum> {
    Some(MbAlbum {
        id: g["id"].as_str().filter(|id| is_mbid(id))?.to_owned(),
        title: text(&g["title"])?,
        primary_type: text(&g["primary-type"]),
        secondary_types: g["secondary-types"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(text)
            .collect(),
        first_release_date: text(&g["first-release-date"]),
    })
}

/// The label of the first official release in a release browse (see
/// [`MusicBrainz::album_label`]). A date without month or day sorts after full dates of the
/// same year: "1976" may be any time that year.
fn earliest_label(found: &Value, home: Option<&str>) -> Option<String> {
    let padded = |d: &str| match d.len() {
        4 => format!("{d}-99-99"),
        7 => format!("{d}-99"),
        _ => d.to_owned(),
    };
    let mut releases: Vec<&Value> = found["releases"].as_array().into_iter().flatten().collect();
    releases.sort_by_key(|r| {
        (
            r["status"].as_str() != Some("Official"),
            r["date"].as_str().filter(|d| !d.is_empty()).map_or_else(|| "9999".into(), padded),
            home.is_none() || r["country"].as_str() != home,
        )
    });
    releases.iter().find_map(|r| {
        r["label-info"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| text(&l["label"]["name"]))
            .find(|name| name != "[no label]")
    })
}

/// The year of a MusicBrainz date (`YYYY`, `YYYY-MM` or `YYYY-MM-DD`).
pub fn release_year(date: Option<&str>) -> Option<i64> {
    date?.get(..4)?.parse().ok()
}

/// A MusicBrainz id: a lowercase or uppercase UUID.
pub fn is_mbid(s: &str) -> bool {
    s.len() == 36
        && s.char_indices().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() }
        })
}

fn is_qid(s: &str) -> bool {
    s.len() > 1 && s.starts_with('Q') && s[1..].chars().all(|c| c.is_ascii_digit())
}

/// Percent-encodes a path segment (everything but unreserved characters).
fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Text for inside a quoted Lucene phrase.
fn phrase(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| "music metadata".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_phrases() {
        assert!(is_mbid("b10bbbfc-cf9e-42e0-be17-e2c3e1d2600d"));
        assert!(!is_mbid("b10bbbfc-cf9e-42e0-be17-e2c3e1d2600"));
        assert!(!is_mbid("../../../etc/passwd-aaaaaaaaaaaaaaaaaaaaaa"));
        assert!(is_qid("Q1299"));
        assert!(!is_qid("Q12a"));
        assert_eq!(phrase(r#"Say "Hi" \o/"#), r#"Say \"Hi\" \\o/"#);
        assert_eq!(release_year(Some("2010-03-01")), Some(2010));
        assert_eq!(release_year(Some("")), None);
        assert_eq!(encode_segment("Björk_(album)/x"), "Bj%C3%B6rk_%28album%29%2Fx");
    }

    #[test]
    fn the_first_full_date_wins_then_the_artists_country() {
        let found = serde_json::json!({ "releases": [
            { "status": "Official", "date": "1976", "country": "US",
              "label-info": [{ "label": { "name": "Atlantic" } }] },
            { "status": "Promotion", "date": "1976-01-01", "country": "SE",
              "label-info": [{ "label": { "name": "Promo" } }] },
            { "status": "Official", "date": "1976-10-11", "country": "FR",
              "label-info": [{ "label": { "name": "Vogue" } }] },
            { "status": "Official", "date": "1976-10-11", "country": "SE",
              "label-info": [{ "label": { "name": "Polar" } }] }
        ]});
        assert_eq!(earliest_label(&found, Some("SE")).as_deref(), Some("Polar"));
        assert_eq!(earliest_label(&found, Some("XE")).as_deref(), Some("Vogue"));
    }

    #[test]
    fn genres_by_votes() {
        let v = serde_json::json!([
            {"name": "pop", "count": 2},
            {"name": "rock", "count": 9},
            {"name": "electronic"}
        ]);
        assert_eq!(genres(&v), ["rock", "pop", "electronic"]);
    }
}
