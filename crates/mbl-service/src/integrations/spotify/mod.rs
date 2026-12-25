//! A person's own Spotify playlists as a source for MBL's own lists, and a remote for what they
//! play on Spotify (docs/plans/spotify.md).
//!
//! An administrator enters the client ID of an app registered with Spotify; each person then
//! connects their own account (Authorization Code with PKCE, so there is no client secret).
//! MBL reads the names of the songs in a playlist, finds them among its own music and in the
//! karaoke song book, and makes a playlist or a karaoke list of what it has. The remote is in
//! `player`.
//!
//! What Spotify's terms ask for shapes this: only the sign-in is stored, and it is deleted when
//! the person disconnects. Playlists and songs stay in memory for a few minutes. MBL gets no
//! sound from Spotify, does not show lyrics or run karaoke over it, looks nothing up elsewhere
//! with its data, and gives none of it to the assistant or to MCP.

pub(crate) mod matching;
mod player;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mbl_core::{Actor, Error, ItemId, Result, UserId, time::now_ms};
use mbl_db::Db;
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::spotify::{self as repo, SpotifyAccount};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::collections::PlaylistService;
use crate::karaoke_lists::{KaraokeListService, KaraokeSongRef};
use crate::song_book::SongBookService;
use matching::{Shelf, Wanted};
pub use player::{
    SpotifyCommand, SpotifyControls, SpotifyDevice, SpotifyNowPlaying, SpotifyPlayerState,
    SpotifyPlayerToken,
};
use reqwest::Method;

const KEY_CLIENT_ID: &str = "spotify_client_id";
const KEY_BROWSER_PLAYER: &str = "spotify_browser_player";
/// Test servers' addresses; there is no API for them.
const KEY_ACCOUNTS_URL: &str = "spotify_accounts_url";
const KEY_API_URL: &str = "spotify_api_url";
const ACCOUNTS_URL: &str = "https://accounts.spotify.com";
const API_URL: &str = "https://api.spotify.com/v1";

/// Where Spotify sends the browser back; registered in the Spotify app.
pub const CALLBACK_PATH: &str = "/api/v1/spotify/callback";
/// Ties a sign-in to the browser that started it.
pub const STATE_COOKIE: &str = "mbl_spotify";
const SCOPE_PLAY_HERE: &str = "streaming";
/// What Spotify's own player in the browser asks for besides `SCOPES`.
const BROWSER_SCOPES: &str = "streaming user-read-email user-read-private";
const SCOPE_CONTROL: &str = "user-modify-playback-state";
const SCOPES: &str = "playlist-read-private playlist-read-collaborative user-library-read \
     user-read-playback-state user-modify-playback-state";

/// The id of the person's saved songs among their playlists.
const SAVED: &str = "saved";
const PENDING_TTL_MS: i64 = 10 * 60_000;
const MAX_PENDING: usize = 100;
/// Spotify's sign-in ends this long after the person approved it, renewed or not.
const SIGN_IN_LASTS_MS: i64 = 180 * 86_400_000;
/// How long a playlist's songs stay in memory.
const READ_TTL_MS: i64 = 5 * 60_000;
const MAX_READ: usize = 32;
const MAX_PLAYLISTS: usize = 1000;
const MAX_SONGS: usize = 2000;
const MAX_BODY: usize = 8 * 1024 * 1024;
/// A wait Spotify asks for that is worth taking at once.
const SHORT_WAIT_SECS: u64 = 5;
const MAX_NAME: usize = 80;

/// The server's Spotify app, for administrators.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifySettings {
    pub client_id: String,
    /// The address to register as redirect URI in the Spotify app.
    pub redirect_uri: String,
    /// Spotify accepts the address: https, or 127.0.0.1 with a port.
    pub address_ok: bool,
    /// People may play in the browser with Spotify's own player, whose script then runs in MBL's
    /// page. Off until an administrator turns it on.
    pub browser_player: bool,
}

#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSpotifySettings {
    /// The app's client ID; empty removes it. A change disconnects everyone.
    pub client_id: String,
    /// Let people play in the browser; left out, it stays as it is.
    #[serde(default)]
    pub browser_player: Option<bool>,
}

