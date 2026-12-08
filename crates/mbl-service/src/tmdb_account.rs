//! Personal ratings with each user's own TMDB account, both ways.
//!
//! A user connects by approving a request token on themoviedb.org; MBL then keeps a TMDB
//! session for that user (a secret, never returned). A sync compares films, shows and episodes
//! that have TMDB ids. TMDB keeps no time for a rating, so MBL remembers the rating both sides
//! had after the last sync: the side whose rating differs from it changed it, and that change
//! wins. Uses the server's TMDB API key (Server settings).
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use mbl_core::{Actor, Error, ItemId, Result, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::items as items_repo;
use mbl_db::repo::rating_sync::{self as repo, TmdbAccount};
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::trakt::{self as trakt_repo, TraktRef};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

const DEFAULT_BASE_URL: &str = "https://api.themoviedb.org/3";
const APPROVE_URL: &str = "https://www.themoviedb.org/authenticate/";
/// At most this many pages (20 titles each) are read per list.
const MAX_PAGES: i64 = 100;

/// One user's TMDB connection.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TmdbAccountStatus {
    /// The server has a TMDB API key.
    pub available: bool,
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// While connecting: open this page on themoviedb.org and approve, then finish.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approve_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// What one TMDB sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RatingSyncReport {
    /// Ratings taken from the other side (or removed here because they were removed there).
    pub received: usize,
    /// Ratings sent.
    pub sent: usize,
    /// Ratings removed on the other side.
    pub removed: usize,
}

#[derive(Debug, Clone)]
pub struct TmdbAccountService {
    db: Db,
    http: reqwest::Client,
}

/// The TMDB path of a title's rating.
fn rating_path(title: &TraktRef) -> Option<String> {
    match title {
        TraktRef::Movie { tmdb: Some(id), .. } => Some(format!("/movie/{id}/rating")),
        TraktRef::Show { tmdb: Some(id), .. } => Some(format!("/tv/{id}/rating")),
        TraktRef::Episode { show_tmdb, season, number } => {
            Some(format!("/tv/{show_tmdb}/season/{season}/episode/{number}/rating"))
        }
        _ => None,
    }
}

/// A TMDB rating (0.5–10) as MBL's 1–10.
fn from_tmdb(value: f64) -> Option<i64> {
    (value > 0.0).then(|| (value.round() as i64).clamp(1, 10))
}

