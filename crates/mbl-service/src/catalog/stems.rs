//! Karaoke K6: the singer apart from the backing with HTDemucs (`mbl_ai::stems`).
//!
//! An admin asks for a track (`karaoke.stems`, one job per track). The job decodes the track,
//! separates the vocals, encodes the backing (mix minus vocals) as AAC and turns the vocals
//! into notes (`mbl_analysis::melody`). Both are kept under `<data dir>/stems/<item>/`, tied to
//! the file's path, size and time, so a changed file is separated again. The notes stand in
//! for an UltraStar file in karaoke; the backing is played instead of the song with
//! "Vocals: backing track".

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

use crate::ai_engines::AiEngineService;
use crate::stream::StreamService;
use crate::ultrastar::{KaraokeLine, KaraokeNote, KaraokeSong, KaraokeVoice, NoteKind};

/// Bumped when the stored result changes shape or meaning.
const VERSION: u32 = 1;
/// Longer tracks are refused (memory: about 1.5 GB of samples at this length).
const MAX_SECONDS: usize = 15 * 60;
const BACKING: &str = "backing.m4a";
const MELODY: &str = "melody.json";
/// A gap this long, or a line this long, starts a new line when there are no timed lyrics.
const LINE_GAP_MS: u64 = 1_200;
const LINE_MAX_MS: u64 = 8_000;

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
    pub item_id: ItemId,
    pub state: StemState,
    /// Share done while running (0–1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// HTDemucs and ONNX Runtime are installed on the server.
    pub engine_installed: bool,
    /// The caller may ask for a separation (an admin, with the engine installed).
    pub can_separate: bool,
    /// Notes found in the vocals, when ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<u32>,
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

#[derive(Debug, Clone)]
enum Work {
    Queued,
    Running(f32),
    Failed(String),
}

type SharedModel = Arc<dyn StemModel>;
/// True once the job should stop.
pub type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
pub struct StemService {
    db: Db,
    stream: StreamService,
    ai: AiEngineService,
    jobs: Option<JobQueue>,
    work: Arc<Mutex<HashMap<i64, Work>>>,
    /// The opened network, by model path; opening takes seconds.
    model: Arc<tokio::sync::Mutex<Option<(PathBuf, SharedModel)>>>,
    /// A stand-in network (tests), used instead of the installed one.
    stand_in: Arc<std::sync::RwLock<Option<SharedModel>>>,
}

impl std::fmt::Debug for StemService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StemService").finish_non_exhaustive()
    }
}

