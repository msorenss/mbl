//! UltraStar files from USDB (usdb.animux.de), the community's database of karaoke text files.
//!
//! USDB has no API: it is a PHP site. Searching and downloading need a (free) account, so an
//! admin enters their own user name and password; MBL signs in with the site's login form and
//! keeps the session cookie in memory. Only text files are fetched (notes and lyrics); the
//! audio must already be in the library. See `docs/plans/karaoke.md` (K2b).

pub(crate) mod automatic;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mbl_core::{Actor, Error, ItemId, MediaKind, Result};
use mbl_db::Db;
use mbl_db::repo::items::{self, ItemFilter};
use mbl_db::repo::media;
use mbl_db::repo::settings::SettingsRepo;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use utoipa::ToSchema;

const KEY_USER: &str = "usdb_user";
const KEY_PASSWORD: &str = "usdb_password";
/// MBL fetches files by itself (`automatic`).
const KEY_AUTOMATIC: &str = "usdb_automatic";
/// Test setting: another address for the site (a fake server in tests).
const KEY_BASE_URL: &str = "usdb_base_url";
pub const DEFAULT_BASE_URL: &str = "https://usdb.animux.de";
/// What the settings answer shows instead of the stored password.
pub const PASSWORD_MASK: &str = "<set>";

/// USDB is run by volunteers: never more than one request a second.
const PACE: Duration = Duration::from_secs(1);
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_TXT_BYTES: usize = 512 * 1024;
const MAX_RESULTS: usize = 50;
const MAX_QUERY_CHARS: usize = 100;

const NOT_LOGGED_IN: &str = "You are not logged in";
const LOGIN_INVALID: &str = "Login or Password invalid";
const NOT_FOUND: &str = "Datensatz nicht gefunden";

/// Tags that name files beside the song; MBL keeps only the audio, which it sets itself.
const FILE_TAGS: [&str; 7] =
    ["MP3", "AUDIO", "VIDEO", "COVER", "BACKGROUND", "VOCALS", "INSTRUMENTAL"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsdbSettings {
    /// A user name and password are stored.
    pub configured: bool,
    pub user: String,
    /// `"<set>"` when a password is stored, else empty. The password itself is never sent.
    pub password: String,
    /// MBL fetches a song's file by itself when it has none: found by artist and title the
    /// first time someone opens the song, in any app.
    pub automatic: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateUsdbSettings {
    /// Empty removes the account (user name and password).
    #[serde(default)]
    pub user: String,
    /// Leave out, empty or `"<set>"` to keep the stored password.
    #[serde(default)]
    pub password: Option<String>,
    /// Fetch files by itself; leave out to keep it as it is. Off when the account is removed.
    #[serde(default)]
    pub automatic: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsdbSignIn {
    /// The name USDB greets the account with.
    pub user: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsdbSong {
    /// USDB's song id.
    pub id: i64,
    pub artist: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub year: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub edition: String,
    /// The file has golden notes.
    pub golden: bool,
    pub views: i64,
    /// The users' rating, 0–10 (two per star), when the list shows one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
}

/// How a USDB list is sorted (karaoke K7 Y6e).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum UsdbChartOrder {
    /// The most viewed first.
    #[default]
    Views,
    /// The best rated first.
    Rating,
    /// The latest changed first.
    Latest,
}

impl UsdbChartOrder {
    fn form_value(self) -> &'static str {
        match self {
            Self::Views => "views",
            Self::Rating => "rating",
            Self::Latest => "lastchange",
        }
    }
}

/// Which USDB list to read: sorted by `order`, in one `language` or from one `edition`
/// ("SingStar"), from row `start` (50 a page).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct UsdbChartQuery {
    #[serde(default)]
    pub order: UsdbChartOrder,
    /// As USDB writes it, e.g. "English", "German", "Swedish".
    #[serde(default)]
    pub language: Option<String>,
    /// Part of the edition, e.g. "SingStar".
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub start: u32,
}

/// What MBL has for a song on a USDB list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsdbChartSong {
    #[serde(flatten)]
    pub song: UsdbSong,
    /// A library track with the same artist and title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_id: Option<i64>,
    /// Where that track's karaoke file came from, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_notes: Option<crate::song_book::NotesFrom>,
    /// The track's karaoke file is this USDB song.
    pub track_has_this: bool,
    /// A video MBL saved this song's file for, else the first one its USDB page names (as far
    /// as MBL has read it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_url: Option<String>,
    /// MBL keeps this song's file for that video.
    pub video_has_this: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsdbChart {
    pub songs: Vec<UsdbChartSong>,
    pub start: u32,
    /// USDB has more rows after these.
    pub more: bool,
}

/// USDB lists read lately, by query: when each was read and its rows.
type Charts = std::collections::HashMap<String, (i64, Vec<UsdbSong>)>;

/// How long a USDB list is kept before it is read again.
const CHART_FRESH_MS: i64 = 3 * 3600 * 1000;
/// Lists kept at most (the oldest go first).
const CHART_KEEP: usize = 128;
/// Rows past this are not read (twenty pages).
const CHART_MAX_START: u32 = 950;

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UseUsdbSong {
    /// USDB's song id (from a search).
    pub song_id: i64,
    /// Write over a karaoke file that is already next to the track.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsdbSaved {
    /// File name of the karaoke file, next to the track's audio.
    pub file: String,
    pub notes: usize,
    /// Singers in the file (2 for a duet).
    pub voices: usize,
}

/// A USDB song that may be a video's karaoke file (karaoke K7 Y4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsdbVideoMatch {
    pub song: UsdbSong,
    /// YouTube video ids the song's page links to (most embed the video the file was made for).
    pub videos: Vec<String>,
    /// The page links to the video being played, so the file is timed to it.
    pub same_video: bool,
}

