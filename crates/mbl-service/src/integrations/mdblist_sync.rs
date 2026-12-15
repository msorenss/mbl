//! Each user's ratings and watch history sent to their own MDBList account, and scrobbling.
//!
//! A user pastes their MDBList API key (mdblist.com → Preferences; a secret, never returned).
//! MBL sends new and changed ratings, removes ratings removed in MBL, adds watched films and
//! episodes and removes unwatched ones, using MDBList's sync API (in beta at MDBList), which
//! takes the same requests as Trakt's. Nothing is read back: MBL stays the source. While a
//! title plays it is scrobbled, as with Trakt.
use std::collections::HashMap;
use std::time::Duration;

use mbl_core::{Actor, Error, ItemId, Result, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::rating_sync::{self as repo, MdbListAccount};
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::trakt::{self as trakt_repo, LocalRating, LocalWatched};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::trakt::{ScrobbleAction, history_entry, scrobble_body, trakt_entry};

const KEY_BASE_URL: &str = "mdblist_base_url";
const DEFAULT_BASE_URL: &str = "https://api.mdblist.com";

/// One user's MDBList connection.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MdbListAccountStatus {
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Watched films and episodes are sent too (not only ratings).
    pub sync_history: bool,
    /// Films and episodes are scrobbled while they play.
    pub scrobble: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// Connect (with `apiKey`) or change what is sent; leave a field out to keep it.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateMdbListAccount {
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub sync_history: Option<bool>,
    #[serde(default)]
    pub scrobble: Option<bool>,
}

/// What one MDBList sync sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MdbListSyncReport {
    pub ratings_sent: usize,
    pub ratings_removed: usize,
    pub watched_sent: usize,
    pub unwatched_sent: usize,
}

#[derive(Debug, Clone)]
pub struct MdbListSyncService {
    db: Db,
    http: reqwest::Client,
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 128 && key.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl MdbListSyncService {
    pub fn new(db: Db) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { db, http }
    }

