//! Songs played from a site, for lyrics and karaoke (plan K7, step Y1). A YouTube video gets
//! the key `youtube:<video id>`; lyrics, the timing shift and karaoke files hang on that key the
//! way they hang on `item_id` for tracks. A song is saved when someone plays it, and only
//! saved songs can be read, so MBL never looks up lyrics for a key nobody played.

use std::path::{Path, PathBuf};

use mbl_core::ItemId;
use mbl_core::online::{OnlinePlayback, OnlineSong};
use mbl_core::plugin_api::OnlineMusic;
use mbl_db::repo::lyrics::TrackLookupMeta;
use mbl_db::repo::online_songs::{self as repo, Timing, TimingSource};

use super::*;
use crate::karaoke_made::{KaraokeMakeStatus, MakeFailure, Place, Song as MadeSong, place};
use crate::lyrics::{LyricsResponse, LyricsSource, SongRef};
use crate::stems::{SongAudio, StemState, StemStatus};
use crate::ultrastar::KaraokeSong;
use crate::usdb::UsdbSaved;

const YOUTUBE: &str = "youtube";
const MAX_TITLE_CHARS: usize = 200;

/// The 11-character id of a YouTube video address (`watch?v=`, `youtu.be/`, shorts, live,
/// embed), or `None` for anything else.
pub fn youtube_video_id(raw: &str) -> Option<String> {
    let url = Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "https" | "http") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).unwrap_or(&host);
    let id = match host {
        "youtu.be" => url.path_segments()?.next()?.to_owned(),
        "youtube.com" | "music.youtube.com" => {
            let mut segments = url.path_segments()?;
            match segments.next()? {
                "watch" => url.query_pairs().find(|(k, _)| k == "v")?.1.into_owned(),
                "shorts" | "live" | "embed" => segments.next()?.to_owned(),
                _ => return None,
            }
        }
        _ => return None,
    };
    valid_video_id(&id).then_some(id)
}

fn valid_video_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The song key for a page address, when it is a video MBL can sing along with.
pub fn song_key_for(url: &str) -> Option<String> {
    youtube_video_id(url).map(|id| format!("{YOUTUBE}:{id}"))
}

/// The video id in a song key; `None` when the key is not one MBL makes.
pub fn video_id(key: &str) -> Option<&str> {
    key.strip_prefix("youtube:").filter(|id| valid_video_id(id))
}

/// The most addresses one lookup reads (a search shows fewer results).
pub const MAX_LOOKUP: usize = 100;

/// Addresses to mark (karaoke K7 Y6a): search results, history, anything with a video link.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SongLookupInput {
    /// Page addresses; those that are not YouTube videos are left out of the answer.
    pub urls: Vec<String>,
}

/// What MBL already has for a video, read from what it keeps (no request to another site).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SongMarks {
    /// The address as it was asked for.
    pub url: String,
    /// `youtube:<video id>`.
    pub song_key: String,
    /// Someone played it, so MBL knows its artist and title.
    pub known: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// An UltraStar file (uploaded or from USDB): notes and points.
    pub karaoke_file: bool,
    /// Where the karaoke file came from (USDB, an upload) and the edition it names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<crate::song_book::NotesFrom>,
    /// Online lyrics are cached for it.
    pub lyrics: bool,
    /// The cached lyrics are timed line by line.
    pub synced_lyrics: bool,
    /// Its voice is separated from the backing (Y5).
    pub voice_separated: bool,
    /// The best score sung to it, when someone has.
    pub best_score: Option<i64>,
    /// A USDB page MBL has read links to this video, so USDB has a file made for it.
    pub usdb_file: bool,
}

impl SongMarks {
    /// Whether there is anything to show.
    pub fn any(&self) -> bool {
        self.karaoke_file
            || self.lyrics
            || self.voice_separated
            || self.best_score.is_some()
            || self.usdb_file
    }
}

/// The marks for the addresses that are videos MBL has something for, in the order asked.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SongLookup {
    pub songs: Vec<SongMarks>,
}

/// Additions to a music video's title that are not part of the song's name.
const NOISE: &[&str] = &[
    "official",
    "video",
    "audio",
    "lyric",
    "lyrics",
    "visualizer",
    "visualiser",
    "remaster",
    "remastered",
    "hd",
    "hq",
    "4k",
    "mv",
    "m/v",
    "live",
    "music",
];