/// One person's Spotify connection.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyStatus {
    /// An administrator entered a Spotify app, and this profile may use it.
    pub available: bool,
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// When Spotify ends the sign-in and it has to be made again (ms).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<i64>,
    /// The person let MBL see and control what Spotify plays; if not, they connect again.
    pub can_control: bool,
    /// The administrator lets people play in the browser.
    pub browser_player: bool,
    /// The person approved it too; if not, they connect again.
    pub can_play_here: bool,
    pub redirect_uri: String,
    pub address_ok: bool,
}

/// Where to send the browser to approve the connection.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartedSpotify {
    pub url: String,
    #[serde(skip)]
    pub state: String,
}

/// One of the person's playlists, or their saved songs (`id` is `saved`).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyPlaylist {
    pub id: String,
    /// Empty for the saved songs.
    pub name: String,
    pub songs: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// The playlist on Spotify.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Its cover, on Spotify's servers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// The song in MBL's own music.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyTrackMatch {
    pub item_id: i64,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// The same recording as far as can be told; otherwise another version (live, longer).
    pub same: bool,
}

/// The song in MBL's karaoke song book: a track or a video.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyKaraokeMatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    pub title: String,
    /// It has notes and gives points; otherwise only timed lyrics.
    pub notes: bool,
    pub same: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifySong {
    pub title: String,
    pub artists: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// The song on Spotify.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<SpotifyTrackMatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub karaoke: Option<SpotifyKaraokeMatch>,
}

/// A playlist's songs and which of them MBL has.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyPlaylistDetail {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub songs: Vec<SpotifySong>,
    /// Songs in the playlist on Spotify; more than `songs` when it is longer than MBL reads.
    pub total: i64,
    /// MBL is still looking through the music folders for karaoke files.
    pub sweeping: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SpotifyImportTarget {
    Playlist,
    KaraokeList,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportSpotifyPlaylist {
    pub target: SpotifyImportTarget,
    pub name: String,
    /// Take another version (live, longer) when MBL does not have the same recording.
    #[serde(default)]
    pub other_versions: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyImported {
    pub target: SpotifyImportTarget,
    /// The new playlist or karaoke list.
    pub id: i64,
    pub name: String,
    pub added: usize,
    /// Songs of the playlist that are not in the new list.
    pub left_out: usize,
}

/// How a sign-in ended; the reason is a key the web app explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotifyOutcome {
    Connected,
    Failed(&'static str),
}

struct Pending {
    user: UserId,
    client_id: String,
    verifier: String,
    redirect_uri: String,
    scopes: String,
    created: i64,
}

#[derive(Debug, Clone)]
struct ReadSong {
    title: String,
    artists: Vec<String>,
    album: Option<String>,
    duration_ms: Option<i64>,
    url: Option<String>,
}

#[derive(Debug)]
struct ReadPlaylist {
    name: String,
    url: Option<String>,
    songs: Vec<ReadSong>,
    total: i64,
}

/// The read playlists of each person, with when they were read.
type ReadLists = HashMap<(UserId, String), (Arc<ReadPlaylist>, i64)>;

#[derive(Default)]
struct Memory {
    pending: Mutex<HashMap<String, Pending>>,
    read: Mutex<ReadLists>,
    /// One renewal at a time: Spotify may replace the refresh token.
    renewing: tokio::sync::Mutex<()>,
}

struct App {
    client_id: String,
    accounts: String,
    api: String,
}

#[derive(Clone)]
pub struct SpotifyService {
    db: Db,
    http: reqwest::Client,
    playlists: PlaylistService,
    book: SongBookService,
    lists: KaraokeListService,
    memory: Arc<Memory>,
}

impl std::fmt::Debug for SpotifyService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpotifyService").finish_non_exhaustive()
    }
}

fn random(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| Error::Internal(format!("random: {e}").into()))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Spotify sends people back only to https, or to this machine by number and port.
fn address_ok(base: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base) else { return false };
    match url.scheme() {
        "https" => true,
        "http" => matches!(url.host_str(), Some("127.0.0.1" | "[::1]")) && url.port().is_some(),
        _ => false,
    }
}

