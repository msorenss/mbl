//! MDBList (`api.mdblist.com`): ratings from IMDb, Rotten Tomatoes (critics and audience),
//! Metacritic, Letterboxd, Trakt and TMDB in one call, looked up by IMDb or TMDB id only.
//!
//! Every response carries `X-RateLimit-Remaining`; a used-up daily limit is `429` with
//! `Retry-After`. Titles are asked for in batches of up to [`BATCH`].
use std::time::Duration;

use mbl_core::{Error, Result};
use serde::Deserialize;

use crate::SourceRating;

pub const DEFAULT_BASE_URL: &str = "https://api.mdblist.com";
/// The most ids MDBList accepts in one batch request.
pub const BATCH: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MdbKind {
    Movie,
    Show,
}

impl MdbKind {
    fn path(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Show => "show",
        }
    }
}

/// Which id a batch uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MdbIdKind {
    Imdb,
    Tmdb,
}

/// One title's ratings and the ids MDBList knows it by.
#[derive(Debug, Clone, PartialEq)]
pub struct MdbTitle {
    pub imdb: Option<String>,
    pub tmdb: Option<i64>,
    pub ratings: Vec<SourceRating>,
}

/// One batch's answer and how many requests the key has left today.
#[derive(Debug, Clone, PartialEq)]
pub struct MdbBatch {
    pub titles: Vec<MdbTitle>,
    pub remaining: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct MdbListClient {
    http: reqwest::Client,
    base_url: String,
    key: String,
}

#[derive(Debug, Deserialize)]
struct Item {
    #[serde(default)]
    ids: Ids,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    ratings: Vec<Rating>,
}

#[derive(Debug, Default, Deserialize)]
struct Ids {
    imdb: Option<String>,
    tmdb: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct Rating {
    source: String,
    value: Option<f64>,
    votes: Option<i64>,
    /// A path on the source's site; IMDb's is a number and is ignored.
    url: Option<serde_json::Value>,
}

impl MdbListClient {
    pub fn new(key: &str, base_url: Option<&str>) -> Result<Self> {
        let key = key.trim();
        if key.is_empty() || key.len() > 128 || !key.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::Validation(
                "The MDBList API key has letters and digits only".into(),
            ));
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(Error::internal)?;
        Ok(Self {
            http,
            base_url: base_url.unwrap_or(DEFAULT_BASE_URL).trim_end_matches('/').to_string(),
            key: key.to_string(),
        })
    }

    /// Ratings for up to [`BATCH`] titles of one kind, by IMDb (`tt…`) or TMDB id.
    pub async fn batch(&self, kind: MdbKind, by: MdbIdKind, ids: &[String]) -> Result<MdbBatch> {
        if ids.is_empty() {
            return Ok(MdbBatch { titles: Vec::new(), remaining: None });
        }
        if ids.len() > BATCH {
            return Err(Error::Validation(format!("At most {BATCH} titles per MDBList request")));
        }
        let provider = match by {
            MdbIdKind::Imdb => "imdb",
            MdbIdKind::Tmdb => "tmdb",
        };
        let url = format!("{}/{provider}/{}", self.base_url, kind.path());
        let response = self
            .http
            .post(&url)
            .query(&[("apikey", &self.key)])
            .json(&serde_json::json!({ "ids": ids }))
            .send()
            .await
            .map_err(|e| Error::External(format!("MDBList did not answer: {}", e.without_url())))?;
        let header = |name: &str| {
            response.headers().get(name).and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok())
        };
        let remaining = header("x-ratelimit-remaining");
        match response.status().as_u16() {
            200 => {}
            429 => {
                return Err(Error::RateLimited {
                    retry_after_secs: header("retry-after").unwrap_or(3600),
                });
            }
            401 | 403 => {
                return Err(Error::External("MDBList refused the API key".into()));
            }
            status => {
                return Err(Error::External(format!("MDBList answered HTTP {status}")));
            }
        }
        let items: Vec<Item> = response.json().await.map_err(|e| {
            Error::External(format!("MDBList sent an unreadable answer: {}", e.without_url()))
        })?;
        let titles = items
            .into_iter()
            .map(|item| {
                let tv = item.kind.as_deref() == Some("show") || kind == MdbKind::Show;
                let ratings =
                    item.ratings.iter().filter_map(|r| convert(r, &item.ids, tv)).collect();
                MdbTitle { imdb: item.ids.imdb, tmdb: item.ids.tmdb, ratings }
            })
            .collect();
        Ok(MdbBatch { titles, remaining })
    }

