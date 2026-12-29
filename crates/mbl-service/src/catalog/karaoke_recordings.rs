//! Singers' own recordings: made in the singer's app when they ask for it, sent here as one
//! audio file and kept beside the database (`karaoke-recordings/<id>.<ext>`). Only the owner
//! hears a recording until they share it; then the accounts of this server that may open its
//! song do too. FFmpeg rewrites each upload without converting it, so nothing but sound is
//! kept and players can seek in it. Each account has a size limit, which admins set.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use mbl_core::{Actor, Error, ItemId, Result};
use mbl_db::Db;
use mbl_db::repo::karaoke_recordings::{self as repo, NewRecording, RecordingRow};
use mbl_db::repo::settings::SettingsRepo;
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use utoipa::{IntoParams, ToSchema};

use crate::karaoke_key::MAX_KEY;
use crate::karaoke_lists::{KaraokeListService, KaraokeSongRef};
use crate::stream::StreamService;

/// One recording at most; half an hour of singing takes about a quarter of it.
pub const MAX_UPLOAD: usize = 32 * 1024 * 1024;
const MAX_LENGTH_SECS: u32 = 30 * 60;
const MAX_SCORE: i64 = 10_000;
/// Shared recordings looked through for the list, the latest first.
const SHARED_PAGE: i64 = 200;
const LIMIT: &str = "karaoke.recordings_limit_mb";
const DEFAULT_LIMIT_MB: u32 = 500;
const MAX_LIMIT_MB: u32 = 1_000_000;
const MB: i64 = 1_000_000;
const FFMPEG_TIME: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeRecording {
    pub id: i64,
    /// The library track; 0 for a video, or when the track has been removed.
    pub item_id: i64,
    /// The video sung to (`youtube:<id>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    /// Where in the song the recording starts.
    pub start_ms: i64,
    pub duration_ms: i64,
    pub size_bytes: i64,
    /// `audio/webm`, `audio/ogg` or `audio/mp4`.
    pub mime_type: String,
    /// The music is in the recording, not only the voice.
    pub with_music: bool,
    /// Semitones the song played above its own key (−6 to 6). A recording with only the voice
    /// is played over the song in this key.
    pub key: i8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<i64>,
    /// Unix time in ms.
    pub created_at: i64,
    /// Other accounts on this server that may open the song can hear it.
    pub shared: bool,
    /// The caller's own.
    pub mine: bool,
    pub owner_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeRecordings {
    /// The latest first.
    pub recordings: Vec<KaraokeRecording>,
    /// What the caller's own recordings take.
    pub used_bytes: i64,
    /// What they may take; 0 when recordings are turned off.
    pub max_bytes: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum RecordingScope {
    #[default]
    Mine,
    Shared,
}

#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct RecordingsQuery {
    /// `mine` (the default) or `shared`: what accounts share, the caller's own included.
    #[serde(default)]
    pub scope: RecordingScope,
}

/// What was sung; the sound is the request's body.
#[derive(Debug, Clone, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct NewKaraokeRecording {
    /// The library track (leave out or 0 with `songKey`).
    #[serde(default)]
    pub item_id: Option<i64>,
    /// The video sung to (`youtube:<id>`).
    #[serde(default)]
    pub song_key: Option<String>,
    /// Where in the song the recording starts.
    #[serde(default)]
    pub start_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default)]
    pub with_music: bool,
    /// Semitones the song played above its own key: −6 to 6, 0 when left out.
    #[serde(default)]
    pub key: i8,
    #[serde(default)]
    pub score: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateKaraokeRecording {
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeRecordingSettings {
    /// Megabytes each account may use; 0 turns recordings off (those there stay).
    pub limit_mb: u32,
}

/// The sound of a recording, ready to be sent.
#[derive(Debug, Clone)]
pub struct RecordingFile {
    pub path: PathBuf,
    pub mime_type: String,
    /// A name for a download, such as `Artist - Title.webm`.
    pub name: String,
}

/// The kinds of sound taken: MIME type, file ending, and FFmpeg's reader and writer.
struct Kind {
    mime: &'static str,
    ext: &'static str,
    demuxer: &'static str,
    muxer: &'static str,
}

const KINDS: [Kind; 3] = [
    Kind { mime: "audio/webm", ext: "webm", demuxer: "matroska", muxer: "webm" },
    Kind { mime: "audio/ogg", ext: "ogg", demuxer: "ogg", muxer: "ogg" },
    Kind { mime: "audio/mp4", ext: "m4a", demuxer: "mov", muxer: "mp4" },
];

/// `audio/webm;codecs=opus` is `audio/webm`.
fn kind_of(content_type: &str) -> Option<&'static Kind> {
    let mime = content_type.split(';').next().unwrap_or("").trim();
    KINDS.iter().find(|k| k.mime.eq_ignore_ascii_case(mime))
}