/// Drops a bracketed addition such as "(Official Music Video)" or "[HD]", and a trailing
/// "| Channel" or "- Official Video".
fn clean_title(title: &str) -> String {
    let mut out = String::new();
    let mut rest = title;
    while let Some(start) = rest.find(['(', '[']) {
        let close = if rest.as_bytes()[start] == b'(' { ')' } else { ']' };
        let Some(len) = rest[start..].find(close) else { break };
        let inner = rest[start + 1..start + len].to_lowercase();
        out.push_str(&rest[..start]);
        if !inner.split(|c: char| !c.is_alphanumeric() && c != '/').any(|w| NOISE.contains(&w)) {
            out.push_str(&rest[start..=start + len]);
        }
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    let mut text = out.split('|').next().unwrap_or_default().to_owned();
    // "Song - Official Video" (a dash before an addition only).
    if let Some((head, tail)) = text.rsplit_once(" - ")
        && tail.to_lowercase().split_whitespace().all(|w| NOISE.contains(&w))
    {
        text = head.to_owned();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Artist - Song (Official Video)" → (Some("Artist"), "Song"). A title without a dash is
/// only cleaned.
pub fn split_music_title(title: &str) -> (Option<String>, String) {
    let cleaned = clean_title(title);
    for dash in [" - ", " – ", " — ", " ~ "] {
        if let Some((artist, song)) = cleaned.split_once(dash) {
            let (artist, song) = (artist.trim(), song.trim());
            if !artist.is_empty() && !song.is_empty() {
                return (Some(artist.to_owned()), song.to_owned());
            }
        }
    }
    (None, cleaned)
}

fn short(text: &str) -> Option<String> {
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.chars().filter(|c| !c.is_control()).take(MAX_TITLE_CHARS).collect();
    (!text.is_empty()).then_some(text)
}

/// The song in a page: what the site said about the music first, else the video title split
/// at its dash. `None` when the page is not a video or has no usable title.
pub fn song_for(
    page: &str,
    music: Option<&OnlineMusic>,
    title: Option<&str>,
) -> Option<OnlineSong> {
    let key = song_key_for(page)?;
    let music = music.cloned().unwrap_or_default();
    let (title_artist, title_song) = title.map(split_music_title).unwrap_or((None, String::new()));
    let track = music.track.as_deref().and_then(short).or_else(|| short(&title_song))?;
    let artist = music
        .artist
        .as_deref()
        // yt-dlp joins several artists with ", "; lyrics sites know the first.
        .and_then(|a| short(a.split(", ").next().unwrap_or(a)))
        .or_else(|| title_artist.as_deref().and_then(short));
    let duration_ms = music
        .duration_secs
        .filter(|s| s.is_finite() && *s > 0.0 && *s < 86_400.0)
        .map(|s| (s * 1000.0) as u64);
    Some(OnlineSong {
        key,
        title: track,
        artist,
        album: music.album.as_deref().and_then(short),
        duration_ms,
        version_of: None,
    })
}

/// What lyrics are looked up by. A video's album and length seldom match the record's, and
/// LRCLIB only answers when they do; the timing shift covers a longer intro.
fn lookup_meta(song: &OnlineSong) -> TrackLookupMeta {
    TrackLookupMeta {
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: None,
        duration_secs: None,
        video_secs: song.duration_ms.map(|ms| ms / 1000).filter(|secs| *secs > 0),
    }
}

/// How far words that are moved `now` ms may be moved more, to stay within what is allowed.
fn within(now: i64) -> (i64, i64) {
    let max = crate::lyrics::MAX_LYRICS_OFFSET_MS;
    (-max - now, max - now)
}

/// The shift that puts the file's notes on the separated voice, when one clearly does.
async fn find_timing(
    file: &crate::ultrastar::UltraStar,
    voice: Vec<mbl_analysis::melody::MelodyNote>,
) -> Result<Option<i64>> {
    let notes = file.sung_notes();
    tokio::task::spawn_blocking(move || {
        mbl_analysis::melody::find_shift(&notes, &voice, crate::lyrics::MAX_LYRICS_OFFSET_MS)
    })
    .await
    .map_err(Error::internal)
}

impl OnlineService {
    /// Remembers the song of a page that started playing and names it in the answer. Best
    /// effort: a failure to save only means no lyrics for it.
    pub(super) async fn note_song(
        &self,
        playback: &mut OnlinePlayback,
        request: &mbl_core::online::PlayOnlineEpisode,
        music: Option<&OnlineMusic>,
        title: Option<&str>,
    ) {
        let Some(mut song) = song_for(&request.url, music, title) else { return };
        let known = repo::song(&self.db, &song.key).await.ok().flatten();
        let chosen = match (&request.song, &known) {
            (Some(chosen), _) => Some(chosen.clone()),
            (None, Some(known)) => Self::given_name(known, &request.url, title),
            (None, None) => None,
        };
        if let Some(chosen) = chosen
            && self.is_the_chosen(&song.key, &chosen, title).await
            && let (Some(artist), Some(name)) = (short(&chosen.artist), short(&chosen.title))
        {
            if song.title != name {
                song.album = None;
            }
            song.title = name;
            song.artist = Some(artist);
        }
        // What was found under another name (or not found) says nothing about this song.
        let renamed =
            known.is_some_and(|known| known.title != song.title || known.artist != song.artist);
        if let Some(title) = title {
            song.version_of = self.original_of(&song.key, title).await.unwrap_or_else(|error| {
                tracing::warn!(target: "mbl::online", %error, "could not look for the original song");
                None
            });
        }
        if let Err(error) = repo::save_song(&self.db, &song, mbl_core::time::now_ms()).await {
            tracing::warn!(target: "mbl::online", %error, "could not remember the online song");
            return;
        }
        if renamed {
            let lyrics = repo::forget_cached(&self.db, &song.key).await;
            let miss = mbl_db::repo::usdb_automatic::forget_video_miss(&self.db, &song.key).await;
            if let Err(error) = lyrics.and(miss) {
                tracing::warn!(target: "mbl::online", %error, "could not forget the old lyrics");
            }
        }
        playback.song = Some(song);
    }

    /// Remembers a video nobody has played yet, so that it can be put in a karaoke list or a
    /// room's queue: under the found song's name, or its own title when `artist` is unknown.
    /// Its first play checks the name against the video. False when MBL already knows it.
    pub async fn remember_found(
        &self,
        actor: &Actor,
        key: &str,
        title: &str,
        artist: Option<&str>,
    ) -> Result<bool> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        let id = video_id(key).ok_or(Error::NotFound)?;
        if repo::song(&self.db, key).await?.is_some() {
            return Ok(false);
        }
        if !self.plays_youtube().await {
            return Err(Error::Unavailable("no plugin plays this video".into()));
        }
        let page = format!("https://www.youtube.com/watch?v={id}");
        let music = artist.and_then(short).map(|artist| OnlineMusic {
            track: Some(title.to_owned()),
            artist: Some(artist),
            ..Default::default()
        });
        let mut song = song_for(&page, music.as_ref(), Some(title))
            .ok_or_else(|| Error::Validation("give the video a title".into()))?;
        song.version_of = self.original_of(key, title).await?;
        repo::save_song(&self.db, &song, mbl_core::time::now_ms()).await?;
        Ok(true)
    }

    /// The name a video was given when it was found or chosen (not one made from its own
    /// title), for a play that does not say which song it is: from a list, a room or history.
    fn given_name(
        known: &OnlineSong,
        page: &str,
        title: Option<&str>,
    ) -> Option<mbl_core::online::ChosenSong> {
        let own = song_for(page, None, title);
        if own.is_some_and(|own| own.title == known.title && own.artist == known.artist) {
            return None;
        }
        Some(mbl_core::online::ChosenSong {
            artist: known.artist.clone()?,
            title: known.title.clone(),
            usdb_id: None,
        })
    }

    /// Whether the video can be the song the viewer chose: USDB's page for the song links to
    /// it, or its title has every word of the song's. A name is kept for everyone, so a video
    /// of something else keeps its own.
    async fn is_the_chosen(
        &self,
        key: &str,
        chosen: &mbl_core::online::ChosenSong,
        title: Option<&str>,
    ) -> bool {
        if let Some(id) = video_id(key)
            && let Ok(pages) = mbl_db::repo::usdb_videos::songs_with(&self.db, id).await
            && chosen.usdb_id.map_or(!pages.is_empty(), |wanted| pages.contains(&wanted))
        {
            return true;
        }
        title.is_some_and(|title| super::versions::has_words(title, &chosen.title))
    }

    /// A song someone played (WebTV viewers only).
    pub async fn song(&self, actor: &Actor, key: &str) -> Result<OnlineSong> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        video_id(key).ok_or(Error::NotFound)?;
        repo::song(&self.db, key).await?.ok_or(Error::NotFound)
    }

    /// The song's lyrics: the karaoke file's syllables when there is one, else online lyrics
    /// (when an admin turned them on), with the song's timing shift applied.
    pub async fn song_lyrics(&self, actor: &Actor, key: &str) -> Result<LyricsResponse> {
        let song = self.song(actor, key).await?;
        let file = self.karaoke_file_or_usdb(&song).await;
        if file.is_none()
            && let Some(original) = &song.version_of
            && repo::song(&self.db, original).await?.is_some()
        {
            let mut lyrics = Box::pin(self.song_lyrics(actor, original)).await?;
            let (timing, pending) = self.version_timing(&song.key, original).await?;
            lyrics.song_key = Some(song.key);
            lyrics.offset_ms = 0;
            lyrics.offset_auto = false;
            lyrics.placed_ms = None;
            lyrics.usdb_file = None; // The original's, and rejected there.
            lyrics.made_with_ai = false;
            lyrics.made_rejected = false;
            if lyrics.synced {
                crate::lyrics::shift_lines(&mut lyrics.lines, timing.offset_ms);
                lyrics.offset_ms = timing.offset_ms;
                lyrics.offset_auto = timing.source == TimingSource::Auto;
                lyrics.timing_pending = pending;
            }
            return Ok(lyrics);
        }
        let (offset, offset_auto) = self.timing(&song.key, file.as_ref()).await?;
        let mut usdb_file = None;
        let (synced, source, mut lines) = match file {
            Some(file) if !file.lyric_lines().is_empty() => {
                usdb_file = self.usdb_song_of(&song.key).await?;
                (true, LyricsSource::UltraStar, file.lyric_lines())
            }
            _ => {
                let meta = lookup_meta(&song);
                crate::lyrics::online_lyrics(
                    &self.db,
                    self.plugin_admin.as_ref(),
                    SongRef::Online(&song.key),
                    || async { Ok(Some(meta)) },
                )
                .await?
            }
        };
        // Words for a recording with another intro are moved to where they are sung, once.
        let (offset, offset_auto) = if synced && source != LyricsSource::UltraStar {
            self.timing_of_words(&song.key, &lines).await?.unwrap_or((offset, offset_auto))
        } else {
            (offset, offset_auto)
        };
        let offset_ms = if synced && offset != 0 {
            crate::lyrics::shift_lines(&mut lines, offset);
            offset
        } else {
            0
        };
        let made_song = MadeSong::Online(song.key.clone());
        let mut lyrics = LyricsResponse {
            item_id: ItemId(0),
            song_key: Some(song.key),
            synced,
            source,
            lines,
            offset_ms,
            offset_auto: offset_auto && synced,
            placed_ms: None,
            timing_pending: false,
            usdb_file,
            made_with_ai: false,
            made_rejected: false,
            can_make_karaoke: false,
        };
        if let Some(made) = &self.made
            && source != LyricsSource::UltraStar
        {
            made.tell(actor, &made_song, &mut lyrics).await?;
        }
        Ok(lyrics)
    }

    /// The song's shift and whether MBL found it. Looked for once, the first time a song with a
    /// karaoke file and a separated voice is asked for (Y7b).
    async fn timing(
        &self,
        key: &str,
        file: Option<&crate::ultrastar::UltraStar>,
    ) -> Result<(i64, bool)> {
        if let Some(timing) = repo::timing(&self.db, key).await? {
            return Ok((timing.offset_ms, timing.source == TimingSource::Auto));
        }
        let (Some(file), Some(stems)) = (file, &self.stems) else { return Ok((0, false)) };
        let Some(voice) = stems.song_notes(key).await else { return Ok((0, false)) };
        let found = find_timing(file, voice).await?;
        let source = if found.is_some() { TimingSource::Auto } else { TimingSource::NotFound };
        let timing = Timing { offset_ms: found.unwrap_or(0), transpose: 0, source };
        repo::set_timing(&self.db, key, timing).await?;
        tracing::info!(target: "mbl::lyrics", song = %key, offset_ms = ?found, "looked for the lyrics timing");
        Ok((found.unwrap_or(0), found.is_some()))
    }

    /// The shift that puts a video's lyrics on its singing, looked for once, when MBL has the
    /// voice and may make the song's karaoke file. `None` when it was looked for before, or
    /// cannot be.
    async fn timing_of_words(
        &self,
        key: &str,
        lines: &[crate::lyrics::LyricLine],
    ) -> Result<Option<(i64, bool)>> {
        let (Some(made), Some(stems)) = (&self.made, &self.stems) else { return Ok(None) };
        if repo::timing(&self.db, key).await?.is_some()
            || !made.wanted(&MadeSong::Online(key.to_owned())).await?
        {
            return Ok(None);
        }
        let Some(voice) = stems.song_notes(key).await else { return Ok(None) };
        let (offset_ms, source) = match place(lines, voice, within(0)).await? {
            Place::Fits => return Ok(None),
            Place::Moved(by) => (by, TimingSource::Auto),
            Place::Nowhere => (0, TimingSource::NotFound),
        };
        repo::set_timing(&self.db, key, Timing { offset_ms, transpose: 0, source }).await?;
        tracing::info!(target: "mbl::lyrics", song = %key, offset_ms, ?source, "looked for the place of the words");
        Ok(Some((offset_ms, source == TimingSource::Auto)))
    }

    /// Before a karaoke file is made because somebody asked: when the words do not fit the
    /// video's voice, looks for another place for them, and then for the lyrics of a recording
    /// as long as the video. Keeps what fits, and gives the lyrics to make the file from.
    async fn fit_words(
        &self,
        actor: &Actor,
        song: &OnlineSong,
        lyrics: LyricsResponse,
        voice: &[mbl_analysis::melody::MelodyNote],
    ) -> Result<LyricsResponse> {
        if !lyrics.synced
            || lyrics.source == LyricsSource::UltraStar
            || lyrics.made_with_ai
            || voice.is_empty()
        {
            return Ok(lyrics);
        }
        let now = lyrics.offset_ms;
        // A time set by hand stays when the words fit there, or clearly nowhere else.
        let by_hand = now != 0 && !lyrics.offset_auto;
        if by_hand && place(&lyrics.lines, voice.to_vec(), (0, 0)).await? == Place::Fits {
            return Ok(lyrics);
        }
        let moved = match place(&lyrics.lines, voice.to_vec(), within(now)).await? {
            Place::Fits => return Ok(lyrics),
            Place::Moved(by) => Some(now + by),
            Place::Nowhere => None,
        };
        let mut found = moved;
        if found.is_none() && !by_hand {
            for (text, lines) in crate::lyrics::other_texts(&self.db, &lookup_meta(song)).await? {
                found = match place(&lines, voice.to_vec(), within(0)).await? {
                    Place::Fits => Some(0),
                    Place::Moved(by) => Some(by),
                    Place::Nowhere => continue,
                };
                crate::lyrics::keep_text(&self.db, &song.key, &text).await;
                break;
            }
        }
        let Some(offset_ms) = found else { return Ok(lyrics) };
        let timing = Timing { offset_ms, transpose: 0, source: TimingSource::Auto };
        repo::set_timing(&self.db, &song.key, timing).await?;
        tracing::info!(target: "mbl::lyrics", song = %song.key, offset_ms, other_text = moved.is_none(), "words placed on the voice");
        self.song_lyrics(actor, &song.key).await
    }

    /// Finds the song's shift again, in place of the one that is set (admins).
    pub async fn find_song_offset(&self, actor: &Actor, key: &str) -> Result<i64> {
        actor.require_admin()?;
        let song = self.song(actor, key).await?;
        let file = self.karaoke_file(&song.key).await;
        if file.is_none()
            && let Some(original) = &song.version_of
        {
            let old = repo::timing(&self.db, &song.key).await?;
            let Some(found) = self.line_up(&song.key, original).await? else {
                if let Some(old) = old {
                    repo::set_timing(&self.db, &song.key, old).await?;
                }
                return Err(Error::Validation(
                    "The music in this video does not follow the original's, or is played at another speed. Set the timing by hand, or choose another version."
                        .into(),
                ));
            };
            return Ok(found.shift_ms);
        }
        let voice = match &self.stems {
            Some(stems) => stems.song_notes(&song.key).await,
            None => None,
        }
        .ok_or_else(|| Error::Validation("Separate the video's voice first".into()))?;
        let Some(file) = file else {
            // Without a karaoke file the words themselves are matched with the voice.
            let lyrics = self.song_lyrics(actor, &song.key).await?;
            let lyrics = self.fit_words(actor, &song, lyrics, &voice).await?;
            if lyrics.synced && place(&lyrics.lines, voice, (0, 0)).await? == Place::Fits {
                return Ok(lyrics.offset_ms);
            }
            return Err(Error::Validation(
                "The lyrics do not match the voice in this video. Set the timing by hand, or add a karaoke file from USDB."
                    .into(),
            ));
        };
        let found = find_timing(&file, voice).await?.ok_or_else(|| {
            Error::Validation(
                "The karaoke file's notes do not match the voice in this video. Set the timing by hand, or choose another file."
                    .into(),
            )
        })?;
        let timing = Timing { offset_ms: found, transpose: 0, source: TimingSource::Auto };
        repo::set_timing(&self.db, &song.key, timing).await?;
        Ok(found)
    }

    /// A new karaoke file: a shift found for the old one, or set by hand for it, gives way to
    /// one that fits the new file.
    async fn retime(&self, key: &str) -> Result<()> {
        let old = repo::timing(&self.db, key).await?;
        if old.is_none() {
            return Ok(()); // Found when the song is next asked for.
        }
        let voice = match &self.stems {
            Some(stems) => stems.song_notes(key).await,
            None => None,
        };
        let (Some(file), Some(voice)) = (self.karaoke_file(key).await, voice) else {
            return Ok(());
        };
        let (offset_ms, source) = match find_timing(&file, voice).await? {
            Some(found) => (found, TimingSource::Auto),
            None if old.is_some_and(|t| t.source == TimingSource::Admin) => return Ok(()),
            None => (0, TimingSource::NotFound),
        };
        repo::set_timing(&self.db, key, Timing { offset_ms, transpose: 0, source }).await
    }

    /// Voice separation for videos (karaoke K7 Y5).
    pub fn with_stems(mut self, stems: crate::stems::StemService) -> Self {
        self.stems = Some(stems);
        self
    }

    /// Karaoke files MBL makes itself.
    pub fn with_made(mut self, made: crate::karaoke_made::KaraokeMadeService) -> Self {
        self.made = Some(made);
        self
    }

    /// Karaoke files from USDB without anyone choosing them.
    pub fn with_usdb(mut self, usdb: crate::usdb::UsdbService) -> Self {
        self.usdb = Some(usdb);
        self
    }

    fn stems(&self) -> Result<&crate::stems::StemService> {
        self.stems.as_ref().ok_or_else(|| Error::Unavailable("no voice separation".into()))
    }

    /// Whether the video's voice is separated, on its way, or can be.
    pub async fn song_stems(&self, actor: &Actor, key: &str) -> Result<StemStatus> {
        let song = self.song(actor, key).await?;
        Ok(self.stems()?.song_status(&song.key, actor.is_admin).await)
    }

    /// Separate the video's voice in the background (admins, when turned on): the extractor
    /// plugin gives the address of its sound, which the job fetches once.
    pub async fn separate_song(
        &self,
        actor: &Actor,
        key: &str,
        model: Option<crate::stems::StemModelId>,
    ) -> Result<StemStatus> {
        actor.require_admin()?;
        let song = self.song(actor, key).await?;
        let stems = self.stems()?;
        let status = stems.song_status(&song.key, true).await;
        if !status.can_separate || crate::stems::StemService::nothing_to_do(&status, model) {
            // Nothing to fetch: `request_song` gives the status, or says what is missing.
            let nothing = SongAudio { url: String::new(), headers: Vec::new() };
            return stems.request_song(&song.key, nothing, model).await;
        }
        let audio = self.song_audio(&song.key).await?;
        stems.request_song(&song.key, audio, model).await
    }

    /// The video a karaoke file is made for: the original, for a karaoke version that borrows
    /// its notes.
    async fn made_for(&self, actor: &Actor, key: &str) -> Result<OnlineSong> {
        let song = self.song(actor, key).await?;
        if let Some(original) = &song.version_of
            && self.karaoke_file_or_usdb(&song).await.is_none()
            && let Some(original) = repo::song(&self.db, original).await?
        {
            return Ok(original);
        }
        Ok(song)
    }

    fn made(&self) -> Result<&crate::karaoke_made::KaraokeMadeService> {
        self.made.as_ref().ok_or_else(|| Error::Unavailable("no karaoke files".into()))
    }

    /// How far the video's karaoke file has come.
    pub async fn song_make_status(&self, actor: &Actor, key: &str) -> Result<KaraokeMakeStatus> {
        let song = self.made_for(actor, key).await?;
        let stems = self.stems()?.song_status(&song.key, actor.is_admin).await;
        self.made()?.make_status(&MadeSong::Online(song.key), &stems).await
    }

    /// Makes the video's karaoke file (admins), and separates its voice first when needed.
    pub async fn make_song(&self, actor: &Actor, key: &str) -> Result<KaraokeMakeStatus> {
        actor.require_admin()?;
        let song = self.made_for(actor, key).await?;
        let (made, stems) = (self.made()?, self.stems()?);
        let made_song = MadeSong::Online(song.key.clone());
        if made.is_working(&made_song) {
            return self.song_make_status(actor, key).await;
        }
        let lyrics = match self.song_lyrics(actor, &song.key).await {
            Err(Error::NotFound) => None,
            other => Some(other?),
        };
        let voice = stems.song_notes(&song.key).await;
        let lyrics = match (lyrics, &voice) {
            (Some(lyrics), Some(voice)) => Some(self.fit_words(actor, &song, lyrics, voice).await?),
            (lyrics, _) => lyrics,
        };
        if !made.begin(&made_song, lyrics, voice).await? {
            let status = stems.song_status(&song.key, true).await;
            if !status.engine_installed {
                made.fail(&made_song, MakeFailure::NotInstalled);
            } else if !status.can_separate {
                made.fail(&made_song, MakeFailure::VideosOff);
            } else {
                match self.separate_song(actor, &song.key, None).await {
                    Ok(_) => self.finish_song(actor.clone(), song.key.clone()),
                    Err(error) => {
                        made.fail(&made_song, MakeFailure::Failed);
                        return Err(error);
                    }
                }
            }
        }
        self.song_make_status(actor, key).await
    }

    /// Makes the file once the video's voice is there.
    fn finish_song(&self, actor: Actor, key: String) {
        let this = self.clone();
        tokio::spawn(async move {
            let song = MadeSong::Online(key.clone());
            let (Ok(made), Ok(stems)) = (this.made(), this.stems()) else { return };
            while stems.song_status(&key, true).await.is_on_its_way() {
                tokio::time::sleep(crate::karaoke_made::LOOK_AGAIN).await;
            }
            let made_file = async {
                let Some(voice) = stems.song_notes(&key).await else { return Ok(false) };
                let lyrics = this.song_lyrics(&actor, &key).await?;
                let lyrics = match this.song(&actor, &key).await {
                    Ok(video) => this.fit_words(&actor, &video, lyrics, &voice).await?,
                    Err(_) => lyrics,
                };
                made.begin(&song, Some(lyrics), Some(voice)).await
            };
            made.finish(&song, made_file.await);
        });
    }

    /// The video's backing track (its sound without the singer), when separated.
    pub async fn song_backing(&self, actor: &Actor, key: &str) -> Result<PathBuf> {
        let song = self.song(actor, key).await?;
        self.stems()?.song_backing(&song.key).await
    }

    /// Where the video's sound is, from the extractor plugin for its site.
    pub(super) async fn song_audio(&self, key: &str) -> Result<SongAudio> {
        use mbl_core::plugin_api::{Capability, OnlineResolveInput, OnlineResolveOutput};
        let id = video_id(key).ok_or(Error::NotFound)?;
        let page = format!("https://www.youtube.com/watch?v={id}");
        let admin = self
            .plugin_admin
            .as_ref()
            .ok_or_else(|| Error::Unavailable("Plugins are not available on this server".into()))?;
        let extractors = admin.host().extractors_for("www.youtube.com").await;
        if extractors.is_empty() {
            return Err(Error::Validation(
                "Add the yt-dlp plugin first (Plugins → Online sources → Setup guide)".into(),
            ));
        }
        let mut last = Error::External("The plugin found no sound for this video".into());
        for plugin in extractors {
            let settings = admin.settings_for(&plugin).await;
            let input =
                OnlineResolveInput { url: page.clone(), wanted: None, separate_audio: true };
            match admin
                .host()
                .call_as::<_, OnlineResolveOutput>(
                    &plugin,
                    Capability::OnlineResolve,
                    "resolve",
                    settings,
                    &input,
                )
                .await
            {
                Ok(found) => {
                    if let Some(stream) = found.streams.into_iter().next() {
                        let headers = super::http::stream_headers(&stream.headers)
                            .into_iter()
                            .map(|(n, v)| (n.to_owned(), v))
                            .collect();
                        return Ok(SongAudio {
                            url: stream.audio_url.unwrap_or(stream.url),
                            headers,
                        });
                    }
                }
                Err(error) => {
                    last = Error::External(format!("The plugin could not read the video: {error}"))
                }
            }
        }
        Err(last)
    }

    /// The song's karaoke notes: its UltraStar file, else the melody of its separated voice
    /// in the lines of its lyrics; not found without either.
    pub async fn song_karaoke(&self, actor: &Actor, key: &str) -> Result<KaraokeSong> {
        let song = self.song(actor, key).await?;
        let Some(file) = self.karaoke_file_or_usdb(&song).await else {
            if let Some(original) = &song.version_of
                && repo::song(&self.db, original).await?.is_some()
            {
                let mut notes = Box::pin(self.song_karaoke(actor, original)).await?;
                let (timing, _) = self.version_timing(&song.key, original).await?;
                crate::lyrics::move_song(&mut notes, timing.offset_ms);
                notes.transpose(timing.transpose);
                notes.song_key = Some(song.key);
                return Ok(notes);
            }
            let notes = match &self.stems {
                Some(stems) => stems.song_notes(&song.key).await,
                None => None,
            };
            let Some(notes) = notes else {
                // Made on another server, where the voice was.
                let imported = match &self.made {
                    Some(made) => made.imported(&MadeSong::Online(song.key)).await?,
                    None => None,
                };
                return imported.ok_or(Error::NotFound);
            };
            let lyrics = self.song_lyrics(actor, &song.key).await.ok().filter(|l| l.synced);
            if let (Some(made), Some(lyrics)) = (&self.made, &lyrics)
                && let Some(file) = made.for_video(&song.key, notes.clone(), lyrics).await?
            {
                return Ok(file);
            }
            let starts: Vec<u64> = lyrics
                .map(|l| l.lines.iter().filter_map(|l| l.start_ms).collect())
                .unwrap_or_default();
            let mut from_voice = crate::stems::song_from_notes(ItemId(0), &notes, &starts);
            from_voice.song_key = Some(song.key);
            return Ok(from_voice);
        };
        if let Some(made) = &self.made {
            made.replaced(&MadeSong::Online(song.key.clone())).await?;
        }
        let mut notes = file.song(ItemId(0));
        let (offset, _) = self.timing(&song.key, Some(&file)).await?;
        notes.song_key = Some(song.key);
        crate::lyrics::shift_song(&mut notes, offset);
        Ok(notes)
    }

    /// Sets the song's lyrics shift (admins).
    pub async fn set_song_offset(&self, actor: &Actor, key: &str, offset_ms: i64) -> Result<i64> {
        actor.require_admin()?;
        let song = self.song(actor, key).await?;
        let max = match song.version_of {
            Some(_) => super::versions::MAX_SHIFT_MS,
            None => crate::lyrics::MAX_LYRICS_OFFSET_MS,
        };
        crate::lyrics::check_offset_within(offset_ms, max)?;
        // The key a karaoke version is played in stays as it was found.
        let transpose = repo::timing(&self.db, &song.key).await?.map_or(0, |t| t.transpose);
        let timing = Timing { offset_ms, transpose, source: TimingSource::Admin };
        repo::set_timing(&self.db, &song.key, timing).await?;
        tracing::info!(target: "mbl::lyrics", song = %song.key, offset_ms, "lyrics timing changed");
        Ok(offset_ms)
    }

    /// Saves an UltraStar file for the song (admins); a conflict when it has one and `replace`
    /// is not set.
    pub async fn upload_song_karaoke(
        &self,
        actor: &Actor,
        key: &str,
        bytes: &[u8],
        replace: bool,
    ) -> Result<UsdbSaved> {
        actor.require_admin()?;
        let song = self.song(actor, key).await?;
        if bytes.len() > crate::usdb::MAX_TXT_BYTES {
            return Err(Error::Validation(
                "The karaoke file is too large (512 KiB at most)".into(),
            ));
        }
        self.save_song_karaoke(&song.key, &crate::ultrastar::decode(bytes), replace, "upload", None)
            .await
    }

    /// Saves a karaoke file from USDB for the song (admins; the text from
    /// `UsdbService::song_text` for USDB song `usdb_id`). USDB's own faults are reported as
    /// USDB's.
    pub async fn use_usdb_text(
        &self,
        actor: &Actor,
        key: &str,
        usdb_id: i64,
        text: &str,
        replace: bool,
    ) -> Result<UsdbSaved> {
        actor.require_admin()?;
        let song = self.song(actor, key).await?;
        self.save_song_karaoke(&song.key, text, replace, "usdb", Some(usdb_id)).await.map_err(|e| {
            match e {
                Error::Validation(text) => Error::External(format!("USDB's file: {text}")),
                other => other,
            }
        })
    }

    /// The USDB song the video's karaoke file is from, when it is from USDB.
    async fn usdb_song_of(&self, key: &str) -> Result<Option<i64>> {
        let origin = mbl_db::repo::karaoke_book::video_origin(&self.db, key).await?;
        Ok(origin.filter(|o| o.source == "usdb").and_then(|o| o.usdb_id))
    }

    /// Takes away the video's karaoke file from USDB song `song_id`, and does not fetch that one
    /// for it again by itself (admins). The next one that fits is looked for when the song is
    /// asked for again. Not found when the video uses another file.
    pub async fn reject_usdb_file(&self, actor: &Actor, key: &str, song_id: i64) -> Result<()> {
        actor.require_admin()?;
        let song = self.song(actor, key).await?;
        if self.usdb_song_of(&song.key).await? != Some(song_id) {
            return Err(Error::NotFound);
        }
        match tokio::fs::remove_file(self.karaoke_path(&song.key).await?).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::internal(error));
            }
            _ => {}
        }
        let now = mbl_core::time::now_ms();
        mbl_db::repo::usdb_automatic::reject_video(&self.db, &song.key, song_id, now).await?;
        tracing::info!(target: "mbl::usdb", song = %song.key, usdb = song_id, "karaoke file rejected");
        Ok(())
    }

    /// Whether the caller may see videos in the song book (WebTV is on and open to them).
    pub async fn may_sing_videos(&self, actor: &Actor) -> bool {
        Self::authorize(actor).is_ok() && self.require_enabled().await.is_ok()
    }

    /// Whether MBL keeps a karaoke file for the video.
    pub async fn has_karaoke_file(&self, key: &str) -> bool {
        match self.karaoke_path(key).await {
            Ok(path) => tokio::fs::try_exists(&path).await.unwrap_or(false),
            Err(_) => false,
        }
    }

    /// Where the video's karaoke file came from, when MBL keeps one.
    async fn notes_from(&self, key: &str) -> Result<Option<crate::song_book::NotesFrom>> {
        if !self.has_karaoke_file(key).await {
            return Ok(None);
        }
        let origin = mbl_db::repo::karaoke_book::video_origin(&self.db, key).await?;
        Ok(Some(crate::song_book::NotesFrom::from_origin(origin.unwrap_or_default())))
    }

    /// Saves a karaoke file from another server for a song MBL knows (admins).
    pub(crate) async fn import_karaoke(
        &self,
        actor: &Actor,
        key: &str,
        text: &str,
        usdb_id: Option<i64>,
        replace: bool,
    ) -> Result<()> {
        actor.require_admin()?;
        let source = if usdb_id.is_some() { "usdb" } else { "upload" };
        self.save_song_karaoke(key, text, replace, source, usdb_id).await.map(|_| ())
    }

    /// Remembers a song that came with files from another server, unless MBL knows it.
    pub(crate) async fn import_song(&self, actor: &Actor, song: OnlineSong) -> Result<()> {
        if !actor.is_admin {
            Self::authorize(actor)?;
            self.require_enabled().await?;
        }
        video_id(&song.key).ok_or(Error::NotFound)?;
        if repo::song(&self.db, &song.key).await?.is_some() {
            return Ok(());
        }
        let song = OnlineSong {
            title: short(&song.title).ok_or(Error::NotFound)?,
            artist: song.artist.as_deref().and_then(short),
            album: song.album.as_deref().and_then(short),
            version_of: song.version_of.filter(|of| *of != song.key && video_id(of).is_some()),
            ..song
        };
        repo::save_song(&self.db, &song, mbl_core::time::now_ms()).await
    }

    /// The video's karaoke file, whether it is there or not.
    pub(crate) async fn karaoke_file_path(&self, key: &str) -> Result<PathBuf> {
        self.karaoke_path(key).await
    }

    async fn save_song_karaoke(
        &self,
        key: &str,
        text: &str,
        replace: bool,
        source: &str,
        usdb_id: Option<i64>,
    ) -> Result<UsdbSaved> {
        let target = self.karaoke_path(key).await?;
        if !replace && tokio::fs::try_exists(&target).await.unwrap_or(false) {
            return Err(Error::Conflict("This video already has a karaoke file".into()));
        }
        let folder = target.parent().unwrap_or(Path::new("."));
        tokio::fs::create_dir_all(folder).await.map_err(Error::internal)?;
        let audio = target.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_owned();
        let saved = crate::usdb::save_named(text, &audio, &target).await?;
        let header = mbl_parser::ultrastar::header(text).unwrap_or_default();
        let origin = mbl_db::repo::karaoke_book::Origin {
            source: source.to_owned(),
            usdb_id,
            edition: header.edition,
            creator: header.creator,
        };
        mbl_db::repo::karaoke_book::save_video_origin(
            &self.db,
            key,
            &origin,
            mbl_core::time::now_ms(),
        )
        .await?;
        self.retime(key).await?;
        tracing::info!(target: "mbl::usdb", song = %key, notes = saved.notes, "karaoke file saved for an online song");
        Ok(saved)
    }

    /// Marks search results and other video addresses with what MBL has for each (karaoke K7
    /// Y6a): a karaoke file, lyrics, a separated voice, a best score, a USDB file made for it.
    /// Only reads what the server keeps; videos with nothing are left out.
    pub async fn lookup_songs(&self, actor: &Actor, input: SongLookupInput) -> Result<SongLookup> {
        Self::authorize(actor)?;
        self.require_enabled().await?;
        if input.urls.len() > MAX_LOOKUP {
            return Err(Error::Validation(format!("At most {MAX_LOOKUP} addresses at a time")));
        }
        let mut seen = std::collections::HashSet::new();
        let mut songs = Vec::new();
        for url in input.urls {
            let Some(key) = song_key_for(&url) else { continue };
            if !seen.insert(key.clone()) {
                continue;
            }
            let marks = self.marks(url, key).await?;
            if marks.any() {
                songs.push(marks);
            }
        }
        Ok(SongLookup { songs })
    }

    pub(crate) async fn marks(&self, url: String, key: String) -> Result<SongMarks> {
        let id = video_id(&key).unwrap_or_default().to_owned();
        let song = repo::song(&self.db, &key).await?;
        let lyrics = match &song {
            Some(_) => repo::get_cached(&self.db, &key).await?.filter(|c| c.provider.is_some()),
            None => None,
        };
        let best_score = match &song {
            Some(_) => repo::top_scores(&self.db, &key).await?.first().map(|s| s.score),
            None => None,
        };
        let notes = self.notes_from(&key).await?;
        let karaoke_file = notes.is_some();
        let voice_separated = match &self.stems {
            Some(stems) => stems.song_status(&key, false).await.state == StemState::Ready,
            None => false,
        };
        let usdb_file = !mbl_db::repo::usdb_videos::songs_with(&self.db, &id).await?.is_empty();
        Ok(SongMarks {
            url,
            song_key: key,
            known: song.is_some(),
            title: song.as_ref().map(|s| s.title.clone()),
            artist: song.and_then(|s| s.artist),
            karaoke_file,
            notes,
            synced_lyrics: lyrics.as_ref().is_some_and(|l| l.synced),
            lyrics: lyrics.is_some(),
            voice_separated,
            best_score,
            usdb_file,
        })
    }

    /// `<data dir>/karaoke/youtube/<video id>.txt`.
    async fn karaoke_path(&self, key: &str) -> Result<PathBuf> {
        let id = video_id(key).ok_or(Error::NotFound)?;
        let file = mbl_db::repo::maintenance::db_file(&self.db)
            .await?
            .ok_or_else(|| Error::Validation("The database is not a file".into()))?;
        Ok(Path::new(&file)
            .parent()
            .unwrap_or(Path::new("."))
            .join("karaoke")
            .join(YOUTUBE)
            .join(format!("{id}.txt")))
    }

    /// The song's karaoke file, looked for on USDB when it has none and an admin has turned that
    /// on. A karaoke version of a song MBL knows uses that song's file instead.
    async fn karaoke_file_or_usdb(&self, song: &OnlineSong) -> Option<crate::ultrastar::UltraStar> {
        if let Some(file) = self.karaoke_file(&song.key).await {
            return Some(file);
        }
        if let Some(original) = &song.version_of
            && repo::song(&self.db, original).await.ok()?.is_some()
        {
            return None;
        }
        let usdb = self.usdb.as_ref()?;
        let artist = song.artist.clone()?;
        let missed = mbl_db::repo::usdb_automatic::video_miss(&self.db, &song.key).await.ok()?;
        if missed.is_some_and(crate::usdb::automatic::still_missing) || !usdb.is_automatic().await {
            return None;
        }
        let wanted = crate::usdb::automatic::WantedSong {
            artist,
            title: song.title.clone(),
            duration_ms: song.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
            video: video_id(&song.key).map(str::to_owned),
            rejected: mbl_db::repo::usdb_automatic::rejected_for_video(&self.db, &song.key)
                .await
                .ok()?,
        };
        let (service, source, key) = (self.clone(), usdb.clone(), song.key.clone());
        usdb.once(&song.key, crate::usdb::automatic::VIDEO_WAIT, async move {
            let Some((id, text)) = source.find_file(&wanted).await? else {
                let now = mbl_core::time::now_ms();
                return mbl_db::repo::usdb_automatic::save_video_miss(&service.db, &key, now).await;
            };
            match service.save_song_karaoke(&key, &text, false, "usdb", Some(id)).await {
                Ok(_) => {
                    tracing::info!(target: "mbl::usdb", song = %key, usdb = id, "karaoke file fetched");
                    Ok(())
                }
                Err(Error::Conflict(_)) => Ok(()), // Someone chose a file meanwhile.
                Err(error) => Err(error),
            }
        })
        .await;
        self.karaoke_file(&song.key).await
    }

    async fn karaoke_file(&self, key: &str) -> Option<crate::ultrastar::UltraStar> {
        let path = self.karaoke_path(key).await.ok()?;
        let bytes = tokio::fs::read(&path).await.ok()?;
        if bytes.len() > crate::usdb::MAX_TXT_BYTES {
            return None;
        }
        crate::ultrastar::parse(&crate::ultrastar::decode(&bytes))
    }
}

