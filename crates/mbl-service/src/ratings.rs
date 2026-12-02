//! Ratings from MDBList (IMDb, Rotten Tomatoes, Metacritic, Letterboxd, Trakt, TMDB) for
//! films and shows, fetched in the background within a daily budget.
//!
//! The key is stored in `settings` and never returned. Titles are looked up by IMDb or TMDB
//! id only (never by name), in batches of up to 200, and asked again on a schedule
//! (`metadata::ratings_due`). A used-up daily limit pauses fetching until MDBList's reset.
use async_trait::async_trait;
use mbl_core::{Actor, Error, MediaKind, Result, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::metadata::{self, ItemRating, RatingTarget};
use mbl_db::repo::settings::SettingsRepo;
use mbl_jobs::{JobCtx, JobHandler, JobQueue, Priority, kinds};
use mbl_metadata::mdblist::{BATCH, MdbIdKind, MdbKind, MdbListClient};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

const KEY_API: &str = "mdblist_api_key";
const KEY_BASE_URL: &str = "mdblist_base_url";
const KEY_BUDGET: &str = "mdblist_daily_budget";
/// `YYYY-MM-DD:<count>`: requests used on that UTC day.
const KEY_USED: &str = "mdblist_used";
const KEY_PAUSED: &str = "mdblist_paused_until";
const KEY_ERROR: &str = "mdblist_last_error";
const KEY_DISPLAY: &str = "ratings_display";
const PROVIDER: &str = "mdblist";
/// A free MDBList key allows about 1,000 requests a day; leave room for other use.
pub const DEFAULT_BUDGET: u64 = 900;
/// Rating sources the title page shows, in order, unless an admin chose others.
pub const DEFAULT_DISPLAY: [&str; 7] =
    ["imdb", "rt_critics", "rt_audience", "metacritic", "letterboxd", "trakt", "tmdb"];
const KNOWN_SOURCES: [&str; 10] = [
    "imdb",
    "rt_critics",
    "rt_audience",
    "metacritic",
    "metacritic_user",
    "letterboxd",
    "trakt",
    "tmdb",
    "rogerebert",
    "myanimelist",
];

/// Rating settings as shown to an admin; the key is never returned.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RatingsSettings {
    pub has_mdblist_key: bool,
    /// Requests MBL may use per day (UTC).
    pub daily_budget: u64,
    pub used_today: u64,
    /// When fetching resumes after MDBList's daily limit (ms), if paused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_until: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Sources the title page shows, in order.
    pub display_sources: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateRatingsSettings {
    /// New MDBList API key; leave out to keep the stored one.
    #[serde(default)]
    pub mdblist_api_key: Option<String>,
    /// Remove the stored key.
    #[serde(default)]
    pub clear_mdblist_key: bool,
    #[serde(default)]
    pub daily_budget: Option<u64>,
    #[serde(default)]
    pub display_sources: Option<Vec<String>>,
}

/// The result of checking the key.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RatingsTest {
    /// MDBList's daily limit for the key, when it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily_limit: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct RatingsService {
    db: Db,
    jobs: Option<JobQueue>,
}

impl RatingsService {
    pub fn new(db: Db, jobs: Option<JobQueue>) -> Self {
        Self { db, jobs }
    }

    fn settings(&self) -> SettingsRepo {
        SettingsRepo::new(self.db.clone())
    }

    async fn stored(&self, key: &str) -> Result<Option<String>> {
        Ok(self.settings().get(key).await?.filter(|v| !v.is_empty()))
    }

