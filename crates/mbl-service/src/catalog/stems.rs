//! Karaoke K6: the singer apart from the backing with HTDemucs (`mbl_ai::stems`) or, faster,
//! Spleeter (`mbl_ai::spleeter`); see `stems/models.rs` for the choice.
//!
//! An admin asks for a track (`karaoke.stems`, one job per track). The job decodes the track,
//! separates the vocals, encodes the backing (mix minus vocals) as AAC and turns the vocals
//! into notes (`mbl_analysis::melody`). Both are kept under `<data dir>/stems/<item>/`, tied to
//! the file's path, size and time, so a changed file is separated again. The notes stand in
//! for an UltraStar file in karaoke; the backing is played instead of the song with
//! "Vocals: backing track".
//!
//! Karaoke K7 Y5: a video from a site (`youtube:<id>`) is separated the same way when an admin
//! turned it on (off by default: it fetches the video's sound once). The address of the sound
//! comes from the extractor plugin when asked; the result is kept under
//! `<data dir>/stems/youtube/<id>/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mbl_ai::stems::{SAMPLE_RATE, StemModel};
use mbl_analysis::melody::MelodyNote;
use mbl_core::{Actor, Error, ItemId, MediaKind, Result};
use mbl_db::Db;
use mbl_db::repo::items::{self, ItemFilter};
use mbl_db::repo::media;
use mbl_jobs::{JobCtx, JobHandler, JobQueue, Priority, kinds};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use utoipa::ToSchema;

mod library;
mod models;
mod moved;
pub use library::{SeparatedVideo, SeparatedVideos, UpdateVideoStems};
use models::VocalModel;
pub use models::{ChooseStemModel, StemModelId, StemModelInfo, StemModels};
pub(crate) use moved::StemsOf;

use crate::ai_engines::AiEngineService;
use crate::stream::StreamService;
use crate::ultrastar::{KaraokeLine, KaraokeNote, KaraokeSong, KaraokeVoice, NoteKind};

/// Bumped when the stored result changes shape or meaning.
const VERSION: u32 = 3;
/// Notes from before version 3 start a phrase late, but are good enough to keep.
const OLDEST_KEPT: u32 = 2;
/// Longer tracks are refused (memory: about 1.5 GB of samples at this length).
const MAX_SECONDS: usize = 15 * 60;
const BACKING: &str = "backing.m4a";
const MELODY: &str = "melody.json";
/// A gap this long, or a line this long, starts a new line when there are no timed lyrics.
const LINE_GAP_MS: u64 = 1_200;
const LINE_MAX_MS: u64 = 8_000;
/// The setting that lets admins separate videos' voices (`"true"`; off when missing).
const VIDEO_STEMS: &str = "karaoke.video_stems";

/// Whether admins may separate the voice of videos, and whether the engine is there.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VideoStemsSetting {
    pub enabled: bool,
    /// A model for voice separation and ONNX Runtime are installed on the server (read only).
    #[serde(default)]
    pub engine_installed: bool,
    /// Videos added to a karaoke list or a room's song queue are separated before their turn.
    pub ahead: bool,
    /// What separated videos may take in GB (0: no limit); those played longest ago go first.
    pub limit_gb: u32,
}

/// Where a video's sound is fetched from: an address the extractor plugin gave, with the
/// request headers its media servers want.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongAudio {
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

/// What is separated: a track's file, or a video's sound.
enum Input {
    File(PathBuf),
    Url(SongAudio),
}

