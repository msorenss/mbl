//! Subtitles generated from the speech with Whisper (on a Hailo-10H or with whisper.cpp).
//!
//! The speech map MBL already keeps for matching subtitles (20 ms frames, see
//! [`mbl_analysis::subsync`]) splits the film into stretches of speech. FFmpeg decodes the audio
//! once, start to end, as 16 kHz mono; each stretch is handed to the recognizer as it passes, so
//! memory stays small however long the film is. Every stretch becomes one or more cues at the
//! time it was spoken, and the result is saved next to the video as `<name>.<language>.whisper.srt`
//! (the scanner reads that name, so the track survives a rescan) and added as a track.
//!
//! One generation runs at a time on the server; it can be followed and stopped.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mbl_analysis::subsync::{FRAME_MS, SubtitleCue, serialize_srt};
use mbl_core::{Actor, Error, ItemId, PartId, Result};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use utoipa::ToSchema;

use super::{SubtitleSearchService, clean_language};

/// Sample rate the recognizer takes.
const RATE: i64 = 16_000;
/// Speech closer than this to the stretch before joins it.
const JOIN_GAP_MS: i64 = 500;
/// A stretch is cut when it grows past this (Whisper reads at most 30 s; short stretches give
/// cues that follow the speech).
const MAX_STRETCH_MS: i64 = 8_000;
/// Stretches shorter than this are skipped (a cough, a door).
const MIN_STRETCH_MS: i64 = 400;
/// Added before and after each stretch, so first and last syllables are kept.
const PAD_MS: i64 = 150;
/// Characters per subtitle line.
const LINE_CHARS: usize = 42;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum GenerationState {
    Running,
    Done,
    Failed,
    Cancelled,
}

/// How a subtitle generation is going.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleGeneration {
    pub item_id: ItemId,
    /// The file the track belongs to.
    pub part_id: PartId,
    pub state: GenerationState,
    pub language: String,
    /// The recognizer, e.g. `Whisper-Base.hef` or `whisper.cpp(ggml-base.bin)`.
    pub engine: String,
    /// 0–1, by the place in the film.
    pub progress: f32,
    /// Cues written so far.
    pub cues: u32,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The new track, when done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GenerateSubtitlesRequest {
    /// The language spoken (`sv`, `en`…); it names the file and tells Whisper what to expect.
    pub language: String,
    /// The file that plays (`partId` of the playback); the original when left out.
    #[serde(default)]
    pub part_id: Option<PartId>,
}

/// Generations by title, and the one that runs.
#[derive(Debug, Default)]
pub(crate) struct Generations {
    jobs: Mutex<HashMap<ItemId, (SubtitleGeneration, Arc<AtomicBool>)>>,
    running: Arc<tokio::sync::Mutex<()>>,
}

impl Generations {
    fn update(&self, item: ItemId, change: impl FnOnce(&mut SubtitleGeneration)) {
        if let Ok(mut jobs) = self.jobs.lock()
            && let Some((job, _)) = jobs.get_mut(&item)
        {
            change(job);
        }
    }
}

/// A stretch of speech, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stretch {
    pub start: i64,
    pub end: i64,
}

