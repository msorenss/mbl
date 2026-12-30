//! Karaoke files MBL makes itself, by itself when an admin has turned that on (off from the
//! start), or when an admin asks for one song: the notes of the separated voice with the words of timed lyrics laid on them
//! (`mbl_analysis::karaoke_file`, the only part that knows how).
//!
//! A file beside the music, an upload and one from USDB always go first; the callers ask here
//! only when there is none. The first time someone opens such a song for karaoke, or puts it
//! in a list or a room's queue, its voice is separated in the background when the server has
//! nothing better to do. The file is then made at the next question, in a moment. It is made
//! again when the lyrics, the voice or the method changed. A video's voice is only
//! fetched when an admin asks; else its file is made once it has been separated for other
//! reasons. The switch only decides what is made unasked: a file that is made is used.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use mbl_analysis::karaoke_file::{self, MadeFile, TimedLine, TimedWord};
use mbl_analysis::melody::MelodyNote;
use mbl_core::{Actor, Error, ItemId, Result};
use mbl_db::Db;
use mbl_db::repo::karaoke_made::{self as repo, Made};
use mbl_db::repo::settings::SettingsRepo;
use mbl_jobs::{ActivityProbe, JobCtx, JobHandler, JobQueue, Priority, kinds};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

pub use repo::Song;

use crate::lyrics::{LyricLine, LyricsResponse, LyricsSource};
use crate::stems::{StemService, StemState, StemStatus};
use crate::ultrastar::{KaraokeLine, KaraokeNote, KaraokeSong, KaraokeVoice, NoteKind};

/// The switch (`"true"`; off when missing).
const KEY: &str = "karaoke.made_files";
/// Whether singers get points on made notes; the user chose no (2026-12-28), as even a flawless
/// singer got only about 60 % of them. Clients are told with `noPoints`. Turned on, the points are
/// still no high score, and the texts that say "give no points" need changing.
const GIVES_POINTS: bool = false;
/// Songs waiting for their voice at a time; more are asked for again when they are opened.
const MAX_WAITING: usize = 200;

/// Whether MBL makes karaoke files by itself. Files that are made are used in any case.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeMadeSetting {
    pub enabled: bool,
    /// A model for voice separation and ONNX Runtime are installed on the server (read only).
    #[serde(default)]
    pub engine_installed: bool,
    /// Songs that have a file MBL made (read only).
    #[serde(default)]
    pub songs: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MakeState {
    /// Nobody has asked for it since the server started, and there is no file.
    None,
    /// Waiting for its turn to have the voice separated.
    Queued,
    Separating,
    Making,
    Ready,
    Failed,
}

/// Why no karaoke file could be made. More may come: show an unknown one as `failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MakeFailure {
    /// The words do not seem to belong to this recording.
    WordsDoNotFit,
    /// No singing was found.
    NoVoice,
    /// No model for voice separation is installed.
    NotInstalled,
    /// Voice separation for videos is turned off.
    VideosOff,
    NoTimedLyrics,
    /// The separation failed; the server's log says why.
    Failed,
}

/// How far a karaoke file asked for with the button has come.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeMakeStatus {
    pub state: MakeState,
    /// Share of the whole work done (0–1), while separating or making.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    /// Only when it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<MakeFailure>,
}

/// How often it is looked whether an asked-for voice is ready.
pub(crate) const LOOK_AGAIN: Duration = Duration::from_millis(500);
/// The separation's share of the work; the notes and words take a second or two.
const SEPARATING_SHARE: f32 = 0.95;

/// What has become of a file somebody asked for.
#[derive(Debug, Clone, Copy)]
enum Asked {
    Working,
    Failed(MakeFailure),
}

/// Nobody hears a smaller move of the words than this.
const SMALL_MOVE_MS: i64 = 100;

/// What a look at a song's words and its voice says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Fits,
    /// They fit when they are moved this much.
    Moved(i64),
    Nowhere,
}

