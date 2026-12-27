//! Karaoke in another key: the song, or its backing track, made higher or lower by whole
//! semitones without changing its speed.
//!
//! FFmpeg makes a file once somebody asks for a key, one file at a time and at low priority. The
//! player asks again every second until it is ready, and a file nobody asks for any longer is not
//! made. Files are kept in `<cache>/karaoke-key/`, up to [`MAX_BYTES`]; those played longest ago go
//! first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use mbl_core::{Actor, Error, ItemId, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;

use crate::online::OnlineService;
use crate::stems::StemService;

/// The furthest a song goes, up or down.
pub const MAX_KEY: i8 = 6;
/// Longer songs are refused.
const MAX_LENGTH: Duration = Duration::from_secs(15 * 60);
/// What the finished files may take together.
const MAX_BYTES: u64 = 500 * 1024 * 1024;
/// A file played this recently stays, also when the folder is full.
const KEEP_PLAYED: Duration = Duration::from_secs(3600);
/// A file that waits for its turn is dropped when nobody has asked for it this long.
const FORGOTTEN: Duration = Duration::from_secs(10);
/// How long a failure is told before the next request tries again.
const FAILED_FOR: Duration = Duration::from_secs(10);
/// The folder in the cache; `cache_sweep` clears what a stopped server left in it.
pub(crate) const FOLDER: &str = "karaoke-key";

/// What is made in another key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum KeyTrack {
    /// The song as it is.
    Song,
    /// Its backing track, once its voice is separated.
    Backing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum KeyState {
    Ready,
    Making,
    Failed,
}

/// How far the song in another key has come.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyStatus {
    pub state: KeyState,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl KeyStatus {
    fn of(state: KeyState) -> Self {
        Self { state, error: None }
    }
}

/// A file being made, waiting for its turn, or failed.
enum Work {
    Making { asked: Instant },
    Failed { at: Instant, error: String },
}

struct Inner {
    stems: StemService,
    online: OnlineService,
    ffmpeg: PathBuf,
    folder: PathBuf,
    /// By file name.
    work: Mutex<HashMap<String, Work>>,
    /// When a file was last played, by name.
    played: Mutex<HashMap<String, SystemTime>>,
    turn: tokio::sync::Mutex<()>,
    rubberband: tokio::sync::OnceCell<bool>,
}

#[derive(Clone)]
pub struct KaraokeKeyService(Arc<Inner>);

impl std::fmt::Debug for KaraokeKeyService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KaraokeKeyService").finish_non_exhaustive()
    }
}

/// The FFmpeg filter that moves the sound by `semitones`. Without Rubber Band the sound is played
/// faster or slower, and then stretched back to its length.
fn filter(semitones: i8, rubberband: bool) -> String {
    let pitch = 2f64.powf(f64::from(semitones) / 12.0);
    if rubberband {
        format!("aresample=44100,rubberband=pitch={pitch:.6}")
    } else {
        format!(
            "aresample=44100,asetrate={:.0},aresample=44100,atempo={:.6}",
            44_100.0 * pitch,
            1.0 / pitch
        )
    }
}

