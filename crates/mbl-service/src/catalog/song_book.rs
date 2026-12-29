//! The karaoke song book (karaoke K7 Y6b): every song that can be sung, the library's tracks
//! and the videos someone played, with where its notes and lyrics come from (USDB, SingStar or
//! another edition, an upload, the separated voice) and how it was sung.
//!
//! MBL reads a track's UltraStar file and `.lrc` lyrics only when the track plays, so a sweep
//! over the tracks' folders keeps what lies beside each (`karaoke_tracks`). It runs in the
//! background when the book is opened and the last sweep is older than [`SWEEP_EVERY_MS`], or
//! when an admin asks; a file MBL saves is recorded at once.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use mbl_core::{Actor, ItemId, Result};
use mbl_db::Db;
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::karaoke_book::{self as repo, Found, Origin};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::online::OnlineService;
use crate::stems::StemService;

/// How old the last sweep may be before opening the book starts another.
pub const SWEEP_EVERY_MS: i64 = 6 * 60 * 60 * 1000;
/// Bytes of an `.lrc` file read to tell timed lyrics from plain text.
const LRC_PEEK: usize = 16 * 1024;

/// Where a song's notes come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NotesSource {
    /// A file from USDB, the UltraStar song database.
    Usdb,
    /// A file an admin uploaded.
    Upload,
    /// A file that lay beside the audio (a song pack, a SingStar rip).
    Folder,
    /// A karaoke file MBL saved before it kept where files came from.
    File,
    /// Notes MBL found in the separated voice (no file).
    Voice,
}

/// Where a song's notes come from, and the game or pack the file names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotesFrom {
    pub source: NotesSource,
    /// USDB's song id, for a file from USDB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usdb_id: Option<i64>,
    /// The file's `#EDITION`, e.g. "SingStar 80s".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    /// The file's `#CREATOR`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    /// The notes are in a file MBL made itself (`source` is `voice`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made_with_ai: bool,
}

impl NotesFrom {
    pub(crate) fn from_origin(origin: Origin) -> Self {
        let source = match origin.source.as_str() {
            "usdb" => NotesSource::Usdb,
            "upload" => NotesSource::Upload,
            "folder" => NotesSource::Folder,
            _ => NotesSource::File,
        };
        Self {
            source,
            usdb_id: origin.usdb_id,
            edition: origin.edition,
            creator: origin.creator,
            made_with_ai: false,
        }
    }

    fn voice(made_with_ai: bool) -> Self {
        Self {
            source: NotesSource::Voice,
            usdb_id: None,
            edition: None,
            creator: None,
            made_with_ai,
        }
    }
}

/// Where a song's lyrics come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LyricsSourceKind {
    /// The karaoke file's syllables.
    Karaoke,
    /// An `.lrc` file beside the audio.
    Lrc,
    Karalyr,
    Lrclib,
    /// Another online provider.
    Online,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricsFrom {
    pub source: LyricsSourceKind,
    /// Timed line by line (or syllable by syllable).
    pub synced: bool,
}

fn online_lyrics(provider: Option<String>, synced: bool) -> Option<LyricsFrom> {
    let source = match provider?.as_str() {
        "karalyr" => LyricsSourceKind::Karalyr,
        "lrclib" => LyricsSourceKind::Lrclib,
        _ => LyricsSourceKind::Online,
    };
    Some(LyricsFrom { source, synced })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum BookSongKind {
    /// A track in a music library.
    Track,
    /// A video from a site (YouTube).
    Video,
}

/// One song in the book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BookSong {
    pub kind: BookSongKind,
    /// The track, for a track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    /// `youtube:<id>`, for a video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    /// The video's page, for a video (played in WebTV).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// Where the notes come from; without notes the song is sung from its lyrics only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<NotesFrom>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<LyricsFrom>,
    /// The voice is separated, so it can be sung over the backing.
    pub backing: bool,
    /// Scores kept for it (the best ten).
    pub scores: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_score: Option<i64>,
    /// When it was last sung for points (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sung_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SongBook {
    pub songs: Vec<BookSong>,
    /// A sweep over the music folders is running; the list grows when it is done.
    pub sweeping: bool,
    /// When the last sweep finished (ms), if one has since the server started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swept_at_ms: Option<i64>,
}

#[derive(Default)]
struct Sweep {
    running: AtomicBool,
    /// When the last sweep finished, 0 before the first.
    done_ms: AtomicI64,
}

#[derive(Clone)]
pub struct SongBookService {
    db: Db,
    online: OnlineService,
    stems: StemService,
    sweep: Arc<Sweep>,
}

impl std::fmt::Debug for SongBookService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SongBookService").finish_non_exhaustive()
    }
}

impl SongBookService {
    pub fn new(db: Db, online: OnlineService, stems: StemService) -> Self {
        Self { db, online, stems, sweep: Arc::default() }
    }