fn form(pairs: &[(&str, &str)]) -> Result<String> {
    let mut url = reqwest::Url::parse("http://form.invalid/").map_err(Error::internal)?;
    url.query_pairs_mut().extend_pairs(pairs);
    Ok(url.query().unwrap_or_default().to_owned())
}

/// An https address from Spotify, for a link or a picture.
fn link(value: &Value) -> Option<String> {
    value.as_str().filter(|u| u.starts_with("https://") && u.len() <= 1000).map(str::to_owned)
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned)
}

/// A song from a playlist entry (`item`, formerly `track`) or a saved song; podcasts are not.
fn read_song(entry: &Value) -> Option<ReadSong> {
    let song = if entry["item"].is_object() { &entry["item"] } else { &entry["track"] };
    if song["type"].as_str().is_some_and(|t| t != "track") {
        return None;
    }
    Some(ReadSong {
        title: text(&song["name"])?,
        artists: song["artists"]
            .as_array()
            .map(|a| a.iter().filter_map(|a| text(&a["name"])).collect())
            .unwrap_or_default(),
        album: text(&song["album"]["name"]),
        duration_ms: song["duration_ms"].as_i64(),
        url: link(&song["external_urls"]["spotify"]),
    })
}

fn has_scope(scopes: &str, scope: &str) -> bool {
    scopes.split_whitespace().any(|s| s == scope)
}

fn clean_name(name: &str) -> Result<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    if name.is_empty() {
        return Err(Error::Validation("give the list a name".into()));
    }
    Ok(name)
}

impl SpotifyService {
    pub fn new(
        db: Db,
        playlists: PlaylistService,
        book: SongBookService,
        lists: KaraokeListService,
    ) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("MBL/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self { db, http, playlists, book, lists, memory: Arc::default() }
    }

    async fn stored(&self, key: &str) -> Result<Option<String>> {
        let value = SettingsRepo::new(self.db.clone()).get(key).await?;
        Ok(value.filter(|v| !v.is_empty()))
    }

    async fn app(&self) -> Result<Option<App>> {
        let Some(client_id) = self.stored(KEY_CLIENT_ID).await? else { return Ok(None) };
        let url = |stored: Option<String>, default: &str| {
            stored.unwrap_or_else(|| default.to_owned()).trim_end_matches('/').to_owned()
        };
        Ok(Some(App {
            client_id,
            accounts: url(self.stored(KEY_ACCOUNTS_URL).await?, ACCOUNTS_URL),
            api: url(self.stored(KEY_API_URL).await?, API_URL),
        }))
    }

    async fn require_app(&self, actor: &Actor) -> Result<App> {
        if actor.is_managed {
            return Err(Error::Forbidden);
        }
        self.app().await?.ok_or_else(|| {
            Error::Validation("An administrator sets up Spotify under Server settings first".into())
        })
    }

    /// The Spotify app (administrators). `base` is this server's address as the browser sees it.
    pub async fn settings(&self, actor: &Actor, base: &str) -> Result<SpotifySettings> {
        actor.require_admin()?;
        Ok(SpotifySettings {
            client_id: self.stored(KEY_CLIENT_ID).await?.unwrap_or_default(),
            redirect_uri: format!("{base}{CALLBACK_PATH}"),
            address_ok: address_ok(base),
            browser_player: self.browser_player().await?,
        })
    }

    async fn browser_player(&self) -> Result<bool> {
        Ok(self.stored(KEY_BROWSER_PLAYER).await?.as_deref() == Some("true"))
    }

