//! Trakt sync of each user's own ratings, watch history and progress, and scrobbling.
//!
//! An administrator registers an app on trakt.tv and enters its client id and secret; each
//! user then connects their own Trakt account with a device code (`trakt.tv/activate`). A sync
//! compares films, shows and episodes both ways: the newer rating wins, a rating removed in
//! MBL is removed on Trakt, and titles MBL does not have are left alone. Seasons stay in MBL.
//!
//! Watched films and episodes sync both ways too: a title watched on one side becomes watched
//! on the other, and a title unwatched on one side after both had it is unwatched on the other.
//! Unfinished titles on Trakt give MBL a place to resume from. While a user plays a film or an
//! episode, MBL scrobbles it (start, pause, stop), so Trakt shows it as watching and records it.
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use mbl_core::{Actor, Error, ItemId, Result, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::trakt::{
    self as repo, DeviceCode, LocalRating, LocalWatched, TraktAccount, TraktRef,
};
use mbl_db::repo::watch::{self as watch_repo, SyncedWatchState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

const KEY_CLIENT_ID: &str = "trakt_client_id";
const KEY_CLIENT_SECRET: &str = "trakt_client_secret";
/// A test server's address; there is no API for it.
const KEY_BASE_URL: &str = "trakt_base_url";
const DEFAULT_BASE_URL: &str = "https://api.trakt.tv";
const REDIRECT: &str = "urn:ietf:wg:oauth:2.0:oob";

/// Trakt app settings as shown to an admin; the secret is never returned.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TraktSettings {
    pub client_id: String,
    pub has_client_secret: bool,
}

#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTraktSettings {
    #[serde(default)]
    pub client_id: Option<String>,
    /// New secret; leave out to keep the stored one.
    #[serde(default)]
    pub client_secret: Option<String>,
    /// Remove the app; connected accounts stop syncing.
    #[serde(default)]
    pub clear: bool,
}

/// A device sign-in in progress: open `verificationUrl` and enter `userCode`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TraktPending {
    pub user_code: String,
    pub verification_url: String,
    pub expires_at: i64,
    /// How often to ask whether the sign-in is done (seconds).
    pub interval: i64,
}

/// One user's Trakt connection.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TraktStatus {
    /// An administrator set up Trakt.
    pub available: bool,
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<TraktPending>,
    /// Watched titles and progress sync too (not only ratings).
    pub sync_history: bool,
    /// Films and episodes are scrobbled while they play.
    pub scrobble: bool,
}

/// What a connected account syncs besides ratings; leave a field out to keep it.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TraktOptions {
    #[serde(default)]
    pub sync_history: Option<bool>,
    #[serde(default)]
    pub scrobble: Option<bool>,
}

/// A scrobble step: playback started or resumed, paused, or ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrobbleAction {
    Start,
    Pause,
    Stop,
}

impl ScrobbleAction {
    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Start => "/scrobble/start",
            Self::Pause => "/scrobble/pause",
            Self::Stop => "/scrobble/stop",
        }
    }
}

/// What one sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TraktSyncReport {
    /// Ratings taken from Trakt.
    pub received: usize,
    /// Ratings sent to Trakt.
    pub sent: usize,
    /// Ratings removed on Trakt.
    pub removed: usize,
    /// Titles marked watched in MBL because Trakt had them.
    #[serde(default)]
    pub watched_received: usize,
    /// Titles added to the Trakt history.
    #[serde(default)]
    pub watched_sent: usize,
    /// Titles unwatched in MBL because they were unwatched on Trakt.
    #[serde(default)]
    pub unwatched_here: usize,
    /// Titles removed from the Trakt history because they were unwatched in MBL.
    #[serde(default)]
    pub unwatched_there: usize,
    /// Places to resume from taken from Trakt.
    #[serde(default)]
    pub progress_received: usize,
}

#[derive(Debug, Clone)]
struct App {
    base: String,
    client_id: String,
    client_secret: String,
}

#[derive(Debug, Clone)]
pub struct TraktService {
    db: Db,
    http: reqwest::Client,
}

pub(crate) fn iso(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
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
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// `2014-09-01T09:10:11.000Z` → milliseconds; `None` when it does not parse.
pub(crate) fn parse_iso(raw: &str) -> Option<i64> {
    let (date, time) = raw.trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let mut t = time.split(':');
    let (h, min) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let s: f64 = t.next()?.parse().ok()?;
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + h * 3600 + min * 60) * 1000 + (s * 1000.0) as i64)
}