/// How many search results get their page read when looking for a video's file.
const VIDEO_CANDIDATES: usize = 5;
/// A song page's videos are read again after this long.
const VIDEOS_FRESH_MS: i64 = 30 * 24 * 3600 * 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Account {
    base: String,
    user: String,
    password: String,
}

#[derive(Debug, Default)]
struct Session {
    /// The account this session signed in with; another account starts a new session.
    account: Option<Account>,
    cookies: BTreeMap<String, String>,
    signed_in: Option<String>,
    last_request: Option<Instant>,
}

/// USDB searches and downloads; one session for the whole server.
#[derive(Debug, Clone)]
pub struct UsdbService {
    db: Db,
    session: std::sync::Arc<Mutex<Session>>,
    /// USDB lists read lately, by query: when read and the rows.
    charts: std::sync::Arc<std::sync::Mutex<Charts>>,
    /// Files being fetched without anyone choosing them.
    automatic: std::sync::Arc<std::sync::Mutex<automatic::Automatic>>,
}

impl UsdbService {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            session: std::sync::Arc::new(Mutex::new(Session::default())),
            charts: std::sync::Arc::default(),
            automatic: std::sync::Arc::default(),
        }
    }

    pub async fn settings(&self, actor: &Actor) -> Result<UsdbSettings> {
        actor.require_admin()?;
        let repo = SettingsRepo::new(self.db.clone());
        let user = repo.get(KEY_USER).await?.unwrap_or_default();
        let has_password = repo.get(KEY_PASSWORD).await?.is_some_and(|p| !p.is_empty());
        Ok(UsdbSettings {
            configured: !user.is_empty() && has_password,
            user,
            password: if has_password { PASSWORD_MASK.to_owned() } else { String::new() },
            automatic: self.is_automatic().await,
        })
    }

    pub async fn update_settings(
        &self,
        actor: &Actor,
        update: UpdateUsdbSettings,
    ) -> Result<UsdbSettings> {
        actor.require_admin()?;
        let repo = SettingsRepo::new(self.db.clone());
        let user = update.user.trim();
        if user.is_empty() {
            repo.delete(KEY_USER).await?;
            repo.delete(KEY_PASSWORD).await?;
            repo.delete(KEY_AUTOMATIC).await?;
        } else {
            if user.chars().count() > 64 || user.chars().any(char::is_control) {
                return Err(Error::Validation("The USDB user name is not valid".into()));
            }
            repo.set(KEY_USER, user).await?;
            match update.password.as_deref() {
                None | Some("" | PASSWORD_MASK) => {}
                Some(password) => {
                    if password.len() > 256 {
                        return Err(Error::Validation("The USDB password is too long".into()));
                    }
                    repo.set(KEY_PASSWORD, password).await?;
                }
            }
            if let Some(on) = update.automatic {
                repo.set(KEY_AUTOMATIC, if on { "true" } else { "false" }).await?;
            }
        }
        // The next request signs in again with what is stored now.
        *self.session.lock().await = Session::default();
        if let Ok(mut automatic) = self.automatic.lock() {
            automatic.resume();
        }
        self.settings(actor).await
    }

    /// Signs in with the stored account and tells who USDB greets.
    pub async fn test(&self, actor: &Actor) -> Result<UsdbSignIn> {
        actor.require_admin()?;
        let account = self.account().await?;
        let mut session = self.session.lock().await;
        let client = client()?;
        let user = sign_in(&client, &mut session, &account).await?;
        Ok(UsdbSignIn { user })
    }

    pub async fn search(&self, actor: &Actor, artist: &str, title: &str) -> Result<Vec<UsdbSong>> {
        actor.require_admin()?;
        let artist = clean_query(artist);
        let title = clean_query(title);
        if artist.is_empty() && title.is_empty() {
            return Err(Error::Validation("Give an artist or a title".into()));
        }
        self.find_songs(&artist, &title).await
    }

    /// Whether an admin has connected an account.
    pub(crate) async fn is_connected(&self) -> bool {
        self.account().await.is_ok()
    }

    /// Songs for what someone typed: "artist - title", a title, an artist, or both in either
    /// order. USDB asks for the two apart, so they are tried in turn, at a request a second,
    /// until `until`. Gives what was found and what went wrong, if anything did. The caller
    /// checks who is asking.
    pub(crate) async fn find_by_words(
        &self,
        query: &str,
        until: tokio::time::Instant,
    ) -> (Vec<UsdbSong>, Option<Trouble>) {
        let mut found: Vec<UsdbSong> = Vec::new();
        let mut trouble = None;
        for (nth, (artist, title)) in tries(query).into_iter().enumerate() {
            // The whole text as a title and as an artist are both wanted; the rest are guesses.
            if nth >= 2 && !found.is_empty() {
                break;
            }
            match tokio::time::timeout_at(until, self.recent_songs(&artist, &title)).await {
                Ok(Ok(songs)) => {
                    for song in songs {
                        if !found.iter().any(|f| f.id == song.id) {
                            found.push(song);
                        }
                    }
                }
                Ok(Err(error)) => trouble = Some(Trouble::Failed(error)),
                Err(_) => trouble = Some(Trouble::Timeout),
            }
            if trouble.is_some() {
                break;
            }
        }
        found.sort_by_key(|s| std::cmp::Reverse(s.views));
        found.truncate(MAX_RESULTS);
        (found, trouble)
    }

    /// [`Self::find_songs`], kept as long as a list.
    async fn recent_songs(&self, artist: &str, title: &str) -> Result<Vec<UsdbSong>> {
        let key = format!("search|{}|{}", artist.to_lowercase(), title.to_lowercase());
        if let Some(songs) = self.kept(&key) {
            return Ok(songs);
        }
        let songs = self.find_songs(artist, title).await?;
        self.keep(key, &songs);
        Ok(songs)
    }

    fn kept(&self, key: &str) -> Option<Vec<UsdbSong>> {
        let now = mbl_core::time::now_ms();
        let charts = self.charts.lock().ok()?;
        charts.get(key).filter(|(at, _)| now - at < CHART_FRESH_MS).map(|(_, s)| s.clone())
    }

    fn keep(&self, key: String, songs: &[UsdbSong]) {
        let Ok(mut charts) = self.charts.lock() else { return };
        if charts.len() >= CHART_KEEP
            && let Some(oldest) =
                charts.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone())
        {
            charts.remove(&oldest);
        }
        charts.insert(key, (mbl_core::time::now_ms(), songs.to_vec()));
    }

    async fn find_songs(&self, artist: &str, title: &str) -> Result<Vec<UsdbSong>> {
        let form = [
            ("interpret", artist),
            ("title", title),
            ("details", "1"),
            ("order", "lastchange"),
            ("ud", "desc"),
            ("limit", "50"),
            ("start", "0"),
        ];
        let page = self.page("?link=list", &form).await?;
        Ok(parse_song_list(&page))
    }

    /// A USDB list (karaoke K7 Y6e, admins: it uses their account): the most viewed, best
    /// rated or latest songs, in a language or from an edition, marked with what MBL has. A
    /// list is read from USDB once in [`CHART_FRESH_MS`]; the marks are read every time.
    pub async fn chart(&self, actor: &Actor, query: UsdbChartQuery) -> Result<UsdbChart> {
        actor.require_admin()?;
        if query.start > CHART_MAX_START || !query.start.is_multiple_of(MAX_RESULTS as u32) {
            return Err(Error::Validation(format!(
                "start is a multiple of {MAX_RESULTS}, at most {CHART_MAX_START}"
            )));
        }
        let language = clean_query(query.language.as_deref().unwrap_or(""));
        let edition = clean_query(query.edition.as_deref().unwrap_or(""));
        let key = format!("{:?}|{language}|{edition}|{}", query.order, query.start);
        let songs = match self.kept(&key) {
            Some(songs) => songs,
            None => {
                let start = query.start.to_string();
                let limit = MAX_RESULTS.to_string();
                let form = [
                    ("interpret", ""),
                    ("title", ""),
                    ("edition", edition.as_str()),
                    ("language", language.as_str()),
                    ("details", "1"),
                    ("order", query.order.form_value()),
                    ("ud", "desc"),
                    ("limit", limit.as_str()),
                    ("start", start.as_str()),
                ];
                let songs = parse_song_list(&self.page("?link=list", &form).await?);
                self.keep(key, &songs);
                songs
            }
        };
        let more = songs.len() == MAX_RESULTS;
        let filter = ItemFilter::for_user(actor);
        let mut marked = Vec::with_capacity(songs.len());
        for song in songs {
            marked.push(self.chart_marks(&filter, song).await?);
        }
        Ok(UsdbChart { songs: marked, start: query.start, more })
    }

    /// The song with what MBL has for it, as `filter` lets the caller see.
    pub(crate) async fn chart_marks(
        &self,
        filter: &ItemFilter,
        song: UsdbSong,
    ) -> Result<UsdbChartSong> {
        use mbl_db::repo::karaoke_book as book;
        let track = book::track_named(&self.db, filter, &song.artist, &song.title).await?;
        let (track_id, origin) = match track {
            Some((id, origin)) => (Some(id.0), origin),
            None => (None, None),
        };
        let track_has_this =
            origin.as_ref().is_some_and(|o| o.source == "usdb" && o.usdb_id == Some(song.id));
        let saved = book::video_with_usdb(&self.db, song.id).await?;
        let video_has_this = saved.is_some();
        let video = match saved {
            Some(key) => crate::online::songs::video_id(&key).map(str::to_owned),
            None => mbl_db::repo::usdb_videos::get(&self.db, song.id)
                .await?
                .and_then(|(videos, _)| videos.into_iter().next()),
        };
        Ok(UsdbChartSong {
            track_id,
            track_notes: origin.map(crate::song_book::NotesFrom::from_origin),
            track_has_this,
            video_url: video.map(|id| format!("https://www.youtube.com/watch?v={id}")),
            video_has_this,
            song,
        })
    }

    /// Fetches USDB song `song_id` and writes it beside the track's audio as `<stem>.txt`.
    pub async fn use_song(
        &self,
        actor: &Actor,
        item: ItemId,
        choice: UseUsdbSong,
    ) -> Result<UsdbSaved> {
        actor.require_admin()?;
        let (audio, target) = self.target(actor, item, choice.replace).await?;
        if choice.song_id <= 0 {
            return Err(Error::Validation("Not a USDB song id".into()));
        }
        let page =
            self.page(&format!("?link=gettxt&id={}", choice.song_id), &[("wd", "1")]).await?;
        let raw =
            textarea(&page).ok_or_else(|| Error::External("USDB sent no karaoke file".into()))?;
        if raw.len() > MAX_TXT_BYTES {
            return Err(Error::External("The karaoke file is too large".into()));
        }
        let saved = save_txt(&raw, &audio, &target).await.map_err(|e| match e {
            Error::Validation(text) => Error::External(format!("USDB's file: {text}")),
            other => other,
        })?;
        self.record(item, &raw, "usdb", Some(choice.song_id)).await?;
        tracing::info!(target: "mbl::usdb", item = item.0, song = choice.song_id, notes = saved.notes, "karaoke file saved");
        Ok(saved)
    }

    /// Records where the track's new karaoke file came from, for the song book.
    async fn record(
        &self,
        item: ItemId,
        text: &str,
        source: &str,
        usdb_id: Option<i64>,
    ) -> Result<()> {
        let header = mbl_parser::ultrastar::header(text).unwrap_or_default();
        let origin = mbl_db::repo::karaoke_book::Origin {
            source: source.to_owned(),
            usdb_id,
            edition: header.edition,
            creator: header.creator,
        };
        mbl_db::repo::karaoke_book::save_track_origin(
            &self.db,
            item,
            &origin,
            mbl_core::time::now_ms(),
        )
        .await
    }

    /// The YouTube videos USDB song `song_id`'s page links to, in page order. A page is read
    /// once a month at most.
    pub async fn song_videos(&self, actor: &Actor, song_id: i64) -> Result<Vec<String>> {
        actor.require_admin()?;
        if song_id <= 0 {
            return Err(Error::Validation("Not a USDB song id".into()));
        }
        self.videos_of(song_id).await
    }

    /// The videos USDB's page for the song links to. The caller checks who is asking.
    pub(crate) async fn videos_of(&self, song_id: i64) -> Result<Vec<String>> {
        let now = mbl_core::time::now_ms();
        if let Some((videos, at)) = mbl_db::repo::usdb_videos::get(&self.db, song_id).await?
            && now - at < VIDEOS_FRESH_MS
        {
            return Ok(videos);
        }
        let page = self.page(&format!("?link=detail&id={song_id}"), &[]).await?;
        let videos = youtube_ids(&page);
        mbl_db::repo::usdb_videos::save(&self.db, song_id, &videos, now).await?;
        Ok(videos)
    }

    /// USDB songs that may be the karaoke file of YouTube video `video_id` (by `artist` and
    /// `title`): the search's most viewed results with the videos their pages link to, those
    /// that link to this very video first.
    pub async fn find_for_video(
        &self,
        actor: &Actor,
        artist: &str,
        title: &str,
        video_id: &str,
    ) -> Result<Vec<UsdbVideoMatch>> {
        let mut songs = self.search(actor, artist, title).await?;
        songs.sort_by_key(|s| std::cmp::Reverse(s.views));
        let mut found = Vec::new();
        for song in songs.into_iter().take(VIDEO_CANDIDATES) {
            let videos = self.song_videos(actor, song.id).await.unwrap_or_default();
            let same_video = videos.iter().any(|v| v == video_id);
            found.push(UsdbVideoMatch { song, videos, same_video });
        }
        // Stable: within each group the most viewed stays first.
        found.sort_by_key(|m| !m.same_video);
        Ok(found)
    }

    /// The text of USDB song `song_id`'s karaoke file, as USDB keeps it.
    pub async fn song_text(&self, actor: &Actor, song_id: i64) -> Result<String> {
        actor.require_admin()?;
        if song_id <= 0 {
            return Err(Error::Validation("Not a USDB song id".into()));
        }
        self.text_of(song_id).await
    }

    async fn text_of(&self, song_id: i64) -> Result<String> {
        let page = self.page(&format!("?link=gettxt&id={song_id}"), &[("wd", "1")]).await?;
        let raw =
            textarea(&page).ok_or_else(|| Error::External("USDB sent no karaoke file".into()))?;
        if raw.len() > MAX_TXT_BYTES {
            return Err(Error::External("The karaoke file is too large".into()));
        }
        Ok(raw)
    }

    /// Writes an UltraStar file someone uploaded beside the track's audio as `<stem>.txt`
    /// (UTF-8 or Windows-1252; pointed at the track like a file from USDB).
    pub async fn upload(
        &self,
        actor: &Actor,
        item: ItemId,
        bytes: &[u8],
        replace: bool,
    ) -> Result<UsdbSaved> {
        actor.require_admin()?;
        if bytes.len() > MAX_TXT_BYTES {
            return Err(Error::Validation(
                "The karaoke file is too large (512 KiB at most)".into(),
            ));
        }
        let (audio, target) = self.target(actor, item, replace).await?;
        let text = crate::ultrastar::decode(bytes);
        let saved = save_txt(&text, &audio, &target).await?;
        self.record(item, &text, "upload", None).await?;
        tracing::info!(target: "mbl::usdb", item = item.0, notes = saved.notes, "uploaded karaoke file saved");
        Ok(saved)
    }

    /// Saves a karaoke file from another server beside the track (admins).
    pub(crate) async fn import(
        &self,
        actor: &Actor,
        item: ItemId,
        text: &str,
        usdb_id: Option<i64>,
        replace: bool,
    ) -> Result<()> {
        actor.require_admin()?;
        let (audio, target) = self.target(actor, item, replace).await?;
        save_txt(text, &audio, &target).await?;
        let source = if usdb_id.is_some() { "usdb" } else { "upload" };
        self.record(item, text, source, usdb_id).await
    }

    /// The track's audio file and the `.txt` beside it; a conflict when one is there and
    /// `replace` is not set.
    async fn target(
        &self,
        actor: &Actor,
        item: ItemId,
        replace: bool,
    ) -> Result<(PathBuf, PathBuf)> {
        let detail = items::detail(&self.db, &ItemFilter::for_user(actor), item)
            .await?
            .ok_or(Error::NotFound)?;
        if detail.kind != MediaKind::Track {
            return Err(Error::Validation("Karaoke files are for music tracks".into()));
        }
        let part = media::parts_for_item(&self.db, item)
            .await?
            .into_iter()
            .next()
            .ok_or(Error::NotFound)?;
        let audio = PathBuf::from(&part.path);
        let target = audio.with_extension("txt");
        if !replace && tokio::fs::try_exists(&target).await.unwrap_or(false) {
            return Err(Error::Conflict("A karaoke file is already next to this track".into()));
        }
        Ok((audio, target))
    }

    async fn account(&self) -> Result<Account> {
        let repo = SettingsRepo::new(self.db.clone());
        let user = repo.get(KEY_USER).await?.unwrap_or_default();
        let password = repo.get(KEY_PASSWORD).await?.unwrap_or_default();
        if user.is_empty() || password.is_empty() {
            return Err(Error::Validation(
                "Enter a USDB account in the server settings first".into(),
            ));
        }
        let base = repo
            .get(KEY_BASE_URL)
            .await?
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
        Ok(Account { base: base.trim_end_matches('/').to_owned(), user, password })
    }

    /// A page that needs the account: signs in first, and again once if USDB forgot us.
    async fn page(&self, path: &str, form: &[(&str, &str)]) -> Result<String> {
        let account = self.account().await?;
        let client = client()?;
        let mut session = self.session.lock().await;
        if session.account.as_ref() != Some(&account) || session.signed_in.is_none() {
            sign_in(&client, &mut session, &account).await?;
        }
        let url = format!("{}/{path}", account.base);
        let mut page = request(&client, &mut session, &url, Some(form)).await?;
        if page.contains(NOT_LOGGED_IN) {
            sign_in(&client, &mut session, &account).await?;
            page = request(&client, &mut session, &url, Some(form)).await?;
            if page.contains(NOT_LOGGED_IN) {
                session.signed_in = None;
                return Err(Error::External("USDB did not keep the sign-in".into()));
            }
        }
        if page.contains(NOT_FOUND) {
            return Err(Error::NotFound);
        }
        Ok(page)
    }
}

fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("MBL/{} (https://github.com/msorenss/mbl)", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(5))
        .timeout(TIMEOUT)
        // Cookies come with the redirect answers, which a client without a cookie store
        // would follow and lose; MBL reads them itself.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(Error::internal)
}

/// Signs in: the start page (session cookie), the login form, then the profile page to see
/// who USDB greets. A wrong password is a validation error with USDB's meaning.
async fn sign_in(
    client: &reqwest::Client,
    session: &mut Session,
    account: &Account,
) -> Result<String> {
    session.cookies.clear();
    session.signed_in = None;
    session.account = Some(account.clone());
    let start = format!("{}/", account.base);
    request(client, session, &start, None).await?;
    let answer = request(
        client,
        session,
        &start,
        Some(&[("user", &account.user), ("pass", &account.password), ("login", "Login")]),
    )
    .await?;
    if answer.contains(LOGIN_INVALID) {
        return Err(Error::Validation("USDB did not accept the user name or password".into()));
    }
    let profile = request(client, session, &format!("{}/?link=profil", account.base), None).await?;
    let user = greeted_user(&profile)
        .ok_or_else(|| Error::Validation("USDB did not accept the user name or password".into()))?;
    session.signed_in = Some(user.clone());
    tracing::debug!(target: "mbl::usdb", "signed in to USDB");
    Ok(user)
}