/// Whether the words fit the singing where they are, or `from..=to` ms from there. A place that
/// is clearly better comes before one that will do.
pub(crate) async fn place(
    lines: &[LyricLine],
    voice: Vec<MelodyNote>,
    (from, to): (i64, i64),
) -> Result<Place> {
    let lines = timed_lines(lines);
    tokio::task::spawn_blocking(move || {
        if let Some(by) = karaoke_file::find_place(&lines, &voice)
            && by.abs() > SMALL_MOVE_MS
            && (from..=to).contains(&by)
            && karaoke_file::make(&karaoke_file::moved(&lines, by), &voice).is_good()
        {
            return Place::Moved(by);
        }
        if karaoke_file::make(&lines, &voice).is_good() { Place::Fits } else { Place::Nowhere }
    })
    .await
    .map_err(Error::internal)
}

/// Behind one pointer: it is copied into services that are themselves copied into many others,
/// and larger ones make the tests run out of stack.
#[derive(Clone)]
pub struct KaraokeMadeService(Arc<Inner>);

pub struct Inner {
    db: Db,
    stems: StemService,
    jobs: Option<JobQueue>,
    /// Lyrics plugins.
    plugins: Option<crate::plugin_admin::PluginAdminService>,
    waiting: Mutex<HashSet<ItemId>>,
    /// The files asked for with the button since the server started, until they are ready.
    asked: Mutex<HashMap<Song, Asked>>,
}

impl std::ops::Deref for KaraokeMadeService {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl std::fmt::Debug for KaraokeMadeService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KaraokeMadeService").finish_non_exhaustive()
    }
}

pub(crate) async fn is_on(db: &Db) -> Result<bool> {
    Ok(SettingsRepo::new(db.clone()).get(KEY).await?.as_deref() == Some("true"))
}

/// Whether the song is sung from a file MBL made: its points are no high score. A karaoke
/// version of a video is sung from the original's.
pub(crate) async fn in_use(db: &Db, song: &Song) -> Result<bool> {
    let original = match song {
        Song::Online(key) => repo::original_of(db, key).await?.map(Song::Online),
        Song::Item(_) => None,
    };
    let made = repo::get(db, original.as_ref().unwrap_or(song)).await?;
    Ok(made.is_some_and(|made| made.lines.is_some()))
}

/// The tracks and videos sung from a file MBL made, for the song book.
pub(crate) async fn in_use_all(db: &Db) -> Result<(HashSet<ItemId>, HashSet<String>)> {
    repo::songs(db).await
}

/// Whether a file can be made from these lyrics: timed, and not a karaoke file's already.
fn usable(lyrics: &LyricsResponse) -> bool {
    lyrics.synced && lyrics.source != LyricsSource::UltraStar
}

/// `made_from` of a file made on another server: this one cannot tell what it was made from, so
/// it is kept until the method is newer and the voice is here.
const IMPORTED: &str = "imported";
/// More lines than any song has.
const MAX_IMPORTED_LINES: usize = 5_000;

fn timed_lines(lines: &[LyricLine]) -> Vec<TimedLine> {
    let mut lines: Vec<TimedLine> = lines
        .iter()
        .filter_map(|line| {
            let words = if line.words.is_empty() {
                line.text
                    .split_whitespace()
                    .map(|text| TimedWord { start_ms: None, text: text.to_owned() })
                    .collect()
            } else {
                line.words
                    .iter()
                    .filter(|w| !w.text.trim().is_empty())
                    .map(|w| TimedWord {
                        start_ms: Some(w.start_ms),
                        text: w.text.trim().to_owned(),
                    })
                    .collect()
            };
            Some(TimedLine { start_ms: line.start_ms?, words })
        })
        .collect();
    lines.sort_by_key(|line| line.start_ms);
    lines
}

/// Whether an admin has set the time of the words, by ear.
fn set_by_hand(lyrics: &LyricsResponse) -> bool {
    lyrics.offset_ms != 0 && !lyrics.offset_auto
}