    async fn budget(&self) -> Result<u64> {
        Ok(self.stored(KEY_BUDGET).await?.and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_BUDGET))
    }

    async fn used_today(&self) -> Result<u64> {
        let today = today();
        Ok(self
            .stored(KEY_USED)
            .await?
            .and_then(|v| {
                let (day, count) = v.split_once(':')?;
                (day == today).then(|| count.parse().ok()).flatten()
            })
            .unwrap_or(0))
    }

    /// The sources the title page shows, in order.
    pub async fn display_sources(&self) -> Result<Vec<String>> {
        Ok(self
            .stored(KEY_DISPLAY)
            .await?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_else(|| DEFAULT_DISPLAY.iter().map(|s| (*s).to_string()).collect()))
    }

    /// An item's ratings in the order (and selection) the admin chose; NFO ratings with their
    /// own names come last.
    pub async fn for_display(&self, ratings: Vec<ItemRating>) -> Result<Vec<ItemRating>> {
        let order = self.display_sources().await?;
        let mut shown: Vec<ItemRating> = order
            .iter()
            .filter_map(|source| ratings.iter().find(|r| &r.source == source).cloned())
            .collect();
        shown.extend(ratings.into_iter().filter(|r| r.source.starts_with("nfo:")));
        Ok(shown)
    }

    pub async fn get_settings(&self, actor: &Actor) -> Result<RatingsSettings> {
        actor.require_admin()?;
        Ok(RatingsSettings {
            has_mdblist_key: self.stored(KEY_API).await?.is_some(),
            daily_budget: self.budget().await?,
            used_today: self.used_today().await?,
            paused_until: self
                .stored(KEY_PAUSED)
                .await?
                .and_then(|v| v.parse().ok())
                .filter(|t| *t > now_ms()),
            last_error: self.stored(KEY_ERROR).await?,
            display_sources: self.display_sources().await?,
        })
    }

    pub async fn update_settings(
        &self,
        actor: &Actor,
        update: UpdateRatingsSettings,
    ) -> Result<RatingsSettings> {
        actor.require_admin()?;
        let repo = self.settings();
        if let Some(sources) = &update.display_sources {
            if sources.len() > KNOWN_SOURCES.len()
                || sources.iter().any(|s| !KNOWN_SOURCES.contains(&s.as_str()))
            {
                return Err(Error::Validation(format!(
                    "Rating sources must be among: {}",
                    KNOWN_SOURCES.join(", ")
                )));
            }
            let mut unique: Vec<&String> = Vec::new();
            for s in sources {
                if !unique.contains(&s) {
                    unique.push(s);
                }
            }
            repo.set(KEY_DISPLAY, &serde_json::to_string(&unique).map_err(Error::internal)?)
                .await?;
        }
        if let Some(budget) = update.daily_budget {
            if !(1..=100_000).contains(&budget) {
                return Err(Error::Validation("The daily budget is 1–100,000 requests".into()));
            }
            repo.set(KEY_BUDGET, &budget.to_string()).await?;
        }
        if update.clear_mdblist_key {
            for key in [KEY_API, KEY_PAUSED, KEY_ERROR] {
                repo.delete(key).await?;
            }
        } else if let Some(key) =
            update.mdblist_api_key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty())
        {
            MdbListClient::new(&key, None)?;
            repo.set(KEY_API, &key).await?;
            for key in [KEY_PAUSED, KEY_ERROR] {
                repo.delete(key).await?;
            }
            self.queue(Priority::Normal).await?;
        }
        self.get_settings(actor).await
    }

    async fn client(&self) -> Result<Option<MdbListClient>> {
        let Some(key) = self.stored(KEY_API).await? else { return Ok(None) };
        // A test server's address can be set in the settings table; there is no API for it.
        let base = self.stored(KEY_BASE_URL).await?;
        MdbListClient::new(&key, base.as_deref()).map(Some)
    }

    pub async fn test(&self, actor: &Actor) -> Result<RatingsTest> {
        actor.require_admin()?;
        let client = self
            .client()
            .await?
            .ok_or_else(|| Error::Validation("Add an MDBList API key first".into()))?;
        Ok(RatingsTest { daily_limit: client.test().await? })
    }

    /// Queues a ratings run when a key is stored.
    pub async fn queue(&self, priority: Priority) -> Result<()> {
        if let Some(jobs) = &self.jobs
            && self.stored(KEY_API).await?.is_some()
        {
            jobs.enqueue(kinds::METADATA_RATINGS, &serde_json::json!({}), priority).await?;
        }
        Ok(())
    }

    /// Fetches ratings for due titles within today's budget. Returns how many titles MDBList
    /// answered for.
    pub async fn run(&self) -> Result<usize> {
        let Some(client) = self.client().await? else { return Ok(0) };
        let repo = self.settings();
        if self
            .stored(KEY_PAUSED)
            .await?
            .and_then(|v| v.parse::<i64>().ok())
            .is_some_and(|until| until > now_ms())
        {
            return Ok(0);
        }
        let mut left = self.budget().await?.saturating_sub(self.used_today().await?);
        let mut done = 0;
        while left > 0 {
            let limit = i64::try_from(left.min(4 * BATCH as u64)).unwrap_or(i64::MAX);
            let due = metadata::ratings_due(&self.db, PROVIDER, now_ms(), limit).await?;
            if due.is_empty() {
                break;
            }
            for (kind, by, group) in groups(&due) {
                if left == 0 {
                    break;
                }
                let group: Vec<&RatingTarget> =
                    group.into_iter().take(usize::try_from(left).unwrap_or(BATCH)).collect();
                let ids: Vec<String> = group
                    .iter()
                    .filter_map(|t| match by {
                        MdbIdKind::Imdb => t.imdb_id.clone(),
                        MdbIdKind::Tmdb => t.tmdb_id.map(|i| i.to_string()),
                    })
                    .collect();
                // MDBList may count each title in a batch as a request.
                let cost = ids.len() as u64;
                let answer = match client.batch(kind, by, &ids).await {
                    Ok(answer) => answer,
                    Err(Error::RateLimited { retry_after_secs }) => {
                        let until =
                            now_ms() + i64::try_from(retry_after_secs).unwrap_or(3600) * 1000;
                        repo.set(KEY_PAUSED, &until.to_string()).await?;
                        repo.set(KEY_ERROR, "MDBList's daily limit is used up").await?;
                        tracing::info!(target: "mbl::ratings", retry_after_secs, "MDBList limit reached");
                        return Ok(done);
                    }
                    Err(error) => {
                        repo.set(KEY_ERROR, &error.to_string()).await?;
                        return Err(error);
                    }
                };
                left = left.saturating_sub(cost);
                self.add_used(cost).await?;
                done += self.store(&group, by, answer.titles).await?;
                if answer.remaining == Some(0) {
                    return Ok(done);
                }
            }
        }
        repo.delete(KEY_ERROR).await?;
        tracing::info!(target: "mbl::ratings", titles = done, "MDBList ratings fetched");
        Ok(done)
    }

    async fn add_used(&self, cost: u64) -> Result<()> {
        let used = self.used_today().await? + cost;
        self.settings().set(KEY_USED, &format!("{}:{used}", today())).await
    }

    async fn store(
        &self,
        group: &[&RatingTarget],
        by: MdbIdKind,
        titles: Vec<mbl_metadata::mdblist::MdbTitle>,
    ) -> Result<usize> {
        let now = now_ms();
        let mut found = 0;
        let mut tx = self.db.write.begin().await?;
        for target in group {
            let title = titles.iter().find(|t| match by {
                MdbIdKind::Imdb => t.imdb.is_some() && t.imdb == target.imdb_id,
                MdbIdKind::Tmdb => t.tmdb.is_some() && t.tmdb == target.tmdb_id,
            });
            if let Some(title) = title {
                found += 1;
                let ratings: Vec<ItemRating> = title
                    .ratings
                    .iter()
                    .map(|r| ItemRating {
                        source: r.source.clone(),
                        value: r.value,
                        max: r.max,
                        votes: r.votes,
                        url: r.url.clone(),
                        provider: PROVIDER.into(),
                    })
                    .collect();
                metadata::replace_ratings(&mut tx, target.id, PROVIDER, &ratings, now).await?;
            }
            // Checked also when MDBList does not know the title, so it is asked again later.
            metadata::mark_rating_checked(&mut tx, target.id, PROVIDER, now).await?;
        }
        tx.commit().await?;
        Ok(found)
    }
}

