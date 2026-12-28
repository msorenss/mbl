//! The karaoke search: one field, and a choice of where to look. The song book (what the server
//! already has), USDB, LRCLIB (songs with lyrics) and YouTube are asked one at a time, so a
//! client can show each as it answers and a slow one holds nothing up.
//!
//! Everyone who may use WebTV may search; only admins connect the USDB account. A source that
//! fails answers with what it found and a warning, not with an error.

use std::collections::HashSet;
use std::time::Duration;

use mbl_core::{Actor, Error, ItemId, Result};
use mbl_db::Db;
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::karaoke_book as book;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::online::OnlineService;
use crate::online::versions::FoundVideo;
use crate::song_book::{
    BookSong, LyricsFrom, LyricsSourceKind, NotesFrom, NotesSource, SongBookService,
};
use crate::usdb::{Trouble, UsdbService, UsdbSong, split_at_dash};

/// The most hits from one source.
const MAX_HITS: usize = 50;
/// The most videos offered for one song.
const MAX_VIDEOS: usize = 12;
const MAX_QUERY_CHARS: usize = 160;
/// How long one source may take; clients wait 30 s.
const PATIENCE: Duration = Duration::from_secs(25);

/// Where the karaoke search looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum KaraokeSource {
    /// The song book: tracks in the libraries and videos someone played.
    Library,
    /// USDB, the UltraStar song database: karaoke files with notes.
    Usdb,
    /// Songs with lyrics (LRCLIB).
    Songs,
    /// YouTube videos.
    Youtube,
}

/// Why a source cannot be used, or stopped before it was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum KaraokeSearchNoteCode {
    /// An admin has to turn it on or connect an account first.
    NotConfigured,
    /// This account may not use sources outside the server.
    AdminOnly,
    RateLimited,
    /// It took too long; the results are what came in time.
    Timeout,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeSearchNote {
    pub code: KaraokeSearchNoteCode,
    /// In English, for the clients that have no words of their own for the code.
    pub message: String,
}

impl KaraokeSearchNote {
    fn new(code: KaraokeSearchNoteCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    fn timeout() -> Self {
        Self::new(KaraokeSearchNoteCode::Timeout, "It took too long to answer")
    }

    fn of(error: &Error) -> Self {
        let code = match error {
            Error::RateLimited { .. } => KaraokeSearchNoteCode::RateLimited,
            Error::Forbidden => KaraokeSearchNoteCode::AdminOnly,
            _ => KaraokeSearchNoteCode::Failed,
        };
        // What went wrong inside the server is for its log.
        let message = match error {
            Error::Internal(_) => "Something went wrong on the server".to_owned(),
            other => other.to_string(),
        };
        Self::new(code, message)
    }
}

/// A source, and whether the caller can search it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeSourceStatus {
    pub id: KaraokeSource,
    pub available: bool,
    /// Why not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<KaraokeSearchNote>,
}

/// Places the general search can look beside the libraries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SearchSource {
    /// `/api/v1/karaoke/search?source=library`
    KaraokeLibrary,
    /// `/api/v1/karaoke/search?source=usdb`
    KaraokeUsdb,
    /// `/api/v1/karaoke/search?source=songs`
    KaraokeSongs,
    /// `/api/v1/karaoke/search?source=youtube`
    KaraokeYoutube,
    /// `/api/v1/online/search`: the search engines and the plugins that find videos.
    Webtv,
}

/// A place for the general search, and whether the caller can search it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchSourceStatus {
    pub id: SearchSource,
    pub available: bool,
    /// Why it is not available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<KaraokeSearchNote>,
}

#[derive(Debug, Clone, Deserialize, ToSchema, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct KaraokeSearchQuery {
    pub source: KaraokeSource,
    /// Words from the title or the artist, or "artist - title".
    pub q: String,
}

/// Something to sing. With `itemId` it is a track; with `url` a video for WebTV's player;
/// with neither, ask for the song's videos (`/api/v1/karaoke/search/videos`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeHit {
    pub source: KaraokeSource,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// The library's track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    /// The video's page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// `youtube:<id>`, with `url`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    /// The song on USDB, for a hit from there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usdb: Option<UsdbSong>,
    /// Where the notes MBL has for it come from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<NotesFrom>,
    /// The lyrics it is known to have.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<LyricsFrom>,
    /// The voice is separated, so it can be sung over the backing.
    pub backing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_score: Option<i64>,
}

impl KaraokeHit {
    fn new(source: KaraokeSource, title: String) -> Self {
        Self {
            source,
            title,
            artist: None,
            album: None,
            duration_ms: None,
            item_id: None,
            url: None,
            song_key: None,
            usdb: None,
            notes: None,
            lyrics: None,
            backing: false,
            best_score: None,
        }
    }
}