    pub async fn update_settings(
        &self,
        actor: &Actor,
        update: UpdateSpotifySettings,
        base: &str,
    ) -> Result<SpotifySettings> {
        actor.require_admin()?;
        let new = update.client_id.trim();
        if !new.is_empty() && (new.len() != 32 || !new.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return Err(Error::Validation(
                "A Spotify client ID has 32 letters and digits; copy it from the app's page".into(),
            ));
        }
        let settings = SettingsRepo::new(self.db.clone());
        // Removing the app turns the browser player off, too.
        if new.is_empty() || update.browser_player == Some(false) {
            settings.delete(KEY_BROWSER_PLAYER).await?;
        } else if update.browser_player == Some(true) {
            settings.set(KEY_BROWSER_PLAYER, "true").await?;
        }
        if self.stored(KEY_CLIENT_ID).await?.unwrap_or_default() != new {
            // Sign-ins belong to the app they were made for.
            repo::delete_all(&self.db).await?;
            self.memory.pending.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.memory.read.lock().unwrap_or_else(|e| e.into_inner()).clear();
            if new.is_empty() {
                settings.delete(KEY_CLIENT_ID).await?;
            } else {
                settings.set(KEY_CLIENT_ID, new).await?;
            }
        }
        self.settings(actor, base).await
    }

    pub async fn status(&self, actor: &Actor, base: &str) -> Result<SpotifyStatus> {
        let available = !actor.is_managed && self.app().await?.is_some();
        let account = if available { repo::account(&self.db, actor.user_id).await? } else { None };
        let browser_player = available && self.browser_player().await?;
        Ok(SpotifyStatus {
            available,
            connected: account.is_some(),
            ends_at: account.as_ref().map(|a| a.authorized_at + SIGN_IN_LASTS_MS),
            browser_player,
            can_play_here: browser_player
                && account.as_ref().is_some_and(|a| has_scope(&a.scopes, SCOPE_PLAY_HERE)),
            can_control: account.as_ref().is_some_and(|a| has_scope(&a.scopes, SCOPE_CONTROL)),
            name: account.and_then(|a| a.display_name),
            redirect_uri: format!("{base}{CALLBACK_PATH}"),
            address_ok: address_ok(base),
        })
    }

    /// Starts connecting the caller's account: the address on Spotify, and the state for the
    /// cookie.
    pub async fn start(&self, actor: &Actor, base: &str) -> Result<StartedSpotify> {
        let app = self.require_app(actor).await?;
        if !address_ok(base) {
            return Err(Error::Validation(
                "Spotify only sends people back to an https address; open MBL over https".into(),
            ));
        }
        let (state, verifier) = (random(24)?, random(48)?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let redirect_uri = format!("{base}{CALLBACK_PATH}");
        let scopes = if self.browser_player().await? {
            format!("{SCOPES} {BROWSER_SCOPES}")
        } else {
            SCOPES.to_owned()
        };
        let query = form(&[
            ("client_id", &app.client_id),
            ("response_type", "code"),
            ("redirect_uri", &redirect_uri),
            ("state", &state),
            ("scope", &scopes),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ])?;
        let now = now_ms();
        let mut pending = self.memory.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|_, p| now - p.created < PENDING_TTL_MS && p.user != actor.user_id);
        if pending.len() >= MAX_PENDING
            && let Some(oldest) =
                pending.iter().min_by_key(|(_, p)| p.created).map(|(k, _)| k.clone())
        {
            pending.remove(&oldest);
        }
        pending.insert(
            state.clone(),
            Pending {
                user: actor.user_id,
                client_id: app.client_id,
                verifier,
                redirect_uri,
                scopes,
                created: now,
            },
        );
        Ok(StartedSpotify { url: format!("{}/authorize?{query}", app.accounts), state })
    }

    /// Spotify sent the browser back. The cookie must carry the same state, so nobody can have
    /// another person approve a connection for them.
    pub async fn callback(
        &self,
        state: Option<&str>,
        code: Option<&str>,
        error: Option<&str>,
        cookie_state: Option<&str>,
    ) -> SpotifyOutcome {
        let pending = state
            .and_then(|s| self.memory.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(s));
        let Some(pending) = pending.filter(|p| now_ms() - p.created < PENDING_TTL_MS) else {
            return SpotifyOutcome::Failed("expired");
        };
        if cookie_state != state {
            return SpotifyOutcome::Failed("browser");
        }
        let code = match (error, code) {
            (Some("access_denied"), _) => return SpotifyOutcome::Failed("denied"),
            (None, Some(code)) => code,
            _ => return SpotifyOutcome::Failed("provider"),
        };
        match self.finish(&pending, code).await {
            Ok(()) => SpotifyOutcome::Connected,
            Err(failure) => {
                tracing::warn!(target: "mbl::spotify", failure = failure.code(), "connecting a Spotify account failed");
                SpotifyOutcome::Failed(match failure {
                    Error::Forbidden => "notListed",
                    Error::External(_) | Error::RateLimited { .. } => "provider",
                    _ => "server",
                })
            }
        }
    }