pub fn too_large() -> Error {
    Error::TooLarge {
        code: "recording_too_large",
        message: format!("a recording is at most {} MB", MAX_UPLOAD / 1024 / 1024),
    }
}

fn full() -> Error {
    Error::TooLarge {
        code: "recordings_full",
        message: "there is no room left for your recordings; delete some first".into(),
    }
}

#[derive(Clone)]
pub struct KaraokeRecordingService {
    db: Db,
    songs: KaraokeListService,
    stream: StreamService,
    /// One upload is counted and saved at a time, so two cannot share the last space.
    saving: Arc<tokio::sync::Mutex<()>>,
    /// One conversion at a time, and never two of the same recording.
    converting: Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for KaraokeRecordingService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KaraokeRecordingService").finish_non_exhaustive()
    }
}

impl KaraokeRecordingService {
    pub fn new(db: Db, songs: KaraokeListService, stream: StreamService) -> Self {
        Self { db, songs, stream, saving: Arc::default(), converting: Arc::default() }
    }

    async fn folder(&self) -> Result<PathBuf> {
        let file = mbl_db::repo::maintenance::db_file(&self.db)
            .await?
            .ok_or_else(|| Error::Unavailable("the database is not a file".into()))?;
        Ok(Path::new(&file).parent().unwrap_or(Path::new(".")).join("karaoke-recordings"))
    }