/// What a file is made from, short enough to keep.
fn made_from(lines: &[TimedLine], notes: &[MelodyNote], by_hand: bool) -> Result<String> {
    let mut bytes = serde_json::to_vec(&(lines, notes)).map_err(Error::internal)?;
    if by_hand {
        bytes.extend(b"by hand");
    }
    Ok(Sha256::digest(&bytes).iter().take(16).map(|b| format!("{b:02x}")).collect())
}

/// The file's lines, or `None` when it is too poor to sing from.
fn good_lines(made: MadeFile) -> Option<Vec<KaraokeLine>> {
    if !made.is_good() {
        return None;
    }
    let lines: Vec<KaraokeLine> = made
        .lines
        .into_iter()
        .filter_map(|notes| {
            let start_ms = notes.first()?.start_ms;
            let end_ms = notes.iter().map(|n| n.start_ms + n.duration_ms).max()?;
            let notes = notes
                .into_iter()
                .map(|n| KaraokeNote {
                    start_ms: n.start_ms,
                    duration_ms: n.duration_ms,
                    pitch: n.midi - 60,
                    text: n.text,
                    // Every client draws these without a pitch and gives no points for them.
                    kind: if n.no_pitch { NoteKind::Freestyle } else { NoteKind::Normal },
                })
                .collect();
            Some(KaraokeLine { start_ms, end_ms, notes })
        })
        .collect();
    (!lines.is_empty()).then_some(lines)
}

fn song_of(song: &Song, lines: Vec<KaraokeLine>) -> KaraokeSong {
    let sung = |n: &&KaraokeNote| n.kind != NoteKind::Freestyle;
    let pitches = || lines.iter().flat_map(|l| &l.notes).filter(sung).map(|n| n.pitch);
    let (min_pitch, max_pitch) = (pitches().min().unwrap_or(0), pitches().max().unwrap_or(0));
    let (item_id, song_key) = match song {
        Song::Item(id) => (*id, None),
        Song::Online(key) => (ItemId(0), Some(key.clone())),
    };
    KaraokeSong {
        item_id,
        song_key,
        voices: vec![KaraokeVoice { name: None, lines }],
        min_pitch,
        max_pitch,
        from_vocals: false,
        made_with_ai: true,
        no_points: !GIVES_POINTS,
    }
}

impl KaraokeMadeService {
    pub fn new(
        db: Db,
        stems: StemService,
        jobs: Option<JobQueue>,
        plugins: Option<crate::plugin_admin::PluginAdminService>,
    ) -> Self {
        Self(Arc::new(Inner {
            db,
            stems,
            jobs,
            plugins,
            waiting: Mutex::default(),
            asked: Mutex::default(),
        }))
    }

    pub async fn setting(&self, actor: &Actor) -> Result<KaraokeMadeSetting> {
        actor.require_admin()?;
        let (items, videos) = repo::songs(&self.db).await?;
        Ok(KaraokeMadeSetting {
            enabled: is_on(&self.db).await?,
            engine_installed: self.stems.engine_installed().await,
            songs: u32::try_from(items.len() + videos.len()).unwrap_or(u32::MAX),
        })
    }

    /// Turns it on or off (admins). Off, no more files are made unasked; those made are used.
    pub async fn set(&self, actor: &Actor, enabled: bool) -> Result<KaraokeMadeSetting> {
        actor.require_admin()?;
        if enabled && !self.stems.engine_installed().await {
            return Err(Error::Validation(
                "Install a model for voice separation on the AI page first".into(),
            ));
        }
        SettingsRepo::new(self.db.clone()).set(KEY, if enabled { "true" } else { "false" }).await?;
        self.setting(actor).await
    }