    async fn base(&self) -> Result<String> {
        Ok(SettingsRepo::new(self.db.clone())
            .get(KEY_BASE_URL)
            .await?
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.into())
            .trim_end_matches('/')
            .to_owned())
    }

    async fn request(&self, key: &str, path: &str, body: Option<Value>) -> Result<(u16, Value)> {
        let url = format!("{}{path}", self.base().await?);
        let req = match body {
            Some(body) => self.http.post(url).json(&body),
            None => self.http.get(url),
        };
        let res = req.query(&[("apikey", key)]).send().await.map_err(|e| {
            // The key is in the address; never show it.
            Error::External(format!("MDBList did not answer: {}", e.without_url()))
        })?;
        let status = res.status().as_u16();
        let body = res.json().await.unwrap_or(Value::Null);
        match status {
            401 | 403 => Err(Error::External("MDBList refused the API key".into())),
            429 => Err(Error::External("MDBList's daily limit for this key is used up".into())),
            _ => Ok((status, body)),
        }
    }

    fn allowed(actor: &Actor) -> Result<()> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    pub async fn status(&self, actor: &Actor) -> Result<MdbListAccountStatus> {
        let account = repo::mdblist_account(&self.db, actor.user_id).await?;
        Ok(MdbListAccountStatus {
            connected: account.is_some(),
            username: account.as_ref().and_then(|a| a.username.clone()),
            sync_history: account.as_ref().is_some_and(|a| a.sync_history),
            scrobble: account.as_ref().is_some_and(|a| a.scrobble),
            last_sync_at: account.as_ref().and_then(|a| a.last_sync_at),
            last_error: account.as_ref().and_then(|a| a.last_error.clone()),
        })
    }

    /// Connects with an API key (checked with MDBList first) or changes what is sent.
    pub async fn update(
        &self,
        actor: &Actor,
        update: UpdateMdbListAccount,
    ) -> Result<MdbListAccountStatus> {
        Self::allowed(actor)?;
        let existing = repo::mdblist_account(&self.db, actor.user_id).await?;
        let mut account = match (update.api_key.as_deref().map(str::trim), existing) {
            (Some(key), existing) => {
                if !valid_key(key) {
                    return Err(Error::Validation(
                        "An MDBList API key has only letters and digits".into(),
                    ));
                }
                let (status, me) = self.request(key, "/user", None).await?;
                if status != 200 {
                    return Err(Error::External(format!("MDBList answered HTTP {status}")));
                }
                let changed = existing.as_ref().is_none_or(|e| e.api_key != key);
                if changed {
                    // Another account: what was sent to the old one says nothing about it.
                    repo::delete_mdblist_account(&self.db, actor.user_id).await?;
                }
                MdbListAccount {
                    user_id: actor.user_id,
                    api_key: key.to_owned(),
                    username: me["username"].as_str().map(str::to_owned),
                    sync_history: existing.as_ref().is_none_or(|e| e.sync_history),
                    scrobble: existing.as_ref().is_none_or(|e| e.scrobble),
                    connected_at: existing.as_ref().map_or(now_ms(), |e| e.connected_at),
                    last_sync_at: existing
                        .as_ref()
                        .filter(|_| !changed)
                        .and_then(|e| e.last_sync_at),
                    last_error: None,
                }
            }
            (None, Some(existing)) => existing,
            (None, None) => {
                return Err(Error::Validation("Paste your MDBList API key first".into()));
            }
        };
        if let Some(history) = update.sync_history {
            account.sync_history = history;
        }
        if let Some(scrobble) = update.scrobble {
            account.scrobble = scrobble;
        }
        repo::save_mdblist_account(&self.db, &account).await?;
        self.status(actor).await
    }

    pub async fn disconnect(&self, actor: &Actor) -> Result<()> {
        repo::delete_mdblist_account(&self.db, actor.user_id).await
    }

    pub async fn sync_mine(&self, actor: &Actor) -> Result<MdbListSyncReport> {
        Self::allowed(actor)?;
        let account = repo::mdblist_account(&self.db, actor.user_id)
            .await?
            .ok_or_else(|| Error::Validation("Connect MDBList first".into()))?;
        self.sync_account(account).await
    }

    /// Sends every account's changes (hourly); errors are kept per account.
    pub async fn sync_all(&self) -> Result<()> {
        for account in repo::mdblist_accounts(&self.db).await? {
            let user = account.user_id;
            if let Err(error) = self.sync_account(account).await {
                tracing::info!(user_id = %user, error = %error, "MDBList sync failed");
            }
        }
        Ok(())
    }

    async fn sync_account(&self, account: MdbListAccount) -> Result<MdbListSyncReport> {
        let user = account.user_id;
        let result = self.sync_with(&account).await;
        if let Some(mut stored) = repo::mdblist_account(&self.db, user).await? {
            match &result {
                Ok(_) => {
                    stored.last_sync_at = Some(now_ms());
                    stored.last_error = None;
                }
                Err(error) => stored.last_error = Some(error.to_string()),
            }
            repo::save_mdblist_account(&self.db, &stored).await?;
        }
        result
    }

    /// Posts `entries` (Trakt-shaped `movies`/`shows` objects) to `path` in batches of 200.
    async fn post_all(
        &self,
        key: &str,
        path: &str,
        entries: &[(&'static str, Value)],
    ) -> Result<()> {
        for chunk in entries.chunks(200) {
            let mut body = json!({ "movies": [], "shows": [] });
            for (kind, entry) in chunk {
                if let Some(array) = body[*kind].as_array_mut() {
                    array.push(entry.clone());
                }
            }
            let (status, _) = self.request(key, path, Some(body)).await?;
            if !(200..300).contains(&status) {
                return Err(Error::External(format!("MDBList answered HTTP {status}")));
            }
        }
        Ok(())
    }

    async fn sync_with(&self, account: &MdbListAccount) -> Result<MdbListSyncReport> {
        let user = account.user_id;
        let key = &account.api_key;
        let mut report = MdbListSyncReport::default();

        // Ratings: new or changed ones, and ones removed in MBL.
        let local: Vec<LocalRating> = trakt_repo::local_ratings(&self.db, user).await?;
        let sent = repo::mdblist_sent(&self.db, user, "rating").await?;
        let changed: Vec<&LocalRating> =
            local.iter().filter(|r| sent.get(&r.item_id) != Some(&r.rating)).collect();
        let kept: HashMap<ItemId, &LocalRating> = local.iter().map(|r| (r.item_id, r)).collect();
        let mut gone: Vec<(ItemId, LocalRating)> = Vec::new();
        for item in sent.keys().filter(|i| !kept.contains_key(i)) {
            if let Some((title, _)) = trakt_repo::title_ref(&self.db, *item).await? {
                gone.push((*item, LocalRating { item_id: *item, rating: 0, rated_at: 0, title }));
            }
        }
        if !changed.is_empty() {
            let entries: Vec<_> = changed.iter().map(|r| trakt_entry(r)).collect();
            self.post_all(key, "/sync/ratings", &entries).await?;
            for r in &changed {
                repo::mark_mdblist_sent(&self.db, user, "rating", r.item_id, Some(r.rating))
                    .await?;
            }
            report.ratings_sent = changed.len();
        }
        if !gone.is_empty() {
            let entries: Vec<_> = gone.iter().map(|(_, r)| trakt_entry(r)).collect();
            self.post_all(key, "/sync/ratings/remove", &entries).await?;
            for (item, _) in &gone {
                repo::mark_mdblist_sent(&self.db, user, "rating", *item, None).await?;
            }
            report.ratings_removed = gone.len();
        }
        // Ratings of titles that left the library are forgotten too.
        for item in sent.keys().filter(|i| !kept.contains_key(i)) {
            repo::mark_mdblist_sent(&self.db, user, "rating", *item, None).await?;
        }

        if account.sync_history {
            let watched: Vec<LocalWatched> = trakt_repo::local_watched(&self.db, user).await?;
            let sent = repo::mdblist_sent(&self.db, user, "watched").await?;
            let new: Vec<&LocalWatched> =
                watched.iter().filter(|w| !sent.contains_key(&w.item_id)).collect();
            let still: HashMap<ItemId, ()> = watched.iter().map(|w| (w.item_id, ())).collect();
            let mut unwatched: Vec<LocalWatched> = Vec::new();
            for item in sent.keys().filter(|i| !still.contains_key(i)) {
                if let Some((title, _)) = trakt_repo::title_ref(&self.db, *item).await? {
                    unwatched.push(LocalWatched { item_id: *item, watched_at: 0, title });
                }
            }
            if !new.is_empty() {
                let entries: Vec<_> = new.iter().filter_map(|w| history_entry(w)).collect();
                self.post_all(key, "/sync/watched", &entries).await?;
                for w in &new {
                    repo::mark_mdblist_sent(
                        &self.db,
                        user,
                        "watched",
                        w.item_id,
                        Some(w.watched_at),
                    )
                    .await?;
                }
                report.watched_sent = new.len();
            }
            if !unwatched.is_empty() {
                let entries: Vec<_> = unwatched.iter().filter_map(history_entry).collect();
                self.post_all(key, "/sync/watched/remove", &entries).await?;
                report.unwatched_sent = unwatched.len();
            }
            for item in sent.keys().filter(|i| !still.contains_key(i)) {
                repo::mark_mdblist_sent(&self.db, user, "watched", *item, None).await?;
            }
        }
        tracing::info!(user_id = %user, ratings_sent = report.ratings_sent,
            ratings_removed = report.ratings_removed, watched_sent = report.watched_sent,
            unwatched_sent = report.unwatched_sent, "MDBList synced");
        Ok(report)
    }

    /// Scrobbles to MDBList like [`crate::trakt::TraktService::scrobble`].
    pub async fn scrobble(
        &self,
        user: UserId,
        item: ItemId,
        action: ScrobbleAction,
        position_ms: u64,
        duration_ms: u64,
    ) -> Result<()> {
        let Some(account) = repo::mdblist_account(&self.db, user).await? else { return Ok(()) };
        if !account.scrobble {
            return Ok(());
        }
        let Some((title, length)) = trakt_repo::title_ref(&self.db, item).await? else {
            return Ok(());
        };
        let duration =
            if duration_ms > 0 { duration_ms as f64 } else { length.unwrap_or(0) as f64 };
        if duration <= 0.0 {
            return Ok(());
        }
        let progress = (position_ms as f64 / duration * 100.0).clamp(0.0, 100.0);
        let Some(body) = scrobble_body(&title, progress) else { return Ok(()) };
        let (status, _) = self.request(&account.api_key, action.path(), Some(body)).await?;
        match status {
            200..=299 | 409 | 404 => Ok(()),
            other => Err(Error::External(format!("MDBList answered HTTP {other}"))),
        }
    }
}