    async fn limit_mb(&self) -> Result<u32> {
        let saved = SettingsRepo::new(self.db.clone()).get(LIMIT).await?;
        Ok(saved.and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_LIMIT_MB))
    }

    async fn max_bytes(&self) -> Result<i64> {
        Ok(i64::from(self.limit_mb().await?) * MB)
    }

    /// What an account may keep, in bytes.
    pub(crate) async fn room(&self) -> Result<u64> {
        Ok(self.max_bytes().await?.unsigned_abs())
    }

    pub async fn settings(&self, actor: &Actor) -> Result<KaraokeRecordingSettings> {
        actor.require_admin()?;
        Ok(KaraokeRecordingSettings { limit_mb: self.limit_mb().await? })
    }

    pub async fn set_settings(
        &self,
        actor: &Actor,
        change: KaraokeRecordingSettings,
    ) -> Result<KaraokeRecordingSettings> {
        actor.require_admin()?;
        if change.limit_mb > MAX_LIMIT_MB {
            return Err(Error::Validation(format!("the limit is at most {MAX_LIMIT_MB} MB")));
        }
        SettingsRepo::new(self.db.clone()).set(LIMIT, &change.limit_mb.to_string()).await?;
        self.settings(actor).await
    }

    /// The caller may open the recording's song now.
    async fn may_open(&self, actor: &Actor, item: Option<ItemId>, key: Option<&str>) -> bool {
        let song = KaraokeSongRef {
            item_id: item.map(|i| i.0),
            song_key: key.map(ToOwned::to_owned),
            ..Default::default()
        };
        self.songs.check_song(actor, &song).await.is_ok()
    }

    /// The caller's own recordings, or those shared by accounts for songs the caller may open.
    pub async fn list(&self, actor: &Actor, query: RecordingsQuery) -> Result<KaraokeRecordings> {
        let rows = match query.scope {
            RecordingScope::Mine => repo::of_user(&self.db, actor.user_id).await?,
            RecordingScope::Shared => {
                let mut open = std::collections::HashMap::new();
                let mut rows = Vec::new();
                for row in repo::shared(&self.db, SHARED_PAGE).await? {
                    let song = (row.recording.item_id, row.recording.song_key.clone());
                    let may = match open.get(&song) {
                        Some(may) => *may,
                        None => {
                            let may = self.may_open(actor, song.0, song.1.as_deref()).await;
                            open.insert(song, may);
                            may
                        }
                    };
                    if may || row.recording.user_id == actor.user_id {
                        rows.push(row);
                    }
                }
                rows
            }
        };
        Ok(KaraokeRecordings {
            recordings: rows.into_iter().map(|r| view(actor, r)).collect(),
            used_bytes: repo::used_bytes(&self.db, actor.user_id).await?,
            max_bytes: self.max_bytes().await?,
        })
    }

    /// Refuses an upload that cannot be kept, before its body is read. `length` is what the
    /// request says about its size, if it does.
    pub async fn check_room(&self, actor: &Actor, length: Option<u64>) -> Result<()> {
        let max = self.max_bytes().await?;
        if max == 0 {
            return Err(Error::Forbidden);
        }
        if length.is_some_and(|l| l > MAX_UPLOAD as u64) {
            return Err(too_large());
        }
        let used = repo::used_bytes(&self.db, actor.user_id).await?;
        let more = length.and_then(|l| i64::try_from(l).ok()).unwrap_or(0);
        if used >= max || used + more > max {
            return Err(full());
        }
        Ok(())
    }

    /// Saves a recording of a song the caller may open.
    pub async fn add(
        &self,
        actor: &Actor,
        new: NewKaraokeRecording,
        content_type: &str,
        sound: &[u8],
    ) -> Result<KaraokeRecording> {
        self.keep(actor, new, content_type, sound, mbl_core::time::now_ms()).await
    }

    /// The caller's own recordings with their files, for an export.
    pub(crate) async fn files(&self, actor: &Actor) -> Result<Vec<(NewRecording, PathBuf)>> {
        let folder = self.folder().await?;
        let rows = repo::of_user(&self.db, actor.user_id).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let kind = kind_of(&row.recording.mime_type)?;
                Some((row.recording, folder.join(format!("{}.{}", row.id, kind.ext))))
            })
            .collect())
    }

    /// [`Self::add`] for a recording made at `created_at`.
    pub(crate) async fn keep(
        &self,
        actor: &Actor,
        new: NewKaraokeRecording,
        content_type: &str,
        sound: &[u8],
        created_at: i64,
    ) -> Result<KaraokeRecording> {
        if self.max_bytes().await? == 0 {
            return Err(Error::Forbidden);
        }
        if new.key.unsigned_abs() > MAX_KEY.unsigned_abs() {
            return Err(Error::Validation(format!("the key is -{MAX_KEY} to {MAX_KEY} semitones")));
        }
        let kind = kind_of(content_type).ok_or_else(|| {
            Error::Validation("send audio/webm, audio/ogg or audio/mp4 as Content-Type".into())
        })?;
        if sound.len() > MAX_UPLOAD {
            return Err(too_large());
        }
        let song = self
            .songs
            .check_song(
                actor,
                &KaraokeSongRef {
                    item_id: new.item_id.filter(|i| *i > 0),
                    song_key: new.song_key,
                    ..Default::default()
                },
            )
            .await?;

        let folder = self.folder().await?;
        tokio::fs::create_dir_all(&folder).await?;
        let raw = tempfile::Builder::new().prefix(PART).tempfile_in(&folder)?.into_temp_path();
        let clean = tempfile::Builder::new().prefix(PART).tempfile_in(&folder)?.into_temp_path();
        tokio::fs::write(&raw, sound).await?;
        let sung = self
            .ffmpeg(&raw, kind.demuxer, &["-c:a", "copy"], kind.muxer, &clean)
            .await
            .map_err(|e| match e {
                Error::External(_) => Error::Validation("the recording is not sound".into()),
                other => other,
            })?;
        let size_bytes = i64::try_from(tokio::fs::metadata(&clean).await?.len()).unwrap_or(0);

        let saving = self.saving.lock().await;
        if repo::used_bytes(&self.db, actor.user_id).await? + size_bytes > self.max_bytes().await? {
            return Err(full());
        }
        let longest = i64::from(MAX_LENGTH_SECS) * 1000;
        let id = repo::insert(
            &self.db,
            &NewRecording {
                user_id: actor.user_id,
                item_id: song.item_id,
                song_key: song.song_key,
                title: song.title,
                artist: song.artist,
                start_ms: new.start_ms.clamp(0, 24 * 3_600_000),
                duration_ms: sung.unwrap_or(new.duration_ms).clamp(0, longest),
                size_bytes,
                mime_type: kind.mime.into(),
                with_music: new.with_music,
                key: new.key,
                score: new.score.map(|s| s.clamp(0, MAX_SCORE)),
                created_at,
            },
        )
        .await?;
        if let Err(e) = clean.persist(folder.join(format!("{id}.{}", kind.ext))) {
            repo::delete(&self.db, id).await?;
            return Err(Error::internal(e.error));
        }
        drop(saving);
        let row = repo::get(&self.db, id).await?.ok_or(Error::NotFound)?;
        Ok(view(actor, row))
    }

    /// A recording the caller may hear: their own, or a shared one of a song they may open.
    async fn heard_by(&self, actor: &Actor, id: i64) -> Result<RecordingRow> {
        let row = repo::get(&self.db, id).await?.ok_or(Error::NotFound)?;
        let r = &row.recording;
        if r.user_id == actor.user_id
            || (row.shared && self.may_open(actor, r.item_id, r.song_key.as_deref()).await)
        {
            return Ok(row);
        }
        Err(Error::NotFound)
    }

    /// The sound; `m4a` asks for AAC in MP4, which every browser and phone plays.
    pub async fn audio(&self, actor: &Actor, id: i64, m4a: bool) -> Result<RecordingFile> {
        let row = self.heard_by(actor, id).await?;
        let r = row.recording;
        let kind = kind_of(&r.mime_type).ok_or(Error::NotFound)?;
        let folder = self.folder().await?;
        let saved = folder.join(format!("{id}.{}", kind.ext));
        let name = match &r.artist {
            Some(artist) => format!("{artist} - {}", r.title),
            None => r.title.clone(),
        };
        if !m4a || kind.mime == "audio/mp4" {
            return Ok(RecordingFile {
                path: saved,
                mime_type: kind.mime.into(),
                name: format!("{name}.{}", kind.ext),
            });
        }
        let path = folder.join(format!("{id}.aac.m4a"));
        let _one = self.converting.lock().await;
        if !tokio::fs::try_exists(&path).await? {
            if !tokio::fs::try_exists(&saved).await? {
                return Err(Error::NotFound);
            }
            let part = tempfile::Builder::new().prefix(PART).tempfile_in(&folder)?.into_temp_path();
            self.ffmpeg(&saved, kind.demuxer, &["-c:a", "aac", "-b:a", "128k"], "mp4", &part)
                .await?;
            part.persist(&path).map_err(|e| Error::internal(e.error))?;
        }
        Ok(RecordingFile { path, mime_type: "audio/mp4".into(), name: format!("{name}.m4a") })
    }

    /// Shares a recording with the server's accounts, or stops it (the owner).
    pub async fn update(
        &self,
        actor: &Actor,
        id: i64,
        change: UpdateKaraokeRecording,
    ) -> Result<KaraokeRecording> {
        let row = repo::get(&self.db, id).await?.ok_or(Error::NotFound)?;
        if row.recording.user_id != actor.user_id {
            return Err(Error::NotFound);
        }
        repo::set_shared(&self.db, id, change.shared).await?;
        Ok(view(actor, RecordingRow { shared: change.shared, ..row }))
    }

    /// Deletes a recording: the owner, or an admin one that is shared.
    pub async fn delete(&self, actor: &Actor, id: i64) -> Result<()> {
        let row = repo::get(&self.db, id).await?.ok_or(Error::NotFound)?;
        if row.recording.user_id != actor.user_id && !(actor.is_admin && row.shared) {
            return Err(Error::NotFound);
        }
        repo::delete(&self.db, id).await?;
        self.sweep().await
    }

    /// Removes files without a recording: a deleted one, or those of a deleted account.
    pub async fn sweep(&self) -> Result<()> {
        let folder = self.folder().await?;
        if !tokio::fs::try_exists(&folder).await? {
            return Ok(());
        }
        // Files first: a recording saved meanwhile has its row before its file.
        let mut files = Vec::new();
        let mut entries = tokio::fs::read_dir(&folder).await?;
        while let Some(entry) = entries.next_entry().await? {
            files.push(entry);
        }
        let ids = repo::ids(&self.db).await?;
        for entry in files {
            let name = entry.file_name();
            let gone = match id_of(&name) {
                Some(id) => !ids.contains(&id),
                // An upload or conversion that was cut off, by its age.
                None => {
                    name.to_string_lossy().starts_with(PART)
                        && entry
                            .metadata()
                            .await
                            .ok()
                            .and_then(|m| m.modified().ok()?.elapsed().ok())
                            .is_some_and(|age| age > Duration::from_secs(24 * 3600))
                }
            };
            if gone && let Err(e) = tokio::fs::remove_file(entry.path()).await {
                // Windows keeps a file someone is listening to; the next sweep takes it.
                tracing::debug!(error = %e, "a karaoke recording's file stays for now");
            }
        }
        Ok(())
    }

    /// Writes the first sound track of `input` to `output` and tells how long it is. The reader
    /// is given, so a file cannot pass for a playlist that opens other files.
    async fn ffmpeg(
        &self,
        input: &Path,
        demuxer: &str,
        codec: &[&str],
        muxer: &str,
        output: &Path,
    ) -> Result<Option<i64>> {
        let seconds = MAX_LENGTH_SECS.to_string();
        let mut command = Command::new(self.stream.ffmpeg_bin());
        command
            .args(["-nostdin", "-v", "error", "-y", "-protocol_whitelist", "file", "-f", demuxer])
            .arg("-i")
            .arg(input)
            .args(["-map", "0:a:0", "-map_metadata", "-1", "-map_chapters", "-1", "-t", &seconds])
            .args(codec);
        if muxer == "mp4" {
            command.args(["-movflags", "+faststart"]);
        }
        command
            .args(["-progress", "pipe:1", "-f", muxer])
            .arg(output)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let done = tokio::time::timeout(FFMPEG_TIME, command.output())
            .await
            .map_err(|_| Error::Unavailable("FFmpeg took too long".into()))?
            .map_err(|e| Error::Unavailable(format!("FFmpeg did not start: {e}")))?;
        if !done.status.success() {
            let said = String::from_utf8_lossy(&done.stderr);
            let line = said.lines().last().unwrap_or("FFmpeg failed").chars().take(200).collect();
            return Err(Error::External(line));
        }
        Ok(length_ms(&String::from_utf8_lossy(&done.stdout)))
    }
}