    /// The file for a track without one of its own, which the caller may see. `None` when it
    /// cannot be made, waits for the voice (asked for here), or is not made as that is off.
    pub async fn for_item(&self, actor: &Actor, item: ItemId) -> Result<Option<KaraokeSong>> {
        if !self.wanted(&Song::Item(item)).await? {
            return Ok(None);
        }
        let plugins = self.plugins.as_ref();
        let lyrics = match crate::lyrics::lyrics_for_item(&self.db, plugins, actor, item).await {
            Err(Error::NotFound) => return self.imported(&Song::Item(item)).await,
            other => other?,
        };
        let song = Song::Item(item);
        if !usable(&lyrics) {
            return self.imported(&song).await;
        }
        match self.stems.voice(actor, item).await? {
            Some(notes) => self.make(&song, notes, &lyrics).await,
            None => {
                let row = repo::get(&self.db, &song).await?;
                if !row.is_some_and(|m| {
                    m.rejected || (m.made_from == IMPORTED && m.method >= karaoke_file::METHOD)
                }) {
                    self.ask_for_voice(item).await?;
                }
                self.imported(&song).await
            }
        }
    }

    /// Tracks that will be sung soon (a list, a room's queue): their voices are asked for. Never
    /// fails: they can be sung without.
    pub fn prepare(&self, actor: &Actor, items: Vec<ItemId>) {
        if items.is_empty() {
            return;
        }
        let (this, actor) = (self.clone(), actor.clone());
        tokio::spawn(async move {
            for item in items {
                if let Err(error) = this.for_item(&actor, item).await {
                    tracing::warn!(target: "mbl::karaoke", item = item.0, %error, "could not prepare a karaoke file");
                }
            }
        });
    }

    /// The same for a video, from its separated voice.
    pub async fn for_video(
        &self,
        key: &str,
        voice: Vec<MelodyNote>,
        lyrics: &LyricsResponse,
    ) -> Result<Option<KaraokeSong>> {
        let song = Song::Online(key.to_owned());
        if !usable(lyrics) || !self.wanted(&song).await? {
            return Ok(None);
        }
        self.make(&song, voice, lyrics).await
    }

    /// Whether the song has a made file, or may get one unasked.
    pub(crate) async fn wanted(&self, song: &Song) -> Result<bool> {
        Ok(is_on(&self.db).await?
            || repo::get(&self.db, song).await?.is_some_and(|made| made.lines.is_some()))
    }

    fn set_asked(&self, song: &Song, asked: Option<Asked>) {
        if let Ok(mut all) = self.asked.lock() {
            match asked {
                Some(asked) => all.insert(song.clone(), asked),
                None => all.remove(song),
            };
        }
    }

    /// Whether the song's file is on its way because somebody asked for it.
    pub(crate) fn is_working(&self, song: &Song) -> bool {
        self.asked.lock().is_ok_and(|all| matches!(all.get(song), Some(Asked::Working)))
    }

    pub(crate) fn fail(&self, song: &Song, why: MakeFailure) {
        self.set_asked(song, Some(Asked::Failed(why)));
    }

    /// Makes an asked-for file when that can be done, or keeps why not. False when the voice
    /// has to be separated first. The caller has checked that the actor is an admin who may
    /// see the song.
    pub(crate) async fn begin(
        &self,
        song: &Song,
        lyrics: Option<LyricsResponse>,
        voice: Option<Vec<MelodyNote>>,
    ) -> Result<bool> {
        let Some(lyrics) = lyrics.filter(|l| l.synced) else {
            self.fail(song, MakeFailure::NoTimedLyrics);
            return Ok(true);
        };
        if lyrics.source == LyricsSource::UltraStar {
            self.set_asked(song, None);
            return Ok(true);
        }
        let kept = repo::get(&self.db, song).await?;
        if kept.as_ref().is_some_and(|made| made.lines.is_some()) {
            self.set_asked(song, None);
            return Ok(true);
        }
        if kept.is_some_and(|made| made.rejected) {
            repo::forget(&self.db, song).await?;
        }
        self.set_asked(song, Some(Asked::Working));
        let Some(voice) = voice else { return Ok(false) };
        if voice.is_empty() {
            self.fail(song, MakeFailure::NoVoice);
            return Ok(true);
        }
        match self.make(song, voice, &lyrics).await {
            Ok(Some(_)) => self.set_asked(song, None),
            Ok(None) => self.fail(song, MakeFailure::WordsDoNotFit),
            Err(error) => {
                self.fail(song, MakeFailure::Failed);
                return Err(error);
            }
        }
        Ok(true)
    }