/// One request at USDB's pace; keeps the cookies it sets. `form` makes it a POST.
async fn request(
    client: &reqwest::Client,
    session: &mut Session,
    url: &str,
    form: Option<&[(&str, &str)]>,
) -> Result<String> {
    if let Some(last) = session.last_request {
        let next = last + PACE;
        let now = Instant::now();
        if next > now {
            tokio::time::sleep(next - now).await;
        }
    }
    session.last_request = Some(Instant::now());
    let builder = match form {
        Some(form) => client
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form_body(form)),
        None => client.get(url),
    };
    let builder = match cookie_header(&session.cookies) {
        Some(cookie) => builder.header(reqwest::header::COOKIE, cookie),
        None => builder,
    };
    let response = builder.send().await.map_err(|error| {
        let error = error.without_url();
        tracing::debug!(target: "mbl::usdb", %error, "USDB request failed");
        Error::External("USDB did not answer".into())
    })?;
    for value in response.headers().get_all(reqwest::header::SET_COOKIE) {
        if let Ok(value) = value.to_str() {
            keep_cookie(&mut session.cookies, value);
        }
    }
    let status = response.status();
    if !(status.is_success() || status.is_redirection()) {
        tracing::debug!(target: "mbl::usdb", %status, "USDB answered with an error");
        return Err(Error::External(format!("USDB answered {}", status.as_u16())));
    }
    if response.content_length().is_some_and(|len| len > MAX_PAGE_BYTES as u64) {
        return Err(Error::External("USDB's answer is too large".into()));
    }
    let bytes =
        response.bytes().await.map_err(|_| Error::External("USDB did not answer".into()))?;
    if bytes.len() > MAX_PAGE_BYTES {
        return Err(Error::External("USDB's answer is too large".into()));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `application/x-www-form-urlencoded` (reqwest is built without its `form` feature).
fn form_body(form: &[(&str, &str)]) -> String {
    let Ok(mut url) = reqwest::Url::parse("http://form.invalid/") else {
        return String::new();
    };
    url.query_pairs_mut().extend_pairs(form);
    url.query().unwrap_or_default().to_owned()
}

fn keep_cookie(cookies: &mut BTreeMap<String, String>, set_cookie: &str) {
    let pair = set_cookie.split(';').next().unwrap_or_default();
    let Some((name, value)) = pair.split_once('=') else { return };
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() {
        return;
    }
    if value.is_empty() || value == "deleted" {
        cookies.remove(name);
    } else {
        cookies.insert(name.to_owned(), value.to_owned());
    }
}

fn cookie_header(cookies: &BTreeMap<String, String>) -> Option<String> {
    (!cookies.is_empty())
        .then(|| cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
}

/// Why a search stopped before it was done.
#[derive(Debug)]
pub(crate) enum Trouble {
    Timeout,
    Failed(Error),
}

/// The most (artist, title) pairs tried for one search.
const MAX_TRIES: usize = 8;

/// "artist - title", split at its first dash with spaces around it.
pub(crate) fn split_at_dash(query: &str) -> Option<(&str, &str)> {
    [" - ", " – ", " — "]
        .iter()
        .find_map(|dash| query.split_once(dash))
        .map(|(artist, title)| (artist.trim(), title.trim()))
        .filter(|(artist, title)| !artist.is_empty() && !title.is_empty())
}

/// The (artist, title) pairs typed words can mean, the likeliest first.
fn tries(query: &str) -> Vec<(String, String)> {
    let query = clean_query(query);
    let pair = |artist: &str, title: &str| (artist.to_owned(), title.to_owned());
    if let Some((artist, title)) = split_at_dash(&query) {
        return vec![pair(artist, title), pair(title, artist)];
    }
    let mut out = vec![pair("", &query), pair(&query, "")];
    let words: Vec<&str> = query.split_whitespace().collect();
    for cut in 1..words.len() {
        let (first, rest) = (words[..cut].join(" "), words[cut..].join(" "));
        out.push(pair(&first, &rest));
        out.push(pair(&rest, &first));
    }
    out.truncate(MAX_TRIES);
    out
}

fn clean_query(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_QUERY_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// The user name on the profile page: `<span class='gen'>Welcome <b>name</b>`.
fn greeted_user(page: &str) -> Option<String> {
    let at = page.find("<td class='row3' colspan='2'>")?;
    let rest = &page[at..];
    let span = rest.find("<span class='gen'>")?;
    let rest = &rest[span..];
    let bold = rest.find("<b>")? + 3;
    let end = rest[bold..].find("</b>")?;
    let name = unescape(rest[bold..bold + end].trim());
    (!name.is_empty() && !name.contains('<')).then_some(name)
}

/// Rows of USDB's song list: `<tr class="list_trN" data-songid="…">` with twelve cells
/// (sample, cover, artist, title, genre, year, edition, golden notes, language, creator,
/// rating, views).
fn parse_song_list(page: &str) -> Vec<UsdbSong> {
    let mut songs = Vec::new();
    let mut rest = page;
    while let Some(at) = rest.find("data-songid=\"") {
        rest = &rest[at + "data-songid=\"".len()..];
        let Some(quote) = rest.find('"') else { break };
        let id = rest[..quote].parse::<i64>().ok();
        let row_end = rest.find("</tr>").unwrap_or(rest.len());
        let row = &rest[..row_end];
        rest = &rest[row_end..];
        let (Some(id), cells) = (id, cells(row)) else { continue };
        if cells.len() < 12 {
            continue;
        }
        let golden = matches!(cells[7].to_lowercase().as_str(), "yes" | "ja" | "oui" | "sí" | "si");
        let rating = raw_cells(row).get(10).and_then(|cell| stars(cell));
        songs.push(UsdbSong {
            id,
            artist: cells[2].clone(),
            title: cells[3].clone(),
            year: cells[5].clone(),
            edition: cells[6].clone(),
            golden,
            language: cells[8].clone(),
            views: cells[11].replace(['.', ','], "").parse().unwrap_or(0),
            rating,
        });
        if songs.len() == MAX_RESULTS {
            break;
        }
    }
    songs
}

/// The HTML inside each `<td>` of a row.
fn raw_cells(row: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = row;
    while let Some(at) = rest.find("<td") {
        rest = &rest[at..];
        let Some(open_end) = rest.find('>') else { break };
        let inner = &rest[open_end + 1..];
        let close = inner.find("</td>").unwrap_or(inner.len());
        out.push(&inner[..close]);
        rest = &inner[close..];
    }
    out
}

/// A rating cell's stars as 0–10 (two per star): full star images count 2, half stars 1,
/// empty ones 0. `None` when the cell shows no stars.
fn stars(cell: &str) -> Option<u8> {
    let mut seen = false;
    let mut halves = 0u8;
    for img in cell.split("<img").skip(1) {
        let src = img.split('>').next().unwrap_or("").to_lowercase();
        if !src.contains("star") {
            continue;
        }
        seen = true;
        if src.contains("half") {
            halves = halves.saturating_add(1);
        } else if !(src.contains("empty") || src.contains("no_star") || src.contains("grey")) {
            halves = halves.saturating_add(2);
        }
    }
    seen.then_some(halves.min(10))
}

/// The text of each `<td>` in a row, tags removed and entities decoded.
fn cells(row: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = row;
    while let Some(at) = rest.find("<td") {
        rest = &rest[at..];
        let Some(open_end) = rest.find('>') else { break };
        let inner = &rest[open_end + 1..];
        let close = inner.find("</td>").unwrap_or(inner.len());
        out.push(unescape(strip_tags(&inner[..close]).trim()));
        rest = &inner[close..];
    }
    out
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// YouTube video ids a page links to or embeds, in page order, each once.
pub(crate) fn youtube_ids(page: &str) -> Vec<String> {
    const MARKERS: [&str; 6] = [
        "youtube.com/embed/",
        "youtube-nocookie.com/embed/",
        "youtube.com/watch?v=",
        "youtube.com/watch?amp;v=",
        "youtube.com/v/",
        "youtu.be/",
    ];
    let id_char = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    let mut found: Vec<(usize, String)> = Vec::new();
    for marker in MARKERS {
        let mut from = 0;
        while let Some(at) = page[from..].find(marker) {
            let start = from + at + marker.len();
            from = start;
            let bytes = page.as_bytes();
            let end = start + 11;
            if end <= bytes.len()
                && bytes[start..end].iter().all(|b| id_char(*b))
                && bytes.get(end).is_none_or(|b| !id_char(*b))
            {
                found.push((start, page[start..end].to_owned()));
            }
        }
    }
    found.sort_by_key(|(at, _)| *at);
    let mut ids: Vec<String> = Vec::new();
    for (_, id) in found {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// The first `<textarea>`'s text (the file on USDB's text page).
fn textarea(page: &str) -> Option<String> {
    let at = page.find("<textarea")?;
    let rest = &page[at..];
    let open_end = rest.find('>')? + 1;
    let close = rest[open_end..].find("</textarea>")?;
    Some(unescape(&rest[open_end..open_end + close]))
}

/// HTML entities: the five XML ones, `&nbsp;`, numeric ones and the letters common in song
/// names. Anything else is left as it is.
fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest[1..].find(';').filter(|&end| end <= 10).map(|end| &rest[1..=end]);
        let decoded = entity.and_then(|e| {
            if let Some(num) = e.strip_prefix("#x").or_else(|| e.strip_prefix("#X")) {
                u32::from_str_radix(num, 16).ok().and_then(char::from_u32)
            } else if let Some(num) = e.strip_prefix('#') {
                num.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                named_entity(e)
            }
        });
        match (entity, decoded) {
            (Some(e), Some(c)) => {
                out.push(c);
                rest = &rest[e.len() + 2..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "Auml" => 'Ä',
        "Ouml" => 'Ö',
        "Uuml" => 'Ü',
        "szlig" => 'ß',
        "aring" => 'å',
        "Aring" => 'Å',
        "eacute" => 'é',
        "egrave" => 'è',
        "Eacute" => 'É',
        "agrave" => 'à',
        "ccedil" => 'ç',
        "ntilde" => 'ñ',
        _ => return None,
    })
}

/// Points the file at `audio` and drops tags for files MBL does not have (video, cover,
/// background, separate vocal/instrumental files). Line ends become `\n`.
pub(crate) fn prepare_txt(raw: &str, audio: &str) -> String {
    let raw = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut out = Vec::new();
    let mut in_header = true;
    let mut audio_written = false;
    let audio_lines = [format!("#AUDIO:{audio}"), format!("#MP3:{audio}")];
    for line in raw.lines() {
        if in_header && !line.starts_with('#') && !line.trim().is_empty() {
            in_header = false;
            if !audio_written {
                out.extend(audio_lines.iter().cloned());
                audio_written = true;
            }
        }
        if in_header && line.starts_with('#') {
            let tag = line[1..].split(':').next().unwrap_or_default().trim().to_ascii_uppercase();
            if FILE_TAGS.contains(&tag.as_str()) {
                if !audio_written {
                    out.extend(audio_lines.iter().cloned());
                    audio_written = true;
                }
                continue;
            }
        }
        out.push(line.to_owned());
    }
    let mut text = out.join("\n");
    text.push('\n');
    text
}

/// Points `raw` at `audio`, checks it is an UltraStar file with notes and writes it to `target`.
async fn save_txt(raw: &str, audio: &Path, target: &Path) -> Result<UsdbSaved> {
    let audio_name = audio
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Error::Validation("The track's file name is not valid text".into()))?;
    save_named(raw, audio_name, target).await
}

/// Points `raw` at the audio named `audio_name`, checks it is an UltraStar file with notes and
/// writes it to `target` (whose folder must exist).
pub(crate) async fn save_named(raw: &str, audio_name: &str, target: &Path) -> Result<UsdbSaved> {
    let text = prepare_txt(raw, audio_name);
    let song = crate::ultrastar::parse(&text)
        .ok_or_else(|| Error::Validation("This is not an UltraStar file (#BPM missing)".into()))?;
    let notes = song.voices.iter().flat_map(|v| &v.lines).map(|l| l.notes.len()).sum();
    if notes == 0 {
        return Err(Error::Validation("The karaoke file has no notes".into()));
    }
    write_file(target, &text).await?;
    Ok(UsdbSaved {
        file: target.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned(),
        notes,
        voices: song.voices.len(),
    })
}

/// Writes through a temporary file in the same folder, so a reader never sees half a file.
async fn write_file(target: &Path, text: &str) -> Result<()> {
    let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("karaoke.txt");
    let temp = target.with_file_name(format!(".{name}.mbl-part"));
    let written = async {
        tokio::fs::write(&temp, text.as_bytes()).await?;
        tokio::fs::rename(&temp, target).await
    }
    .await;
    if let Err(error) = written {
        let _ = tokio::fs::remove_file(&temp).await;
        tracing::warn!(target: "mbl::usdb", %error, path = %target.display(), "could not save the karaoke file");
        return Err(match error.kind() {
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
                Error::Conflict("MBL may not write to the track's folder".into())
            }
            _ => Error::internal(error),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"<table><tr class="list_tr1"
data-songid="123" data-lastchange="1700000000" onclick="x">
<td></td><td onclick="show()"><img src="data/cover/123.jpg" alt=""></td><td>Nob&amp;ody</td>
<td><a href="?link=detail&id=123">Made Up</td>
<td>Pop</td>
<td>1999</td>
<td>SingStar</td>
<td>Yes</td>
<td>English</td>
<td>someone</td>
<td><img src="images/star.png"></td>
<td>1.234</td></tr>
<tr class="list_tr2" data-songid="7" data-lastchange="1"><td>too few</td></tr>
<tr class="list_tr1" data-songid="8" data-lastchange="1"><td><source src="s.mp3"></td><td></td><td>Duo</td>
<td><a href=x>Twice</td><td></td><td></td><td></td><td>Nein</td><td>Deutsch</td><td>a</td><td></td><td>5</td></tr></table>"#;

    #[test]
    fn reads_the_song_list() {
        let songs = parse_song_list(LIST);
        assert_eq!(songs.len(), 2);
        assert_eq!(songs[0].id, 123);
        assert_eq!(songs[0].artist, "Nob&ody");
        assert_eq!(songs[0].title, "Made Up");
        assert_eq!(songs[0].year, "1999");
        assert_eq!(songs[0].edition, "SingStar");
        assert!(songs[0].golden);
        assert_eq!(songs[0].language, "English");
        assert_eq!(songs[0].views, 1234);
        assert_eq!((songs[1].id, songs[1].golden, songs[1].views), (8, false, 5));
        assert_eq!(songs[0].rating, Some(2), "one star image");
    }

    #[test]
    fn a_rating_is_read_from_its_star_images() {
        let cell = r#"<img src="images/star.png"><img src="images/star.png"><img src="images/star.png"><img src="images/half_star.png"><img src="images/empty_star.png">"#;
        assert_eq!(stars(cell), Some(7));
        assert_eq!(stars("<img src=\"images/cover.png\">"), None);
        assert_eq!(stars(""), None);
        assert_eq!(stars(&"<img src=\"star.png\">".repeat(9)), Some(10));
    }

    #[test]
    fn a_chart_order_is_sent_as_usdb_names_it() {
        assert_eq!(UsdbChartOrder::Views.form_value(), "views");
        assert_eq!(UsdbChartOrder::Latest.form_value(), "lastchange");
    }

    #[test]
    fn finds_the_youtube_videos_a_song_page_links_to() {
        let page = r#"<td><iframe src="https://www.youtube.com/embed/Sj_9CiNkkn4?rel=0"></iframe>
            <a href="https://youtu.be/--8mvZzZIcU">fast</a> and again
            <a href="http://www.youtube.com/watch?v=Sj_9CiNkkn4&amp;t=3">it</a>,
            <a href="https://www.youtube.com/watch?v=tooshort">no</a>
            <a href="https://youtu.be/ABCDEFGHIJKLM">too long</a>"#;
        assert_eq!(youtube_ids(page), vec!["Sj_9CiNkkn4".to_owned(), "--8mvZzZIcU".to_owned()]);
        assert!(youtube_ids("<p>no video</p>").is_empty());
    }

    #[test]
    fn reads_the_greeting_and_the_textarea() {
        let profile =
            "<td class='row3' colspan='2'>\n <span class='gen'>Welcome <b>singer&#39;s</b> !";
        assert_eq!(greeted_user(profile).as_deref(), Some("singer's"));
        assert_eq!(greeted_user("<span class='gen'>Welcome, Please login</span>"), None);
        let page = "<form><textarea name=\"txt\" rows=\"25\">#TITLE:A &amp; B\n: 0 1 2 L&auml;\nE</textarea>";
        assert_eq!(textarea(page).as_deref(), Some("#TITLE:A & B\n: 0 1 2 Lä\nE"));
    }

    #[test]
    fn entities_that_are_not_known_stay() {
        assert_eq!(unescape("a &unknown; b &#228; &#xE5; & c"), "a &unknown; b ä å & c");
    }

    #[test]
    fn forms_are_encoded() {
        assert_eq!(
            form_body(&[("user", "a b&c"), ("pass", "ä=1")]),
            "user=a+b%26c&pass=%C3%A4%3D1"
        );
    }

    #[test]
    fn cookies_are_kept_and_removed() {
        let mut jar = BTreeMap::new();
        keep_cookie(&mut jar, "PHPSESSID=abc; path=/; HttpOnly");
        keep_cookie(&mut jar, "ziplock=1; expires=Thu");
        assert_eq!(cookie_header(&jar).as_deref(), Some("PHPSESSID=abc; ziplock=1"));
        keep_cookie(&mut jar, "ziplock=deleted; expires=Thu, 01-Jan-1970");
        assert_eq!(cookie_header(&jar).as_deref(), Some("PHPSESSID=abc"));
    }

    #[test]
    fn the_file_points_at_the_track_and_drops_other_files() {
        let raw = "\u{feff}#ARTIST:Nobody\r\n#TITLE:Made Up\r\n#MP3:Nobody - Made Up.mp3\r\n\
#VIDEO:v=abc,co=x.jpg\r\n#COVER:Nobody - Made Up [CO].jpg\r\n#BPM:240\r\n#GAP:1000\r\n: 0 4 5 La\r\nE\r\n";
        let text = prepare_txt(raw, "01 Made Up.flac");
        assert_eq!(
            text,
            "#ARTIST:Nobody\n#TITLE:Made Up\n#AUDIO:01 Made Up.flac\n#MP3:01 Made Up.flac\n#BPM:240\n#GAP:1000\n: 0 4 5 La\nE\n"
        );
        let song = crate::ultrastar::parse(&text).expect("still parses");
        assert_eq!(song.audio.as_deref(), Some("01 Made Up.flac"));
        // No file tag at all: the audio goes before the first note.
        let bare = prepare_txt("#TITLE:X\n#BPM:300\n: 0 1 1 a\nE\n", "x.ogg");
        assert_eq!(bare, "#TITLE:X\n#BPM:300\n#AUDIO:x.ogg\n#MP3:x.ogg\n: 0 1 1 a\nE\n");
    }
}