const PART: &str = ".part-";

/// `12.webm` and `12.aac.m4a` belong to recording 12.
fn id_of(name: &OsStr) -> Option<i64> {
    name.to_str()?.split('.').next()?.parse().ok()
}

/// The last `out_time_us` of FFmpeg's `-progress`.
fn length_ms(progress: &str) -> Option<i64> {
    progress
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("out_time_us=")?.trim().parse::<i64>().ok())
        .filter(|us| *us > 0)
        .map(|us| us / 1000)
}

fn view(actor: &Actor, row: RecordingRow) -> KaraokeRecording {
    let r = row.recording;
    KaraokeRecording {
        id: row.id,
        item_id: r.item_id.map_or(0, |i| i.0),
        song_key: r.song_key,
        title: r.title,
        artist: r.artist,
        start_ms: r.start_ms,
        duration_ms: r.duration_ms,
        size_bytes: r.size_bytes,
        mime_type: r.mime_type,
        with_music: r.with_music,
        key: r.key,
        score: r.score,
        created_at: r.created_at,
        shared: row.shared,
        mine: r.user_id == actor.user_id,
        owner_name: row.owner_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sound_types_are_taken() {
        assert_eq!(kind_of("audio/webm;codecs=opus").map(|k| k.ext), Some("webm"));
        assert_eq!(kind_of("Audio/MP4").map(|k| k.ext), Some("m4a"));
        for other in ["video/webm", "text/html", "application/vnd.apple.mpegurl", ""] {
            assert!(kind_of(other).is_none(), "{other}");
        }
    }

    #[test]
    fn a_files_recording_and_length_are_read() {
        assert_eq!(id_of(OsStr::new("12.webm")), Some(12));
        assert_eq!(id_of(OsStr::new("12.aac.m4a")), Some(12));
        assert_eq!(id_of(OsStr::new(".part-12")), None);
        assert_eq!(
            length_ms("out_time_us=1000000\nprogress=continue\nout_time_us=2500000\nprogress=end"),
            Some(2500)
        );
        assert_eq!(length_ms("out_time_us=N/A\n"), None);
    }
}
