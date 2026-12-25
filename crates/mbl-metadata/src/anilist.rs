//! Anime metadata from AniList (public GraphQL API, no key; at most 90 requests a minute).
//! Used for libraries with "Anime metadata" turned on: AniList fills what TMDB left empty and
//! adds its score.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use mbl_core::{Error, Result};
use serde_json::{Value, json};

use crate::matcher::normalize_title;

pub const ANILIST_URL: &str = "https://graphql.anilist.co";

/// One anime on AniList.
#[derive(Debug, Clone, PartialEq)]
pub struct AniListMedia {
    pub id: i64,
    pub title_english: Option<String>,
    pub title_romaji: Option<String>,
    pub title_native: Option<String>,
    pub description: Option<String>,
    pub genres: Vec<String>,
    pub year: Option<i32>,
    /// 0–100.
    pub average_score: Option<f64>,
    pub votes: Option<i64>,
    pub cover: Option<String>,
    pub banner: Option<String>,
    /// `TV`, `MOVIE`, `OVA`, …
    pub format: Option<String>,
}

#[derive(Clone)]
pub struct AniListClient {
    http: reqwest::Client,
    url: String,
    limiter: Arc<DefaultDirectRateLimiter>,
}

const FIELDS: &str = "id title { romaji english native } description(asHtml: false) genres \
     seasonYear startDate { year } averageScore popularity coverImage { extraLarge large } \
     bannerImage format";

impl AniListClient {
    pub fn new(url: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(Error::internal)?;
        // 90 a minute is AniList's limit; stay under it.
        let quota = Quota::with_period(Duration::from_millis(750))
            .unwrap_or_else(|| Quota::per_second(NonZeroU32::MIN));
        Ok(Self { http, url: url.into(), limiter: Arc::new(RateLimiter::direct(quota)) })
    }

    async fn query(&self, query: &str, variables: Value) -> Result<Value> {
        self.limiter.until_ready().await;
        let resp = self
            .http
            .post(&self.url)
            .json(&json!({ "query": query, "variables": variables }))
            .send()
            .await
            .map_err(|e| {
                Error::External(format!("Could not reach AniList: {}", e.without_url()))
            })?;
        let status = resp.status();
        if status.as_u16() == 404 {
            return Err(Error::NotFound);
        }
        if !status.is_success() {
            return Err(Error::External(format!("AniList answered {}", status.as_u16())));
        }
        resp.json().await.map_err(|e| Error::External(format!("AniList: {}", e.without_url())))
    }

    /// One anime by its AniList id.
    pub async fn get(&self, id: i64) -> Result<Option<AniListMedia>> {
        let q = format!("query ($id: Int) {{ Media(id: $id, type: ANIME) {{ {FIELDS} }} }}");
        let v = self.query(&q, json!({ "id": id })).await?;
        Ok(media(&v["data"]["Media"]))
    }

    /// The best match for a title (and year): an exact title (English, romaji or native) first,
    /// films for films and series for series; `None` when nothing matches well.
    pub async fn find(
        &self,
        title: &str,
        year: Option<i32>,
        film: bool,
    ) -> Result<Option<AniListMedia>> {
        let formats: &[&str] =
            if film { &["MOVIE"] } else { &["TV", "TV_SHORT", "ONA", "OVA", "SPECIAL"] };
        let q = format!(
            "query ($search: String, $formats: [MediaFormat]) {{ Page(perPage: 8) {{ \
             media(search: $search, type: ANIME, format_in: $formats, sort: SEARCH_MATCH) {{ {FIELDS} }} }} }}"
        );
        let v = self.query(&q, json!({ "search": title, "formats": formats })).await?;
        let found: Vec<AniListMedia> =
            v["data"]["Page"]["media"].as_array().into_iter().flatten().filter_map(media).collect();
        Ok(best(title, year, found))
    }
}

