//! Taking along what MBL has made or fetched to another server: karaoke files, lyrics and their
//! timing, separated voices, subtitles and a singer's own recordings. An export is one file
//! ([`file_archive`](crate::catalog::file_archive)); an import first says what it would do and
//! changes nothing until it is told to. Songs and films are found on the other server by
//! [`media_match`](crate::media_match), never by their number.
//!
//! Admins take everything, and their own recordings; everyone else their own recordings.

mod apply;
mod collect;
mod plan;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use mbl_core::time::now_ms;
use mbl_core::{Actor, Error, ItemId, Result};
use mbl_db::Db;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use utoipa::ToSchema;

pub use crate::catalog::file_archive::FileKind;
use crate::catalog::file_archive::{self, Archive};
use crate::karaoke_made::KaraokeMadeService;
use crate::karaoke_recordings::KaraokeRecordingService;
use crate::media_match::{FileKey, MediaKey, MediaMatchService};
use crate::online::OnlineService;
use crate::song_book::SongBookService;
use crate::stems::StemService;
use crate::subtitle_search::SubtitleSearchService;
use crate::usdb::UsdbService;

const ADMIN_KINDS: [FileKind; 5] = [
    FileKind::Karaoke,
    FileKind::Lyrics,
    FileKind::Subtitles,
    FileKind::Stems,
    FileKind::Recordings,
];
/// An export or import nobody came back to is forgotten after this.
const KEPT: Duration = Duration::from_secs(6 * 3600);
/// Never filled by an export or import.
const SPARE_BYTES: u64 = 1024 * 1024 * 1024;
/// Room beside the recordings themselves in what somebody who is no admin may send.
const LIST_BYTES: u64 = 16 * 1024 * 1024;
/// Titles and failures told about; the rest is a number.
const MAX_TOLD: usize = 500;