impl From<BookSong> for KaraokeHit {
    fn from(song: BookSong) -> Self {
        Self {
            artist: song.artist,
            album: song.album,
            duration_ms: song.duration_ms,
            item_id: song.item_id,
            url: song.url,
            song_key: song.song_key,
            notes: song.notes,
            lyrics: song.lyrics,
            backing: song.backing,
            best_score: song.best_score,
            ..Self::new(KaraokeSource::Library, song.title)
        }
    }
}

/// One source's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeSearchAnswer {
    pub source: KaraokeSource,
    pub query: String,
    pub results: Vec<KaraokeHit>,
    /// The source could not be asked, or stopped before it was done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<KaraokeSearchNote>,
}

#[derive(Debug, Clone, Deserialize, ToSchema, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeVideoQuery {
    #[serde(default)]
    pub artist: String,
    pub title: String,
    /// USDB's song id, for a song found there: the videos its page names come first.
    #[serde(default)]
    pub usdb_id: Option<i64>,
}

/// A video of a song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeVideo {
    pub url: String,
    pub title: String,
    pub song_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// USDB's page for the song names it, so USDB's notes most likely fit it.
    pub from_usdb: bool,
}

#[derive(Clone)]
pub struct KaraokeSearchService {
    db: Db,
    online: OnlineService,
    usdb: UsdbService,
    song_book: SongBookService,
}

impl std::fmt::Debug for KaraokeSearchService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KaraokeSearchService").finish_non_exhaustive()
    }
}

impl KaraokeSearchService {
    pub fn new(
        db: Db,
        online: OnlineService,
        usdb: UsdbService,
        song_book: SongBookService,
    ) -> Self {
        Self { db, online, usdb, song_book }
    }

    /// The sources in the order to show them, and which of them the caller can search.
    pub async fn sources(&self, actor: &Actor) -> Result<Vec<KaraokeSourceStatus>> {
        let mut out = Vec::new();
        for id in [
            KaraokeSource::Library,
            KaraokeSource::Usdb,
            KaraokeSource::Songs,
            KaraokeSource::Youtube,
        ] {
            let reason = self.closed(actor, id).await?;
            out.push(KaraokeSourceStatus { id, available: reason.is_none(), reason });
        }
        Ok(out)
    }

    /// What the general search can ask beside the libraries, in the order to show it.
    pub async fn everywhere(&self, actor: &Actor) -> Result<Vec<SearchSourceStatus>> {
        let mut out: Vec<_> = self
            .sources(actor)
            .await?
            .into_iter()
            .map(|source| SearchSourceStatus {
                id: match source.id {
                    KaraokeSource::Library => SearchSource::KaraokeLibrary,
                    KaraokeSource::Usdb => SearchSource::KaraokeUsdb,
                    KaraokeSource::Songs => SearchSource::KaraokeSongs,
                    KaraokeSource::Youtube => SearchSource::KaraokeYoutube,
                },
                available: source.available,
                reason: source.reason,
            })
            .collect();
        let reason = if !OnlineService::may_search(actor) {
            Some(KaraokeSearchNote::new(
                KaraokeSearchNoteCode::AdminOnly,
                "This account may not search outside the server",
            ))
        } else if !self.online.is_on().await {
            Some(KaraokeSearchNote::new(
                KaraokeSearchNoteCode::NotConfigured,
                "An admin has not turned on WebTV yet",
            ))
        } else {
            None
        };
        out.push(SearchSourceStatus {
            id: SearchSource::Webtv,
            available: reason.is_none(),
            reason,
        });
        Ok(out)
    }

    /// Why the caller cannot search `source`, if they cannot.
    async fn closed(
        &self,
        actor: &Actor,
        source: KaraokeSource,
    ) -> Result<Option<KaraokeSearchNote>> {
        if source == KaraokeSource::Library {
            return Ok(None);
        }
        if !OnlineService::may_search(actor) {
            return Ok(Some(KaraokeSearchNote::new(
                KaraokeSearchNoteCode::AdminOnly,
                "This account may not search outside the server",
            )));
        }
        let missing = match source {
            KaraokeSource::Library => None,
            KaraokeSource::Usdb if self.usdb.is_connected().await => None,
            KaraokeSource::Usdb => Some("An admin has not connected a USDB account yet"),
            // Their songs are sung to a video.
            _ if !self.online.plays_youtube().await => {
                Some("An admin has not turned on WebTV and YouTube yet")
            }
            KaraokeSource::Songs if !crate::lyrics::searches_songs(&self.db).await? => {
                Some("An admin has not turned on online lyrics yet")
            }
            _ => None,
        };
        Ok(missing
            .map(|message| KaraokeSearchNote::new(KaraokeSearchNoteCode::NotConfigured, message)))
    }