    /// Ends the work on an asked-for file: `outcome` is what [`Self::begin`] said once the
    /// separation had ended.
    pub(crate) fn finish(&self, song: &Song, outcome: Result<bool>) {
        match outcome {
            Ok(true) => {}
            Ok(false) => self.fail(song, MakeFailure::Failed),
            Err(error) => {
                tracing::warn!(target: "mbl::karaoke", ?song, %error, "could not make a karaoke file");
                self.fail(song, MakeFailure::Failed);
            }
        }
    }

    pub(crate) async fn make_status(
        &self,
        song: &Song,
        stems: &StemStatus,
    ) -> Result<KaraokeMakeStatus> {
        let asked = self.asked.lock().ok().and_then(|all| all.get(song).copied());
        let (state, progress, reason) = match asked {
            Some(Asked::Failed(why)) => (MakeState::Failed, None, Some(why)),
            Some(Asked::Working) => match stems.state {
                StemState::Queued => (MakeState::Queued, None, None),
                StemState::Running => {
                    let done = stems.progress.unwrap_or(0.0) * SEPARATING_SHARE;
                    (MakeState::Separating, Some(done), None)
                }
                _ => (MakeState::Making, Some(SEPARATING_SHARE), None),
            },
            None if repo::get(&self.db, song).await?.is_some_and(|m| m.lines.is_some()) => {
                (MakeState::Ready, None, None)
            }
            None => (MakeState::None, None, None),
        };
        Ok(KaraokeMakeStatus { state, progress, reason })
    }

    /// How far the track's karaoke file has come.
    pub async fn item_make_status(&self, actor: &Actor, item: ItemId) -> Result<KaraokeMakeStatus> {
        let stems = self.stems.status(actor, item).await?;
        self.make_status(&Song::Item(item), &stems).await
    }

    /// Makes the track's karaoke file (admins), and separates its voice first when needed.
    pub async fn make_item(&self, actor: &Actor, item: ItemId) -> Result<KaraokeMakeStatus> {
        actor.require_admin()?;
        let song = Song::Item(item);
        let voice = self.stems.voice(actor, item).await?;
        if self.is_working(&song) {
            return self.item_make_status(actor, item).await;
        }
        if !self.begin(&song, self.lyrics(actor, item).await?, voice).await? {
            if !self.stems.engine_installed().await {
                self.fail(&song, MakeFailure::NotInstalled);
            } else if let Err(error) = self.stems.request(actor, item, None).await {
                self.fail(&song, MakeFailure::Failed);
                return Err(error);
            } else {
                self.finish_item(actor.clone(), item);
            }
        }
        self.item_make_status(actor, item).await
    }

    async fn lyrics(&self, actor: &Actor, item: ItemId) -> Result<Option<LyricsResponse>> {
        let plugins = self.plugins.as_ref();
        match crate::lyrics::lyrics_for_item(&self.db, plugins, actor, item).await {
            Err(Error::NotFound) => Ok(None),
            other => other.map(Some),
        }
    }