    /// The songs the caller may sing: tracks in libraries they can open, and videos when they
    /// may use WebTV. Starts a sweep in the background when the last is old.
    pub async fn book(&self, actor: &Actor) -> Result<SongBook> {
        let now = mbl_core::time::now_ms();
        let done = self.sweep.done_ms.load(Ordering::Relaxed);
        if done == 0 || now - done > SWEEP_EVERY_MS {
            self.start_sweep();
        }
        let (separated_items, separated_videos) = self.stems.separated().await;
        let (made_items, made_videos) = crate::karaoke_made::in_use_all(&self.db).await?;
        let also: Vec<ItemId> = separated_items.iter().copied().collect();
        let mut songs = Vec::new();
        for t in repo::tracks(&self.db, &ItemFilter::for_user(actor), &also).await? {
            let backing = separated_items.contains(&t.item_id);
            let notes = match t.origin {
                Some(origin) => Some(NotesFrom::from_origin(origin)),
                None if backing => Some(NotesFrom::voice(made_items.contains(&t.item_id))),
                None => None,
            };
            let lyrics = if notes.as_ref().is_some_and(|n| n.source != NotesSource::Voice) {
                Some(LyricsFrom { source: LyricsSourceKind::Karaoke, synced: true })
            } else if t.lrc > 0 {
                Some(LyricsFrom { source: LyricsSourceKind::Lrc, synced: t.lrc == 2 })
            } else {
                online_lyrics(t.provider, t.synced)
            };
            songs.push(BookSong {
                kind: BookSongKind::Track,
                item_id: Some(t.item_id.0),
                song_key: None,
                url: None,
                title: t.title,
                artist: t.artist,
                album: t.album,
                duration_ms: t.duration_ms,
                notes,
                lyrics,
                backing,
                scores: t.sung.scores,
                best_score: t.sung.best,
                last_sung_ms: t.sung.last_ms,
            });
        }
        if self.online.may_sing_videos(actor).await {
            for v in repo::videos(&self.db).await? {
                let file = self.online.has_karaoke_file(&v.key).await;
                let backing = separated_videos.contains(&v.key);
                let notes = match (file, v.origin) {
                    (true, Some(origin)) => Some(NotesFrom::from_origin(origin)),
                    (true, None) => Some(NotesFrom::from_origin(Origin::default())),
                    (false, _) if backing => Some(NotesFrom::voice(made_videos.contains(&v.key))),
                    (false, _) => None,
                };
                let lyrics = if file {
                    Some(LyricsFrom { source: LyricsSourceKind::Karaoke, synced: true })
                } else {
                    online_lyrics(v.provider, v.synced)
                };
                if notes.is_none() && lyrics.is_none() && v.sung.scores == 0 {
                    continue;
                }
                songs.push(BookSong {
                    kind: BookSongKind::Video,
                    item_id: None,
                    url: crate::online::songs::video_id(&v.key)
                        .map(|id| format!("https://www.youtube.com/watch?v={id}")),
                    song_key: Some(v.key),
                    title: v.title,
                    artist: v.artist,
                    album: None,
                    duration_ms: v.duration_ms,
                    notes,
                    lyrics,
                    backing,
                    scores: v.sung.scores,
                    best_score: v.sung.best,
                    last_sung_ms: v.sung.last_ms,
                });
            }
        }
        songs.sort_by_cached_key(|s| {
            (s.artist.as_deref().unwrap_or("").to_lowercase(), s.title.to_lowercase())
        });
        let done = self.sweep.done_ms.load(Ordering::Relaxed);
        Ok(SongBook {
            songs,
            sweeping: self.sweep.running.load(Ordering::Relaxed),
            swept_at_ms: (done > 0).then_some(done),
        })
    }

    /// Looks through the music folders again now (admins); the book shows `sweeping` meanwhile.
    pub async fn sweep_now(&self, actor: &Actor) -> Result<SongBook> {
        actor.require_admin()?;
        self.start_sweep();
        self.book(actor).await
    }

    fn start_sweep(&self) {
        if self.sweep.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let this = self.clone();
        tokio::spawn(async move {
            match sweep(&this.db).await {
                Ok(count) => {
                    tracing::info!(target: "mbl::karaoke", tracks = count, "song book: folders looked through");
                }
                Err(error) => {
                    tracing::warn!(target: "mbl::karaoke", %error, "song book: the sweep failed");
                }
            }
            this.sweep.done_ms.store(mbl_core::time::now_ms(), Ordering::Relaxed);
            this.sweep.running.store(false, Ordering::Release);
        });
    }

    /// Waits for a sweep when the last one is too old to count on.
    pub(crate) async fn fresh(&self) -> Result<()> {
        let done = self.sweep.done_ms.load(Ordering::Relaxed);
        if done == 0 || mbl_core::time::now_ms() - done > SWEEP_EVERY_MS {
            self.sweep_and_wait().await?;
        }
        Ok(())
    }

    /// Runs a sweep and waits for it.
    pub async fn sweep_and_wait(&self) -> Result<usize> {
        let count = sweep(&self.db).await?;
        self.sweep.done_ms.store(mbl_core::time::now_ms(), Ordering::Relaxed);
        Ok(count)
    }
}