#[cfg(test)]
mod song_tests {
    use super::*;

    #[test]
    fn youtube_addresses_give_their_video_id() {
        let id = Some("Sj_9CiNkkn4".to_owned());
        assert_eq!(youtube_video_id("https://www.youtube.com/watch?v=Sj_9CiNkkn4&t=3"), id);
        assert_eq!(youtube_video_id("https://youtu.be/Sj_9CiNkkn4?si=x"), id);
        assert_eq!(youtube_video_id("https://m.youtube.com/shorts/Sj_9CiNkkn4"), id);
        assert_eq!(youtube_video_id("https://music.youtube.com/watch?v=Sj_9CiNkkn4"), id);
        assert_eq!(youtube_video_id("https://www.youtube.com/embed/Sj_9CiNkkn4"), id);
        assert_eq!(youtube_video_id("https://www.youtube.com/watch?v=short"), None);
        assert_eq!(youtube_video_id("https://www.youtube.com/channel/Sj_9CiNkkn4"), None);
        assert_eq!(youtube_video_id("https://vimeo.com/watch?v=Sj_9CiNkkn4"), None);
        assert_eq!(youtube_video_id("https://youtube.com.evil.example/watch?v=Sj_9CiNkkn4"), None);
        assert_eq!(
            song_key_for("https://youtu.be/Sj_9CiNkkn4").as_deref(),
            Some("youtube:Sj_9CiNkkn4")
        );
        assert_eq!(video_id("youtube:Sj_9CiNkkn4"), Some("Sj_9CiNkkn4"));
        assert_eq!(video_id("youtube:../../etc"), None);
        assert_eq!(video_id("vimeo:Sj_9CiNkkn4"), None);
    }