    /// Makes the file once the track's voice is there.
    fn finish_item(&self, actor: Actor, item: ItemId) {
        let this = self.clone();
        tokio::spawn(async move {
            let made_file = async {
                loop {
                    let status = this.stems.status(&actor, item).await?;
                    if status.state == StemState::None {
                        // The song was being separated aside, which stops when something plays.
                        this.stems.request(&actor, item, None).await?;
                    } else if !status.is_on_its_way() {
                        break;
                    }
                    tokio::time::sleep(LOOK_AGAIN).await;
                }
                let Some(voice) = this.stems.voice(&actor, item).await? else { return Ok(false) };
                let lyrics = this.lyrics(&actor, item).await?;
                this.begin(&Song::Item(item), lyrics, Some(voice)).await
            };
            this.finish(&Song::Item(item), made_file.await);
        });
    }

    /// The kept file, when it is made from the same things in the same way; else a new one.
    async fn make(
        &self,
        song: &Song,
        voice: Vec<MelodyNote>,
        lyrics: &LyricsResponse,
    ) -> Result<Option<KaraokeSong>> {
        let lines = timed_lines(&lyrics.lines);
        let by_hand = set_by_hand(lyrics);
        let from = made_from(&lines, &voice, by_hand)?;
        let kept = repo::get(&self.db, song).await?;
        // Moved since it was matched, the song is that much off.
        let placed = kept.as_ref().filter(|made| made.lines.is_some()).and_then(|m| m.placed_ms);
        let placed = placed.filter(|_| !lyrics.offset_auto).unwrap_or(lyrics.offset_ms);
        if let Some(kept) = kept
            && (kept.rejected
                || (kept.method >= karaoke_file::METHOD
                    && (kept.made_from == from || kept.made_from == IMPORTED)))
        {
            let Some(text) = kept.lines else { return Ok(None) };
            if let Ok(lines) = serde_json::from_str(&text) {
                return Ok(Some(song_of(song, lines)));
            }
        }
        let mut made = tokio::task::spawn_blocking(move || karaoke_file::make(&lines, &voice))
            .await
            .map_err(Error::internal)?;
        // Somebody has heard where the words belong; they still have to cover the singing.
        made.in_place |= by_hand;
        let (covered, on_start, used) = (made.covered, made.on_start, made.used);
        let (one_tone, fit, in_place) = (made.one_tone, made.fit, made.in_place);
        let lines = good_lines(made);
        let text =
            lines.as_ref().map(serde_json::to_string).transpose().map_err(Error::internal)?;
        let row = Made {
            method: karaoke_file::METHOD,
            made_from: from,
            lines: text,
            rejected: false,
            placed_ms: Some(placed),
        };
        repo::save(&self.db, song, &row, mbl_core::time::now_ms()).await?;
        tracing::info!(target: "mbl::karaoke", ?song, covered, on_start, used, one_tone, fit, in_place, by_hand, good = lines.is_some(), "karaoke file made");
        Ok(lines.map(|lines| song_of(song, lines)))
    }

    /// The file that came from another server, for a song without a separated voice here.
    pub(crate) async fn imported(&self, song: &Song) -> Result<Option<KaraokeSong>> {
        let row = repo::get(&self.db, song).await?.filter(|made| made.made_from == IMPORTED);
        let lines = row.and_then(|made| serde_json::from_str(&made.lines?).ok());
        Ok(lines.map(|lines| song_of(song, lines)))
    }

    /// Saves a file made on another server with `method` (admins).
    pub(crate) async fn import(
        &self,
        actor: &Actor,
        song: &Song,
        method: u32,
        lines: &[u8],
    ) -> Result<()> {
        actor.require_admin()?;
        let bad = || Error::Validation("the karaoke file is damaged".into());
        let lines: Vec<KaraokeLine> = serde_json::from_slice(lines).map_err(|_| bad())?;
        if lines.is_empty() || lines.len() > MAX_IMPORTED_LINES {
            return Err(bad());
        }
        let made = Made {
            // Not a later one than this server has: a new method here makes it again.
            method: method.min(karaoke_file::METHOD),
            made_from: IMPORTED.into(),
            lines: Some(serde_json::to_string(&lines).map_err(Error::internal)?),
            rejected: false,
            placed_ms: None,
        };
        repo::save(&self.db, song, &made, mbl_core::time::now_ms()).await
    }