    /// Checks the key with MDBList's `/user` endpoint; returns the daily limit when given.
    pub async fn test(&self) -> Result<Option<u64>> {
        let response = self
            .http
            .get(format!("{}/user", self.base_url))
            .query(&[("apikey", &self.key)])
            .send()
            .await
            .map_err(|e| Error::External(format!("MDBList did not answer: {}", e.without_url())))?;
        match response.status().as_u16() {
            200 => Ok(response
                .headers()
                .get("x-ratelimit-limit")
                .and_then(|v| v.to_str().ok()?.parse().ok())),
            401 | 403 => Err(Error::External("MDBList refused the API key".into())),
            429 => Err(Error::RateLimited { retry_after_secs: 3600 }),
            status => Err(Error::External(format!("MDBList answered HTTP {status}"))),
        }
    }
}

/// MBL's source name, the scale and a link for one MDBList rating; `None` for an empty one.
fn convert(r: &Rating, ids: &Ids, tv: bool) -> Option<SourceRating> {
    let value = r.value.filter(|v| v.is_finite() && *v >= 0.0)?;
    let path = r.url.as_ref().and_then(|u| u.as_str()).map(str::trim).filter(|p| !p.is_empty());
    let site = |base: &str| path.map(|p| format!("{base}/{}", p.trim_start_matches('/')));
    let (source, max, url) = match r.source.as_str() {
        "imdb" => {
            ("imdb", 10.0, ids.imdb.as_ref().map(|id| format!("https://www.imdb.com/title/{id}/")))
        }
        "tomatoes" => ("rt_critics", 100.0, site("https://www.rottentomatoes.com")),
        "popcorn" | "audience" | "tomatoesaudience" => {
            ("rt_audience", 100.0, site("https://www.rottentomatoes.com"))
        }
        "metacritic" => (
            "metacritic",
            100.0,
            site(if tv {
                "https://www.metacritic.com/tv"
            } else {
                "https://www.metacritic.com/movie"
            }),
        ),
        "metacriticuser" => ("metacritic_user", 10.0, None),
        "letterboxd" => ("letterboxd", 5.0, site("https://letterboxd.com")),
        "trakt" => ("trakt", 100.0, None),
        "tmdb" => (
            "tmdb",
            100.0,
            ids.tmdb.map(|id| {
                format!("https://www.themoviedb.org/{}/{id}", if tv { "tv" } else { "movie" })
            }),
        ),
        "rogerebert" => ("rogerebert", 4.0, None),
        "myanimelist" => ("myanimelist", 10.0, None),
        _ => return None,
    };
    if value > max {
        return None;
    }
    Some(SourceRating {
        source: source.into(),
        value,
        max,
        votes: r.votes.filter(|v| *v >= 0),
        url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratings_are_named_scaled_and_linked() {
        let item: Item = serde_json::from_value(serde_json::json!({
            "type": "movie",
            "ids": {"imdb": "tt0073195", "tmdb": 578},
            "ratings": [
                {"source": "imdb", "value": 8.1, "score": 81, "votes": 673852, "url": 99},
                {"source": "metacritic", "value": 87, "votes": 21, "url": "/jaws"},
                {"source": "metacriticuser", "value": null, "votes": null, "url": null},
                {"source": "tomatoes", "value": 97, "votes": 102, "url": "/m/jaws"},
                {"source": "popcorn", "value": 90, "votes": 250000, "url": "/m/jaws"},
                {"source": "tmdb", "value": 76, "votes": 10114, "url": null},
                {"source": "letterboxd", "value": 4.0, "votes": 876082, "url": "/film/jaws/"},
                {"source": "letterboxd2", "value": 1, "url": null},
                {"source": "trakt", "value": 780, "url": null}
            ]
        }))
        .unwrap();
        let got: Vec<SourceRating> =
            item.ratings.iter().filter_map(|r| convert(r, &item.ids, false)).collect();
        let names: Vec<&str> = got.iter().map(|r| r.source.as_str()).collect();
        assert_eq!(
            names,
            ["imdb", "metacritic", "rt_critics", "rt_audience", "tmdb", "letterboxd"]
        );
        assert_eq!(got[0].url.as_deref(), Some("https://www.imdb.com/title/tt0073195/"));
        assert_eq!(got[1].url.as_deref(), Some("https://www.metacritic.com/movie/jaws"));
        assert_eq!(got[2].url.as_deref(), Some("https://www.rottentomatoes.com/m/jaws"));
        assert_eq!(got[4].url.as_deref(), Some("https://www.themoviedb.org/movie/578"));
        assert_eq!(
            (got[5].max, got[5].url.as_deref()),
            (5.0, Some("https://letterboxd.com/film/jaws/"))
        );
    }

    #[test]
    fn keys_are_checked() {
        assert!(MdbListClient::new("abc123", None).is_ok());
        assert!(MdbListClient::new("", None).is_err());
        assert!(MdbListClient::new("has space", None).is_err());
        assert!(MdbListClient::new("a&b=c", None).is_err());
    }
}
