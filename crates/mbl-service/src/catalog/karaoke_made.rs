//! Karaoke files MBL makes itself, when an admin has turned it on (off from the start): the
//! notes of the separated voice with the words of timed lyrics laid on them
//! (`mbl_analysis::karaoke_file`, the only part that knows how).
//!
//! A file beside the music, an upload and one from USDB always go first; the callers ask here
//! only when there is none. The first time someone opens such a song for karaoke, or puts it
//! in a list or a room's queue, its voice is separated in the background when the server has
//! nothing better to do. The file is then made at the next question, in a moment. It is made
//! again when the lyrics, the voice or the method changed. A video's voice is never fetched
//! for this: a file is made when it has been separated for other reasons.

use std::collections::HashSet;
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
use crate::stems::StemService;
use crate::ultrastar::{KaraokeLine, KaraokeNote, KaraokeSong, KaraokeVoice, NoteKind};

/// The switch (`"true"`; off when missing).
const KEY: &str = "karaoke.made_files";
/// Whether singers get points on made notes; the user chose no (2026-12-28), as even a flawless
/// singer got only about 60 % of them. Clients are told with `noPoints`. Turned on, the points are
/// still no high score, and the texts that say "give no points" need changing.
const GIVES_POINTS: bool = false;
/// Songs waiting for their voice at a time; more are asked for again when they are opened.
const MAX_WAITING: usize = 200;

/// Whether MBL makes karaoke files itself.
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
    if !is_on(db).await? {
        return Ok(false);
    }
    let original = match song {
        Song::Online(key) => repo::original_of(db, key).await?.map(Song::Online),
        Song::Item(_) => None,
    };
    let made = repo::get(db, original.as_ref().unwrap_or(song)).await?;
    Ok(made.is_some_and(|made| made.lines.is_some()))
}

/// The tracks and videos sung from a file MBL made, for the song book.
pub(crate) async fn in_use_all(db: &Db) -> Result<(HashSet<ItemId>, HashSet<String>)> {
    if is_on(db).await? { repo::songs(db).await } else { Ok(Default::default()) }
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

/// What a file is made from, short enough to keep.
fn made_from(lines: &[TimedLine], notes: &[MelodyNote]) -> Result<String> {
    let bytes = serde_json::to_vec(&(lines, notes)).map_err(Error::internal)?;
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
                    kind: NoteKind::Normal,
                })
                .collect();
            Some(KaraokeLine { start_ms, end_ms, notes })
        })
        .collect();
    (!lines.is_empty()).then_some(lines)
}

fn song_of(song: &Song, lines: Vec<KaraokeLine>) -> KaraokeSong {
    let pitches = || lines.iter().flat_map(|l| &l.notes).map(|n| n.pitch);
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
        Self(Arc::new(Inner { db, stems, jobs, plugins, waiting: Mutex::default() }))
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

    /// Turns it on or off (admins). Files made earlier are kept, and used again when it is on.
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

    /// The file for a track without one of its own, which the caller may see. `None` when it is
    /// off, cannot be made, or waits for the voice (asked for here).
    pub async fn for_item(&self, actor: &Actor, item: ItemId) -> Result<Option<KaraokeSong>> {
        if !is_on(&self.db).await? {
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
                    m.method >= karaoke_file::METHOD && (m.rejected || m.made_from == IMPORTED)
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
        if !usable(lyrics) || !is_on(&self.db).await? {
            return Ok(None);
        }
        self.make(&Song::Online(key.to_owned()), voice, lyrics).await
    }

    /// The kept file, when it is made from the same things in the same way; else a new one.
    async fn make(
        &self,
        song: &Song,
        voice: Vec<MelodyNote>,
        lyrics: &LyricsResponse,
    ) -> Result<Option<KaraokeSong>> {
        let lines = timed_lines(&lyrics.lines);
        let from = made_from(&lines, &voice)?;
        if let Some(kept) = repo::get(&self.db, song).await?
            && kept.method >= karaoke_file::METHOD
            && (kept.rejected || kept.made_from == from || kept.made_from == IMPORTED)
        {
            let Some(text) = kept.lines else { return Ok(None) };
            if let Ok(lines) = serde_json::from_str(&text) {
                return Ok(Some(song_of(song, lines)));
            }
        }
        let made = tokio::task::spawn_blocking(move || karaoke_file::make(&lines, &voice))
            .await
            .map_err(Error::internal)?;
        let (covered, on_start, used) = (made.covered, made.on_start, made.used);
        let lines = good_lines(made);
        let text =
            lines.as_ref().map(serde_json::to_string).transpose().map_err(Error::internal)?;
        let row =
            Made { method: karaoke_file::METHOD, made_from: from, lines: text, rejected: false };
        repo::save(&self.db, song, &row, mbl_core::time::now_ms()).await?;
        tracing::info!(target: "mbl::karaoke", ?song, covered, on_start, used, good = lines.is_some(), "karaoke file made");
        Ok(lines.map(|lines| song_of(song, lines)))
    }

    /// The file that came from another server, for a song without a separated voice here.
    pub(crate) async fn imported(&self, song: &Song) -> Result<Option<KaraokeSong>> {
        if !is_on(&self.db).await? {
            return Ok(None);
        }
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

    /// Whether the song is sung from a made file, and whether an admin rejected it: both told
    /// with its lyrics.
    pub(crate) async fn state(&self, song: &Song) -> Result<(bool, bool)> {
        if !is_on(&self.db).await? {
            return Ok((false, false));
        }
        Ok(repo::get(&self.db, song).await?.map_or((false, false), |made| {
            (made.lines.is_some(), made.rejected && made.method >= karaoke_file::METHOD)
        }))
    }

    /// Takes the made file away for everyone (admins); this method does not make it again.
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
        if !self.stems.engine_installed().await || self.stems.tried(item) {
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
        if !is_on(&self.made.db).await? {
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
        let first = made_from(&lines, &voice).unwrap();
        assert_eq!(first, made_from(&lines, &voice).unwrap());
        assert_ne!(first, made_from(&lines[..1], &voice).unwrap());
        assert_ne!(first, made_from(&lines, &[]).unwrap());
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
}