/// Stretches of speech from a speech map: runs of speech frames joined across short pauses,
/// cut at [`MAX_STRETCH_MS`], short ones dropped, each padded a little.
pub(crate) fn stretches(speech: &[bool]) -> Vec<Stretch> {
    let mut runs: Vec<Stretch> = Vec::new();
    let mut i = 0;
    while i < speech.len() {
        if !speech[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < speech.len() && speech[i] {
            i += 1;
        }
        runs.push(Stretch { start: start as i64 * FRAME_MS, end: i as i64 * FRAME_MS });
    }
    let mut out: Vec<Stretch> = Vec::new();
    for run in runs {
        match out.last_mut() {
            Some(last)
                if run.start - last.end <= JOIN_GAP_MS
                    && run.end - last.start <= MAX_STRETCH_MS =>
            {
                last.end = run.end;
            }
            _ => out.push(run),
        }
    }
    // A single run longer than the limit (music under speech, a monologue) is cut evenly.
    let mut cut = Vec::new();
    for s in out {
        let len = s.end - s.start;
        let pieces = (len + MAX_STRETCH_MS - 1) / MAX_STRETCH_MS;
        let step = len / pieces.max(1);
        for p in 0..pieces.max(1) {
            let start = s.start + p * step;
            let end = if p == pieces - 1 { s.end } else { start + step };
            cut.push(Stretch { start, end });
        }
    }
    let total = speech.len() as i64 * FRAME_MS;
    let mut padded: Vec<Stretch> = cut
        .into_iter()
        .filter(|s| s.end - s.start >= MIN_STRETCH_MS)
        .map(|s| Stretch { start: (s.start - PAD_MS).max(0), end: (s.end + PAD_MS).min(total) })
        .collect();
    // Padding must not make neighbours overlap.
    for i in 1..padded.len() {
        if padded[i].start < padded[i - 1].end {
            let mid = (padded[i].start + padded[i - 1].end) / 2;
            padded[i - 1].end = mid;
            padded[i].start = mid;
        }
    }
    padded
}

/// What Whisper says about silence, music and credits rather than speech.
fn is_noise(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || !t.chars().any(char::is_alphanumeric) {
        return true;
    }
    let bracketed = (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('(') && t.ends_with(')'))
        || (t.starts_with('*') && t.ends_with('*'))
        || t.starts_with('♪');
    if bracketed {
        return true;
    }
    let lower = t.to_lowercase();
    [
        "thanks for watching",
        "thank you for watching",
        "subtitles by",
        "subtitled by",
        "please subscribe",
        "amara.org",
        "transcribed by",
        "www.",
    ]
    .iter()
    .any(|n| lower.contains(n))
}

/// Text as lines of at most [`LINE_CHARS`], broken between words.
fn lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match out.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= LINE_CHARS => {
                line.push(' ');
                line.push_str(word);
            }
            _ => out.push(word.to_owned()),
        }
    }
    out
}

/// Cues for one stretch: two lines each, the time shared out by length. Each cue stays at least
/// a second on screen when the stretch allows it.
pub(crate) fn cues_for(stretch: Stretch, text: &str) -> Vec<SubtitleCue> {
    let text = text.trim();
    if is_noise(text) {
        return Vec::new();
    }
    let lines = lines(text);
    let groups: Vec<String> = lines.chunks(2).map(|c| c.join("\n")).collect();
    let total_chars: usize = groups.iter().map(|g| g.chars().count()).sum::<usize>().max(1);
    let span = (stretch.end - stretch.start).max(1);
    let mut at = stretch.start;
    let mut cues = Vec::new();
    for (n, group) in groups.iter().enumerate() {
        let share = span * group.chars().count() as i64 / total_chars as i64;
        let end = if n == groups.len() - 1 { stretch.end } else { at + share };
        let end = end.max(at + 1_000.min(span));
        cues.push(SubtitleCue { start_ms: at, end_ms: end, text: group.clone() });
        at = end;
    }
    cues
}

/// `<dir>/<stem>.<lang>.whisper.srt`.
fn target_file(video: &Path, language: &str) -> Result<PathBuf> {
    let dir = video.parent().ok_or(Error::NotFound)?;
    let stem = video.file_stem().and_then(|s| s.to_str()).ok_or(Error::NotFound)?;
    Ok(dir.join(format!("{stem}.{language}.whisper.srt")))
}

impl SubtitleSearchService {
    /// The latest generation for a title, if any.
    pub async fn generation(&self, actor: &Actor, item: ItemId) -> Result<SubtitleGeneration> {
        actor.require_admin()?;
        let jobs = self.generations.jobs.lock().map_err(|_| Error::Internal("lock".into()))?;
        jobs.get(&item).map(|(job, _)| job.clone()).ok_or(Error::NotFound)
    }