/// How much there is of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileCount {
    pub kind: FileKind,
    pub count: u64,
    /// About how much room they take in the file.
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FilesOverview {
    /// The kinds the caller may take along.
    pub kinds: Vec<FileCount>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartFileExport {
    pub kinds: Vec<FileKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileTransferState {
    Running,
    /// An export to download, or an import that waits for a yes.
    Ready,
    /// An import that has run.
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileExport {
    pub id: String,
    pub state: FileTransferState,
    /// The file's size, when it is ready.
    pub bytes: u64,
    /// Files that could not be read, or whose song or film is gone.
    pub left_out: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What an import finds of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileImportKind {
    pub kind: FileKind,
    /// Their song or film is here, and has none.
    pub new: u32,
    /// Their song or film has one already.
    pub there: u32,
    /// It may be one of several songs or films: see `titles`.
    pub unsure: u32,
    /// The song or film, or a file of it with the same length, is not here.
    pub not_found: u32,
}

/// A song or film here that one in the file may be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileImportCandidate {
    pub item_id: ItemId,
    pub title: String,
    /// Artist and album, show and season, or year.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A song or film in the file that was not found for certain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileImportTitle {
    /// Its number in the file, for `chosen`.
    pub media: u32,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub kinds: Vec<FileKind>,
    /// Empty when nothing here is like it.
    pub candidates: Vec<FileImportCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileImportFailure {
    pub title: String,
    pub kind: FileKind,
    pub reason: String,
}

/// Something that is off on this server, without which what is imported is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileImportNeed {
    /// Lyrics from the internet.
    OnlineLyrics,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileImport {
    pub id: String,
    pub state: FileTransferState,
    /// When the file was made (Unix ms).
    pub made_at: i64,
    pub kinds: Vec<FileImportKind>,
    /// What to turn on for all of it to be used.
    pub needs: Vec<FileImportNeed>,
    /// Those not found for certain, the ones to choose between first.
    pub titles: Vec<FileImportTitle>,
    /// How many more there are than `titles` holds.
    pub more_titles: u32,
    /// While it runs, and after.
    pub done: u32,
    pub total: u32,
    pub saved: u32,
    pub failed: Vec<FileImportFailure>,
    pub more_failed: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileImportChoice {
    pub media: u32,
    pub item_id: ItemId,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StartFileImport {
    /// The kinds to take.
    pub kinds: Vec<FileKind>,
    /// Kinds where the file's replaces the one that is here. Subtitles are put beside those that
    /// are here instead, and a recording that is here is never replaced.
    #[serde(default)]
    pub replace: Vec<FileKind>,
    /// For titles with candidates: which one it is. Those left out are not imported.
    #[serde(default)]
    pub chosen: Vec<FileImportChoice>,
}

/// The caller's latest export and import, if there are any.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileTransfers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<FileExport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<FileImport>,
}

/// What an entry says beside its file; which fields are there depends on the kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Info {
    /// The file it was made for: subtitles and separated voices.
    #[serde(skip_serializing_if = "Option::is_none")]
    part: Option<FileKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    sdh: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    usdb_id: Option<i64>,
    /// The method a karaoke file was made with, for one MBL made itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<u32>,
    /// The original of a karaoke version of an online song.
    #[serde(skip_serializing_if = "Option::is_none")]
    version_of: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recording: Option<RecordingInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordingInfo {
    mime_type: String,
    start_ms: i64,
    duration_ms: i64,
    with_music: bool,
    key: i8,
    score: Option<i64>,
    created_at: i64,
}

/// `lyrics` as they travel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Lyrics {
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offset_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transpose: Option<i32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    auto: bool,
}

/// The uploaded file. The archive has it open, so it goes first.
struct Upload {
    archive: Archive<MediaKey>,
    _path: tempfile::TempPath,
}

struct ExportSlot {
    at: i64,
    status: FileExport,
    file: Option<Arc<tempfile::TempPath>>,
}

struct ImportSlot {
    at: i64,
    status: FileImport,
    upload: Option<Arc<Mutex<Upload>>>,
}

#[derive(Default)]
struct Slot {
    export: Option<ExportSlot>,
    import: Option<ImportSlot>,
}

#[derive(Clone)]
pub struct FileTransferService(Arc<Inner>);

pub struct Inner {
    db: Db,
    stems: StemService,
    made: KaraokeMadeService,
    online: OnlineService,
    recordings: KaraokeRecordingService,
    subtitles: SubtitleSearchService,
    usdb: UsdbService,
    book: SongBookService,
    matching: MediaMatchService,
    /// By account.
    slots: Mutex<HashMap<i64, Slot>>,
    /// One at a time: they read and write a lot.
    one: tokio::sync::Mutex<()>,
}

impl std::ops::Deref for FileTransferService {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl std::fmt::Debug for FileTransferService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileTransferService").finish_non_exhaustive()
    }
}

fn kinds_for(actor: &Actor) -> &'static [FileKind] {
    if actor.is_admin { &ADMIN_KINDS } else { &[FileKind::Recordings] }
}

/// What went wrong, for the page: without the kind of error in front.
fn said(error: &Error) -> String {
    match error {
        Error::Validation(text)
        | Error::Conflict(text)
        | Error::External(text)
        | Error::Unavailable(text)
        | Error::TooLarge { message: text, .. } => text.clone(),
        Error::NotFound => "the song or film is not here".into(),
        Error::Forbidden => "this server does not allow it".into(),
        other => {
            tracing::warn!(target: "mbl::files", error = %other, "a file could not be moved");
            "it could not be saved; see the server's log".into()
        }
    }
}

fn new_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| Error::Internal(format!("random: {e}").into()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl FileTransferService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: Db,
        stems: StemService,
        made: KaraokeMadeService,
        online: OnlineService,
        recordings: KaraokeRecordingService,
        subtitles: SubtitleSearchService,
        usdb: UsdbService,
        book: SongBookService,
    ) -> Self {
        Self(Arc::new(Inner {
            matching: MediaMatchService::new(db.clone()),
            db,
            stems,
            made,
            online,
            recordings,
            subtitles,
            usdb,
            book,
            slots: Mutex::default(),
            one: tokio::sync::Mutex::default(),
        }))
    }

    async fn folder(&self) -> Result<PathBuf> {
        let file = mbl_db::repo::maintenance::db_file(&self.db)
            .await?
            .ok_or_else(|| Error::Unavailable("the database is not a file".into()))?;
        let folder = Path::new(&file).parent().unwrap_or(Path::new(".")).join("transfers");
        tokio::fs::create_dir_all(&folder).await?;
        Ok(folder)
    }

    fn with_slot<T>(&self, actor: &Actor, change: impl FnOnce(&mut Slot) -> T) -> Result<T> {
        let mut slots =
            self.slots.lock().map_err(|_| Error::Unavailable("try again later".into()))?;
        Ok(change(slots.entry(actor.user_id.0).or_default()))
    }

    /// The caller's latest export and import.
    pub fn transfers(&self, actor: &Actor) -> Result<FileTransfers> {
        self.with_slot(actor, |slot| FileTransfers {
            export: slot.export.as_ref().map(|e| e.status.clone()),
            import: slot.import.as_ref().map(|i| i.status.clone()),
        })
    }

    /// Starts an export; [`Self::transfers`] tells when it is ready.
    pub async fn start_export(
        &self,
        actor: &Actor,
        request: StartFileExport,
    ) -> Result<FileExport> {
        let mut kinds = request.kinds;
        kinds.dedup();
        if kinds.is_empty() {
            return Err(Error::Validation("choose what to export".into()));
        }
        if kinds.iter().any(|kind| !kinds_for(actor).contains(kind)) {
            return Err(Error::Forbidden);
        }
        let status = FileExport {
            id: new_id()?,
            state: FileTransferState::Running,
            bytes: 0,
            left_out: 0,
            error: None,
        };
        let new = ExportSlot { at: now_ms(), status: status.clone(), file: None };
        self.with_slot(actor, |slot| {
            let busy = slot.export.as_ref().map(|e| e.status.state);
            if busy == Some(FileTransferState::Running) {
                return Err(Error::Conflict("an export is running already".into()));
            }
            slot.export = Some(new);
            Ok(())
        })??;
        let (this, actor, id) = (self.clone(), actor.clone(), status.id.clone());
        tokio::spawn(async move {
            let made = {
                let _one = this.one.lock().await;
                this.export(&actor, &kinds).await
            };
            let _ = this.with_slot(&actor, |slot| {
                let Some(slot) = slot.export.as_mut().filter(|e| e.status.id == id) else { return };
                match made {
                    Ok((file, bytes, left_out)) => {
                        slot.file = Some(Arc::new(file));
                        slot.status.bytes = bytes;
                        slot.status.left_out = left_out;
                        slot.status.state = FileTransferState::Ready;
                    }
                    Err(error) => {
                        slot.status.error = Some(said(&error));
                        slot.status.state = FileTransferState::Failed;
                    }
                }
            });
        });
        Ok(status)
    }

    /// Makes the file: where it is, its size and how many files were left out.
    async fn export(
        &self,
        actor: &Actor,
        kinds: &[FileKind],
    ) -> Result<(tempfile::TempPath, u64, u32)> {
        let found = self.collect(actor, kinds).await?;
        let folder = self.folder().await?;
        let left = mbl_platform::disk::available_bytes(&folder)?;
        if found.bytes.saturating_add(SPARE_BYTES) > left {
            return Err(Error::Validation(
                "there is not enough room on the server's disk for the file".into(),
            ));
        }
        let count = found.files.len();
        let (file, unread) = tokio::task::spawn_blocking(move || {
            let file = tempfile::Builder::new()
                .prefix("export-")
                .suffix(".zip")
                .tempfile_in(folder)?
                .into_temp_path();
            let version = env!("CARGO_PKG_VERSION");
            let unread = file_archive::write(&file, version, now_ms(), found.media, &found.files)?;
            Ok::<_, Error>((file, unread))
        })
        .await
        .map_err(Error::internal)??;
        let bytes = tokio::fs::metadata(&file).await?.len();
        tracing::info!(target: "mbl::files", files = count - unread, bytes, "files exported");
        Ok((file, bytes, u32::try_from(unread).unwrap_or(u32::MAX).saturating_add(found.left_out)))
    }

    /// The finished export's file and its name. It stays while the answer is held.
    pub fn export_file(
        &self,
        actor: &Actor,
        id: &str,
    ) -> Result<(Arc<tempfile::TempPath>, String)> {
        let found = self.with_slot(actor, |slot| {
            let slot = slot.export.as_ref().filter(|e| e.status.id == id)?;
            Some((slot.file.clone()?, slot.at))
        })?;
        let (file, at) = found.ok_or(Error::NotFound)?;
        let day = mbl_core::time::from_ms(at).map(|t| t.date().to_string()).unwrap_or_default();
        Ok((file, format!("mbl-files-{day}.zip")))
    }

    /// Forgets the export and deletes its file.
    pub fn forget_export(&self, actor: &Actor) -> Result<()> {
        self.with_slot(actor, |slot| match &slot.export {
            Some(e) if e.status.state == FileTransferState::Running => {
                Err(Error::Conflict("the export is still running".into()))
            }
            _ => {
                slot.export = None;
                Ok(())
            }
        })?
    }

    /// Takes a file somebody sends and tells what an import of it would do. Nothing is saved.
    pub async fn receive<B: AsRef<[u8]>, E: std::fmt::Display>(
        &self,
        actor: &Actor,
        length: Option<u64>,
        mut body: impl Stream<Item = std::result::Result<B, E>> + Unpin,
    ) -> Result<FileImport> {
        let running = self.with_slot(actor, |slot| {
            slot.import.as_ref().is_some_and(|i| i.status.state == FileTransferState::Running)
        })?;
        if running {
            return Err(Error::Conflict("an import is running already".into()));
        }
        let folder = self.folder().await?;
        let mut limit = mbl_platform::disk::available_bytes(&folder)?.saturating_sub(SPARE_BYTES);
        if !actor.is_admin {
            limit = limit.min(self.recordings.room().await?.saturating_add(LIST_BYTES));
        }
        let too_large = || Error::TooLarge {
            code: "file_too_large",
            message: "the file is larger than there is room for on the server".into(),
        };
        if length.is_some_and(|length| length > limit) {
            return Err(too_large());
        }
        let (file, path) = tempfile::Builder::new()
            .prefix("import-")
            .suffix(".zip")
            .tempfile_in(folder)?
            .into_parts();
        let mut file = tokio::fs::File::from_std(file);
        let mut size = 0u64;
        while let Some(piece) = body.next().await {
            let piece = piece.map_err(|e| {
                tracing::debug!(target: "mbl::files", error = %e, "an import was cut off");
                Error::Validation("the file was not received in full".into())
            })?;
            size += piece.as_ref().len() as u64;
            if size > limit {
                return Err(too_large());
            }
            file.write_all(piece.as_ref()).await?;
        }
        file.flush().await?;
        drop(file.into_std().await);
        let upload = tokio::task::spawn_blocking(move || {
            Ok::<_, Error>(Upload { archive: Archive::open(&path)?, _path: path })
        })
        .await
        .map_err(Error::internal)??;
        let status = self.preview(actor, new_id()?, &upload.archive.manifest).await?;
        let new = ImportSlot {
            at: now_ms(),
            status: status.clone(),
            upload: Some(Arc::new(Mutex::new(upload))),
        };
        self.with_slot(actor, |slot| {
            if slot.import.as_ref().is_some_and(|i| i.status.state == FileTransferState::Running) {
                return Err(Error::Conflict("an import is running already".into()));
            }
            slot.import = Some(new);
            Ok(())
        })??;
        Ok(status)
    }

    /// Runs the import that was looked at; [`Self::transfers`] tells how it goes.
    pub fn start_import(
        &self,
        actor: &Actor,
        id: &str,
        request: StartFileImport,
    ) -> Result<FileImport> {
        if request.kinds.is_empty() {
            return Err(Error::Validation("choose what to import".into()));
        }
        if request.kinds.iter().any(|kind| !kinds_for(actor).contains(kind)) {
            return Err(Error::Forbidden);
        }
        let (upload, status) = self.with_slot(actor, |slot| {
            let slot = slot.import.as_mut().filter(|i| i.status.id == id).ok_or(Error::NotFound)?;
            if slot.status.state != FileTransferState::Ready {
                return Err(Error::Conflict("the import has been started already".into()));
            }
            let upload = slot.upload.take().ok_or(Error::NotFound)?;
            slot.status.state = FileTransferState::Running;
            Ok((upload, slot.status.clone()))
        })??;
        let (this, actor, id) = (self.clone(), actor.clone(), id.to_owned());
        tokio::spawn(async move {
            let done = {
                let _one = this.one.lock().await;
                this.apply(&actor, &id, &upload, &request).await
            };
            this.report(&actor, &id, |status| match done {
                Ok(()) => status.state = FileTransferState::Done,
                Err(error) => {
                    status.error = Some(said(&error));
                    status.state = FileTransferState::Failed;
                }
            });
        });
        Ok(status)
    }

    fn report(&self, actor: &Actor, id: &str, change: impl FnOnce(&mut FileImport)) {
        let _ = self.with_slot(actor, |slot| {
            if let Some(slot) = slot.import.as_mut().filter(|i| i.status.id == id) {
                change(&mut slot.status);
            }
        });
    }

    /// Forgets the import and deletes the file that was sent.
    pub fn forget_import(&self, actor: &Actor) -> Result<()> {
        self.with_slot(actor, |slot| match &slot.import {
            Some(i) if i.status.state == FileTransferState::Running => {
                Err(Error::Conflict("the import is still running".into()))
            }
            _ => {
                slot.import = None;
                Ok(())
            }
        })?
    }

    /// Forgets what nobody came back to, and deletes files a restart left behind.
    pub async fn sweep(&self) -> Result<()> {
        let kept = i64::try_from(KEPT.as_millis()).unwrap_or(i64::MAX);
        let before = now_ms().saturating_sub(kept);
        if let Ok(mut slots) = self.slots.lock() {
            for slot in slots.values_mut() {
                let running = FileTransferState::Running;
                slot.export.take_if(|e| e.at < before && e.status.state != running);
                slot.import.take_if(|i| i.at < before && i.status.state != running);
            }
            slots.retain(|_, slot| slot.export.is_some() || slot.import.is_some());
        }
        let folder = self.folder().await?;
        let mut entries = tokio::fs::read_dir(&folder).await?;
        while let Some(entry) = entries.next_entry().await? {
            let old = entry
                .metadata()
                .await
                .ok()
                .and_then(|m| m.modified().ok()?.elapsed().ok())
                .is_some_and(|age| age > KEPT * 4);
            if !old {
                continue;
            }
            let gone = if entry.file_type().await.is_ok_and(|t| t.is_dir()) {
                tokio::fs::remove_dir_all(entry.path()).await
            } else {
                tokio::fs::remove_file(entry.path()).await
            };
            if let Err(error) = gone {
                tracing::debug!(target: "mbl::files", %error, "an old export stays for now");
            }
        }
        Ok(())
    }
}