pub(crate) fn ids(tmdb: &Option<i64>, imdb: &Option<String>) -> Value {
    let mut ids = serde_json::Map::new();
    if let Some(t) = tmdb {
        ids.insert("tmdb".into(), json!(t));
    }
    if let Some(i) = imdb {
        ids.insert("imdb".into(), json!(i));
    }
    Value::Object(ids)
}

/// The Trakt history entry for a watched film or episode (`movies` or `shows`).
pub(crate) fn history_entry(w: &LocalWatched) -> Option<(&'static str, Value)> {
    let at = (w.watched_at > 0).then(|| iso(w.watched_at));
    let mut when = serde_json::Map::new();
    if let Some(at) = at {
        when.insert("watched_at".into(), json!(at));
    }
    match &w.title {
        TraktRef::Movie { tmdb, imdb } => {
            let mut entry = when;
            entry.insert("ids".into(), ids(tmdb, imdb));
            Some(("movies", Value::Object(entry)))
        }
        TraktRef::Episode { show_tmdb, season, number } => {
            let mut episode = when;
            episode.insert("number".into(), json!(number));
            Some((
                "shows",
                json!({
                    "ids": { "tmdb": show_tmdb },
                    "seasons": [{ "number": season, "episodes": [Value::Object(episode)] }]
                }),
            ))
        }
        TraktRef::Show { .. } => None,
    }
}

/// The scrobble body for a film or an episode at `progress` percent.
pub(crate) fn scrobble_body(title: &TraktRef, progress: f64) -> Option<Value> {
    let progress = (progress * 100.0).round() / 100.0;
    match title {
        TraktRef::Movie { tmdb, imdb } => {
            Some(json!({ "movie": { "ids": ids(tmdb, imdb) }, "progress": progress }))
        }
        TraktRef::Episode { show_tmdb, season, number } => Some(json!({
            "show": { "ids": { "tmdb": show_tmdb } },
            "episode": { "season": season, "number": number },
            "progress": progress
        })),
        TraktRef::Show { .. } => None,
    }
}

/// A row of `/sync/watched/movies` or `/sync/playback/{kind}` as a title.
fn row_title(row: &Value) -> Option<TraktRef> {
    if row["movie"].is_object() {
        let (tmdb, imdb) = (
            row["movie"]["ids"]["tmdb"].as_i64(),
            row["movie"]["ids"]["imdb"].as_str().map(str::to_owned),
        );
        return (tmdb.is_some() || imdb.is_some()).then_some(TraktRef::Movie { tmdb, imdb });
    }
    Some(TraktRef::Episode {
        show_tmdb: row["show"]["ids"]["tmdb"].as_i64()?,
        season: row["episode"]["season"].as_i64()?,
        number: row["episode"]["number"].as_i64()?,
    })
}

/// The Trakt request object for a title, with its rating when it has one.
pub(crate) fn trakt_entry(r: &LocalRating) -> (&'static str, Value) {
    let rated = (r.rating > 0).then(|| json!({ "rating": r.rating, "rated_at": iso(r.rated_at) }));
    let with = |mut v: Value| {
        if let (Some(obj), Some(Value::Object(add))) = (v.as_object_mut(), rated.clone()) {
            obj.extend(add);
        }
        v
    };
    match &r.title {
        TraktRef::Movie { tmdb, imdb } => ("movies", with(json!({ "ids": ids(tmdb, imdb) }))),
        TraktRef::Show { tmdb, imdb } => ("shows", with(json!({ "ids": ids(tmdb, imdb) }))),
        TraktRef::Episode { show_tmdb, season, number } => (
            "shows",
            json!({
                "ids": { "tmdb": show_tmdb },
                "seasons": [{ "number": season, "episodes": [with(json!({ "number": number }))] }]
            }),
        ),
    }
}