    pub async fn search(
        &self,
        actor: &Actor,
        query: KaraokeSearchQuery,
    ) -> Result<KaraokeSearchAnswer> {
        let source = query.source;
        let text = checked(&query.q)?;
        if let Some(why) = self.closed(actor, source).await? {
            return Ok(KaraokeSearchAnswer {
                source,
                query: text,
                results: Vec::new(),
                warning: Some(why),
            });
        }
        let until = tokio::time::Instant::now() + PATIENCE;
        let (mut results, warning) = match source {
            KaraokeSource::Library => (self.in_library(actor, &text).await?, None),
            KaraokeSource::Usdb => self.on_usdb(actor, &text, until).await?,
            KaraokeSource::Songs => {
                settle(tokio::time::timeout_at(until, self.with_lyrics(actor, &text)).await)
            }
            KaraokeSource::Youtube => {
                settle(tokio::time::timeout_at(until, self.on_youtube(actor, &text)).await)
            }
        };
        if let Some(note) = &warning {
            tracing::info!(target: "mbl::karaoke", ?source, code = ?note.code, message = %note.message, "karaoke search stopped early");
        }
        results.truncate(MAX_HITS);
        Ok(KaraokeSearchAnswer { source, query: text, results, warning })
    }

    async fn in_library(&self, actor: &Actor, query: &str) -> Result<Vec<KaraokeHit>> {
        let words = words(query);
        let songs = self.song_book.book(actor).await?.songs;
        Ok(songs.into_iter().filter(|s| matches(s, &words)).map(KaraokeHit::from).collect())
    }

    async fn on_usdb(
        &self,
        actor: &Actor,
        query: &str,
        until: tokio::time::Instant,
    ) -> Result<(Vec<KaraokeHit>, Option<KaraokeSearchNote>)> {
        let (songs, trouble) = self.usdb.find_by_words(query, until).await;
        let filter = ItemFilter::for_user(actor);
        let videos = self.online.may_sing_videos(actor).await;
        let mut hits = Vec::with_capacity(songs.len());
        for song in songs {
            let marked = self.usdb.chart_marks(&filter, song).await?;
            let url = marked.video_url.filter(|_| videos);
            let notes = marked.track_notes.or_else(|| {
                marked.video_has_this.then(|| NotesFrom {
                    source: NotesSource::Usdb,
                    usdb_id: Some(marked.song.id),
                    edition: Some(marked.song.edition.clone()).filter(|e| !e.is_empty()),
                    creator: None,
                    made_with_ai: false,
                })
            });
            hits.push(KaraokeHit {
                artist: Some(marked.song.artist.clone()),
                item_id: marked.track_id,
                song_key: url.as_deref().and_then(crate::online::songs::song_key_for),
                url,
                notes,
                usdb: Some(marked.song.clone()),
                ..KaraokeHit::new(KaraokeSource::Usdb, marked.song.title)
            });
        }
        let warning = trouble.map(|trouble| match trouble {
            Trouble::Timeout => KaraokeSearchNote::timeout(),
            Trouble::Failed(error) => KaraokeSearchNote::of(&error),
        });
        Ok((hits, warning))
    }

    async fn with_lyrics(&self, actor: &Actor, query: &str) -> Result<Vec<KaraokeHit>> {
        let filter = ItemFilter::for_user(actor);
        let mut hits = Vec::new();
        for song in crate::lyrics::search_songs(&self.db, query, split_at_dash(query)).await? {
            let track = book::track_named(&self.db, &filter, &song.artist, &song.title).await?;
            let (item_id, origin) = track.map_or((None, None), |(id, o)| (Some(id), o));
            hits.push(KaraokeHit {
                artist: Some(song.artist),
                album: song.album,
                duration_ms: song.duration_ms,
                item_id: item_id.map(|ItemId(id)| id),
                notes: origin.map(NotesFrom::from_origin),
                lyrics: Some(LyricsFrom { source: LyricsSourceKind::Lrclib, synced: song.synced }),
                ..KaraokeHit::new(KaraokeSource::Songs, song.title)
            });
        }
        Ok(hits)
    }