    async fn finish(&self, pending: &Pending, code: &str) -> Result<()> {
        let app = self
            .app()
            .await?
            .filter(|a| a.client_id == pending.client_id)
            .ok_or_else(|| Error::Validation("the Spotify app was changed meanwhile".into()))?;
        let now = now_ms();
        let (status, body) = self
            .token(
                &app,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", code),
                    ("redirect_uri", &pending.redirect_uri),
                    ("client_id", &app.client_id),
                    ("code_verifier", &pending.verifier),
                ],
            )
            .await?;
        let (Some(access), Some(refresh)) =
            (text(&body["access_token"]), text(&body["refresh_token"]))
        else {
            return Err(Error::External(format!("Spotify answered HTTP {status} for a sign-in")));
        };
        // An app in development mode refuses people its owner has not listed (403).
        let (status, me) = self.call(&app, Method::GET, "/me", &access, None).await?;
        let me = answer(status, me)?;
        repo::save_account(
            &self.db,
            &SpotifyAccount {
                user_id: pending.user,
                spotify_id: text(&me["id"])
                    .ok_or_else(|| Error::External("Spotify sent no account".into()))?,
                display_name: text(&me["display_name"]),
                access_token: access,
                refresh_token: refresh,
                expires_at: now + body["expires_in"].as_i64().unwrap_or(3600) * 1000,
                authorized_at: now,
                scopes: text(&body["scope"]).unwrap_or_else(|| pending.scopes.clone()),
            },
        )
        .await?;
        self.forget(pending.user);
        Ok(())
    }

    /// Deletes the caller's connection and everything read with it.
    pub async fn disconnect(&self, actor: &Actor) -> Result<()> {
        // Not while a renewal is on its way.
        let _renewing = self.memory.renewing.lock().await;
        repo::delete_account(&self.db, actor.user_id).await?;
        self.memory
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, p| p.user != actor.user_id);
        self.forget(actor.user_id);
        Ok(())
    }

    fn forget(&self, user: UserId) {
        self.memory
            .read
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(owner, _), _| *owner != user);
    }

    async fn token(&self, app: &App, pairs: &[(&str, &str)]) -> Result<(u16, Value)> {
        let response = self
            .http
            .post(format!("{}/api/token", app.accounts))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form(pairs)?)
            .send()
            .await
            .map_err(|_| Error::External("Spotify did not answer".into()))?;
        let status = response.status().as_u16();
        Ok((status, response.json().await.unwrap_or(Value::Null)))
    }

    /// The caller's connection with an access token that still works; `refused` is one Spotify
    /// just turned down.
    async fn signed_in(
        &self,
        app: &App,
        user: UserId,
        refused: Option<&str>,
    ) -> Result<SpotifyAccount> {
        let _renewing = self.memory.renewing.lock().await;
        let account = repo::account(&self.db, user)
            .await?
            .ok_or_else(|| Error::Conflict("Connect your Spotify account first".into()))?;
        let now = now_ms();
        if account.expires_at - now > 60_000 && refused != Some(account.access_token.as_str()) {
            return Ok(account);
        }
        let (status, body) = self
            .token(
                app,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &account.refresh_token),
                    ("client_id", &app.client_id),
                ],
            )
            .await?;
        if body["error"].as_str() == Some("invalid_grant") {
            repo::delete_account(&self.db, user).await?;
            self.forget(user);
            return Err(Error::Conflict("Spotify has ended the sign-in; connect again".into()));
        }
        let Some(access) = text(&body["access_token"]).filter(|_| status == 200) else {
            return Err(Error::External(format!(
                "Spotify answered HTTP {status} when renewing the sign-in"
            )));
        };
        let refresh = text(&body["refresh_token"]).unwrap_or_else(|| account.refresh_token.clone());
        let expires_at = now + body["expires_in"].as_i64().unwrap_or(3600) * 1000;
        repo::renew(&self.db, user, &access, &refresh, expires_at).await?;
        Ok(SpotifyAccount { access_token: access, refresh_token: refresh, expires_at, ..account })
    }

    /// One request to Spotify's API: the status and the answer (null when there is none).
    /// `Unauthorized` when the token is refused; a short wait Spotify asks for is taken.
    async fn call(
        &self,
        app: &App,
        method: Method,
        path: &str,
        token: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value)> {
        let mut tries = 0;
        loop {
            let mut request =
                self.http.request(method.clone(), format!("{}{path}", app.api)).bearer_auth(token);
            if let Some(body) = body {
                request = request.json(body);
            } else if method != Method::GET {
                // Spotify wants a length also when there is nothing to send.
                request = request.header("content-length", "0").body("");
            }
            let mut response = request
                .send()
                .await
                .map_err(|_| Error::External("Spotify did not answer".into()))?;
            let status = response.status().as_u16();
            if status == 401 {
                return Err(Error::Unauthorized);
            }
            if status == 429 {
                let wait = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(1);
                if wait > SHORT_WAIT_SECS || tries >= 3 {
                    return Err(Error::RateLimited { retry_after_secs: wait });
                }
                tries += 1;
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| Error::External("Spotify stopped answering".into()))?
            {
                if bytes.len() + chunk.len() > MAX_BODY {
                    return Err(Error::External("Spotify sent too much data".into()));
                }
                bytes.extend_from_slice(&chunk);
            }
            return Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)));
        }
    }

    /// A request as the caller; a refused token is renewed once.
    async fn call_as(
        &self,
        app: &App,
        user: UserId,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<(u16, Value)> {
        let account = self.signed_in(app, user, None).await?;
        match self.call(app, method.clone(), path, &account.access_token, body).await {
            Err(Error::Unauthorized) => {
                let renewed = self.signed_in(app, user, Some(&account.access_token)).await?;
                match self.call(app, method, path, &renewed.access_token, body).await {
                    // Never the caller's own MBL session that is refused.
                    Err(Error::Unauthorized) => {
                        Err(Error::External("Spotify refused the sign-in; connect again".into()))
                    }
                    other => other,
                }
            }
            other => other,
        }
    }

    async fn read(&self, app: &App, user: UserId, path: &str) -> Result<Value> {
        let (status, body) = self.call_as(app, user, Method::GET, path, None).await?;
        answer(status, body)
    }

    /// Every entry of a paged list up to `max`, and how many there are.
    async fn pages(
        &self,
        app: &App,
        user: UserId,
        path: &str,
        limit: usize,
        max: usize,
    ) -> Result<(Vec<Value>, i64)> {
        let mut all = Vec::new();
        let mut offset = 0;
        loop {
            let mut page =
                self.read(app, user, &format!("{path}?limit={limit}&offset={offset}")).await?;
            let total = page["total"].as_i64().unwrap_or(0);
            let Value::Array(items) = page["items"].take() else { return Ok((all, total)) };
            offset += items.len();
            let empty = items.is_empty();
            all.extend(items);
            if empty || offset >= max || offset as i64 >= total {
                all.truncate(max);
                return Ok((all, total));
            }
        }
    }

    /// The caller's saved songs and playlists, as Spotify orders them.
    pub async fn playlists(&self, actor: &Actor) -> Result<Vec<SpotifyPlaylist>> {
        let app = self.require_app(actor).await?;
        let user = actor.user_id;
        let saved = self.read(&app, user, "/me/tracks?limit=1").await?;
        let (lists, _) = self.pages(&app, user, "/me/playlists", 50, MAX_PLAYLISTS).await?;
        let mut out = vec![SpotifyPlaylist {
            id: SAVED.into(),
            name: String::new(),
            songs: saved["total"].as_i64().unwrap_or(0),
            owner: None,
            url: Some("https://open.spotify.com/collection/tracks".into()),
            image: None,
        }];
        out.extend(lists.iter().filter_map(|p| {
            Some(SpotifyPlaylist {
                id: text(&p["id"])?,
                name: text(&p["name"]).unwrap_or_else(|| "–".into()),
                songs: p["items"]["total"].as_i64().or(p["tracks"]["total"].as_i64()).unwrap_or(0),
                owner: text(&p["owner"]["display_name"]),
                url: link(&p["external_urls"]["spotify"]),
                image: link(&p["images"][0]["url"]),
            })
        }));
        Ok(out)
    }

    /// A playlist's songs from Spotify, or from memory when read a moment ago.
    async fn songs(&self, actor: &Actor, id: &str) -> Result<Arc<ReadPlaylist>> {
        let app = self.require_app(actor).await?;
        if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Error::NotFound);
        }
        let user = actor.user_id;
        let key = (user, id.to_owned());
        let now = now_ms();
        {
            let mut read = self.memory.read.lock().unwrap_or_else(|e| e.into_inner());
            read.retain(|_, (_, at)| now - *at < READ_TTL_MS);
            if let Some((playlist, _)) = read.get(&key) {
                return Ok(playlist.clone());
            }
        }
        let (name, url, path) = if id == SAVED {
            (String::new(), None, "/me/tracks".to_owned())
        } else {
            let head = self
                .read(&app, user, &format!("/playlists/{id}?fields=name,external_urls"))
                .await
                .map_err(not_readable)?;
            (
                text(&head["name"]).unwrap_or_default(),
                link(&head["external_urls"]["spotify"]),
                format!("/playlists/{id}/items"),
            )
        };
        let (entries, total) =
            self.pages(&app, user, &path, 50, MAX_SONGS).await.map_err(not_readable)?;
        let songs = entries.iter().filter_map(read_song).collect();
        let playlist = Arc::new(ReadPlaylist { name, url, songs, total });
        // Not kept when the person disconnected while it was read.
        if repo::account(&self.db, user).await?.is_some() {
            let mut read = self.memory.read.lock().unwrap_or_else(|e| e.into_inner());
            if read.len() >= MAX_READ
                && let Some(oldest) =
                    read.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone())
            {
                read.remove(&oldest);
            }
            read.insert(key, (playlist.clone(), now));
        }
        Ok(playlist)
    }

    /// A playlist's songs, each with MBL's own track and karaoke song when there is one.
    pub async fn playlist(&self, actor: &Actor, id: &str) -> Result<SpotifyPlaylistDetail> {
        let playlist = self.songs(actor, id).await?;
        let mut tracks = Shelf::default();
        for t in repo::library_tracks(&self.db, &ItemFilter::for_user(actor)).await? {
            let (title, artist) = (t.title.clone(), t.artist.clone());
            tracks.add(&title, artist.as_deref(), t.duration_ms, 0, t);
        }
        let book = self.book.book(actor).await?;
        let mut karaoke = Shelf::default();
        for song in book.songs {
            let notes = song.notes.is_some();
            if !notes && !song.lyrics.as_ref().is_some_and(|l| l.synced) {
                continue;
            }
            let (title, artist) = (song.title.clone(), song.artist.clone());
            karaoke.add(&title, artist.as_deref(), song.duration_ms, u8::from(!notes), song);
        }
        let songs = playlist
            .songs
            .iter()
            .map(|s| {
                let wanted =
                    Wanted { title: &s.title, artists: &s.artists, duration_ms: s.duration_ms };
                SpotifySong {
                    title: s.title.clone(),
                    artists: s.artists.clone(),
                    album: s.album.clone(),
                    duration_ms: s.duration_ms,
                    url: s.url.clone(),
                    track: tracks.find(wanted).map(|(t, same)| SpotifyTrackMatch {
                        item_id: t.id.0,
                        title: t.title.clone(),
                        artist: t.artist.clone(),
                        album: t.album.clone(),
                        same,
                    }),
                    karaoke: karaoke.find(wanted).map(|(b, same)| SpotifyKaraokeMatch {
                        item_id: b.item_id,
                        song_key: b.song_key.clone(),
                        title: b.title.clone(),
                        notes: b.notes.is_some(),
                        same,
                    }),
                }
            })
            .collect();
        Ok(SpotifyPlaylistDetail {
            id: id.to_owned(),
            name: playlist.name.clone(),
            url: playlist.url.clone(),
            songs,
            total: playlist.total,
            sweeping: book.sweeping,
        })
    }

    /// Makes a playlist or a karaoke list of the songs MBL has, in the playlist's order.
    pub async fn import(
        &self,
        actor: &Actor,
        id: &str,
        req: ImportSpotifyPlaylist,
    ) -> Result<SpotifyImported> {
        let name = clean_name(&req.name)?;
        let songs = self.playlist(actor, id).await?.songs;
        let nothing = || Error::Validation("MBL has none of these songs".into());
        // A song that is there twice is added once, and is not left out.
        let mut found = 0;
        let (list, name, added, chosen) = match req.target {
            SpotifyImportTarget::Playlist => {
                let mut seen = HashSet::new();
                let items: Vec<ItemId> = songs
                    .iter()
                    .filter_map(|s| s.track.as_ref())
                    .filter(|t| t.same || req.other_versions)
                    .inspect(|_| found += 1)
                    .filter(|t| seen.insert(t.item_id))
                    .map(|t| ItemId(t.item_id))
                    .collect();
                if items.is_empty() {
                    return Err(nothing());
                }
                let row = self.playlists.create_with_items(actor, &name, &items).await?;
                (row.id.0, row.name, row.item_count as usize, items.len())
            }
            SpotifyImportTarget::KaraokeList => {
                let mut seen = HashSet::new();
                let refs: Vec<KaraokeSongRef> = songs
                    .iter()
                    .filter_map(|s| s.karaoke.as_ref())
                    .filter(|k| k.same || req.other_versions)
                    .inspect(|_| found += 1)
                    .filter(|k| seen.insert((k.item_id, k.song_key.clone())))
                    .map(|k| KaraokeSongRef {
                        item_id: k.item_id,
                        song_key: k.song_key.clone(),
                        ..Default::default()
                    })
                    .collect();
                if refs.is_empty() {
                    return Err(nothing());
                }
                let made = self.lists.create_with_songs(actor, &name, &refs).await?;
                (made.list.id, made.list.name, made.entries.len(), refs.len())
            }
        };
        Ok(SpotifyImported {
            target: req.target,
            id: list,
            name,
            added,
            left_out: songs.len() - found + chosen.saturating_sub(added),
        })
    }
}