/// The name of the file made from `source` as it is now.
fn file_name(source: &Path, meta: &std::fs::Metadata, track: KeyTrack, semitones: i8) -> String {
    let changed = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    let mut hash = Sha256::new();
    hash.update(source.as_os_str().as_encoded_bytes());
    hash.update(format!("\0{}\0{changed}\0{track:?}\0{semitones}", meta.len()));
    format!("{}.m4a", hex(&hash.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Removes finished files until the folder holds at most `max` bytes: those played longest ago
/// first, and none that `played` or the file's own time puts within [`KEEP_PLAYED`].
fn trim(folder: &Path, max: u64, played: &HashMap<String, SystemTime>, now: SystemTime) {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();
            let meta = std::fs::symlink_metadata(entry.path()).ok()?;
            if !meta.is_file() || !name.ends_with(".m4a") {
                return None;
            }
            let made = meta.modified().ok()?;
            let last = played.get(&name).map_or(made, |p| made.max(*p));
            Some((last, meta.len(), entry.path()))
        })
        .collect();
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    for (last, size, path) in files {
        if total <= max || now.duration_since(last).unwrap_or_default() < KEEP_PLAYED {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

/// FFmpeg behind whatever else the computer does.
fn quiet_ffmpeg(ffmpeg: &Path) -> tokio::process::Command {
    #[cfg(unix)]
    {
        let mut command = tokio::process::Command::new("nice");
        command.args(["-n", "10"]).arg(ffmpeg);
        command
    }
    #[cfg(not(unix))]
    {
        let mut command = tokio::process::Command::new(ffmpeg);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000 | 0x0000_4000); // CREATE_NO_WINDOW, BELOW_NORMAL
        command
    }
}

async fn has_rubberband(ffmpeg: &Path) -> bool {
    tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-filters"])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .is_ok_and(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|line| line.split_whitespace().nth(1) == Some("rubberband"))
        })
}

/// Makes `target` from `source`, through a file of its own beside it.
async fn make(ffmpeg: &Path, source: &Path, filter: &str, target: &Path) -> Result<()> {
    let part = target.with_extension("part");
    let mut command = quiet_ffmpeg(ffmpeg);
    let run = command
        .args(["-nostdin", "-v", "error", "-y", "-threads", "2", "-i"])
        .arg(source)
        .args(["-map", "0:a:0", "-map_metadata", "-1", "-ac", "2", "-af", filter])
        .args(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-f", "mp4"])
        .arg(&part)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let done = tokio::time::timeout(MAX_LENGTH, run).await;
    let error = match done {
        Ok(Ok(out)) if out.status.success() => {
            return tokio::fs::rename(&part, target).await.map_err(Error::internal);
        }
        Ok(Ok(out)) => String::from_utf8_lossy(&out.stderr)
            .lines()
            .last()
            .unwrap_or("FFmpeg stopped")
            .trim()
            .chars()
            .take(200)
            .collect(),
        Ok(Err(e)) => format!("FFmpeg did not start: {e}"),
        Err(_) => "It took too long".to_owned(),
    };
    let _ = tokio::fs::remove_file(&part).await;
    Err(Error::External(error))
}

fn check_key(semitones: i8) -> Result<()> {
    if semitones == 0 || semitones.unsigned_abs() > MAX_KEY.unsigned_abs() {
        return Err(Error::Validation(format!(
            "The key can be changed by 1 to {MAX_KEY} semitones, up or down"
        )));
    }
    Ok(())
}

impl KaraokeKeyService {
    /// Files go in `cache`; `ffmpeg` makes them.
    pub fn new(stems: StemService, online: OnlineService, ffmpeg: PathBuf, cache: &Path) -> Self {
        Self(Arc::new(Inner {
            stems,
            online,
            ffmpeg,
            folder: cache.join(FOLDER),
            work: Mutex::default(),
            played: Mutex::default(),
            turn: tokio::sync::Mutex::default(),
            rubberband: tokio::sync::OnceCell::new(),
        }))
    }

    /// Whether the track is ready in that key; starts making it when it is not.
    pub async fn status(
        &self,
        actor: &Actor,
        item: ItemId,
        track: KeyTrack,
        semitones: i8,
    ) -> Result<KeyStatus> {
        check_key(semitones)?;
        let source = self.source(actor, item, track).await?;
        self.ask(&source, track, semitones).await
    }

    /// The track's file in that key; not found until it is ready.
    pub async fn audio(
        &self,
        actor: &Actor,
        item: ItemId,
        track: KeyTrack,
        semitones: i8,
    ) -> Result<PathBuf> {
        check_key(semitones)?;
        let source = self.source(actor, item, track).await?;
        self.finished(&source, track, semitones).await
    }

    /// The same for a video from a site, whose backing track can change key.
    pub async fn song_status(
        &self,
        actor: &Actor,
        key: &str,
        track: KeyTrack,
        semitones: i8,
    ) -> Result<KeyStatus> {
        let source = self.video(actor, key, track, semitones).await?;
        self.ask(&source, track, semitones).await
    }

    pub async fn song_audio(
        &self,
        actor: &Actor,
        key: &str,
        track: KeyTrack,
        semitones: i8,
    ) -> Result<PathBuf> {
        let source = self.video(actor, key, track, semitones).await?;
        self.finished(&source, track, semitones).await
    }

    async fn source(&self, actor: &Actor, item: ItemId, track: KeyTrack) -> Result<PathBuf> {
        match track {
            // Separated songs are short enough.
            KeyTrack::Backing => self.0.stems.backing(actor, item).await,
            KeyTrack::Song => {
                let (path, length) = self.0.stems.song_file(actor, item).await?;
                if length.is_some_and(|l| l > MAX_LENGTH) {
                    return Err(Error::Validation(format!(
                        "It is longer than {} minutes",
                        MAX_LENGTH.as_secs() / 60
                    )));
                }
                Ok(path)
            }
        }
    }

    async fn video(
        &self,
        actor: &Actor,
        key: &str,
        track: KeyTrack,
        semitones: i8,
    ) -> Result<PathBuf> {
        check_key(semitones)?;
        if track == KeyTrack::Song {
            return Err(Error::Validation(
                "A video changes key with its backing track only".into(),
            ));
        }
        self.0.online.song_backing(actor, key).await
    }

    async fn target(&self, source: &Path, track: KeyTrack, semitones: i8) -> Result<PathBuf> {
        let meta = tokio::fs::metadata(source).await.map_err(|_| Error::NotFound)?;
        Ok(self.0.folder.join(file_name(source, &meta, track, semitones)))
    }

    async fn finished(&self, source: &Path, track: KeyTrack, semitones: i8) -> Result<PathBuf> {
        let target = self.target(source, track, semitones).await?;
        if !tokio::fs::metadata(&target).await.is_ok_and(|m| m.is_file()) {
            return Err(Error::NotFound);
        }
        self.mark_played(&target);
        Ok(target)
    }

    fn mark_played(&self, target: &Path) {
        if let Some(name) = target.file_name().and_then(|n| n.to_str())
            && let Ok(mut played) = self.0.played.lock()
        {
            let now = SystemTime::now();
            played.retain(|_, at| now.duration_since(*at).unwrap_or_default() < KEEP_PLAYED);
            played.insert(name.to_owned(), now);
        }
    }

    async fn ask(&self, source: &Path, track: KeyTrack, semitones: i8) -> Result<KeyStatus> {
        let target = self.target(source, track, semitones).await?;
        let name = target.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        {
            let mut work =
                self.0.work.lock().map_err(|_| Error::Internal("the key work is lost".into()))?;
            match work.get_mut(&name) {
                Some(Work::Making { asked }) => {
                    *asked = Instant::now();
                    return Ok(KeyStatus::of(KeyState::Making));
                }
                Some(Work::Failed { at, error }) if at.elapsed() < FAILED_FOR => {
                    return Ok(KeyStatus { state: KeyState::Failed, error: Some(error.clone()) });
                }
                _ => {}
            }
            // Looked at under the lock: work leaves the map only once its file is in place.
            if target.is_file() {
                drop(work);
                self.mark_played(&target);
                return Ok(KeyStatus::of(KeyState::Ready));
            }
            work.insert(name.clone(), Work::Making { asked: Instant::now() });
        }
        let service = self.clone();
        let source = source.to_owned();
        tokio::spawn(async move { service.make_in_turn(name, source, target, semitones).await });
        Ok(KeyStatus::of(KeyState::Making))
    }

    async fn make_in_turn(&self, name: String, source: PathBuf, target: PathBuf, semitones: i8) {
        let inner = &self.0;
        let _turn = inner.turn.lock().await;
        // Somebody who pressed − three times wants the last key, not the two on the way.
        if let Ok(mut work) = inner.work.lock()
            && matches!(work.get(&name), Some(Work::Making { asked }) if asked.elapsed() > FORGOTTEN)
        {
            work.remove(&name);
            return;
        }
        let rubberband =
            *inner.rubberband.get_or_init(|| async { has_rubberband(&inner.ffmpeg).await }).await;
        let made = match tokio::fs::create_dir_all(&inner.folder).await {
            Ok(()) => make(&inner.ffmpeg, &source, &filter(semitones, rubberband), &target).await,
            Err(e) => Err(Error::internal(e)),
        };
        if let Ok(mut work) = inner.work.lock() {
            work.retain(|_, w| !matches!(w, Work::Failed { at, .. } if at.elapsed() >= FAILED_FOR));
            match &made {
                Ok(()) => work.remove(&name),
                Err(error) => {
                    tracing::warn!(target: "mbl::karaoke", %error, "a song could not be made in another key");
                    work.insert(name, Work::Failed { at: Instant::now(), error: reason(error) })
                }
            };
        }
        let folder = inner.folder.clone();
        let played = inner.played.lock().map(|p| p.clone()).unwrap_or_default();
        let _ = tokio::task::spawn_blocking(move || {
            trim(&folder, MAX_BYTES, &played, SystemTime::now());
        })
        .await;
    }
}

/// The error without the name of its kind.
fn reason(error: &Error) -> String {
    match error {
        Error::External(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_filter_moves_the_key_and_keeps_the_length() {
        assert_eq!(filter(-3, true), "aresample=44100,rubberband=pitch=0.840896");
        assert_eq!(
            filter(-3, false),
            "aresample=44100,asetrate=37084,aresample=44100,atempo=1.189207"
        );
        assert_eq!(filter(6, true), "aresample=44100,rubberband=pitch=1.414214");
    }

    #[test]
    fn a_full_folder_loses_what_was_played_longest_ago() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        let hours = |n: u64| now - Duration::from_secs(n * 3600);
        for (name, made) in [("a.m4a", 9), ("b.m4a", 8), ("c.m4a", 7), ("other.txt", 9)] {
            let path = dir.path().join(name);
            std::fs::write(&path, [0u8; 100]).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(hours(made))
                .unwrap();
        }
        let left = || {
            let mut names: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        // The oldest was played again five hours ago.
        let mut played = HashMap::from([("a.m4a".to_owned(), hours(5))]);
        trim(dir.path(), 300, &played, now);
        assert_eq!(left().len(), 4);
        trim(dir.path(), 200, &played, now);
        assert_eq!(left(), ["a.m4a", "c.m4a", "other.txt"]);
        // One that plays now stays, however full it is.
        played.insert("a.m4a".to_owned(), now);
        trim(dir.path(), 0, &played, now);
        assert_eq!(left(), ["a.m4a", "other.txt"]);
    }

    /// The strongest tone in the middle of a mono sound, to the nearest hertz.
    fn strongest_tone(samples: &[f32]) -> u32 {
        let part = &samples[samples.len() / 3..samples.len() / 3 + 44_100];
        let power = |hz: u32| {
            let step = std::f64::consts::TAU * f64::from(hz) / 44_100.0;
            let (re, im) = part.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
                let (sin, cos) = (step * i as f64).sin_cos();
                (re + f64::from(*v) * cos, im + f64::from(*v) * sin)
            });
            re * re + im * im
        };
        (300..600).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap()
    }

    #[tokio::test]
    async fn both_filters_give_the_right_tone_and_length() {
        let dir = tempfile::tempdir().unwrap();
        let tone = dir.path().join("tone.flac");
        let made = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=5"])
            .arg(&tone)
            .status()
            .unwrap();
        assert!(made.success());
        for rubberband in [has_rubberband(Path::new("ffmpeg")).await, false] {
            let target = dir.path().join(format!("{rubberband}.m4a"));
            make(Path::new("ffmpeg"), &tone, &filter(-3, rubberband), &target).await.unwrap();
            assert!(!target.with_extension("part").exists());
            let out = std::process::Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(&target)
                .args(["-ac", "1", "-ar", "44100", "-f", "f32le", "-"])
                .output()
                .unwrap();
            let samples: Vec<f32> =
                out.stdout.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            let length_ms = samples.len() as f64 / 44.1;
            assert!((length_ms - 5000.0).abs() < 50.0, "{rubberband}: {length_ms} ms");
            let hz = strongest_tone(&samples);
            assert!((368..=372).contains(&hz), "{rubberband}: {hz} Hz");
        }
    }

    #[tokio::test]
    async fn a_failure_says_why_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken.flac");
        std::fs::write(&broken, b"not sound").unwrap();
        let target = dir.path().join("x.m4a");
        let error =
            make(Path::new("ffmpeg"), &broken, &filter(2, false), &target).await.unwrap_err();
        assert!(matches!(&error, Error::External(text) if !text.is_empty()), "{error}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