    async fn on_youtube(&self, actor: &Actor, query: &str) -> Result<Vec<KaraokeHit>> {
        let mut hits = Vec::new();
        for video in self.online.youtube_videos(actor, query).await? {
            let marks = self.online.marks(video.url.clone(), video.song_key.clone()).await?;
            let file = marks.karaoke_file;
            hits.push(KaraokeHit {
                duration_ms: video.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
                url: Some(video.url),
                song_key: Some(video.song_key),
                notes: marks.notes,
                lyrics: (file || marks.lyrics).then_some(LyricsFrom {
                    source: if file { LyricsSourceKind::Karaoke } else { LyricsSourceKind::Online },
                    synced: file || marks.synced_lyrics,
                }),
                backing: marks.voice_separated,
                best_score: marks.best_score,
                ..KaraokeHit::new(KaraokeSource::Youtube, video.title)
            });
        }
        Ok(hits)
    }

    /// Videos to sing a song to, the best first: those USDB's page for it names, then
    /// YouTube's. Empty when there are none.
    pub async fn videos(
        &self,
        actor: &Actor,
        query: KaraokeVideoQuery,
    ) -> Result<Vec<KaraokeVideo>> {
        if !OnlineService::may_search(actor) {
            return Err(Error::Forbidden);
        }
        let title = checked(&query.title)?;
        let artist =
            if query.artist.trim().is_empty() { String::new() } else { checked(&query.artist)? };
        if query.usdb_id.is_some_and(|id| id <= 0) {
            return Err(Error::Validation("Not a USDB song id".into()));
        }
        let from_usdb = async {
            match query.usdb_id {
                Some(id) if self.usdb.is_connected().await => {
                    self.usdb.videos_of(id).await.unwrap_or_else(|error| {
                        tracing::info!(target: "mbl::karaoke", %error, usdb = id, "could not read the song's videos on USDB");
                        Vec::new()
                    })
                }
                _ => Vec::new(),
            }
        };
        let from_youtube = self.online.videos_of_song(actor, &artist, &title);
        let (named, found) = tokio::join!(
            tokio::time::timeout(PATIENCE, from_usdb),
            tokio::time::timeout(PATIENCE, from_youtube),
        );
        let named = named.unwrap_or_default();
        let found: Vec<FoundVideo> = match found {
            Ok(Ok(found)) => found,
            // USDB's are enough.
            _ if !named.is_empty() => Vec::new(),
            Ok(Err(error)) => return Err(error),
            Err(_) => return Err(Error::Unavailable("YouTube took too long to answer".into())),
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for id in named {
            let song_key = format!("youtube:{id}");
            let known = found.iter().find(|v| v.song_key == song_key);
            let name =
                if artist.is_empty() { title.clone() } else { format!("{artist} – {title}") };
            if seen.insert(song_key.clone()) {
                out.push(KaraokeVideo {
                    url: format!("https://www.youtube.com/watch?v={id}"),
                    title: known.map_or(name, |v| v.title.clone()),
                    duration_ms: known.and_then(|v| v.duration_ms),
                    song_key,
                    from_usdb: true,
                });
            }
        }
        for video in found {
            if seen.insert(video.song_key.clone()) {
                out.push(KaraokeVideo {
                    url: video.url,
                    title: video.title,
                    song_key: video.song_key,
                    duration_ms: video.duration_ms,
                    from_usdb: false,
                });
            }
        }
        out.truncate(MAX_VIDEOS);
        Ok(out)
    }
}

type InTime = std::result::Result<Result<Vec<KaraokeHit>>, tokio::time::error::Elapsed>;

fn settle(answer: InTime) -> (Vec<KaraokeHit>, Option<KaraokeSearchNote>) {
    match answer {
        Ok(Ok(hits)) => (hits, None),
        Ok(Err(error)) => (Vec::new(), Some(KaraokeSearchNote::of(&error))),
        Err(_) => (Vec::new(), Some(KaraokeSearchNote::timeout())),
    }
}

/// The words with single spaces between, when there is something to search for.
fn checked(text: &str) -> Result<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > MAX_QUERY_CHARS
        || !text.chars().any(char::is_alphanumeric)
        || text.chars().any(char::is_control)
    {
        return Err(Error::Validation(format!(
            "Search for 1–{MAX_QUERY_CHARS} characters with a letter or a number"
        )));
    }
    Ok(text)
}

fn words(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .map(str::to_owned)
        .collect()
}

/// Whether every word is in the song's title, artist, album or edition.
fn matches(song: &BookSong, words: &[String]) -> bool {
    let edition = song.notes.as_ref().and_then(|n| n.edition.as_deref());
    let text = [Some(song.title.as_str()), song.artist.as_deref(), song.album.as_deref(), edition]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    words.iter().all(|w| text.contains(w))
}