/// A Trakt rating row as `(title, rating, rated_at)`.
fn remote_rating(kind: &str, row: &Value) -> Option<(TraktRef, i64, i64)> {
    let rating = row["rating"].as_i64().filter(|r| (1..=10).contains(r))?;
    let at = row["rated_at"].as_str().and_then(parse_iso).unwrap_or(0);
    let ids = |v: &Value| (v["ids"]["tmdb"].as_i64(), v["ids"]["imdb"].as_str().map(str::to_owned));
    let title = match kind {
        "movies" => {
            let (tmdb, imdb) = ids(&row["movie"]);
            TraktRef::Movie { tmdb, imdb }
        }
        "shows" => {
            let (tmdb, imdb) = ids(&row["show"]);
            TraktRef::Show { tmdb, imdb }
        }
        _ => TraktRef::Episode {
            show_tmdb: row["show"]["ids"]["tmdb"].as_i64()?,
            season: row["episode"]["season"].as_i64()?,
            number: row["episode"]["number"].as_i64()?,
        },
    };
    Some((title, rating, at))
}

impl TraktService {
    pub fn new(db: Db) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { db, http }
    }

    fn settings(&self) -> SettingsRepo {
        SettingsRepo::new(self.db.clone())
    }

    async fn stored(&self, key: &str) -> Result<Option<String>> {
        Ok(self.settings().get(key).await?.filter(|v| !v.is_empty()))
    }

    async fn app(&self) -> Result<Option<App>> {
        let (Some(client_id), Some(client_secret)) =
            (self.stored(KEY_CLIENT_ID).await?, self.stored(KEY_CLIENT_SECRET).await?)
        else {
            return Ok(None);
        };
        let base = self.stored(KEY_BASE_URL).await?.unwrap_or_else(|| DEFAULT_BASE_URL.into());
        Ok(Some(App { base: base.trim_end_matches('/').into(), client_id, client_secret }))
    }

    async fn require_app(&self) -> Result<App> {
        self.app().await?.ok_or_else(|| {
            Error::Validation("An administrator sets up Trakt under Server settings first".into())
        })
    }

    pub async fn get_settings(&self, actor: &Actor) -> Result<TraktSettings> {
        actor.require_admin()?;
        Ok(TraktSettings {
            client_id: self.stored(KEY_CLIENT_ID).await?.unwrap_or_default(),
            has_client_secret: self.stored(KEY_CLIENT_SECRET).await?.is_some(),
        })
    }

    pub async fn update_settings(
        &self,
        actor: &Actor,
        update: UpdateTraktSettings,
    ) -> Result<TraktSettings> {
        actor.require_admin()?;
        let repo = self.settings();
        if update.clear {
            repo.delete(KEY_CLIENT_ID).await?;
            repo.delete(KEY_CLIENT_SECRET).await?;
            return self.get_settings(actor).await;
        }
        let valid = |v: &str| {
            !v.is_empty() && v.len() <= 128 && v.bytes().all(|b| b.is_ascii_alphanumeric())
        };
        if let Some(id) = update.client_id.map(|v| v.trim().to_owned()) {
            if !valid(&id) {
                return Err(Error::Validation("The Trakt client ID has letters and digits".into()));
            }
            repo.set(KEY_CLIENT_ID, &id).await?;
        }
        if let Some(secret) =
            update.client_secret.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
        {
            if !valid(&secret) {
                return Err(Error::Validation(
                    "The Trakt client secret has letters and digits".into(),
                ));
            }
            repo.set(KEY_CLIENT_SECRET, &secret).await?;
        }
        self.get_settings(actor).await
    }

    fn allowed(actor: &Actor) -> Result<()> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        Ok(())
    }

    pub async fn status(&self, actor: &Actor) -> Result<TraktStatus> {
        let available = self.app().await?.is_some() && !actor.is_managed;
        let account = repo::account_for(&self.db, actor.user_id).await?;
        let options = repo::options(&self.db, actor.user_id).await?;
        let pending = repo::device_code(&self.db, actor.user_id)
            .await?
            .filter(|c| c.expires_at > now_ms())
            .map(|c| TraktPending {
                user_code: c.user_code,
                verification_url: c.verification_url,
                expires_at: c.expires_at,
                interval: c.interval_secs,
            });
        Ok(TraktStatus {
            available,
            connected: account.is_some(),
            username: account.as_ref().and_then(|a| a.username.clone()),
            last_sync_at: account.as_ref().and_then(|a| a.last_sync_at),
            last_error: account.as_ref().and_then(|a| a.last_error.clone()),
            pending,
            sync_history: account.is_some() && options.0,
            scrobble: account.is_some() && options.1,
        })
    }

    /// Chooses whether watch history and scrobbling are synced for the caller's account.
    pub async fn set_options(&self, actor: &Actor, options: TraktOptions) -> Result<TraktStatus> {
        Self::allowed(actor)?;
        if repo::account_for(&self.db, actor.user_id).await?.is_none() {
            return Err(Error::Validation("Connect a Trakt account first".into()));
        }
        let (history, scrobble) = repo::options(&self.db, actor.user_id).await?;
        repo::set_options(
            &self.db,
            actor.user_id,
            options.sync_history.unwrap_or(history),
            options.scrobble.unwrap_or(scrobble),
        )
        .await?;
        self.status(actor).await
    }

    async fn post(
        &self,
        app: &App,
        path: &str,
        body: Value,
        token: Option<&str>,
    ) -> Result<(u16, Value)> {
        let mut req = self
            .http
            .post(format!("{}{path}", app.base))
            .header("trakt-api-version", "2")
            .header("trakt-api-key", &app.client_id)
            .json(&body);
        if let Some(token) = token {
            req = req.bearer_auth(token);
        }
        let res =
            req.send().await.map_err(|e| Error::External(format!("Trakt did not answer: {e}")))?;
        let status = res.status().as_u16();
        let body = res.json().await.unwrap_or(Value::Null);
        Ok((status, body))
    }

    async fn get(&self, app: &App, path: &str, token: &str) -> Result<Value> {
        let res = self
            .http
            .get(format!("{}{path}", app.base))
            .header("trakt-api-version", "2")
            .header("trakt-api-key", &app.client_id)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| Error::External(format!("Trakt did not answer: {e}")))?;
        match res.status().as_u16() {
            200 => res
                .json()
                .await
                .map_err(|e| Error::External(format!("Trakt sent an unreadable answer: {e}"))),
            401 => {
                Err(Error::External("Trakt refused the sign-in; connect the account again".into()))
            }
            423 => {
                Err(Error::External("The Trakt account is locked; see trakt.tv settings".into()))
            }
            429 => Err(Error::RateLimited { retry_after_secs: 60 }),
            status => Err(Error::External(format!("Trakt answered HTTP {status}"))),
        }
    }

    /// Starts connecting the caller's Trakt account: returns the code to enter on trakt.tv.
    pub async fn start_connect(&self, actor: &Actor) -> Result<TraktPending> {
        Self::allowed(actor)?;
        let app = self.require_app().await?;
        let (status, body) = self
            .post(&app, "/oauth/device/code", json!({ "client_id": app.client_id }), None)
            .await?;
        if status != 200 {
            return Err(Error::External(format!("Trakt answered HTTP {status} for a device code")));
        }
        let now = now_ms();
        let code = DeviceCode {
            device_code: body["device_code"].as_str().unwrap_or_default().to_owned(),
            user_code: body["user_code"].as_str().unwrap_or_default().to_owned(),
            verification_url: body["verification_url"]
                .as_str()
                .filter(|u| u.starts_with("https://"))
                .unwrap_or("https://trakt.tv/activate")
                .to_owned(),
            expires_at: now + body["expires_in"].as_i64().unwrap_or(600).clamp(60, 1800) * 1000,
            interval_secs: body["interval"].as_i64().unwrap_or(5).clamp(1, 60),
            next_poll_at: now,
        };
        if code.device_code.is_empty() || code.user_code.is_empty() {
            return Err(Error::External("Trakt sent no device code".into()));
        }
        repo::save_device_code(&self.db, actor.user_id, &code).await?;
        Ok(TraktPending {
            user_code: code.user_code,
            verification_url: code.verification_url,
            expires_at: code.expires_at,
            interval: code.interval_secs,
        })
    }

    /// Asks Trakt once whether the sign-in is done (at most at Trakt's interval).
    pub async fn poll_connect(&self, actor: &Actor) -> Result<TraktStatus> {
        Self::allowed(actor)?;
        let app = self.require_app().await?;
        let Some(mut code) = repo::device_code(&self.db, actor.user_id).await? else {
            return self.status(actor).await;
        };
        let now = now_ms();
        if code.expires_at <= now {
            repo::delete_device_code(&self.db, actor.user_id).await?;
            return Err(Error::Validation("The code expired; connect again".into()));
        }
        if code.next_poll_at > now {
            return self.status(actor).await;
        }
        let (status, body) = self
            .post(
                &app,
                "/oauth/device/token",
                json!({
                    "code": code.device_code,
                    "client_id": app.client_id,
                    "client_secret": app.client_secret
                }),
                None,
            )
            .await?;
        match status {
            200 => {
                let mut account = Self::account_from_token(actor.user_id, &body, now, None)?;
                account.username = self.username(&app, &account.access_token).await;
                // A new account: what an earlier one had watched says nothing about it.
                repo::set_synced_watched(&self.db, actor.user_id, &[]).await?;
                repo::save_account(&self.db, &account).await?;
                repo::delete_device_code(&self.db, actor.user_id).await?;
                tracing::info!(user_id = %actor.user_id, "Trakt account connected");
                return self.status(actor).await;
            }
            400 => {}
            429 => code.interval_secs = (code.interval_secs + 5).min(60),
            404 | 409 | 410 | 418 => {
                repo::delete_device_code(&self.db, actor.user_id).await?;
                let why = match status {
                    418 => "The sign-in was declined on Trakt",
                    409 => "The code was already used; connect again",
                    _ => "The code expired; connect again",
                };
                return Err(Error::Validation(why.into()));
            }
            other => return Err(Error::External(format!("Trakt answered HTTP {other}"))),
        }
        code.next_poll_at = now + code.interval_secs * 1000;
        repo::save_device_code(&self.db, actor.user_id, &code).await?;
        self.status(actor).await
    }

    fn account_from_token(
        user: UserId,
        body: &Value,
        now: i64,
        old: Option<&TraktAccount>,
    ) -> Result<TraktAccount> {
        let access = body["access_token"].as_str().filter(|t| !t.is_empty());
        let refresh = body["refresh_token"].as_str().filter(|t| !t.is_empty());
        let (Some(access), Some(refresh)) = (access, refresh) else {
            return Err(Error::External("Trakt sent no token".into()));
        };
        let lifetime = body["expires_in"].as_i64().unwrap_or(7 * 86_400).max(3600);
        Ok(TraktAccount {
            user_id: user,
            access_token: access.into(),
            refresh_token: refresh.into(),
            expires_at: now + lifetime * 1000,
            username: old.and_then(|a| a.username.clone()),
            connected_at: old.map_or(now, |a| a.connected_at),
            last_sync_at: old.and_then(|a| a.last_sync_at),
            last_error: None,
        })
    }

    async fn username(&self, app: &App, token: &str) -> Option<String> {
        let me = self.get(app, "/users/settings", token).await.ok()?;
        me["user"]["username"].as_str().map(str::to_owned)
    }

    /// A current access token, renewed a day before it runs out.
    async fn fresh(&self, app: &App, account: TraktAccount) -> Result<TraktAccount> {
        let now = now_ms();
        if account.expires_at - now > 86_400_000 {
            return Ok(account);
        }
        let (status, body) = self
            .post(
                app,
                "/oauth/token",
                json!({
                    "refresh_token": account.refresh_token,
                    "client_id": app.client_id,
                    "client_secret": app.client_secret,
                    "redirect_uri": REDIRECT,
                    "grant_type": "refresh_token",
                }),
                None,
            )
            .await?;
        if status != 200 {
            return Err(Error::External(
                "Trakt refused to renew the sign-in; connect again".into(),
            ));
        }
        let renewed = Self::account_from_token(account.user_id, &body, now, Some(&account))?;
        repo::save_account(&self.db, &renewed).await?;
        Ok(renewed)
    }

    /// Disconnects the caller's Trakt account (and revokes the token on Trakt).
    pub async fn disconnect(&self, actor: &Actor) -> Result<()> {
        if let (Some(app), Some(account)) =
            (self.app().await?, repo::account_for(&self.db, actor.user_id).await?)
        {
            let _ = self
                .post(
                    &app,
                    "/oauth/revoke",
                    json!({
                        "token": account.access_token,
                        "client_id": app.client_id,
                        "client_secret": app.client_secret
                    }),
                    None,
                )
                .await;
        }
        repo::delete_account(&self.db, actor.user_id).await?;
        tracing::info!(user_id = %actor.user_id, "Trakt account disconnected");
        Ok(())
    }

    /// Syncs the caller's ratings now.
    pub async fn sync_mine(&self, actor: &Actor) -> Result<TraktSyncReport> {
        Self::allowed(actor)?;
        let app = self.require_app().await?;
        let account = repo::account_for(&self.db, actor.user_id)
            .await?
            .ok_or_else(|| Error::Validation("Connect a Trakt account first".into()))?;
        self.sync_account(&app, account).await
    }

    /// Syncs every connected account (hourly); errors are kept per account.
    pub async fn sync_all(&self) -> Result<()> {
        let Some(app) = self.app().await? else { return Ok(()) };
        for account in repo::all_accounts(&self.db).await? {
            let user = account.user_id;
            if let Err(error) = self.sync_account(&app, account).await {
                tracing::info!(user_id = %user, error = %error, "Trakt sync failed");
            }
        }
        Ok(())
    }

    async fn sync_account(&self, app: &App, account: TraktAccount) -> Result<TraktSyncReport> {
        let user = account.user_id;
        let result = async {
            let account = self.fresh(app, account).await?;
            self.sync_with(app, &account).await
        }
        .await;
        let Some(mut stored) = repo::account_for(&self.db, user).await? else {
            return result;
        };
        match &result {
            Ok(_) => {
                stored.last_sync_at = Some(now_ms());
                stored.last_error = None;
            }
            Err(error) => stored.last_error = Some(error.to_string()),
        }
        repo::save_account(&self.db, &stored).await?;
        result
    }

    async fn sync_with(&self, app: &App, account: &TraktAccount) -> Result<TraktSyncReport> {
        let user = account.user_id;
        let token = &account.access_token;
        // Trakt's ratings of titles MBL has: item → (rating, rated_at).
        let mut remote: HashMap<ItemId, (i64, i64)> = HashMap::new();
        for kind in ["movies", "shows", "episodes"] {
            let rows = self.get(app, &format!("/sync/ratings/{kind}"), token).await?;
            for row in rows.as_array().into_iter().flatten() {
                let Some((title, rating, at)) = remote_rating(kind, row) else { continue };
                if let Some(item) = repo::find_title(&self.db, &title).await? {
                    remote.insert(item, (rating, at));
                }
            }
        }
        let local: HashMap<ItemId, LocalRating> = repo::local_ratings(&self.db, user)
            .await?
            .into_iter()
            .map(|r| (r.item_id, r))
            .collect();
        let removals: HashMap<ItemId, LocalRating> = repo::local_removals(&self.db, user)
            .await?
            .into_iter()
            .map(|r| (r.item_id, r))
            .collect();

        let mut report = TraktSyncReport::default();
        let mut add: Vec<LocalRating> = Vec::new();
        let mut remove: Vec<LocalRating> = Vec::new();
        for (item, (rating, at)) in &remote {
            match (local.get(item), removals.get(item)) {
                (Some(mine), _) if mine.rating == *rating => {}
                (Some(mine), _) if mine.rated_at >= *at => add.push(mine.clone()),
                (None, Some(gone)) if gone.rated_at >= *at => remove.push(gone.clone()),
                _ => {
                    repo::store_remote_rating(&self.db, user, *item, Some(*rating), *at).await?;
                    report.received += 1;
                }
            }
        }
        for (item, mine) in &local {
            if !remote.contains_key(item) {
                add.push(mine.clone());
            }
        }
        // Removals of titles Trakt has no rating for are done.
        let settled: Vec<ItemId> =
            removals.keys().filter(|i| !remote.contains_key(i)).copied().collect();
        repo::clear_removals(&self.db, user, &settled).await?;

        for (path, list, removing) in
            [("/sync/ratings", &add, false), ("/sync/ratings/remove", &remove, true)]
        {
            if list.is_empty() {
                continue;
            }
            let mut body = json!({ "movies": [], "shows": [] });
            for r in list {
                let (key, entry) = trakt_entry(r);
                if let Some(array) = body[key].as_array_mut() {
                    array.push(entry);
                }
            }
            self.send(app, path, body, token).await?;
            if removing {
                report.removed += list.len();
                let items: Vec<ItemId> = list.iter().map(|r| r.item_id).collect();
                repo::clear_removals(&self.db, user, &items).await?;
            } else {
                report.sent += list.len();
            }
        }
        if repo::options(&self.db, user).await?.0 {
            self.sync_history(app, account, &mut report).await?;
        }
        tracing::info!(
            user_id = %user,
            received = report.received,
            sent = report.sent,
            removed = report.removed,
            watched_received = report.watched_received,
            watched_sent = report.watched_sent,
            unwatched_here = report.unwatched_here,
            unwatched_there = report.unwatched_there,
            progress_received = report.progress_received,
            "Trakt synced"
        );
        Ok(report)
    }

    /// A write to Trakt (one a second, as Trakt asks).
    async fn send(&self, app: &App, path: &str, body: Value, token: &str) -> Result<()> {
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let (status, _) = self.post(app, path, body, Some(token)).await?;
        match status {
            200 | 201 => Ok(()),
            420 => Err(Error::External(
                "The Trakt account reached its limit (Trakt VIP raises it)".into(),
            )),
            429 => Err(Error::RateLimited { retry_after_secs: 60 }),
            other => Err(Error::External(format!("Trakt answered HTTP {other}"))),
        }
    }

    /// Sends watched titles in batches of 200 to `path` (`/sync/history` or its `/remove`).
    async fn send_history(
        &self,
        app: &App,
        path: &str,
        list: &[LocalWatched],
        token: &str,
    ) -> Result<()> {
        for chunk in list.chunks(200) {
            let mut body = json!({ "movies": [], "shows": [] });
            for w in chunk {
                if let Some((key, entry)) = history_entry(w)
                    && let Some(array) = body[key].as_array_mut()
                {
                    array.push(entry);
                }
            }
            self.send(app, path, body, token).await?;
        }
        Ok(())
    }

    /// Watched films and episodes both ways, then places to resume from Trakt.
    async fn sync_history(
        &self,
        app: &App,
        account: &TraktAccount,
        report: &mut TraktSyncReport,
    ) -> Result<()> {
        let user = account.user_id;
        let token = &account.access_token;
        // Trakt's watched titles MBL has: item → last watched.
        let mut remote: HashMap<ItemId, i64> = HashMap::new();
        let at = |v: &Value| v["last_watched_at"].as_str().and_then(parse_iso).unwrap_or(0);
        let movies = self.get(app, "/sync/watched/movies", token).await?;
        for row in movies.as_array().into_iter().flatten() {
            if let Some(title) = row_title(row)
                && let Some(item) = repo::find_title(&self.db, &title).await?
            {
                remote.insert(item, at(row));
            }
        }
        let shows = self.get(app, "/sync/watched/shows", token).await?;
        for row in shows.as_array().into_iter().flatten() {
            let Some(show_tmdb) = row["show"]["ids"]["tmdb"].as_i64() else { continue };
            for season in row["seasons"].as_array().into_iter().flatten() {
                let Some(season_no) = season["number"].as_i64() else { continue };
                for episode in season["episodes"].as_array().into_iter().flatten() {
                    let Some(number) = episode["number"].as_i64() else { continue };
                    let title = TraktRef::Episode { show_tmdb, season: season_no, number };
                    if let Some(item) = repo::find_title(&self.db, &title).await? {
                        remote.insert(item, at(episode));
                    }
                }
            }
        }

        let local: HashMap<ItemId, LocalWatched> = repo::local_watched(&self.db, user)
            .await?
            .into_iter()
            .map(|w| (w.item_id, w))
            .collect();
        let synced: HashSet<ItemId> =
            repo::synced_watched(&self.db, user).await?.into_iter().collect();
        // An empty list from Trakt where both sides had many titles is more likely a fault
        // than the user unwatching everything; nothing is unwatched in MBL then.
        let trust_remote_absence = !(remote.is_empty() && synced.len() > 20);

        let mut both: Vec<ItemId> = Vec::new();
        let mut send: Vec<LocalWatched> = Vec::new();
        let mut unsend: Vec<LocalWatched> = Vec::new();
        for (item, mine) in &local {
            if remote.contains_key(item) {
                both.push(*item);
            } else if synced.contains(item) && trust_remote_absence {
                watch_repo::set_unwatched_batch(&self.db, user, &[*item]).await?;
                report.unwatched_here += 1;
            } else if synced.contains(item) {
                both.push(*item);
            } else {
                send.push(mine.clone());
            }
        }
        for (item, watched_at) in &remote {
            if local.contains_key(item) {
                continue;
            }
            if synced.contains(item) {
                if let Some((title, _)) = repo::title_ref(&self.db, *item).await? {
                    unsend.push(LocalWatched { item_id: *item, watched_at: 0, title });
                }
            } else {
                let when = if *watched_at > 0 { *watched_at } else { now_ms() };
                watch_repo::set_watched_batch(&self.db, user, &[*item], when).await?;
                report.watched_received += 1;
                both.push(*item);
            }
        }
        if !send.is_empty() {
            self.send_history(app, "/sync/history", &send, token).await?;
            report.watched_sent += send.len();
            both.extend(send.iter().map(|w| w.item_id));
        }
        if !unsend.is_empty() {
            self.send_history(app, "/sync/history/remove", &unsend, token).await?;
            report.unwatched_there += unsend.len();
        }
        repo::set_synced_watched(&self.db, user, &both).await?;

        // Unfinished titles on Trakt: resume there in MBL when Trakt's pause is newer.
        for kind in ["movies", "episodes"] {
            let rows = self.get(app, &format!("/sync/playback/{kind}"), token).await?;
            for row in rows.as_array().into_iter().flatten() {
                let Some(title) = row_title(row) else { continue };
                let Some(item) = repo::find_title(&self.db, &title).await? else { continue };
                if local.contains_key(&item) || remote.contains_key(&item) {
                    continue;
                }
                let Some((_, Some(duration))) = repo::title_ref(&self.db, item).await? else {
                    continue;
                };
                let progress = row["progress"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0);
                let offset = (duration as f64 * progress / 100.0) as i64;
                let paused_at = row["paused_at"].as_str().and_then(parse_iso).unwrap_or(0);
                if offset < 60_000 || paused_at <= 0 {
                    continue;
                }
                let state = SyncedWatchState::Resume { offset_ms: offset };
                if watch_repo::sync_progress_if_newer(&self.db, user, item, state, paused_at)
                    .await?
                {
                    report.progress_received += 1;
                }
            }
        }
        Ok(())
    }

    /// Tells Trakt that `user` started, paused or ended a film or episode. Does nothing for
    /// users without a Trakt account or with scrobbling off, and for titles Trakt cannot know.
    pub async fn scrobble(
        &self,
        user: UserId,
        item: ItemId,
        action: ScrobbleAction,
        position_ms: u64,
        duration_ms: u64,
    ) -> Result<()> {
        let Some(app) = self.app().await? else { return Ok(()) };
        let Some(account) = repo::account_for(&self.db, user).await? else { return Ok(()) };
        if !repo::options(&self.db, user).await?.1 {
            return Ok(());
        }
        let Some((title, length)) = repo::title_ref(&self.db, item).await? else {
            return Ok(());
        };
        let duration =
            if duration_ms > 0 { duration_ms as f64 } else { length.unwrap_or(0) as f64 };
        if duration <= 0.0 {
            return Ok(());
        }
        let progress = (position_ms as f64 / duration * 100.0).clamp(0.0, 100.0);
        let Some(body) = scrobble_body(&title, progress) else { return Ok(()) };
        let account = self.fresh(&app, account).await?;
        let (status, _) = self.post(&app, action.path(), body, Some(&account.access_token)).await?;
        match status {
            // 409: Trakt already recorded this title a moment ago.
            200 | 201 | 409 => Ok(()),
            404 => Ok(()),
            429 => Err(Error::RateLimited { retry_after_secs: 60 }),
            other => Err(Error::External(format!("Trakt answered HTTP {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(parse_iso("2014-09-01T09:10:11.000Z"), Some(1_409_562_611_000));
        assert_eq!(iso(1_409_562_611_000), "2014-09-01T09:10:11.000Z");
        assert_eq!(parse_iso("nonsense"), None);
    }

    #[test]
    fn episodes_are_sent_under_their_show() {
        let r = LocalRating {
            item_id: ItemId(1),
            rating: 8,
            rated_at: 0,
            title: TraktRef::Episode { show_tmdb: 1396, season: 2, number: 3 },
        };
        let (key, entry) = trakt_entry(&r);
        assert_eq!(key, "shows");
        assert_eq!(entry["ids"]["tmdb"], 1396);
        assert_eq!(entry["seasons"][0]["episodes"][0]["number"], 3);
        assert_eq!(entry["seasons"][0]["episodes"][0]["rating"], 8);
        let movie = LocalRating {
            item_id: ItemId(2),
            rating: 0,
            rated_at: 0,
            title: TraktRef::Movie { tmdb: Some(949), imdb: Some("tt0113277".into()) },
        };
        let (key, entry) = trakt_entry(&movie);
        assert_eq!((key, entry["ids"]["imdb"].as_str()), ("movies", Some("tt0113277")));
        assert!(entry.get("rating").is_none(), "removals carry no rating");
    }
}