impl TmdbAccountService {
    pub fn new(db: Db) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { db, http }
    }

    async fn key(&self) -> Result<Option<(String, String)>> {
        let settings = SettingsRepo::new(self.db.clone());
        let key = settings.get("tmdb_api_key").await?.unwrap_or_default().trim().to_owned();
        if key.is_empty() {
            return Ok(None);
        }
        let base = settings
            .get("tmdb_base_url")
            .await?
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.into());
        Ok(Some((key, base.trim_end_matches('/').to_owned())))
    }

    async fn require_key(&self) -> Result<(String, String)> {
        self.key().await?.ok_or_else(|| {
            Error::Validation(
                "An administrator adds a TMDB API key under Server settings first".into(),
            )
        })
    }

    /// One TMDB call; `session` is added for the user's own data.
    async fn call(
        &self,
        method: Method,
        path: &str,
        session: Option<&str>,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<(u16, Value)> {
        let (key, base) = self.require_key().await?;
        let mut params: Vec<(&str, String)> = query.to_vec();
        // v4 read access tokens are JWTs; v3 keys are 32 hex characters.
        let bearer = key.len() > 40;
        if !bearer {
            params.push(("api_key", key.clone()));
        }
        if let Some(session) = session {
            params.push(("session_id", session.to_owned()));
        }
        let mut req = self.http.request(method, format!("{base}{path}")).query(&params);
        if bearer {
            req = req.bearer_auth(&key);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let res = req
            .send()
            .await
            .map_err(|e| Error::External(format!("TMDB did not answer: {}", e.without_url())))?;
        let status = res.status().as_u16();
        let body = res.json().await.unwrap_or(Value::Null);
        match status {
            401 => Err(Error::External(
                "TMDB refused the sign-in; connect the TMDB account again".into(),
            )),
            429 => Err(Error::RateLimited { retry_after_secs: 10 }),
            _ => Ok((status, body)),
        }
    }

    fn allowed(actor: &Actor) -> Result<()> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    pub async fn status(&self, actor: &Actor) -> Result<TmdbAccountStatus> {
        let available = self.key().await?.is_some() && !actor.is_managed;
        let account = repo::tmdb_account(&self.db, actor.user_id).await?;
        let connected = account.as_ref().is_some_and(|a| a.session_id.is_some());
        let approve_url = account
            .as_ref()
            .filter(|a| a.session_id.is_none())
            .filter(|a| a.request_expires_at.unwrap_or(0) > now_ms())
            .and_then(|a| a.request_token.as_ref())
            .map(|t| format!("{APPROVE_URL}{t}"));
        Ok(TmdbAccountStatus {
            available,
            connected,
            username: account.as_ref().and_then(|a| a.username.clone()),
            approve_url,
            last_sync_at: account.as_ref().and_then(|a| a.last_sync_at),
            last_error: account.as_ref().and_then(|a| a.last_error.clone()),
        })
    }

    /// Starts connecting: returns the themoviedb.org page where the user approves MBL.
    pub async fn start_connect(&self, actor: &Actor) -> Result<TmdbAccountStatus> {
        Self::allowed(actor)?;
        let (status, body) =
            self.call(Method::GET, "/authentication/token/new", None, &[], None).await?;
        let token = body["request_token"].as_str().filter(|t| {
            !t.is_empty() && t.len() <= 128 && t.bytes().all(|b| b.is_ascii_alphanumeric())
        });
        let Some(token) = token.filter(|_| status == 200) else {
            return Err(Error::External(format!("TMDB gave no request token (HTTP {status})")));
        };
        let mut account = repo::tmdb_account(&self.db, actor.user_id)
            .await?
            .unwrap_or_else(|| TmdbAccount::new(actor.user_id));
        if account.session_id.is_some() {
            return Err(Error::Conflict("A TMDB account is already connected".into()));
        }
        account.request_token = Some(token.to_owned());
        // TMDB's tokens last an hour.
        account.request_expires_at = Some(now_ms() + 55 * 60_000);
        account.last_error = None;
        repo::save_tmdb_account(&self.db, &account).await?;
        self.status(actor).await
    }

    /// Finishes connecting after the user approved MBL on themoviedb.org.
    pub async fn finish_connect(&self, actor: &Actor) -> Result<TmdbAccountStatus> {
        Self::allowed(actor)?;
        let mut account = repo::tmdb_account(&self.db, actor.user_id)
            .await?
            .filter(|a| a.session_id.is_none())
            .ok_or_else(|| Error::Validation("Start connecting a TMDB account first".into()))?;
        let token = account
            .request_token
            .clone()
            .filter(|_| account.request_expires_at.unwrap_or(0) > now_ms())
            .ok_or_else(|| Error::Validation("The approval expired; connect again".into()))?;
        let (status, body) = self
            .call(
                Method::POST,
                "/authentication/session/new",
                None,
                &[],
                Some(json!({ "request_token": token })),
            )
            .await?;
        let Some(session) = body["session_id"].as_str().filter(|_| status == 200) else {
            return Err(Error::Validation(
                "TMDB has not approved MBL yet; approve it on themoviedb.org and try again".into(),
            ));
        };
        let (_, me) = self.call(Method::GET, "/account", Some(session), &[], None).await?;
        let Some(id) = me["id"].as_i64() else {
            return Err(Error::External("TMDB did not say which account this is".into()));
        };
        account.session_id = Some(session.to_owned());
        account.account_id = Some(id);
        account.username = me["username"].as_str().map(str::to_owned);
        account.request_token = None;
        account.request_expires_at = None;
        account.connected_at = Some(now_ms());
        repo::save_tmdb_account(&self.db, &account).await?;
        repo::set_tmdb_synced(&self.db, actor.user_id, &HashMap::new()).await?;
        tracing::info!(user_id = %actor.user_id, "TMDB account connected");
        self.status(actor).await
    }

    /// Disconnects the caller's TMDB account (and ends the session on TMDB).
    pub async fn disconnect(&self, actor: &Actor) -> Result<()> {
        if let Some(session) =
            repo::tmdb_account(&self.db, actor.user_id).await?.and_then(|a| a.session_id)
        {
            let _ = self
                .call(
                    Method::DELETE,
                    "/authentication/session",
                    None,
                    &[],
                    Some(json!({ "session_id": session })),
                )
                .await;
        }
        repo::delete_tmdb_account(&self.db, actor.user_id).await
    }

    pub async fn sync_mine(&self, actor: &Actor) -> Result<RatingSyncReport> {
        Self::allowed(actor)?;
        let account = repo::tmdb_account(&self.db, actor.user_id)
            .await?
            .filter(|a| a.session_id.is_some())
            .ok_or_else(|| Error::Validation("Connect a TMDB account first".into()))?;
        self.sync_account(account).await
    }

    /// Syncs every connected account (hourly); errors are kept per account.
    pub async fn sync_all(&self) -> Result<()> {
        if self.key().await?.is_none() {
            return Ok(());
        }
        for account in repo::tmdb_connected(&self.db).await? {
            let user = account.user_id;
            if let Err(error) = self.sync_account(account).await {
                tracing::info!(user_id = %user, error = %error, "TMDB rating sync failed");
            }
        }
        Ok(())
    }

    async fn sync_account(&self, account: TmdbAccount) -> Result<RatingSyncReport> {
        let user = account.user_id;
        let result = self.sync_with(&account).await;
        if let Some(mut stored) = repo::tmdb_account(&self.db, user).await? {
            match &result {
                Ok(_) => {
                    stored.last_sync_at = Some(now_ms());
                    stored.last_error = None;
                }
                Err(error) => stored.last_error = Some(error.to_string()),
            }
            repo::save_tmdb_account(&self.db, &stored).await?;
        }
        result
    }

    /// One rated list (`movies`, `tv`, `tv/episodes`), every page.
    async fn rated(&self, account_id: i64, session: &str, list: &str) -> Result<Vec<Value>> {
        let mut rows = Vec::new();
        let mut page = 1;
        loop {
            let (status, body) = self
                .call(
                    Method::GET,
                    &format!("/account/{account_id}/rated/{list}"),
                    Some(session),
                    &[("page", page.to_string())],
                    None,
                )
                .await?;
            if status != 200 {
                return Err(Error::External(format!("TMDB answered HTTP {status}")));
            }
            rows.extend(body["results"].as_array().cloned().unwrap_or_default());
            let total = body["total_pages"].as_i64().unwrap_or(1);
            if page >= total.min(MAX_PAGES) {
                return Ok(rows);
            }
            page += 1;
        }
    }

    async fn sync_with(&self, account: &TmdbAccount) -> Result<RatingSyncReport> {
        let user = account.user_id;
        let (Some(session), Some(account_id)) = (account.session_id.as_deref(), account.account_id)
        else {
            return Err(Error::Validation("Connect a TMDB account first".into()));
        };
        // TMDB's ratings of titles MBL has.
        let mut remote: HashMap<ItemId, i64> = HashMap::new();
        for list in ["movies", "tv", "tv/episodes"] {
            for row in self.rated(account_id, session, list).await? {
                let Some(rating) = row["rating"].as_f64().and_then(from_tmdb) else { continue };
                let title = match list {
                    "movies" => TraktRef::Movie { tmdb: row["id"].as_i64(), imdb: None },
                    "tv" => TraktRef::Show { tmdb: row["id"].as_i64(), imdb: None },
                    _ => {
                        let (Some(show), Some(season), Some(number)) = (
                            row["show_id"].as_i64(),
                            row["season_number"].as_i64(),
                            row["episode_number"].as_i64(),
                        ) else {
                            continue;
                        };
                        TraktRef::Episode { show_tmdb: show, season, number }
                    }
                };
                if let Some(item) = trakt_repo::find_title(&self.db, &title).await? {
                    remote.insert(item, rating);
                }
            }
        }
        let local: HashMap<ItemId, (i64, TraktRef)> = trakt_repo::local_ratings(&self.db, user)
            .await?
            .into_iter()
            .map(|r| (r.item_id, (r.rating, r.title)))
            .collect();
        let synced = repo::tmdb_synced(&self.db, user).await?;
        let items: HashSet<ItemId> = local.keys().chain(remote.keys()).copied().collect();

        let mut report = RatingSyncReport::default();
        let mut now_synced: HashMap<ItemId, i64> = HashMap::new();
        for item in items {
            let mine = local.get(&item).map(|l| l.0);
            let theirs = remote.get(&item).copied();
            let before = synced.get(&item).copied();
            if mine == theirs {
                if let Some(r) = mine {
                    now_synced.insert(item, r);
                }
            } else if mine != before {
                // Changed in MBL: send it (or remove it on TMDB).
                let title = match local.get(&item) {
                    Some((_, title)) => Some(title.clone()),
                    None => trakt_repo::title_ref(&self.db, item).await?.map(|(t, _)| t),
                };
                let Some(path) = title.as_ref().and_then(rating_path) else { continue };
                tokio::time::sleep(Duration::from_millis(250)).await;
                let (status, _) = match mine {
                    Some(r) => {
                        self.call(
                            Method::POST,
                            &path,
                            Some(session),
                            &[],
                            Some(json!({ "value": r })),
                        )
                        .await?
                    }
                    None => self.call(Method::DELETE, &path, Some(session), &[], None).await?,
                };
                if !(200..300).contains(&status) {
                    tracing::info!(user_id = %user, item_id = %item, status,
                        "TMDB refused a rating change");
                    continue;
                }
                match mine {
                    Some(r) => {
                        report.sent += 1;
                        now_synced.insert(item, r);
                    }
                    None => report.removed += 1,
                }
            } else {
                // Changed on TMDB: take it (a removal is recorded, so Trakt follows).
                items_repo::set_my_rating(&self.db, user, item, theirs, now_ms()).await?;
                report.received += 1;
                if let Some(r) = theirs {
                    now_synced.insert(item, r);
                }
            }
        }
        repo::set_tmdb_synced(&self.db, user, &now_synced).await?;
        tracing::info!(user_id = %user, received = report.received, sent = report.sent,
            removed = report.removed, "TMDB ratings synced");
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmdb_ratings_round_to_whole_points() {
        assert_eq!(from_tmdb(7.5), Some(8));
        assert_eq!(from_tmdb(0.5), Some(1));
        assert_eq!(from_tmdb(10.0), Some(10));
        assert_eq!(from_tmdb(0.0), None);
        assert_eq!(
            rating_path(&TraktRef::Episode { show_tmdb: 1396, season: 2, number: 3 }).as_deref(),
            Some("/tv/1396/season/2/episode/3/rating")
        );
        assert_eq!(rating_path(&TraktRef::Movie { tmdb: None, imdb: Some("tt1".into()) }), None);
    }
}