    /// Stop a running generation; what was made so far is thrown away.
    pub async fn cancel_generation(&self, actor: &Actor, item: ItemId) -> Result<()> {
        actor.require_admin()?;
        let jobs = self.generations.jobs.lock().map_err(|_| Error::Internal("lock".into()))?;
        let (job, stop) = jobs.get(&item).ok_or(Error::NotFound)?;
        if job.state != GenerationState::Running {
            return Err(Error::Conflict("no generation is running for this title".into()));
        }
        stop.store(true, Ordering::Release);
        Ok(())
    }

    /// Start making subtitles from the title's speech (admins). Answers at once; follow it with
    /// [`Self::generation`].
    pub async fn generate(
        &self,
        actor: &Actor,
        item: ItemId,
        req: GenerateSubtitlesRequest,
    ) -> Result<SubtitleGeneration> {
        actor.require_admin()?;
        let language = clean_language(&req.language)?;
        let whisper_language = language.split('-').next().unwrap_or(&language).to_owned();
        let detail = self.video(actor, item).await?;
        let part = self.subtitle_part(detail.id, req.part_id).await?;
        let resolved = self.stream.resolve_part(actor, part.id).await?;
        if resolved.path.to_str().is_some_and(|p| p.starts_with(mbl_core::NODE_URI_SCHEME)) {
            return Err(Error::Validation(
                "Subtitles cannot be saved next to files on a storage node yet".into(),
            ));
        }
        let Some(engine) = tokio::task::spawn_blocking(mbl_ai::recognizer).await.ok().flatten()
        else {
            return Err(Error::Unavailable(
                "Generating subtitles needs Whisper on a Hailo-10H or whisper.cpp (Hardware page)"
                    .into(),
            ));
        };
        let permit = self.generations.running.clone().try_lock_owned().map_err(|_| {
            Error::Conflict("Subtitles are being generated for another title; try later".into())
        })?;
        let stop = Arc::new(AtomicBool::new(false));
        let job = SubtitleGeneration {
            item_id: item,
            part_id: part.id,
            state: GenerationState::Running,
            language: language.clone(),
            engine: engine.name(),
            progress: 0.0,
            cues: 0,
            started_at: mbl_core::time::now_ms(),
            finished_at: None,
            error: None,
            stream_index: None,
            file_name: None,
        };
        self.generations
            .jobs
            .lock()
            .map_err(|_| Error::Internal("lock".into()))?
            .insert(item, (job.clone(), stop.clone()));
        tracing::info!(item = item.0, part = part.id.0, engine = %engine.name(), %language, "generating subtitles");
        let service = self.clone();
        let (part_id, video) = (part.id, resolved.path.clone());
        tokio::spawn(async move {
            let _permit = permit;
            let result = service
                .run_generation(item, part_id, &video, &language, &whisper_language, engine, &stop)
                .await;
            let now = mbl_core::time::now_ms();
            match result {
                Ok((stream_index, file_name, cues)) => {
                    tracing::info!(item = item.0, cues, "subtitles generated");
                    service.generations.update(item, |j| {
                        j.state = GenerationState::Done;
                        j.progress = 1.0;
                        j.cues = cues;
                        j.stream_index = Some(stream_index);
                        j.file_name = Some(file_name);
                        j.finished_at = Some(now);
                    });
                }
                Err(_) if stop.load(Ordering::Acquire) => {
                    tracing::info!(item = item.0, "subtitle generation stopped");
                    service.generations.update(item, |j| {
                        j.state = GenerationState::Cancelled;
                        j.finished_at = Some(now);
                    });
                }
                Err(error) => {
                    tracing::warn!(item = item.0, %error, "subtitle generation failed");
                    service.generations.update(item, |j| {
                        j.state = GenerationState::Failed;
                        j.error = Some(error.to_string());
                        j.finished_at = Some(now);
                    });
                }
            }
        });
        Ok(job)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_generation(
        &self,
        item: ItemId,
        part_id: PartId,
        video: &Path,
        language: &str,
        whisper_language: &str,
        engine: Arc<dyn mbl_ai::SpeechRecognizer>,
        stop: &AtomicBool,
    ) -> Result<(u32, String, u32)> {
        let speech = self.stream.speech_map(part_id).await?;
        let stretches = stretches(&speech);
        if stretches.is_empty() {
            return Err(Error::Validation("No speech was found in this title".into()));
        }
        let total_ms = speech.len() as i64 * FRAME_MS;
        let mut child = tokio::process::Command::new(self.stream.ffmpeg_bin())
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(video)
            .args(["-map", "0:a:0", "-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| Error::Unavailable(format!("FFmpeg could not start: {e}")))?;
        let mut stdout = child.stdout.take().ok_or_else(|| Error::Internal("no stdout".into()))?;

        let mut cues: Vec<SubtitleCue> = Vec::new();
        let mut next = 0usize;
        let mut pcm: Vec<f32> = Vec::new();
        let mut position: i64 = 0; // samples read
        let mut buf = vec![0u8; 64 * 1024];
        let mut odd: Option<u8> = None;
        let mut finished = false;
        while next < stretches.len() {
            if stop.load(Ordering::Acquire) {
                return Err(Error::Conflict("stopped".into()));
            }
            let read =
                if finished { 0 } else { stdout.read(&mut buf).await.map_err(Error::internal)? };
            if read == 0 {
                finished = true;
            }
            let mut bytes: Vec<u8> = Vec::with_capacity(read + 1);
            bytes.extend(odd.take());
            bytes.extend_from_slice(&buf[..read]);
            let (pairs, rest) = bytes.as_chunks::<2>();
            odd = rest.first().copied();
            for pair in pairs {
                let ms = position * 1000 / RATE;
                position += 1;
                let Some(s) = stretches.get(next) else { break };
                if ms >= s.start && ms < s.end {
                    pcm.push(f32::from(i16::from_le_bytes(*pair)) / 32768.0);
                }
                if ms + 1 >= s.end {
                    // The stretch has passed: transcribe it now (FFmpeg waits meanwhile).
                    let stretch = *s;
                    next += 1;
                    let samples = std::mem::take(&mut pcm);
                    self.transcribe_stretch(
                        &engine,
                        &samples,
                        whisper_language,
                        stretch,
                        stop,
                        &mut cues,
                    )
                    .await?;
                    let progress = (stretch.end as f32 / total_ms.max(1) as f32).min(1.0);
                    let count = cues.len() as u32;
                    self.generations.update(item, |j| {
                        j.progress = progress;
                        j.cues = count;
                    });
                }
            }
            if finished {
                // The audio ended before the speech map did: transcribe what is left.
                if let Some(s) = stretches.get(next).copied() {
                    let samples = std::mem::take(&mut pcm);
                    self.transcribe_stretch(
                        &engine,
                        &samples,
                        whisper_language,
                        s,
                        stop,
                        &mut cues,
                    )
                    .await?;
                }
                break;
            }
        }
        drop(stdout);
        let _ = child.kill().await;
        if cues.is_empty() {
            return Err(Error::Validation("Whisper heard no words in this title".into()));
        }
        let target = target_file(video, language)?;
        let text = serialize_srt(&cues);
        let tmp = target.with_extension("srt.mbl-part");
        tokio::fs::write(&tmp, text.as_bytes()).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                Error::Validation(format!(
                    "MBL may not write in the folder {}; give the MBL service write access there",
                    target.parent().map(|p| p.display().to_string()).unwrap_or_default()
                ))
            } else {
                Error::internal(e)
            }
        })?;
        if let Err(error) = tokio::fs::rename(&tmp, &target).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(Error::internal(error));
        }
        let target_str = target.to_str().ok_or(Error::NotFound)?.to_owned();
        // Made again: keep the track it already has, drop old conversions.
        let existing =
            mbl_db::repo::media::external_subtitle_index(&self.db, part_id, &target_str).await?;
        let stream_index = match existing {
            Some(idx) => {
                self.stream.forget_subtitle_conversions(part_id, idx).await;
                idx
            }
            None => {
                mbl_db::repo::media::add_external_subtitle(
                    &self.db,
                    part_id,
                    language,
                    Some("Whisper"),
                    &target_str,
                )
                .await?
            }
        };
        let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        Ok((stream_index, file_name, cues.len() as u32))
    }

    async fn transcribe_stretch(
        &self,
        engine: &Arc<dyn mbl_ai::SpeechRecognizer>,
        samples: &[f32],
        language: &str,
        stretch: Stretch,
        stop: &AtomicBool,
        cues: &mut Vec<SubtitleCue>,
    ) -> Result<()> {
        if samples.len() < (MIN_STRETCH_MS * RATE / 1000) as usize / 2 {
            return Ok(());
        }
        // A graphics card engine gives way while every encoder slot is busy.
        while engine.uses_gpu() && mbl_ai::gpu_busy() {
            if stop.load(Ordering::Acquire) {
                return Err(Error::Conflict("stopped".into()));
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
        let Some(text) = engine.transcribe(samples, Some(language)).await else {
            tracing::debug!(start_ms = stretch.start, "a stretch of speech was not transcribed");
            return Ok(());
        };
        cues.extend(cues_for(stretch, &text));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(spans: &[(i64, i64)], total_ms: i64) -> Vec<bool> {
        let mut speech = vec![false; (total_ms / FRAME_MS) as usize];
        for (from, to) in spans {
            for f in (from / FRAME_MS)..(to / FRAME_MS) {
                speech[f as usize] = true;
            }
        }
        speech
    }

    #[test]
    fn speech_becomes_padded_stretches_joined_across_short_pauses() {
        let speech = map(&[(1_000, 2_000), (2_300, 3_000), (6_000, 6_200), (8_000, 9_000)], 20_000);
        let s = stretches(&speech);
        // 1.0–2.0 and 2.3–3.0 join; 6.0–6.2 is too short; 8.0–9.0 stands alone.
        assert_eq!(
            s,
            vec![Stretch { start: 850, end: 3_150 }, Stretch { start: 7_850, end: 9_150 }]
        );
    }

    #[test]
    fn long_speech_is_cut_and_neighbours_never_overlap() {
        let speech = map(&[(0, 20_000)], 30_000);
        let s = stretches(&speech);
        assert_eq!(s.len(), 3);
        assert!(s.iter().all(|x| x.end - x.start <= MAX_STRETCH_MS + 2 * PAD_MS));
        assert!(s.windows(2).all(|w| w[0].end <= w[1].start));
        assert_eq!(s[0].start, 0);
        assert_eq!(s[2].end, 20_150);
    }

    #[test]
    fn text_becomes_two_line_cues_and_noise_is_dropped() {
        let stretch = Stretch { start: 10_000, end: 16_000 };
        let cues = cues_for(stretch, " Hello there. ");
        assert_eq!(
            cues,
            vec![SubtitleCue { start_ms: 10_000, end_ms: 16_000, text: "Hello there.".into() }]
        );
        let long = "We have to leave the city tonight before the bridges close, otherwise we will \
                    never get across the river and nobody will ever find us again.";
        let cues = cues_for(stretch, long);
        assert_eq!(cues.len(), 2);
        assert!(cues.iter().all(|c| c.text.lines().count() <= 2));
        assert!(cues.iter().all(|c| c.text.lines().all(|l| l.chars().count() <= LINE_CHARS)));
        assert_eq!(cues[0].start_ms, 10_000);
        assert_eq!(cues[1].end_ms, 16_000);
        assert_eq!(cues[0].end_ms, cues[1].start_ms);
        for noise in ["", " ... ", "[Music]", "(laughs)", "♪ la la ♪", "Thanks for watching!"] {
            assert!(cues_for(stretch, noise).is_empty(), "{noise:?}");
        }
    }
}