    #[test]
    fn music_video_titles_split_into_artist_and_song() {
        let split = |t: &str| split_music_title(t);
        assert_eq!(
            split("ABBA - Waterloo (Official Music Video)"),
            (Some("ABBA".into()), "Waterloo".into())
        );
        assert_eq!(
            split("Queen – Bohemian Rhapsody [Official Video Remastered]"),
            (Some("Queen".into()), "Bohemian Rhapsody".into())
        );
        assert_eq!(
            split("Daft Punk - Get Lucky (feat. Pharrell) | Official"),
            (Some("Daft Punk".into()), "Get Lucky (feat. Pharrell)".into())
        );
        assert_eq!(
            split("Adele - Hello (Live at the BBC)"),
            (Some("Adele".into()), "Hello".into())
        );
        assert_eq!(split("Song Without Artist (Lyrics)"), (None, "Song Without Artist".into()));
        assert_eq!(split("Toto - Africa - Official Video"), (Some("Toto".into()), "Africa".into()));
    }

    #[test]
    fn the_sites_music_details_win_over_the_title() {
        let music = OnlineMusic {
            artist: Some("ABBA, Benny Andersson".into()),
            track: Some("Waterloo".into()),
            album: Some("Waterloo".into()),
            duration_secs: Some(166.5),
        };
        let page = "https://www.youtube.com/watch?v=Sj_9CiNkkn4";
        let song = song_for(page, Some(&music), Some("Something else entirely")).unwrap();
        assert_eq!(song.key, "youtube:Sj_9CiNkkn4");
        assert_eq!((song.artist.as_deref(), song.title.as_str()), (Some("ABBA"), "Waterloo"));
        assert_eq!(song.duration_ms, Some(166_500));

        let from_title = song_for(page, None, Some("ABBA - Waterloo (Official Video)")).unwrap();
        assert_eq!(
            (from_title.artist.as_deref(), from_title.title.as_str()),
            (Some("ABBA"), "Waterloo")
        );
        assert!(song_for("https://example.com/video", None, Some("A - B")).is_none());
        assert!(song_for(page, None, None).is_none());
    }
}
