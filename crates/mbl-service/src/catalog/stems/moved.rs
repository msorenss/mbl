//! Separated voices taken along to another server, and those that come from one.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use mbl_analysis::melody::MelodyNote;
use mbl_core::{Actor, Error, ItemId, PartId, Result};
use serde::{Deserialize, Serialize};

use super::{BACKING, MAX_SECONDS, MELODY, OLDEST_KEPT, StemService, Stored, VERSION};

const MAX_NOTES: usize = 100_000;
const MAX_ENGINE: usize = 100;
const FFMPEG_TIME: Duration = Duration::from_secs(180);

/// The song a separation is for.
#[derive(Debug, Clone, Copy)]
pub(crate) enum StemsOf<'a> {
    /// The track's own file.
    Track(ItemId, PartId),
    /// `youtube:<id>`.
    Video(&'a str),
}

/// `melody.json` as it travels: without the path of the song's file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Melody {
    version: u32,
    engine: String,
    notes: Vec<MelodyNote>,
}

pub(crate) struct StemFiles {
    pub backing: PathBuf,
    pub melody: Vec<u8>,
    /// The track's file it was made from.
    pub path: String,
}

impl StemService {
    /// How many separations there are, and what they take.
    pub(crate) async fn size_on_disk(&self) -> Result<(u64, u64)> {
        let (items, videos) = self.separated().await;
        let (mut count, mut bytes) = (0, 0);
        let mut dirs = Vec::new();
        for item in items {
            dirs.push(self.dir(item).await?);
        }
        for key in videos {
            dirs.push(self.song_dir(&key).await?);
        }
        for dir in dirs {
            if let Ok(meta) = tokio::fs::metadata(dir.join(BACKING)).await {
                count += 1;
                bytes += meta.len();
            }
        }
        Ok((count, bytes))
    }

    /// The finished separation of a track (for its file as it is now) or a video.
    pub(crate) async fn files_of_track(&self, item: ItemId) -> Option<StemFiles> {
        let source = self.source(None, item).await.ok()?;
        let stored = self.stored(item, &source).await?;
        files(self.dir(item).await.ok()?, stored)
    }

    pub(crate) async fn files_of_video(&self, key: &str) -> Option<StemFiles> {
        let stored = self.stored_song(key).await?;
        files(self.song_dir(key).await.ok()?, stored)
    }

    /// Whether the song has a separation that can be used.
    pub(crate) async fn has(&self, song: StemsOf<'_>) -> bool {
        match song {
            StemsOf::Track(item, _) => match self.source(None, item).await {
                Ok(source) => self.stored(item, &source).await.is_some(),
                Err(_) => false,
            },
            StemsOf::Video(key) => self.stored_song(key).await.is_some(),
        }
    }

    /// Keeps a separation from another server (admins). `backing` goes through FFmpeg, so that
    /// nothing but sound is kept.
    pub(crate) async fn import(
        &self,
        actor: &Actor,
        song: StemsOf<'_>,
        backing: &Path,
        melody: &[u8],
    ) -> Result<()> {
        actor.require_admin()?;
        let melody: Melody = serde_json::from_slice(melody)
            .ok()
            .filter(|m: &Melody| {
                (OLDEST_KEPT..=VERSION).contains(&m.version)
                    && m.notes.len() <= MAX_NOTES
                    && m.engine.len() <= MAX_ENGINE
                    && !m.engine.contains(char::is_control)
            })
            .ok_or_else(|| Error::Validation("the separated voice is damaged".into()))?;
        let (dir, path, size, modified_ms) = match song {
            StemsOf::Track(item, part) => {
                let source = self.source(Some(actor), item).await?;
                let part = mbl_db::repo::media::part_for_stream(&self.db, part)
                    .await?
                    .ok_or(Error::NotFound)?;
                if Path::new(&part.path) != source.path {
                    return Err(Error::Validation(
                        "the song is played from another file here".into(),
                    ));
                }
                (self.dir(item).await?, part.path, source.size, source.modified_ms)
            }
            StemsOf::Video(key) => (self.song_dir(key).await?, key.to_owned(), 0, 0),
        };
        let _one = self.one.lock().await;
        tokio::fs::create_dir_all(&dir).await?;
        let made = tempfile::Builder::new().prefix(".part-").tempfile_in(&dir)?.into_temp_path();
        sound_only(self.stream.ffmpeg_bin(), backing, &made).await?;
        let stored = Stored {
            version: melody.version,
            path,
            size,
            modified_ms,
            engine: melody.engine,
            notes: melody.notes,
        };
        let json = serde_json::to_vec(&stored).map_err(Error::internal)?;
        // The old notes go first: a new backing track must never be read with them.
        match tokio::fs::remove_file(dir.join(MELODY)).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        made.persist(dir.join(BACKING)).map_err(|e| Error::internal(e.error))?;
        tokio::fs::write(dir.join(MELODY), json).await?;
        if let StemsOf::Video(key) = song {
            self.keep_within_limit(key).await?;
        }
        Ok(())
    }
}

fn files(dir: PathBuf, stored: Stored) -> Option<StemFiles> {
    let melody = Melody { version: stored.version, engine: stored.engine, notes: stored.notes };
    Some(StemFiles {
        backing: dir.join(BACKING),
        melody: serde_json::to_vec(&melody).ok()?,
        path: stored.path,
    })
}

/// Copies the first sound track of an MP4 file. The reader is given, so a file cannot pass for a
/// playlist that opens other files.
async fn sound_only(ffmpeg: &Path, input: &Path, output: &Path) -> Result<()> {
    let run = tokio::process::Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-y", "-protocol_whitelist", "file", "-f", "mov", "-i"])
        .arg(input)
        .args(["-map", "0:a:0", "-map_metadata", "-1", "-map_chapters", "-1", "-t"])
        .arg(MAX_SECONDS.to_string())
        .args(["-c:a", "copy", "-movflags", "+faststart", "-f", "mp4"])
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    let done = tokio::time::timeout(FFMPEG_TIME, run)
        .await
        .map_err(|_| Error::Unavailable("FFmpeg took too long".into()))?
        .map_err(|e| Error::Unavailable(format!("FFmpeg did not start: {e}")))?;
    if done.success() {
        Ok(())
    } else {
        Err(Error::Validation("the backing track is not sound".into()))
    }
}