    /// Another file is used for the song now, so the made one goes.
    pub async fn replaced(&self, song: &Song) -> Result<()> {
        if repo::get(&self.db, song).await?.is_some_and(|made| made.lines.is_some()) {
            repo::forget(&self.db, song).await?;
        }
        Ok(())
    }

    /// Tells with the song's lyrics whether it is sung from a made file, whether an admin
    /// rejected one, and whether the caller may have one made.
    pub(crate) async fn tell(
        &self,
        actor: &Actor,
        song: &Song,
        lyrics: &mut LyricsResponse,
    ) -> Result<()> {
        let kept = repo::get(&self.db, song).await?;
        lyrics.made_with_ai = kept.as_ref().is_some_and(|made| made.lines.is_some());
        let placed = kept.as_ref().filter(|made| made.lines.is_some()).and_then(|m| m.placed_ms);
        lyrics.placed_ms = placed.map(|at| if lyrics.offset_auto { lyrics.offset_ms } else { at });
        lyrics.made_rejected = kept.is_some_and(|made| made.rejected);
        lyrics.can_make_karaoke =
            actor.is_admin && usable(lyrics) && !lyrics.made_with_ai && !lyrics.made_rejected;
        Ok(())
    }

    /// Takes the made file away for everyone (admins). It stays away, also with a better method,
    /// until an admin lets it be made again ([`Self::allow`]).
    /// Not found when the song has none. The caller has checked that the actor may see it.
    pub async fn reject(&self, actor: &Actor, song: &Song) -> Result<()> {
        actor.require_admin()?;
        if !repo::reject(&self.db, song).await? {
            return Err(Error::NotFound);
        }
        tracing::info!(target: "mbl::karaoke", ?song, "made karaoke file rejected");
        Ok(())
    }

    /// Lets the song's file be made again (admins).
    pub async fn allow(&self, actor: &Actor, song: &Song) -> Result<()> {
        actor.require_admin()?;
        repo::forget(&self.db, song).await.map(|_| ())
    }

    /// Queues the track's separation for when there is nothing better to do, once.
    async fn ask_for_voice(&self, item: ItemId) -> Result<()> {
        let Some(jobs) = &self.jobs else { return Ok(()) };
        if !is_on(&self.db).await? || !self.stems.engine_installed().await || self.stems.tried(item)
        {
            return Ok(());
        }
        {
            let Ok(mut waiting) = self.waiting.lock() else { return Ok(()) };
            if waiting.len() >= MAX_WAITING || !waiting.insert(item) {
                return Ok(());
            }
        }
        let queued = jobs
            .enqueue(kinds::KARAOKE_MADE, &serde_json::json!({ "itemId": item.0 }), Priority::Idle)
            .await;
        if queued.is_err() {
            self.done(item);
        }
        queued.map(|_| ())
    }

    fn done(&self, item: ItemId) {
        if let Ok(mut waiting) = self.waiting.lock() {
            waiting.remove(&item);
        }
    }
}

/// `karaoke.made` (`{"itemId": n}`): separates a track's voice for its file. One song at a
/// time; it stops when somebody plays something or the computer is hot, and waits when there
/// is too little memory.
pub struct KaraokeMadeJobHandler {
    pub made: KaraokeMadeService,
    pub playback: crate::PlaybackService,
}

impl KaraokeMadeJobHandler {
    fn busy(&self) -> bool {
        self.playback.playback_active() || self.playback.thermal_throttled()
    }
}