/// An exact (normalised) title match wins, the nearest year breaking ties; a year more than
/// one off rules a candidate out.
fn best(title: &str, year: Option<i32>, found: Vec<AniListMedia>) -> Option<AniListMedia> {
    let want = normalize_title(title);
    found
        .into_iter()
        .filter(|m| {
            [&m.title_english, &m.title_romaji, &m.title_native]
                .into_iter()
                .flatten()
                .any(|t| normalize_title(t) == want)
        })
        .filter(|m| match (year, m.year) {
            (Some(a), Some(b)) => (a - b).abs() <= 1,
            _ => true,
        })
        .min_by_key(|m| match (year, m.year) {
            (Some(a), Some(b)) => (a - b).abs(),
            _ => 2,
        })
}

/// AniList descriptions carry `<br>` and `<i>` even in plain text mode.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.replace("<br>", "\n").replace("<br/>", "\n").replace("<br />", "\n").chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&quot;", "\"").replace("&amp;", "&").replace("&#039;", "'").trim().to_owned()
}

fn media(v: &Value) -> Option<AniListMedia> {
    let s = |p: &Value| p.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    let https = |p: &Value| s(p).filter(|u| u.starts_with("https://"));
    Some(AniListMedia {
        id: v["id"].as_i64()?,
        title_english: s(&v["title"]["english"]),
        title_romaji: s(&v["title"]["romaji"]),
        title_native: s(&v["title"]["native"]),
        description: s(&v["description"]).map(|d| plain(&d)).filter(|d| !d.is_empty()),
        genres: v["genres"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| g.as_str().map(str::to_owned))
            .collect(),
        year: v["seasonYear"]
            .as_i64()
            .or(v["startDate"]["year"].as_i64())
            .and_then(|y| i32::try_from(y).ok()),
        average_score: v["averageScore"].as_f64().filter(|s| *s > 0.0),
        votes: v["popularity"].as_i64(),
        cover: https(&v["coverImage"]["extraLarge"]).or(https(&v["coverImage"]["large"])),
        banner: https(&v["bannerImage"]),
        format: s(&v["format"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: i64, en: &str, romaji: &str, year: i32) -> AniListMedia {
        AniListMedia {
            id,
            title_english: Some(en.into()),
            title_romaji: Some(romaji.into()),
            title_native: None,
            description: None,
            genres: Vec::new(),
            year: Some(year),
            average_score: None,
            votes: None,
            cover: None,
            banner: None,
            format: None,
        }
    }

    #[test]
    fn exact_titles_and_near_years_win() {
        let found = vec![
            m(1, "Attack on Titan: Junior High", "Shingeki! Kyojin Chuugakkou", 2015),
            m(2, "Attack on Titan", "Shingeki no Kyojin", 2013),
            m(3, "Attack on Titan", "Shingeki no Kyojin", 2009),
        ];
        assert_eq!(best("Shingeki no Kyojin", Some(2013), found.clone()).map(|m| m.id), Some(2));
        assert_eq!(best("Attack on Titan", Some(2014), found.clone()).map(|m| m.id), Some(2));
        assert_eq!(best("Attack on Titan", Some(2020), found.clone()), None);
        assert_eq!(best("Titan", None, found), None);
    }

    #[test]
    fn descriptions_lose_their_markup() {
        assert_eq!(plain("A <i>boy</i>.<br><br>He &amp; she."), "A boy.\n\nHe & she.");
        let v = json!({
            "id": 5, "title": {"romaji": "X", "english": null, "native": "エックス"},
            "description": "Text", "genres": ["Action"], "seasonYear": null,
            "startDate": {"year": 2001}, "averageScore": 81,
            "coverImage": {"extraLarge": "http://insecure", "large": "https://ok/large.jpg"},
            "bannerImage": "https://ok/banner.jpg", "format": "TV"
        });
        let got = media(&v).unwrap();
        assert_eq!(got.year, Some(2001));
        assert_eq!(got.cover.as_deref(), Some("https://ok/large.jpg"));
        assert_eq!(got.average_score, Some(81.0));
    }
}
