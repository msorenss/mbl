//! What an export holds.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use mbl_core::{Actor, Error, ItemId, PartId, Result};
use mbl_db::repo::file_transfer as repo;
use mbl_db::repo::karaoke_made::{self, Song};

use super::{FileCount, FileKind, FileTransferService, FilesOverview, Info, Lyrics, RecordingInfo};
use crate::catalog::file_archive::{Media, NewEntry, Source};
use crate::media_match::{FileKey, MediaKey};
use crate::stream::is_node_path;

/// About what a karaoke file takes, where counting must not read them all.
const KARAOKE_BYTES: u64 = 12_000;

pub(super) struct Collected {
    pub media: Vec<Media<MediaKey>>,
    pub files: Vec<NewEntry>,
    pub bytes: u64,
    /// Files whose song or film is gone.
    pub left_out: u32,
}

/// The karaoke file beside a track, without the names of files on this server in it.
fn beside_track(audio: &Path) -> std::io::Result<Vec<u8>> {
    let (_, text) = mbl_parser::ultrastar::find_file(audio)
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
    Ok(crate::usdb::prepare_txt(&text, "song").into_bytes())
}

fn of_video(file: &Path) -> std::io::Result<Vec<u8>> {
    let text = crate::ultrastar::decode(&std::fs::read(file)?);
    Ok(crate::usdb::prepare_txt(&text, "song").into_bytes())
}

struct Found {
    song: Song,
    kind: FileKind,
    ending: &'static str,
    source: Source,
    info: Info,
    /// Its part, until it is described.
    part: Option<PartId>,
}

fn found(song: Song, kind: FileKind, ending: &'static str, source: Source) -> Found {
    Found { song, kind, ending, source, info: Info::default(), part: None }
}

fn song_of(item: Option<i64>, key: Option<String>) -> Option<Song> {
    item.map(|id| Song::Item(ItemId(id))).or(key.map(Song::Online))
}

async fn size(path: &Path) -> u64 {
    tokio::fs::metadata(path).await.map_or(0, |meta| meta.len())
}

impl FileTransferService {
    /// What the caller may take along, and about how much room it takes.
    pub async fn overview(&self, actor: &Actor) -> Result<FilesOverview> {
        let mut kinds = Vec::new();
        for kind in super::kinds_for(actor) {
            let (count, bytes) = match kind {
                FileKind::Karaoke => {
                    self.book.fresh().await?;
                    let mut songs: HashSet<Song> = repo::karaoke(&self.db)
                        .await?
                        .into_iter()
                        .filter_map(|row| song_of(row.item_id, row.song_key))
                        .collect();
                    let (items, keys) = karaoke_made::songs(&self.db).await?;
                    songs.extend(items.into_iter().map(Song::Item));
                    songs.extend(keys.into_iter().map(Song::Online));
                    (songs.len() as u64, songs.len() as u64 * KARAOKE_BYTES)
                }
                FileKind::Lyrics => {
                    let (count, characters) = repo::lyrics_size(&self.db).await?;
                    (count.unsigned_abs(), characters.unsigned_abs())
                }
                FileKind::Subtitles => {
                    let mut bytes = 0;
                    let rows = repo::subtitles(&self.db).await?;
                    for row in &rows {
                        bytes += size(Path::new(&row.path)).await;
                    }
                    (rows.len() as u64, bytes)
                }
                FileKind::Stems => self.stems.size_on_disk().await?,
                FileKind::Recordings => {
                    let rows = self.recordings.files(actor).await?;
                    (rows.len() as u64, rows.iter().map(|(r, _)| r.size_bytes.unsigned_abs()).sum())
                }
            };
            kinds.push(FileCount { kind: *kind, count, bytes });
        }
        Ok(FilesOverview { kinds })
    }

    pub(super) async fn collect(&self, actor: &Actor, kinds: &[FileKind]) -> Result<Collected> {
        let mut all = Vec::new();
        for kind in kinds {
            match kind {
                FileKind::Karaoke => self.karaoke(&mut all).await?,
                FileKind::Lyrics => self.lyrics(&mut all).await?,
                FileKind::Subtitles => self.subtitles(&mut all).await?,
                FileKind::Stems => self.stems(&mut all).await?,
                FileKind::Recordings => self.recordings(actor, &mut all).await?,
            }
        }
        self.describe(all).await
    }

    /// Gives each song and film its number in the file and its description.
    async fn describe(&self, all: Vec<Found>) -> Result<Collected> {
        let mut items: Vec<ItemId> = all
            .iter()
            .filter_map(|f| if let Song::Item(id) = &f.song { Some(*id) } else { None })
            .collect();
        items.sort_unstable_by_key(|id| id.0);
        items.dedup();
        let keys = self.matching.keys_of(&items).await?;
        let parts = self.matching.files_of(&items).await?;
        let mut numbers: HashMap<Song, u32> = HashMap::new();
        let mut out = Collected { media: Vec::new(), files: Vec::new(), bytes: 0, left_out: 0 };
        for found in all {
            let number = match numbers.get(&found.song) {
                Some(number) => *number,
                None => {
                    let key = match &found.song {
                        Song::Item(id) => keys.get(id).cloned(),
                        Song::Online(key) => match self.matching.key_of_song(key).await {
                            Err(Error::NotFound) => None,
                            other => Some(other?),
                        },
                    };
                    let Some(key) = key else {
                        out.left_out += 1;
                        continue;
                    };
                    let number = u32::try_from(out.media.len() + 1).map_err(Error::internal)?;
                    out.media.push(Media { reference: number, key });
                    numbers.insert(found.song, number);
                    number
                }
            };
            let mut info = found.info;
            if let Some(part) = found.part {
                let Some(file): Option<&FileKey> = parts.get(&part) else {
                    out.left_out += 1;
                    continue;
                };
                info.part = Some(file.clone());
            }
            out.bytes += match &found.source {
                Source::File(path) => size(path).await,
                Source::Bytes(bytes) => bytes.len() as u64,
                Source::Read(..) => KARAOKE_BYTES,
            };
            out.files.push(NewEntry {
                kind: found.kind,
                media: number,
                ending: found.ending,
                source: found.source,
                info: serde_json::to_value(info).map_err(Error::internal)?,
            });
        }
        Ok(out)
    }

