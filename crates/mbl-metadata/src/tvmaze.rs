//! Series metadata from TVmaze (public API, no key; at least 20 requests per 10 seconds).
//! Used for libraries with "Series data from TVmaze" turned on: it fills what TMDB and the NFO
//! left empty, for the series and its episodes. The data is CC BY-SA, so the rating links to the
//! series' page there.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use governor::{DefaultDirectRateLimiter, Quota, RateLimiter};
use mbl_core::{Error, Result};
use serde_json::Value;

use crate::matcher::normalize_title;
use crate::{MetadataBundle, SourceRating};

pub const TVMAZE_URL: &str = "https://api.tvmaze.com";

/// One series on TVmaze.
#[derive(Debug, Clone, PartialEq)]
pub struct MazeShow {
    pub id: i64,
    pub name: String,
    pub summary: Option<String>,
    /// `YYYY-MM-DD`.
    pub premiered: Option<String>,
    pub genres: Vec<String>,
    pub network: Option<String>,
    pub status: Option<String>,
    /// 0–10.
    pub rating: Option<f64>,
    pub image: Option<String>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    /// The series' page, for the credit.
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MazeEpisode {
    pub title: Option<String>,
    pub summary: Option<String>,
    pub air_date: Option<String>,
    pub rating: Option<f64>,
    pub still: Option<String>,
}

/// Aired `(season, episode)` → the episode.
pub type MazeEpisodes = HashMap<(u32, u32), MazeEpisode>;

impl MazeShow {
    fn year(&self) -> Option<i32> {
        self.premiered.as_deref()?.get(..4)?.parse().ok()
    }

    /// Fills what `b` has no value for, and adds the rating.
    pub fn fill(self, b: &mut MetadataBundle) {
        let year = self.year();
        b.title.get_or_insert(self.name);
        b.summary = b.summary.take().or(self.summary);
        b.year = b.year.or(year);
        b.release_date = b.release_date.take().or(self.premiered);
        b.status = b.status.take().or(self.status);
        b.tvdb_id = b.tvdb_id.or(self.tvdb_id);
        b.imdb_id = b.imdb_id.take().or(self.imdb_id);
        if b.genres.is_empty() {
            b.genres = self.genres;
        }
        if b.studio.is_none() && b.studios.is_empty() {
            b.studio = self.network.clone();
            b.studios.extend(self.network);
        }
        b.posters.extend(self.image);
        if let Some(value) = self.rating
            && !b.ratings.iter().any(|r| r.source == "tvmaze")
        {
            b.ratings.push(SourceRating {
                source: "tvmaze".into(),
                value,
                max: 10.0,
                votes: None,
                url: self.url,
            });
        }
    }
}

#[derive(Clone)]
pub struct TvMazeClient {
    http: reqwest::Client,
    url: String,
    limiter: Arc<DefaultDirectRateLimiter>,
}

impl TvMazeClient {
    pub fn new(url: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(Error::internal)?;
        let quota = Quota::with_period(Duration::from_millis(600))
            .unwrap_or_else(|| Quota::per_second(NonZeroU32::MIN));
        let url = url.into().trim_end_matches('/').to_owned();
        Ok(Self { http, url, limiter: Arc::new(RateLimiter::direct(quota)) })
    }

    /// `None` when TVmaze does not have it.
    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        for last in [false, true] {
            self.limiter.until_ready().await;
            let resp =
                self.http.get(format!("{}{path}", self.url)).query(query).send().await.map_err(
                    |e| Error::External(format!("Could not reach TVmaze: {}", e.without_url())),
                )?;
            match resp.status().as_u16() {
                404 => return Ok(None),
                // "Retry the request after a small pause", says its documentation.
                429 if !last => tokio::time::sleep(Duration::from_secs(5)).await,
                200 => {
                    return resp
                        .json()
                        .await
                        .map(Some)
                        .map_err(|e| Error::External(format!("TVmaze: {}", e.without_url())));
                }
                status => return Err(Error::External(format!("TVmaze answered {status}"))),
            }
        }
        Err(Error::External("TVmaze is busy".into()))
    }