/// Looks beside every track's file and stores what lies there; the number of tracks looked at.
async fn sweep(db: &Db) -> Result<usize> {
    let files: Vec<(ItemId, PathBuf)> = repo::track_files(db)
        .await?
        .into_iter()
        .filter(|f| !crate::stream::is_node_path(&f.path))
        .map(|f| (f.item_id, PathBuf::from(f.path)))
        .collect();
    let mut found = tokio::task::spawn_blocking(move || look(&files))
        .await
        .map_err(mbl_core::Error::internal)?;
    // Files MBL fetched from USDB by itself are not beside the music.
    let mut fetched: HashMap<ItemId, String> =
        crate::usdb::automatic::track_files(db).await?.into_iter().collect();
    for track in found.iter_mut().filter(|f| !f.ultrastar) {
        if let Some(text) = fetched.remove(&track.item_id) {
            let header = mbl_parser::ultrastar::header(&text).unwrap_or_default();
            track.ultrastar = true;
            track.edition = header.edition;
            track.creator = header.creator;
        }
    }
    repo::save_found(db, &found, mbl_core::time::now_ms()).await?;
    Ok(found.len())
}

/// What lies beside each file. Each folder is listed once; folders that cannot be read are
/// left out (what was found there before stays).
fn look(files: &[(ItemId, PathBuf)]) -> Vec<Found> {
    let mut by_folder: HashMap<&Path, Vec<&(ItemId, PathBuf)>> = HashMap::new();
    for file in files {
        if let Some(folder) = file.1.parent() {
            by_folder.entry(folder).or_default().push(file);
        }
    }
    let mut found = Vec::with_capacity(files.len());
    for (folder, tracks) in by_folder {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        let names: HashSet<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_lowercase))
            .collect();
        let any_txt = names.iter().any(|n| n.ends_with(".txt"));
        for (item_id, path) in tracks {
            let header = if any_txt {
                mbl_parser::ultrastar::find_file(path)
                    .and_then(|(_, text)| mbl_parser::ultrastar::header(&text))
            } else {
                None
            };
            let lrc_name = path
                .with_extension("lrc")
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_lowercase)
                .unwrap_or_default();
            let lrc = if names.contains(&lrc_name) { lrc_kind(path) } else { 0 };
            found.push(Found {
                item_id: *item_id,
                ultrastar: header.is_some(),
                lrc,
                edition: header.as_ref().and_then(|h| h.edition.clone()),
                creator: header.and_then(|h| h.creator),
            });
        }
    }
    found
}

/// 2 for timed `.lrc` lyrics, 1 for plain text, 0 when there are none.
fn lrc_kind(audio: &Path) -> i64 {
    use std::io::Read;
    for ext in ["lrc", "LRC"] {
        let Ok(file) = std::fs::File::open(audio.with_extension(ext)) else { continue };
        let mut head = Vec::new();
        if file.take(LRC_PEEK as u64).read_to_end(&mut head).is_err() {
            continue;
        }
        let text = String::from_utf8_lossy(&head);
        let (synced, lines) = crate::lyrics::parse_lrc(&text);
        return match (lines.is_empty(), synced) {
            (true, _) => 0,
            (false, true) => 2,
            (false, false) => 1,
        };
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_read_once_and_karaoke_files_and_lyrics_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("Nobody - Made Up");
        std::fs::create_dir(&pack).unwrap();
        std::fs::write(pack.join("audio.mp3"), b"x").unwrap();
        std::fs::write(
            pack.join("Nobody - Made Up.txt"),
            "#TITLE:Made Up\n#ARTIST:Nobody\n#EDITION:SingStar 80s\n#CREATOR:Someone\n#MP3:audio.mp3\n#BPM:240\n#GAP:0\n: 0 4 5 La\nE\n",
        )
        .unwrap();
        let album = dir.path().join("Album");
        std::fs::create_dir(&album).unwrap();
        for name in ["01 One.flac", "02 Two.flac", "03 Three.flac"] {
            std::fs::write(album.join(name), b"x").unwrap();
        }
        std::fs::write(album.join("01 One.lrc"), "[00:01.00]Hello\n[00:02.00]World\n").unwrap();
        std::fs::write(album.join("02 Two.LRC"), "Hello\nWorld\n").unwrap();
        std::fs::write(album.join("readme.txt"), "Not karaoke").unwrap();

        let files = vec![
            (ItemId(1), pack.join("audio.mp3")),
            (ItemId(2), album.join("01 One.flac")),
            (ItemId(3), album.join("02 Two.flac")),
            (ItemId(4), album.join("03 Three.flac")),
            (ItemId(5), dir.path().join("gone").join("x.mp3")),
        ];
        let mut found = look(&files);
        found.sort_by_key(|f| f.item_id.0);
        assert_eq!(found.len(), 4, "an unreadable folder is left out");
        assert!(found[0].ultrastar);
        assert_eq!(found[0].edition.as_deref(), Some("SingStar 80s"));
        assert_eq!(found[0].creator.as_deref(), Some("Someone"));
        assert_eq!((found[1].ultrastar, found[1].lrc), (false, 2));
        assert_eq!(found[2].lrc, 1, "plain text in an .LRC file");
        assert_eq!((found[3].ultrastar, found[3].lrc), (false, 0));
    }
}