#[async_trait]
impl JobHandler for KaraokeMadeJobHandler {
    fn kind(&self) -> &'static str {
        kinds::KARAOKE_MADE
    }

    async fn run(&self, ctx: JobCtx, payload: serde_json::Value) -> Result<()> {
        let item = ItemId(
            payload["itemId"]
                .as_i64()
                .ok_or_else(|| Error::Validation("a karaoke file without itemId".into()))?,
        );
        // Turned off since, or somebody asked for the same separation and it is on its way.
        if !is_on(&self.made.db).await? || self.made.stems.is_working(item) {
            self.made.done(item);
            return Ok(());
        }
        if self.busy() || !self.made.stems.has_memory().await {
            // Not tried again at once: another song needs as much memory.
            tokio::select! {
                () = ctx.cancel.cancelled() => {}
                () = tokio::time::sleep(Duration::from_secs(30)) => {}
            }
            return Err(mbl_jobs::yield_to_idle());
        }
        let (token, playback) = (ctx.cancel.clone(), self.playback.clone());
        let stop = Arc::new(move || {
            token.is_cancelled() || playback.playback_active() || playback.thermal_throttled()
        });
        let outcome = self.made.stems.run_aside(item, stop).await;
        if outcome.is_err() && (self.busy() || ctx.cancel.is_cancelled()) {
            return Err(mbl_jobs::yield_to_idle());
        }
        self.made.done(item);
        match outcome {
            // The track was removed meanwhile.
            Err(Error::NotFound) => Ok(()),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start_ms: u64, text: &str) -> LyricLine {
        LyricLine { start_ms: Some(start_ms), text: text.into(), words: Vec::new() }
    }

    #[test]
    fn a_change_in_the_lyrics_or_the_voice_is_seen() {
        let voice = [MelodyNote { start_ms: 0, duration_ms: 400, midi: 60 }];
        let lines = timed_lines(&[line(5000, "so far"), line(0, "la la")]);
        assert_eq!(lines[0].words.len(), 2, "in the order they are sung");
        let first = made_from(&lines, &voice, false).unwrap();
        assert_eq!(first, made_from(&lines, &voice, false).unwrap());
        assert_ne!(first, made_from(&lines[..1], &voice, false).unwrap());
        assert_ne!(first, made_from(&lines, &[], false).unwrap());
        assert_ne!(first, made_from(&lines, &voice, true).unwrap());
    }

    #[test]
    fn a_file_where_most_words_have_no_note_is_not_used() {
        let voice = [60, 64, 62].map(|midi| MelodyNote {
            start_ms: (midi as u64 - 60) * 200,
            duration_ms: 350,
            midi,
        });
        let mut voice = voice.to_vec();
        voice.sort_by_key(|n| n.start_ms);
        let lines = timed_lines(&[line(0, "la la la"), line(20_000, "one two three four")]);
        assert!(good_lines(karaoke_file::make(&lines, &voice)).is_none());
        let song = song_of(
            &Song::Item(ItemId(3)),
            good_lines(karaoke_file::make(&lines[..1], &voice)).unwrap(),
        );
        assert!(song.made_with_ai && !song.from_vocals);
        assert_eq!((song.min_pitch, song.max_pitch), (0, 4));
        assert_eq!(song.voices[0].lines[0].notes[0].text, "la ");
    }

    #[test]
    fn a_word_without_a_note_is_shown_without_a_pitch() {
        let note = |start_ms, midi, text: &str, no_pitch| karaoke_file::MadeNote {
            start_ms,
            duration_ms: 300,
            midi,
            text: text.into(),
            no_pitch,
        };
        let made = MadeFile {
            method: karaoke_file::METHOD,
            lines: vec![vec![note(0, 70, "one ", true), note(500, 64, "two ", false)]],
            covered: 1.0,
            on_start: 1.0,
            used: 1.0,
            one_tone: 0.2,
            fit: None,
            in_place: false,
        };
        let song = song_of(&Song::Item(ItemId(3)), good_lines(made).unwrap());
        let notes = &song.voices[0].lines[0].notes;
        assert_eq!((notes[0].kind, notes[1].kind), (NoteKind::Freestyle, NoteKind::Normal));
        assert_eq!((song.min_pitch, song.max_pitch), (4, 4), "it has no part in the range");
    }
}