    async fn karaoke(&self, all: &mut Vec<Found>) -> Result<()> {
        // What lies beside the music is only known after a look.
        self.book.sweep_and_wait().await?;
        // Those MBL fetched from USDB by itself are in the database; one beside the music goes first.
        let mut fetched: HashMap<ItemId, String> =
            crate::usdb::automatic::track_files(&self.db).await?.into_iter().collect();
        let mut with_file = HashSet::new();
        for row in repo::karaoke(&self.db).await? {
            let Some(song) = song_of(row.item_id, row.song_key) else { continue };
            let source = match (&song, row.path) {
                (Song::Item(item), Some(path)) if !is_node_path(&path) => {
                    let path = PathBuf::from(path);
                    match fetched.remove(item) {
                        Some(text) if mbl_parser::ultrastar::find_file(&path).is_none() => {
                            Source::Bytes(crate::usdb::prepare_txt(&text, "song").into_bytes())
                        }
                        _ => Source::Read(beside_track, path),
                    }
                }
                (Song::Online(key), _) => match self.online.karaoke_file_path(key).await {
                    Ok(path) => Source::Read(of_video, path),
                    Err(_) => continue,
                },
                _ => continue,
            };
            with_file.insert(song.clone());
            let mut file = found(song, FileKind::Karaoke, "txt", source);
            file.info.usdb_id = row.usdb_id;
            all.push(file);
        }
        // Those MBL made itself, where no other took their place.
        let (items, keys) = karaoke_made::songs(&self.db).await?;
        let made = items.into_iter().map(Song::Item).chain(keys.into_iter().map(Song::Online));
        for song in made.filter(|song| !with_file.contains(song)) {
            let Some(row) = karaoke_made::get(&self.db, &song).await? else { continue };
            let Some(lines) = row.lines else { continue };
            let source = Source::Bytes(lines.into_bytes());
            let mut file = found(song, FileKind::Karaoke, "json", source);
            file.info.method = Some(row.method);
            all.push(file);
        }
        Ok(())
    }

    async fn lyrics(&self, all: &mut Vec<Found>) -> Result<()> {
        for row in repo::lyrics(&self.db).await? {
            let Some(song) = song_of(row.item_id, row.song_key) else { continue };
            let lyrics = Lyrics {
                text: row.provider.as_ref().and(row.lyrics),
                provider: row.provider,
                offset_ms: row.offset_ms,
                transpose: row.transpose,
                auto: row.source.as_deref() == Some("auto"),
            };
            let bytes = serde_json::to_vec(&lyrics).map_err(Error::internal)?;
            let mut file = found(song, FileKind::Lyrics, "json", Source::Bytes(bytes));
            file.info.version_of = row.version_of;
            all.push(file);
        }
        Ok(())
    }

    async fn subtitles(&self, all: &mut Vec<Found>) -> Result<()> {
        for row in repo::subtitles(&self.db).await? {
            if is_node_path(&row.path) {
                continue;
            }
            let song = Song::Item(ItemId(row.item_id));
            let source = Source::File(PathBuf::from(row.path));
            let mut file = found(song, FileKind::Subtitles, "srt", source);
            file.info.language = row.language;
            file.info.sdh = row.title.as_deref() == Some("SDH");
            file.part = Some(PartId(row.part_id));
            all.push(file);
        }
        Ok(())
    }

    async fn stems(&self, all: &mut Vec<Found>) -> Result<()> {
        let (items, videos) = self.stems.separated().await;
        for item in items {
            let Some(files) = self.stems.files_of_track(item).await else { continue };
            let parts = mbl_db::repo::media::parts_for_item(&self.db, item).await?;
            let Some(part) = parts.into_iter().find(|p| p.path == files.path) else { continue };
            for (ending, source) in
                [("m4a", Source::File(files.backing)), ("json", Source::Bytes(files.melody))]
            {
                let mut file = found(Song::Item(item), FileKind::Stems, ending, source);
                file.part = Some(part.id);
                all.push(file);
            }
        }
        for key in videos {
            let Some(files) = self.stems.files_of_video(&key).await else { continue };
            let song = Song::Online(key);
            all.push(found(song.clone(), FileKind::Stems, "m4a", Source::File(files.backing)));
            all.push(found(song, FileKind::Stems, "json", Source::Bytes(files.melody)));
        }
        Ok(())
    }

    async fn recordings(&self, actor: &Actor, all: &mut Vec<Found>) -> Result<()> {
        for (recording, path) in self.recordings.files(actor).await? {
            let ending = match recording.mime_type.as_str() {
                "audio/webm" => "webm",
                "audio/ogg" => "ogg",
                _ => "m4a",
            };
            // Of a song that was deleted: nothing tells which it was.
            let Some(song) =
                recording.item_id.map(Song::Item).or(recording.song_key.map(Song::Online))
            else {
                continue;
            };
            let mut file = found(song, FileKind::Recordings, ending, Source::File(path));
            file.info.recording = Some(RecordingInfo {
                mime_type: recording.mime_type,
                start_ms: recording.start_ms,
                duration_ms: recording.duration_ms,
                with_music: recording.with_music,
                key: recording.key,
                score: recording.score,
                created_at: recording.created_at,
            });
            all.push(file);
        }
        Ok(())
    }
}