/// The file a track is separated from.
struct Source {
    path: PathBuf,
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
            work: Arc::default(),
            model: Arc::default(),
            stand_in: Arc::default(),
        }
    }

    /// Use `model` instead of the installed HTDemucs (tests use a fake network).
    pub fn use_model(&self, model: SharedModel) {
        if let Ok(mut slot) = self.stand_in.write() {
            *slot = Some(model);
        }
    }

    fn stand_in(&self) -> Option<SharedModel> {
        self.stand_in.read().ok().and_then(|m| m.clone())
    }

    async fn engine_installed(&self) -> bool {
        self.stand_in().is_some() || self.ai.voice_separation().await.is_some()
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
                return Ok(Source { size: meta.len(), modified_ms: modified_ms(&meta), path });
            }
        }
        Err(Error::NotFound)
    }

    /// The stored result, when it is for the file as it is now.
    async fn stored(&self, item: ItemId, source: &Source) -> Option<Stored> {
        let dir = self.dir(item).await.ok()?;
        let text = tokio::fs::read_to_string(dir.join(MELODY)).await.ok()?;
        let stored: Stored = serde_json::from_str(&text).ok()?;
        let fresh = stored.version == VERSION
            && Path::new(&stored.path) == source.path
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
            state: StemState::None,
            progress: None,
            error: None,
            engine_installed,
            can_separate: engine_installed && actor.is_admin,
            notes: None,
        };
        let work = self.work.lock().ok().and_then(|w| w.get(&item.0).cloned());
        match work {
            Some(Work::Queued) => status.state = StemState::Queued,
            Some(Work::Running(p)) => {
                status.state = StemState::Running;
                status.progress = Some(p);
            }
            other => {
                if let Some(stored) = self.stored(item, &source).await {
                    status.state = StemState::Ready;
                    status.notes = Some(stored.notes.len() as u32);
                } else if let Some(Work::Failed(error)) = other {
                    status.state = StemState::Failed;
                    status.error = Some(error);
                }
            }
        }
        Ok(status)
    }

    /// Queue a separation (admins; the engine must be installed). A ready result is kept.
    pub async fn request(&self, actor: &Actor, item: ItemId) -> Result<StemStatus> {
        actor.require_admin()?;
        let status = self.status(actor, item).await?;
        if !status.engine_installed {
            return Err(Error::Validation(
                "Install HTDemucs and ONNX Runtime on the AI page first".into(),
            ));
        }
        if matches!(status.state, StemState::Queued | StemState::Running | StemState::Ready) {
            return Ok(status);
        }
        let jobs = self.jobs.as_ref().ok_or_else(|| Error::Unavailable("no job queue".into()))?;
        jobs.enqueue(
            kinds::KARAOKE_STEMS,
            &serde_json::json!({ "itemId": item.0 }),
            Priority::Normal,
        )
        .await?;
        if let Ok(mut work) = self.work.lock() {
            work.insert(item.0, Work::Queued);
        }
        self.status(actor, item).await
    }

    /// The melody from the vocals as karaoke notes, in the lines of the track's timed lyrics
    /// when it has them.
    pub async fn song(&self, actor: &Actor, item: ItemId) -> Result<KaraokeSong> {
        let source = self.source(Some(actor), item).await?;
        let stored = self.stored(item, &source).await.ok_or(Error::NotFound)?;
        let starts: Vec<u64> = crate::lyrics::lyrics_for_item(&self.db, actor, item)
            .await
            .ok()
            .filter(|l| l.synced)
            .map(|l| l.lines.iter().filter_map(|l| l.start_ms).collect())
            .unwrap_or_default();
        Ok(song_from_notes(item, &stored.notes, &starts))
    }

    /// The backing track's file, for a caller who may see the title.
    pub async fn backing(&self, actor: &Actor, item: ItemId) -> Result<PathBuf> {
        let source = self.source(Some(actor), item).await?;
        self.stored(item, &source).await.ok_or(Error::NotFound)?;
        Ok(self.dir(item).await?.join(BACKING))
    }

    fn set_work(&self, item: ItemId, work: Option<Work>) {
        if let Ok(mut map) = self.work.lock() {
            match work {
                Some(w) => map.insert(item.0, w),
                None => map.remove(&item.0),
            };
        }
    }

    async fn open_model(&self) -> Result<SharedModel> {
        if let Some(model) = self.stand_in() {
            return Ok(model);
        }
        let (lib, model, directml) =
            self.ai.voice_separation().await.ok_or_else(|| {
                Error::Validation("HTDemucs or ONNX Runtime is not installed".into())
            })?;
        let mut cached = self.model.lock().await;
        if let Some((path, opened)) = cached.as_ref()
            && *path == model
        {
            return Ok(opened.clone());
        }
        #[cfg(feature = "onnx")]
        {
            let m = model.clone();
            let opened: SharedModel = tokio::task::spawn_blocking(move || {
                mbl_ai::onnx::HtDemucsOnnx::open(&lib, &m, directml)
                    .map(|o| Arc::new(o) as SharedModel)
            })
            .await
            .map_err(Error::internal)?
            .map_err(Error::External)?;
            *cached = Some((model, opened.clone()));
            Ok(opened)
        }
        #[cfg(not(feature = "onnx"))]
        {
            let _ = (lib, model, directml);
            Err(Error::Unavailable("built without ONNX Runtime".into()))
        }
    }

    /// Separate one track now (what the job does), keeping its state for [`Self::status`].
    pub async fn run(&self, item: ItemId, cancelled: Cancelled) -> Result<()> {
        let outcome = self.separate(item, cancelled).await;
        match &outcome {
            Ok(()) => self.set_work(item, None),
            Err(e) => {
                tracing::warn!(target: "mbl::ai", item_id = item.0, error = %e, "voice separation failed");
                let text = e.to_string();
                let text = text
                    .trim_start_matches("validation: ")
                    .trim_start_matches("external service: ")
                    .trim_end()
                    .to_owned();
                self.set_work(item, Some(Work::Failed(text)));
            }
        }
        outcome
    }

    async fn separate(&self, item: ItemId, cancelled: Cancelled) -> Result<()> {
        let source = self.source(None, item).await?;
        if self.stored(item, &source).await.is_some() {
            return Ok(());
        }
        self.set_work(item, Some(Work::Running(0.0)));
        let model = self.open_model().await?;
        let engine = model.name();
        let (left, right) = decode(self.stream.ffmpeg_bin(), &source.path).await?;
        let started = std::time::Instant::now();
        let gpu = model.uses_gpu();
        let progress_to = self.clone();
        let (left, right, vocals) = tokio::task::spawn_blocking(move || {
            let mut report = |share: f32| {
                // A graphics card gives way to transcoding, as the other AI engines do.
                while gpu && mbl_ai::gpu_busy() && !cancelled() {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                progress_to.set_work(item, Some(Work::Running(share)));
                !cancelled()
            };
            let vocals = mbl_ai::stems::separate_vocals(model.as_ref(), &left, &right, &mut report);
            (left, right, vocals)
        })
        .await
        .map_err(Error::internal)?;
        let [vl, vr] = vocals.map_err(Error::External)?;
        tracing::info!(target: "mbl::ai", item_id = item.0, engine, seconds = started.elapsed().as_secs(), "vocals separated");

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

        let dir = self.dir(item).await?;
        tokio::fs::create_dir_all(&dir).await.map_err(Error::internal)?;
        let part = dir.join(format!("{BACKING}.part"));
        encode_backing(self.stream.ffmpeg_bin(), backing, &part).await?;
        tokio::fs::rename(&part, dir.join(BACKING)).await.map_err(Error::internal)?;
        let stored = Stored {
            version: VERSION,
            path: source.path.to_string_lossy().into_owned(),
            size: source.size,
            modified_ms: source.modified_ms,
            engine,
            notes,
        };
        let json = serde_json::to_vec(&stored).map_err(Error::internal)?;
        tokio::fs::write(dir.join(MELODY), json).await.map_err(Error::internal)?;
        Ok(())
    }
}

/// The track as two channels at the model's rate.
async fn decode(ffmpeg: &Path, input: &Path) -> Result<(Vec<f32>, Vec<f32>)> {
    let mut child = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(input)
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
                "The track is longer than {} minutes",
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
        let item = ItemId(
            payload["itemId"]
                .as_i64()
                .ok_or_else(|| Error::Validation("voice separation without itemId".into()))?,
        );
        let token = ctx.cancel.clone();
        self.stems.run(item, Arc::new(move || token.is_cancelled())).await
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
    fn a_long_line_is_cut() {
        let notes: Vec<MelodyNote> = (0..20).map(|i| note(i * 600, 500, 60)).collect();
        let song = song_from_notes(ItemId(3), &notes, &[]);
        assert!(song.voices[0].lines.iter().all(|l| l.end_ms - l.start_ms <= LINE_MAX_MS));
        assert!(song.voices[0].lines.len() >= 2);
    }
}
