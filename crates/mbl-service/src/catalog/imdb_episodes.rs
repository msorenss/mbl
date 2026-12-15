//! IMDb ratings for episodes from IMDb's own datasets (`datasets.imdbws.com`).
//!
//! MDBList answers for films and shows only, so episodes get their IMDb rating here: once a
//! week MBL downloads `title.episode.tsv.gz` (which episode of which show each IMDb title is)
//! and `title.ratings.tsv.gz` (every title's rating and votes), keeps only the episodes of
//! shows in the library that have an IMDb id, and stores their rating (source `imdb`, provider
//! `imdb_datasets`). An administrator turns it on; IMDb allows the datasets for personal and
//! non-commercial use. The files are read as they arrive and never kept.
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

use flate2::read::MultiGzDecoder;
use futures_util::StreamExt;
use mbl_core::{Error, ItemId, Result, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::metadata::{ItemRating, replace_ratings};
use mbl_db::repo::settings::SettingsRepo;

pub const KEY_ENABLED: &str = "imdb_episode_ratings";
pub const KEY_LAST_RUN: &str = "imdb_episode_ratings_run";
pub const KEY_LAST_COUNT: &str = "imdb_episode_ratings_count";
pub const KEY_LAST_ERROR: &str = "imdb_episode_ratings_error";
/// A test server's address; there is no API for it.
const KEY_BASE_URL: &str = "imdb_datasets_base_url";
const DEFAULT_BASE_URL: &str = "https://datasets.imdbws.com";
const PROVIDER: &str = "imdb_datasets";
const WEEK_MS: i64 = 7 * 86_400_000;
/// IMDb's files are about 50 MB and 8 MB compressed; refuse anything far larger.
const MAX_DOWNLOAD: u64 = 400 * 1024 * 1024;

/// An episode in the library: (show's IMDb id, season, number) → item.
type EpisodeKey = (String, i64, i64);

/// Episodes of shows with an IMDb id.
async fn library_episodes(db: &Db) -> Result<HashMap<EpisodeKey, ItemId>> {
    Ok(mbl_db::repo::rating_sync::imdb_episode_keys(db)
        .await?
        .into_iter()
        .map(|(show, season, number, id)| ((show, season, number), id))
        .collect())
}

/// `title.episode.tsv`: the IMDb id of each library episode (`tconst → item`).
pub fn episode_ids(
    reader: impl Read,
    wanted: &HashMap<EpisodeKey, ItemId>,
) -> Result<HashMap<String, ItemId>> {
    let shows: HashSet<&str> = wanted.keys().map(|k| k.0.as_str()).collect();
    let mut found = HashMap::new();
    for line in BufReader::new(reader).lines().skip(1) {
        let line =
            line.map_err(|e| Error::External(format!("IMDb's episode list broke off: {e}")))?;
        let mut cols = line.split('\t');
        let (Some(tconst), Some(parent), Some(season), Some(number)) =
            (cols.next(), cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if !shows.contains(parent) {
            continue;
        }
        let (Ok(season), Ok(number)) = (season.parse::<i64>(), number.parse::<i64>()) else {
            continue;
        };
        if let Some(item) = wanted.get(&(parent.to_owned(), season, number)) {
            found.insert(tconst.to_owned(), *item);
        }
    }
    Ok(found)
}

/// `title.ratings.tsv`: the rating and votes of the wanted titles.
pub fn ratings_of(
    reader: impl Read,
    wanted: &HashMap<String, ItemId>,
) -> Result<HashMap<String, (f64, i64)>> {
    let mut found = HashMap::new();
    for line in BufReader::new(reader).lines().skip(1) {
        let line = line.map_err(|e| Error::External(format!("IMDb's ratings broke off: {e}")))?;
        let mut cols = line.split('\t');
        let (Some(tconst), Some(rating), Some(votes)) = (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        if !wanted.contains_key(tconst) {
            continue;
        }
        if let (Ok(rating), Ok(votes)) = (rating.parse::<f64>(), votes.parse::<i64>())
            && (0.0..=10.0).contains(&rating)
        {
            found.insert(tconst.to_owned(), (rating, votes));
        }
    }
    Ok(found)
}

#[derive(Debug, Clone)]
pub struct ImdbEpisodeRatings {
    db: Db,
    http: reqwest::Client,
}

impl ImdbEpisodeRatings {
    pub fn new(db: Db) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(600))
            .connect_timeout(Duration::from_secs(20))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { db, http }
    }

    fn settings(&self) -> SettingsRepo {
        SettingsRepo::new(self.db.clone())
    }

    pub async fn enabled(&self) -> Result<bool> {
        Ok(self.settings().get(KEY_ENABLED).await?.as_deref() == Some("1"))
    }

    /// Runs when turned on and the last run is a week old (or never happened).
    pub async fn run_if_due(&self) -> Result<Option<usize>> {
        if !self.enabled().await? {
            return Ok(None);
        }
        let last: i64 =
            self.settings().get(KEY_LAST_RUN).await?.and_then(|v| v.parse().ok()).unwrap_or(0);
        if now_ms() - last < WEEK_MS {
            return Ok(None);
        }
        self.run().await.map(Some)
    }

    /// Downloads a dataset to memory, compressed (at most [`MAX_DOWNLOAD`] bytes).
    async fn download(&self, name: &str) -> Result<Vec<u8>> {
        let base = self
            .settings()
            .get(KEY_BASE_URL)
            .await?
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.into());
        let url = format!("{}/{name}", base.trim_end_matches('/'));
        let res = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| Error::External(format!("IMDb's datasets did not answer: {e}")))?;
        if !res.status().is_success() {
            return Err(Error::External(format!("IMDb's datasets answered HTTP {}", res.status())));
        }
        let mut body = Vec::new();
        let mut stream = res.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.map_err(|e| Error::External(format!("IMDb's download broke off: {e}")))?;
            body.extend_from_slice(&chunk);
            if body.len() as u64 > MAX_DOWNLOAD {
                return Err(Error::External(format!("IMDb's {name} is larger than expected")));
            }
        }
        Ok(body)
    }

    /// Fetches and stores the ratings now. Returns how many episodes got one.
    pub async fn run(&self) -> Result<usize> {
        let result = self.fetch_and_store().await;
        let settings = self.settings();
        settings.set(KEY_LAST_RUN, &now_ms().to_string()).await?;
        match &result {
            Ok(count) => {
                settings.set(KEY_LAST_COUNT, &count.to_string()).await?;
                settings.delete(KEY_LAST_ERROR).await?;
            }
            Err(error) => settings.set(KEY_LAST_ERROR, &error.to_string()).await?,
        }
        result
    }

    async fn fetch_and_store(&self) -> Result<usize> {
        let wanted = library_episodes(&self.db).await?;
        if wanted.is_empty() {
            return Ok(0);
        }
        let episodes = self.download("title.episode.tsv.gz").await?;
        let ids = tokio::task::spawn_blocking(move || {
            episode_ids(MultiGzDecoder::new(episodes.as_slice()), &wanted)
        })
        .await
        .map_err(Error::internal)??;
        if ids.is_empty() {
            return Ok(0);
        }
        let ratings = self.download("title.ratings.tsv.gz").await?;
        let wanted_ids = ids.clone();
        let found = tokio::task::spawn_blocking(move || {
            ratings_of(MultiGzDecoder::new(ratings.as_slice()), &wanted_ids)
        })
        .await
        .map_err(Error::internal)??;

        let now = now_ms();
        let mut conn = self.db.write.acquire().await?;
        for (tconst, item) in &ids {
            // The episode's own IMDb id, when it has none yet.
            mbl_db::repo::rating_sync::set_imdb_id_if_missing(&mut conn, *item, tconst).await?;
            let ratings: Vec<ItemRating> = found
                .get(tconst)
                .map(|(value, votes)| ItemRating {
                    source: "imdb".into(),
                    value: *value,
                    max: 10.0,
                    votes: Some(*votes),
                    url: Some(format!("https://www.imdb.com/title/{tconst}/")),
                    provider: PROVIDER.into(),
                })
                .into_iter()
                .collect();
            replace_ratings(&mut conn, *item, PROVIDER, &ratings, now).await?;
        }
        tracing::info!(episodes = found.len(), "IMDb episode ratings stored");
        Ok(found.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episodes_and_ratings_are_picked_from_the_datasets() {
        let wanted: HashMap<EpisodeKey, ItemId> = [
            (("tt0903747".to_owned(), 1, 1), ItemId(10)),
            (("tt0903747".to_owned(), 1, 2), ItemId(11)),
        ]
        .into_iter()
        .collect();
        let episodes = "tconst\tparentTconst\tseasonNumber\tepisodeNumber\n\
            tt0959621\ttt0903747\t1\t1\n\
            tt1054724\ttt0903747\t1\t2\n\
            tt1054725\ttt0903747\t1\t3\n\
            tt9999999\ttt0000001\t1\t1\n\
            tt8888888\ttt0903747\t\\N\t\\N\n";
        let ids = episode_ids(episodes.as_bytes(), &wanted).unwrap();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids["tt0959621"], ItemId(10));
        let ratings = "tconst\taverageRating\tnumVotes\n\
            tt0959621\t9.0\t41000\n\
            tt1054724\t8.6\t30000\n\
            tt0000001\t5.0\t10\n";
        let found = ratings_of(ratings.as_bytes(), &ids).unwrap();
        assert_eq!(found["tt1054724"], (8.6, 30000));
        assert_eq!(found.len(), 2);
    }
}