/// The answer to a read.
fn answer(status: u16, body: Value) -> Result<Value> {
    match status {
        200 if body.is_null() => Err(Error::External("Spotify sent an unreadable answer".into())),
        200 => Ok(body),
        403 => Err(Error::Forbidden),
        404 => Err(Error::NotFound),
        status => Err(Error::External(format!("Spotify answered HTTP {status}"))),
    }
}

/// Spotify hides the songs of some playlists from apps.
fn not_readable(error: Error) -> Error {
    match error {
        Error::Forbidden | Error::NotFound => Error::Validation(
            "Spotify does not let apps read this playlist; copy its songs to one of your own"
                .into(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn spotify_sends_people_back_to_https_or_this_machine_by_number() {
        for ok in ["https://mbl.example.com", "https://192.168.1.5:8443", "http://127.0.0.1:8420"] {
            assert!(address_ok(ok), "{ok}");
        }
        for bad in ["http://192.168.1.5:8420", "http://localhost:8420", "http://127.0.0.1", ""] {
            assert!(!address_ok(bad), "{bad}");
        }
    }

    #[test]
    fn songs_are_read_with_the_new_and_the_old_field_and_podcasts_are_not() {
        let song = json!({ "type": "track", "name": "Blue Door", "duration_ms": 1000,
            "artists": [{ "name": "Nobody" }], "album": { "name": "Doors" },
            "external_urls": { "spotify": "https://open.spotify.com/track/1" } });
        for field in ["item", "track"] {
            let read = read_song(&json!({ field: song.clone() })).unwrap();
            assert_eq!((read.title.as_str(), read.artists.len()), ("Blue Door", 1));
        }
        assert!(read_song(&json!({ "item": { "type": "episode", "name": "Talk" } })).is_none());
        assert!(read_song(&json!({ "item": null })).is_none());
        assert_eq!(link(&json!("javascript:alert(1)")), None);
    }
}