    /// The series by its TheTVDB or IMDb id, else by an exact title with the year at most one
    /// off.
    pub async fn find(
        &self,
        tvdb: Option<i64>,
        imdb: Option<&str>,
        title: &str,
        year: Option<i32>,
    ) -> Result<Option<MazeShow>> {
        let tvdb = tvdb.map(|id| id.to_string());
        for (name, id) in [("thetvdb", tvdb.as_deref()), ("imdb", imdb)] {
            let Some(id) = id else { continue };
            if let Some(found) = self.get("/lookup/shows", &[(name, id)]).await?
                && let Some(show) = show(&found)
            {
                return Ok(Some(show));
            }
        }
        let found = self.get("/search/shows", &[("q", title)]).await?.unwrap_or_default();
        let shows = found.as_array().into_iter().flatten().filter_map(|hit| show(&hit["show"]));
        Ok(best(title, year, shows))
    }

    /// The regular episodes of a series.
    pub async fn episodes(&self, id: i64) -> Result<MazeEpisodes> {
        let found = self.get(&format!("/shows/{id}/episodes"), &[]).await?.unwrap_or_default();
        Ok(found.as_array().into_iter().flatten().filter_map(episode).collect())
    }
}

/// Several series can have the same name: without a year only the sole one is taken.
fn best(title: &str, year: Option<i32>, shows: impl Iterator<Item = MazeShow>) -> Option<MazeShow> {
    let want = normalize_title(title);
    let mut same: Vec<MazeShow> =
        shows.filter(|show| normalize_title(&show.name) == want).collect();
    let Some(year) = year else {
        return if same.len() == 1 { same.pop() } else { None };
    };
    same.into_iter()
        .filter_map(|show| Some(((show.year()? - year).abs(), show)))
        .filter(|(off, _)| *off <= 1)
        .min_by_key(|(off, _)| *off)
        .map(|(_, show)| show)
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned)
}

/// Descriptions are HTML.
fn plain(v: &Value) -> Option<String> {
    let text = text(v)?.replace("</p><p>", "\n").replace("</p>\n<p>", "\n");
    let text = crate::anilist::plain(&text).replace("&nbsp;", " ");
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

fn https(v: &Value) -> Option<String> {
    text(v).filter(|u| u.starts_with("https://"))
}

fn show(v: &Value) -> Option<MazeShow> {
    Some(MazeShow {
        id: v["id"].as_i64()?,
        name: text(&v["name"])?,
        summary: plain(&v["summary"]),
        premiered: text(&v["premiered"]),
        genres: v["genres"].as_array().into_iter().flatten().filter_map(text).collect(),
        network: text(&v["network"]["name"]).or_else(|| text(&v["webChannel"]["name"])),
        status: text(&v["status"]),
        rating: v["rating"]["average"].as_f64(),
        image: https(&v["image"]["original"]),
        tvdb_id: v["externals"]["thetvdb"].as_i64(),
        imdb_id: text(&v["externals"]["imdb"]),
        url: https(&v["url"]),
    })
}

fn episode(v: &Value) -> Option<((u32, u32), MazeEpisode)> {
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    Some((
        (number(&v["season"])?, number(&v["number"])?),
        MazeEpisode {
            title: text(&v["name"]),
            summary: plain(&v["summary"]),
            air_date: text(&v["airdate"]),
            rating: v["rating"]["average"].as_f64(),
            still: https(&v["image"]["original"]),
        },
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn named(name: &str, premiered: &str) -> MazeShow {
        show(&json!({ "id": 1, "name": name, "premiered": premiered })).unwrap()
    }

    #[test]
    fn a_series_is_taken_only_when_it_is_surely_the_one() {
        let shows = || [named("The Office", "2001-07-09"), named("The Office", "2005-03-24")];
        let year = |found: Option<MazeShow>| found.and_then(|show| show.year());
        assert_eq!(year(best("the office", Some(2005), shows().into_iter())), Some(2005));
        assert_eq!(best("The Office", None, shows().into_iter()), None);
        assert_eq!(best("The Office", Some(2015), shows().into_iter()), None);
        let one = || [named("Bron", "2011-09-28"), named("Bron 2", "2011-09-28")].into_iter();
        assert!(best("Bron", None, one()).is_some());
        assert_eq!(best("Broen", None, one()), None);
    }

    #[test]
    fn descriptions_lose_their_markup() {
        let v = json!("<p>A <b>body</b> &amp; a bridge.</p><p>Then more.</p>");
        assert_eq!(plain(&v).as_deref(), Some("A body & a bridge.\nThen more."));
        assert_eq!(plain(&json!("<p></p>")), None);
    }
}