/// Due titles grouped for batch requests: by kind, by IMDb id when there is one, else TMDB.
fn groups(due: &[RatingTarget]) -> Vec<(MdbKind, MdbIdKind, Vec<&RatingTarget>)> {
    let mut out: Vec<(MdbKind, MdbIdKind, Vec<&RatingTarget>)> = Vec::new();
    for target in due {
        let kind = if target.kind == MediaKind::Show { MdbKind::Show } else { MdbKind::Movie };
        let by = if target.imdb_id.is_some() { MdbIdKind::Imdb } else { MdbIdKind::Tmdb };
        match out.iter_mut().find(|(k, b, g)| *k == kind && *b == by && g.len() < BATCH) {
            Some((_, _, group)) => group.push(target),
            None => out.push((kind, by, vec![target])),
        }
    }
    out
}

fn today() -> String {
    let days = now_ms().div_euclid(86_400_000);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `metadata.ratings` job: fetches due ratings within the daily budget.
pub struct RatingsJobHandler {
    pub ratings: RatingsService,
}

#[async_trait]
impl JobHandler for RatingsJobHandler {
    fn kind(&self) -> &'static str {
        kinds::METADATA_RATINGS
    }

    async fn run(&self, _ctx: JobCtx, _payload: serde_json::Value) -> Result<()> {
        self.ratings.run().await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mbl_core::ItemId;

    #[test]
    fn today_is_a_utc_date() {
        let t = today();
        assert_eq!(t.len(), 10);
        assert_eq!(&t[4..5], "-");
        assert!(t.starts_with("20"));
    }

    #[test]
    fn titles_are_grouped_by_kind_and_id() {
        let target = |id, kind, imdb: Option<&str>, tmdb| RatingTarget {
            id: ItemId(id),
            kind,
            imdb_id: imdb.map(str::to_string),
            tmdb_id: tmdb,
        };
        let due = [
            target(1, MediaKind::Movie, Some("tt1"), Some(5)),
            target(2, MediaKind::Show, None, Some(6)),
            target(3, MediaKind::Movie, None, Some(7)),
            target(4, MediaKind::Movie, Some("tt2"), None),
        ];
        let g = groups(&due);
        let shape: Vec<(MdbKind, MdbIdKind, usize)> =
            g.iter().map(|(k, b, items)| (*k, *b, items.len())).collect();
        assert_eq!(
            shape,
            [
                (MdbKind::Movie, MdbIdKind::Imdb, 2),
                (MdbKind::Show, MdbIdKind::Tmdb, 1),
                (MdbKind::Movie, MdbIdKind::Tmdb, 1)
            ]
        );
    }
}