fn item_key(item: ItemId) -> String {
    format!("item:{}", item.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StemState {
    /// Not separated.
    None,
    Queued,
    Running,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StemStatus {
    /// The track, or 0 for a video.
    pub item_id: ItemId,
    /// The video (`youtube:<id>`), for a video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    pub state: StemState,
    /// Share done while running (0–1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A model for voice separation and ONNX Runtime are installed on the server.
    pub engine_installed: bool,
    /// The caller may ask for a separation (an admin, with the engine installed).
    pub can_separate: bool,
    /// The model that made the stored result. It can be played while this is set, also while
    /// the song is made again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<StemModelId>,
    /// The caller may have it made again with the best model (ask with `model: "best"`).
    #[serde(default)]
    pub can_improve: bool,
    /// Notes found in the vocals, when ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<u32>,
}

impl StemStatus {
    pub(crate) fn is_on_its_way(&self) -> bool {
        matches!(self.state, StemState::Queued | StemState::Running)
    }
}

/// What a finished separation left, next to the backing track.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    version: u32,
    path: String,
    size: u64,
    modified_ms: i64,
    engine: String,
    notes: Vec<MelodyNote>,
}

impl Stored {
    /// Whether a separation with `model` (any, when none) would give this again.
    fn made_by(&self, model: Option<StemModelId>) -> bool {
        model.is_none_or(|m| m == StemModelId::of_engine(&self.engine) && self.version == VERSION)
    }

    /// Reads `melody.json`. Version 1 had the notes' times drifting by 0.4 s in three minutes;
    /// they are put right here, so nothing has to be separated again. Version 2 is kept as it is
    /// until somebody asks for the song again.
    fn read(text: &str) -> Option<Self> {
        let mut stored: Stored = serde_json::from_str(text).ok()?;
        if stored.version == 1 {
            mbl_analysis::melody::undo_drift(&mut stored.notes);
            stored.version = OLDEST_KEPT;
        }
        (OLDEST_KEPT..=VERSION).contains(&stored.version).then_some(stored)
    }
}

#[derive(Debug, Clone)]
enum Work {
    Queued,
    Running(f32),
    Failed(String),
}

/// True once the job should stop.
pub type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
pub struct StemService {
    db: Db,
    stream: StreamService,
    ai: AiEngineService,
    jobs: Option<JobQueue>,
    /// Lyrics plugins, for the lines the melody is laid out in.
    plugins: Option<crate::plugin_admin::PluginAdminService>,
    /// By `item:<id>` or the video's key.
    work: Arc<Mutex<HashMap<String, Work>>>,
    /// The model opened last.
    model: Arc<tokio::sync::Mutex<Option<(StemModelId, VocalModel)>>>,
    /// Stand-in networks (tests), used instead of the installed ones.
    stand_ins: Arc<std::sync::RwLock<Vec<(StemModelId, VocalModel)>>>,
    /// One song at a time: a model takes from 0.8 to 5 GB of memory.
    one: Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for StemService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StemService").finish_non_exhaustive()
    }
}

/// The file a track is separated from.
struct Source {
    path: PathBuf,
    length: Option<std::time::Duration>,
    size: u64,
    modified_ms: i64,
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

impl StemService {
    pub fn new(db: Db, stream: StreamService, ai: AiEngineService, jobs: Option<JobQueue>) -> Self {
        Self {
            db,
            stream,
            ai,
            jobs,
            plugins: None,
            work: Arc::default(),
            model: Arc::default(),
            stand_ins: Arc::default(),
            one: Arc::default(),
        }
    }

    pub fn with_plugin_admin(mut self, admin: crate::plugin_admin::PluginAdminService) -> Self {
        self.plugins = Some(admin);
        self
    }

    /// Use `model` instead of the installed HTDemucs (tests use a fake network).
    pub fn use_model(&self, model: Arc<dyn StemModel>) {
        if let Ok(mut all) = self.stand_ins.write() {
            all.push((StemModelId::Best, VocalModel::Best(model)));
        }
    }

    /// Use `model` instead of the installed Spleeter (tests).
    pub fn use_fast_model(&self, model: Arc<dyn mbl_ai::spleeter::MaskModel>) {
        if let Ok(mut all) = self.stand_ins.write() {
            all.push((StemModelId::Fast, VocalModel::Fast(model)));
        }
    }

    pub(crate) async fn engine_installed(&self) -> bool {
        !self.usable().await.is_empty()
    }

    /// `<data dir>/stems/<item>`.
    async fn dir(&self, item: ItemId) -> Result<PathBuf> {
        let file = mbl_db::repo::maintenance::db_file(&self.db)
            .await?
            .ok_or_else(|| Error::Validation("The database is not a file".into()))?;
        Ok(Path::new(&file)
            .parent()
            .unwrap_or(Path::new("."))
            .join("stems")
            .join(item.0.to_string()))
    }

    /// The track's first readable file; not found for other kinds or titles the caller may not
    /// see.
    async fn source(&self, actor: Option<&Actor>, item: ItemId) -> Result<Source> {
        let filter = actor.map_or_else(ItemFilter::everything, ItemFilter::for_user);
        let detail = items::detail(&self.db, &filter, item).await?.ok_or(Error::NotFound)?;
        if detail.kind != MediaKind::Track {
            return Err(Error::NotFound);
        }
        for part in media::parts_for_item(&self.db, item).await? {
            if part.missing_since.is_some() || crate::stream::is_node_path(&part.path) {
                continue;
            }
            let path = PathBuf::from(&part.path);
            if let Ok(meta) = tokio::fs::metadata(&path).await
                && meta.is_file()
            {
                let length = detail.duration_ms.and_then(|ms| u64::try_from(ms).ok());
                return Ok(Source {
                    size: meta.len(),
                    modified_ms: modified_ms(&meta),
                    path,
                    length: length.map(std::time::Duration::from_millis),
                });
            }
        }
        Err(Error::NotFound)
    }

    /// The stored result, when it is for the file as it is now.
    async fn stored(&self, item: ItemId, source: &Source) -> Option<Stored> {
        let dir = self.dir(item).await.ok()?;
        let text = tokio::fs::read_to_string(dir.join(MELODY)).await.ok()?;
        let stored = Stored::read(&text)?;
        let fresh = Path::new(&stored.path) == source.path
            && stored.size == source.size
            && stored.modified_ms == source.modified_ms;
        (fresh && tokio::fs::metadata(dir.join(BACKING)).await.is_ok_and(|m| m.is_file()))
            .then_some(stored)
    }

    pub async fn status(&self, actor: &Actor, item: ItemId) -> Result<StemStatus> {
        let source = self.source(Some(actor), item).await?;
        let engine_installed = self.engine_installed().await;
        let mut status = StemStatus {
            item_id: item,
            song_key: None,
            state: StemState::None,
            progress: None,
            error: None,
            engine_installed,
            can_separate: engine_installed && actor.is_admin,
            model: None,
            can_improve: false,
            notes: None,
        };
        let work = self.work.lock().ok().and_then(|w| w.get(&item_key(item)).cloned());
        let stored = self.stored(item, &source).await;
        self.fill(&mut status, work, stored).await;
        Ok(status)
    }

    /// Puts the work and the stored result into `status`. While a song is made again, and after
    /// that failed, the earlier result still plays.
    async fn fill(&self, status: &mut StemStatus, work: Option<Work>, stored: Option<Stored>) {
        if let Some(stored) = &stored {
            let model = StemModelId::of_engine(&stored.engine);
            status.state = StemState::Ready;
            status.notes = Some(stored.notes.len() as u32);
            status.model = Some(model);
            status.can_improve = status.can_separate
                && (model != StemModelId::Best || stored.version < VERSION)
                && self.usable().await.contains(&StemModelId::Best);
        }
        match work {
            Some(Work::Queued) => status.state = StemState::Queued,
            Some(Work::Running(p)) => {
                status.state = StemState::Running;
                status.progress = Some(p);
            }
            Some(Work::Failed(error)) => {
                if stored.is_none() {
                    status.state = StemState::Failed;
                }
                status.error = Some(error);
            }
            None => {}
        }
    }

    /// Whether asking for `model` changes nothing: it is on its way, or made with that model.
    pub(crate) fn nothing_to_do(status: &StemStatus, model: Option<StemModelId>) -> bool {
        match status.state {
            StemState::Queued | StemState::Running => true,
            StemState::Ready => model.is_none() || status.model == model,
            StemState::None | StemState::Failed => false,
        }
    }

    async fn check_model(&self, model: Option<StemModelId>) -> Result<()> {
        match model {
            Some(model) if !self.usable().await.contains(&model) => {
                Err(Error::Validation("Install the model on the AI page first".into()))
            }
            _ => Ok(()),
        }
    }

    /// Queue a separation (admins; the engine must be installed), with `model` or the one in
    /// use. A ready result is kept unless another model is asked for.
    pub async fn request(
        &self,
        actor: &Actor,
        item: ItemId,
        model: Option<StemModelId>,
    ) -> Result<StemStatus> {
        actor.require_admin()?;
        let status = self.status(actor, item).await?;
        if !status.engine_installed {
            return Err(Error::Validation(
                "Install a model for voice separation on the AI page first".into(),
            ));
        }
        self.check_model(model).await?;
        if Self::nothing_to_do(&status, model) {
            return Ok(status);
        }
        let jobs = self.jobs.as_ref().ok_or_else(|| Error::Unavailable("no job queue".into()))?;
        // Before the job exists, as in `request_song`.
        self.set_work(&item_key(item), Some(Work::Queued));
        if let Err(error) = jobs
            .enqueue(
                kinds::KARAOKE_STEMS,
                &serde_json::json!({ "itemId": item.0, "model": model }),
                Priority::Normal,
            )
            .await
        {
            self.set_work(&item_key(item), None);
            return Err(error);
        }
        self.status(actor, item).await
    }

    /// The melody from the vocals as karaoke notes, in the lines of the track's timed lyrics
    /// when it has them.
    pub async fn song(&self, actor: &Actor, item: ItemId) -> Result<KaraokeSong> {
        let source = self.source(Some(actor), item).await?;
        let stored = self.stored(item, &source).await.ok_or(Error::NotFound)?;
        let starts: Vec<u64> =
            crate::lyrics::lyrics_for_item(&self.db, self.plugins.as_ref(), actor, item)
                .await
                .ok()
                .filter(|l| l.synced)
                .map(|l| l.lines.iter().filter_map(|l| l.start_ms).collect())
                .unwrap_or_default();
        Ok(song_from_notes(item, &stored.notes, &starts))
    }

    /// The track's own file and its length, for a caller who may see the title.
    pub(crate) async fn song_file(
        &self,
        actor: &Actor,
        item: ItemId,
    ) -> Result<(PathBuf, Option<std::time::Duration>)> {
        self.source(Some(actor), item).await.map(|s| (s.path, s.length))
    }

    /// The backing track's file, for a caller who may see the title.
    pub async fn backing(&self, actor: &Actor, item: ItemId) -> Result<PathBuf> {
        let source = self.source(Some(actor), item).await?;
        self.stored(item, &source).await.ok_or(Error::NotFound)?;
        Ok(self.dir(item).await?.join(BACKING))
    }

    fn set_work(&self, key: &str, work: Option<Work>) {
        if let Ok(mut map) = self.work.lock() {
            match work {
                Some(w) => map.insert(key.to_owned(), w),
                None => map.remove(key),
            };
        }
    }

    /// `<data dir>/stems/youtube/<id>` for a video.
    async fn song_dir(&self, key: &str) -> Result<PathBuf> {
        let id = crate::online::songs::video_id(key).ok_or(Error::NotFound)?;
        let items = self.dir(ItemId(0)).await?;
        Ok(items.parent().unwrap_or(Path::new(".")).join("youtube").join(id))
    }

    /// A video's finished separation.
    async fn stored_song(&self, key: &str) -> Option<Stored> {
        let dir = self.song_dir(key).await.ok()?;
        let text = tokio::fs::read_to_string(dir.join(MELODY)).await.ok()?;
        let stored = Stored::read(&text)?;
        (stored.path == key
            && tokio::fs::metadata(dir.join(BACKING)).await.is_ok_and(|m| m.is_file()))
        .then_some(stored)
    }

    /// The tracks and videos with a separation on disk (the song book, Y6b). Only looks for the
    /// backing file; [`Self::status`] also checks it is for the track's file as it is now.
    pub async fn separated(
        &self,
    ) -> (std::collections::HashSet<ItemId>, std::collections::HashSet<String>) {
        let Ok(dir) = self.dir(ItemId(0)).await else { return Default::default() };
        let root = dir.parent().unwrap_or(Path::new(".")).to_owned();
        tokio::task::spawn_blocking(move || {
            let mut items = std::collections::HashSet::new();
            let mut videos = std::collections::HashSet::new();
            let Ok(entries) = std::fs::read_dir(&root) else { return (items, videos) };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                if name == "youtube" {
                    for video in std::fs::read_dir(entry.path()).into_iter().flatten().flatten() {
                        if video.path().join(BACKING).is_file()
                            && let Some(id) = video.file_name().to_str()
                        {
                            videos.insert(format!("youtube:{id}"));
                        }
                    }
                } else if let Ok(id) = name.parse::<i64>()
                    && entry.path().join(BACKING).is_file()
                {
                    items.insert(ItemId(id));
                }
            }
            (items, videos)
        })
        .await
        .unwrap_or_default()
    }

    /// A video's separation state. The caller has checked that the viewer may see the song;
    /// `admin` says whether they may ask for a separation.
    pub async fn song_status(&self, key: &str, admin: bool) -> StemStatus {
        let setting = self.video_stems().await;
        let mut status = StemStatus {
            item_id: ItemId(0),
            song_key: Some(key.to_owned()),
            state: StemState::None,
            progress: None,
            error: None,
            engine_installed: setting.engine_installed,
            can_separate: admin && setting.enabled && setting.engine_installed,
            model: None,
            can_improve: false,
            notes: None,
        };
        let work = self.work.lock().ok().and_then(|w| w.get(key).cloned());
        let stored = self.stored_song(key).await;
        self.fill(&mut status, work, stored).await;
        status
    }

    /// Queues a video's separation from `audio` (the caller checked the admin and the song).
    pub async fn request_song(
        &self,
        key: &str,
        audio: SongAudio,
        model: Option<StemModelId>,
    ) -> Result<StemStatus> {
        let status = self.song_status(key, true).await;
        if !status.engine_installed {
            return Err(Error::Validation(
                "Install a model for voice separation on the AI page first".into(),
            ));
        }
        if !status.can_separate {
            return Err(Error::Validation("Turn on voice separation for videos first".into()));
        }
        self.check_model(model).await?;
        if Self::nothing_to_do(&status, model) {
            return Ok(status);
        }
        let jobs = self.jobs.as_ref().ok_or_else(|| Error::Unavailable("no job queue".into()))?;
        // Before the job exists: a quick one could end first and then look queued for ever.
        self.set_work(key, Some(Work::Queued));
        if let Err(error) = jobs
            .enqueue(
                kinds::KARAOKE_STEMS,
                &serde_json::json!({ "songKey": key, "audio": audio, "model": model }),
                Priority::Normal,
            )
            .await
        {
            self.set_work(key, None);
            return Err(error);
        }
        Ok(self.song_status(key, true).await)
    }

    /// A video's melody notes, when separated.
    pub async fn song_notes(&self, key: &str) -> Option<Vec<MelodyNote>> {
        self.stored_song(key).await.map(|s| s.notes)
    }

    /// A video's backing track file, when separated.
    pub async fn song_backing(&self, key: &str) -> Result<PathBuf> {
        self.stored_song(key).await.ok_or(Error::NotFound)?;
        Ok(self.song_dir(key).await?.join(BACKING))
    }

    /// The notes heard in a video's music, to compare it with another recording (Y7d): from its
    /// backing track when it is separated, else from `audio`, which is read once and not kept.
    pub async fn song_music(
        &self,
        key: &str,
        audio: Option<SongAudio>,
    ) -> Result<Vec<mbl_analysis::music_match::Chroma>> {
        let input = match audio {
            Some(audio) => Input::Url(audio),
            None => Input::File(self.song_backing(key).await?),
        };
        let (left, right) = decode(self.stream.ffmpeg_bin(), &input).await?;
        tokio::task::spawn_blocking(move || {
            let step = (SAMPLE_RATE / mbl_analysis::music_match::RATE) as usize;
            let mono: Vec<f32> = left
                .chunks(step)
                .zip(right.chunks(step))
                .map(|(l, r)| (l.iter().sum::<f32>() + r.iter().sum::<f32>()) / (2 * step) as f32)
                .collect();
            mbl_analysis::music_match::chroma(&mono)
        })
        .await
        .map_err(Error::internal)
    }

    /// Separate a video now (what the job does).
    pub async fn run_song(
        &self,
        key: &str,
        audio: SongAudio,
        model: Option<StemModelId>,
        cancelled: Cancelled,
    ) -> Result<()> {
        let outcome = async {
            if self.stored_song(key).await.is_some_and(|s| s.made_by(model)) {
                return Ok(());
            }
            let stored = Stored {
                version: VERSION,
                path: key.to_owned(),
                size: 0,
                modified_ms: 0,
                engine: String::new(),
                notes: Vec::new(),
            };
            let dir = self.song_dir(key).await?;
            self.separate_into(key, dir, Input::Url(audio), stored, model, cancelled).await?;
            if let Err(error) = self.keep_within_limit(key).await {
                tracing::warn!(target: "mbl::ai", %error, "could not clean up separated videos");
            }
            Ok(())
        }
        .await;
        self.finish(key, &outcome);
        outcome
    }

    /// Separate one track now (what the job does), keeping its state for [`Self::status`].
    pub async fn run(
        &self,
        item: ItemId,
        model: Option<StemModelId>,
        cancelled: Cancelled,
    ) -> Result<()> {
        let outcome = self.separate(item, model, cancelled).await;
        self.finish(&item_key(item), &outcome);
        outcome
    }

    /// The notes of the track's separated voice, when it has been separated.
    pub(crate) async fn voice(
        &self,
        actor: &Actor,
        item: ItemId,
    ) -> Result<Option<Vec<MelodyNote>>> {
        let source = self.source(Some(actor), item).await?;
        Ok(self.stored(item, &source).await.map(|s| s.notes))
    }

    /// Whether the track is being separated, or could not be since the server started.
    pub(crate) fn tried(&self, item: ItemId) -> bool {
        self.work.lock().is_ok_and(|w| w.contains_key(&item_key(item)))
    }

    /// Whether the track is waiting for its separation, or in the middle of it.
    pub(crate) fn is_working(&self, item: ItemId) -> bool {
        self.work
            .lock()
            .is_ok_and(|w| matches!(w.get(&item_key(item)), Some(Work::Queued | Work::Running(_))))
    }

    /// Whether there is memory enough for the model in use beside everything else that runs.
    /// Yes when the system does not say.
    pub(crate) async fn has_memory(&self) -> bool {
        let Some(model) = self.in_use().await else { return true };
        mbl_platform::system::available_memory_bytes()
            .is_none_or(|free| free > model.memory_bytes() / 2 * 3)
    }

    /// [`Self::run`] with the model in use, for work nobody waits for: when `stop` ends it,
    /// that is no failure to show.
    pub(crate) async fn run_aside(&self, item: ItemId, stop: Cancelled) -> Result<()> {
        let outcome = self.separate(item, None, stop.clone()).await;
        if outcome.is_err() && stop() {
            self.set_work(&item_key(item), None);
        } else {
            self.finish(&item_key(item), &outcome);
        }
        outcome
    }

    /// Keeps a separation's outcome for the status.
    fn finish(&self, key: &str, outcome: &Result<()>) {
        match outcome {
            Ok(()) => self.set_work(key, None),
            Err(e) => {
                tracing::warn!(target: "mbl::ai", key, error = %e, "voice separation failed");
                let text = e.to_string();
                let text = text
                    .trim_start_matches("validation: ")
                    .trim_start_matches("external service: ")
                    .trim_end()
                    .to_owned();
                self.set_work(key, Some(Work::Failed(text)));
            }
        }
    }

    async fn separate(
        &self,
        item: ItemId,
        model: Option<StemModelId>,
        cancelled: Cancelled,
    ) -> Result<()> {
        let source = self.source(None, item).await?;
        if self.stored(item, &source).await.is_some_and(|s| s.made_by(model)) {
            return Ok(());
        }
        let stored = Stored {
            version: VERSION,
            path: source.path.to_string_lossy().into_owned(),
            size: source.size,
            modified_ms: source.modified_ms,
            engine: String::new(),
            notes: Vec::new(),
        };
        let dir = self.dir(item).await?;
        self.separate_into(&item_key(item), dir, Input::File(source.path), stored, model, cancelled)
            .await
    }

    /// Decodes `input`, separates the voice, and keeps the backing and the notes in `dir`.
    async fn separate_into(
        &self,
        key: &str,
        dir: PathBuf,
        input: Input,
        mut stored: Stored,
        model: Option<StemModelId>,
        cancelled: Cancelled,
    ) -> Result<()> {
        let _one = self.one.lock().await;
        self.set_work(key, Some(Work::Running(0.0)));
        let id = match model {
            Some(id) => id,
            None => self.in_use().await.ok_or_else(|| {
                Error::Validation("No model for voice separation is installed".into())
            })?,
        };
        let model = self.open_model(id).await?;
        let engine = model.name();
        let (left, right) = decode(self.stream.ffmpeg_bin(), &input).await?;
        let started = std::time::Instant::now();
        let gpu = model.uses_gpu();
        let progress_to = self.clone();
        let work_key = key.to_owned();
        let (left, right, vocals) = tokio::task::spawn_blocking(move || {
            let mut report = |share: f32| {
                // A graphics card gives way to transcoding, as the other AI engines do.
                while gpu && mbl_ai::gpu_busy() && !cancelled() {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                progress_to.set_work(&work_key, Some(Work::Running(share)));
                !cancelled()
            };
            let vocals = model.separate(&left, &right, &mut report);
            (left, right, vocals)
        })
        .await
        .map_err(Error::internal)?;
        let [vl, vr] = vocals.map_err(Error::External)?;
        self.note_speed(id, left.len(), started.elapsed().as_secs_f32()).await;
        tracing::info!(target: "mbl::ai", key, engine, seconds = started.elapsed().as_secs(), "vocals separated");

        let notes = {
            let mono: Vec<f32> = vl.iter().zip(&vr).map(|(a, b)| (a + b) / 2.0).collect();
            tokio::task::spawn_blocking(move || mbl_analysis::melody::melody(&mono, SAMPLE_RATE))
                .await
                .map_err(Error::internal)?
        };
        let mut backing = Vec::with_capacity(left.len() * 2);
        for i in 0..left.len().min(vl.len()) {
            backing.push(left[i] - vl[i]);
            backing.push(right[i] - vr[i]);
        }
        drop((left, right, vl, vr));

        tokio::fs::create_dir_all(&dir).await.map_err(Error::internal)?;
        let part = dir.join(format!("{BACKING}.part"));
        encode_backing(self.stream.ffmpeg_bin(), backing, &part).await?;
        tokio::fs::rename(&part, dir.join(BACKING)).await.map_err(Error::internal)?;
        stored.engine = engine;
        stored.notes = notes;
        let json = serde_json::to_vec(&stored).map_err(Error::internal)?;
        tokio::fs::write(dir.join(MELODY), json).await.map_err(Error::internal)?;
        Ok(())
    }
}

/// FFmpeg's input options for a video's sound: HTTPS only, with the plugin's headers.
fn url_input(audio: &SongAudio) -> Result<Vec<String>> {
    let url = reqwest::Url::parse(&audio.url)
        .map_err(|_| Error::External("The plugin gave no usable address for the sound".into()))?;
    if url.scheme() != "https" {
        return Err(Error::External("The plugin gave no HTTPS address for the sound".into()));
    }
    let mut args: Vec<String> = ["-protocol_whitelist", "https,tls,tcp,crypto,hls"]
        .into_iter()
        .chain(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"])
        .map(str::to_owned)
        .collect();
    let headers: String = audio
        .headers
        .iter()
        .filter(|(n, v)| {
            ["Referer", "Origin", "User-Agent"].contains(&n.as_str())
                && !v.chars().any(char::is_control)
        })
        .map(|(n, v)| format!("{n}: {v}\r\n"))
        .collect();
    if !headers.is_empty() {
        args.extend(["-headers".to_owned(), headers]);
    }
    args.extend(["-i".to_owned(), url.to_string()]);
    Ok(args)
}

/// The track or the video's sound as two channels at the model's rate.
async fn decode(ffmpeg: &Path, input: &Input) -> Result<(Vec<f32>, Vec<f32>)> {
    let mut command = tokio::process::Command::new(ffmpeg);
    command.args(["-nostdin", "-v", "error"]);
    match input {
        Input::File(path) => {
            command.arg("-i").arg(path);
        }
        Input::Url(audio) => {
            command.args(url_input(audio)?);
        }
    }
    let mut child = command
        .args(["-map", "0:a:0", "-ac", "2", "-ar", &SAMPLE_RATE.to_string(), "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| Error::External(format!("FFmpeg did not start: {e}")))?;
    let mut stdout = child.stdout.take().ok_or_else(|| Error::Internal("no output".into()))?;
    let mut stderr = child.stderr.take().ok_or_else(|| Error::Internal("no output".into()))?;
    let max = MAX_SECONDS * SAMPLE_RATE as usize * 2 * 4;
    let mut bytes = Vec::new();
    let mut chunk = vec![0u8; 1 << 16];
    loop {
        let n = stdout.read(&mut chunk).await.map_err(Error::internal)?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > max {
            return Err(Error::Validation(format!(
                "It is longer than {} minutes",
                MAX_SECONDS / 60
            )));
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    let mut err = String::new();
    let _ = stderr.read_to_string(&mut err).await;
    let status = child.wait().await.map_err(Error::internal)?;
    if !status.success() || bytes.len() < 8 {
        let line = err.lines().last().unwrap_or("no sound").trim().chars().take(200).collect();
        return Err(Error::External(line));
    }
    let frames = bytes.len() / 8;
    let (mut left, mut right) = (Vec::with_capacity(frames), Vec::with_capacity(frames));
    for frame in bytes.as_chunks::<8>().0 {
        left.push(f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]));
        right.push(f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]));
    }
    Ok((left, right))
}

/// Interleaved stereo samples to AAC in MP4, which every browser plays.
async fn encode_backing(ffmpeg: &Path, samples: Vec<f32>, target: &Path) -> Result<()> {
    let mut child = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-y", "-f", "f32le", "-ac", "2", "-ar"])
        .arg(SAMPLE_RATE.to_string())
        .args(["-i", "-", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-f", "mp4"])
        .arg(target)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| Error::External(format!("FFmpeg did not start: {e}")))?;
    let mut stdin = child.stdin.take().ok_or_else(|| Error::Internal("no input".into()))?;
    let mut stderr = child.stderr.take().ok_or_else(|| Error::Internal("no output".into()))?;
    let feed = async move {
        let mut buf = Vec::with_capacity(1 << 16);
        for block in samples.chunks(1 << 14) {
            buf.clear();
            for v in block {
                buf.extend_from_slice(&v.clamp(-1.0, 1.0).to_le_bytes());
            }
            stdin.write_all(&buf).await?;
        }
        stdin.shutdown().await
    };
    let read_err = async {
        let mut err = String::new();
        let _ = stderr.read_to_string(&mut err).await;
        err
    };
    let (fed, err) = tokio::join!(feed, read_err);
    let status = child.wait().await.map_err(Error::internal)?;
    if fed.is_err() || !status.success() {
        let _ = tokio::fs::remove_file(target).await;
        let line =
            err.lines().last().unwrap_or("encoding failed").trim().chars().take(200).collect();
        return Err(Error::External(line));
    }
    Ok(())
}

/// Notes as a karaoke song: one line per timed lyric line, or split at pauses.
pub fn song_from_notes(item: ItemId, notes: &[MelodyNote], line_starts: &[u64]) -> KaraokeSong {
    let mut lines: Vec<KaraokeLine> = Vec::new();
    let mut line_of_last: Option<usize> = None;
    for note in notes {
        let end = note.start_ms + note.duration_ms;
        let lyric = line_starts.iter().rposition(|s| *s <= note.start_ms);
        let new_line = match lines.last() {
            None => true,
            Some(_) if !line_starts.is_empty() => lyric != line_of_last,
            Some(last) => {
                note.start_ms.saturating_sub(last.end_ms) >= LINE_GAP_MS
                    || end.saturating_sub(last.start_ms) > LINE_MAX_MS
            }
        };
        if new_line {
            lines.push(KaraokeLine { start_ms: note.start_ms, end_ms: end, notes: Vec::new() });
            line_of_last = lyric;
        }
        if let Some(line) = lines.last_mut() {
            line.end_ms = line.end_ms.max(end);
            line.notes.push(KaraokeNote {
                start_ms: note.start_ms,
                duration_ms: note.duration_ms,
                pitch: note.midi - 60,
                text: String::new(),
                kind: NoteKind::Normal,
            });
        }
    }
    let pitches = notes.iter().map(|n| n.midi - 60);
    KaraokeSong {
        item_id: item,
        song_key: None,
        min_pitch: pitches.clone().min().unwrap_or(0),
        max_pitch: pitches.max().unwrap_or(0),
        voices: vec![KaraokeVoice { name: None, lines }],
        from_vocals: true,
        made_with_ai: false,
        no_points: false,
    }
}

/// `karaoke.stems` (`{"itemId": n}`).
pub struct StemJobHandler {
    pub stems: StemService,
}

#[async_trait]
impl JobHandler for StemJobHandler {
    fn kind(&self) -> &'static str {
        kinds::KARAOKE_STEMS
    }

    async fn run(&self, ctx: JobCtx, payload: serde_json::Value) -> Result<()> {
        let model = serde_json::from_value(payload["model"].clone()).ok();
        if let Some(key) = payload["songKey"].as_str() {
            let audio: SongAudio =
                serde_json::from_value(payload["audio"].clone()).map_err(|_| {
                    Error::Validation("voice separation without the sound's address".into())
                })?;
            let token = ctx.cancel.clone();
            return self
                .stems
                .run_song(key, audio, model, Arc::new(move || token.is_cancelled()))
                .await;
        }
        let item = ItemId(
            payload["itemId"]
                .as_i64()
                .ok_or_else(|| Error::Validation("voice separation without itemId".into()))?,
        );
        let token = ctx.cancel.clone();
        self.stems.run(item, model, Arc::new(move || token.is_cancelled())).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start_ms: u64, duration_ms: u64, midi: i32) -> MelodyNote {
        MelodyNote { start_ms, duration_ms, midi }
    }

    #[test]
    fn notes_follow_the_lyrics_lines() {
        let notes =
            [note(1000, 300, 60), note(1400, 300, 62), note(5000, 400, 67), note(5500, 200, 64)];
        let song = song_from_notes(ItemId(3), &notes, &[900, 4800]);
        let lines = &song.voices[0].lines;
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].start_ms, lines[0].end_ms, lines[0].notes.len()), (1000, 1700, 2));
        assert_eq!((lines[1].start_ms, lines[1].end_ms), (5000, 5700));
        assert_eq!((song.min_pitch, song.max_pitch), (0, 7));
        assert!(song.from_vocals);
    }

    #[test]
    fn without_lyrics_a_pause_starts_a_line() {
        let notes = [note(0, 500, 60), note(600, 500, 60), note(3000, 500, 59)];
        let song = song_from_notes(ItemId(3), &notes, &[]);
        let lines: Vec<usize> = song.voices[0].lines.iter().map(|l| l.notes.len()).collect();
        assert_eq!(lines, vec![2, 1]);
        assert_eq!(song.min_pitch, -1);
    }

    #[test]
    fn a_videos_sound_is_read_over_https_with_its_headers() {
        let audio = SongAudio {
            url: "https://rr1.example.googlevideo.com/videoplayback?id=1".into(),
            headers: vec![
                ("User-Agent".into(), "Mozilla/5.0".into()),
                ("Cookie".into(), "secret".into()),
                ("Referer".into(), "bad\r\nX: y".into()),
            ],
        };
        let args = url_input(&audio).unwrap_or_default();
        let at = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
        assert_eq!(at("-protocol_whitelist").as_deref(), Some("https,tls,tcp,crypto,hls"));
        assert_eq!(at("-headers").as_deref(), Some("User-Agent: Mozilla/5.0\r\n"));
        assert_eq!(args.last().map(String::as_str), Some(audio.url.as_str()));
        let plain = SongAudio { url: "http://example.com/a.m4a".into(), headers: Vec::new() };
        assert!(url_input(&plain).is_err());
        let file = SongAudio { url: "file:///etc/passwd".into(), headers: Vec::new() };
        assert!(url_input(&file).is_err());
    }

    #[test]
    fn a_long_line_is_cut() {
        let notes: Vec<MelodyNote> = (0..20).map(|i| note(i * 600, 500, 60)).collect();
        let song = song_from_notes(ItemId(3), &notes, &[]);
        assert!(song.voices[0].lines.iter().all(|l| l.end_ms - l.start_ms <= LINE_MAX_MS));
        assert!(song.voices[0].lines.len() >= 2);
    }
}
