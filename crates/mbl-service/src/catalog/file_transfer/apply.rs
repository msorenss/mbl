//! Saving the files of an import, each the way an upload of it would be.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mbl_core::online::OnlineSong;
use mbl_core::time::now_ms;
use mbl_core::{Actor, Error, ItemId, Result};
use mbl_db::repo::karaoke_made::Song;
use mbl_db::repo::online_songs::{Timing, TimingSource};
use mbl_db::repo::{lyrics as track_lyrics, online_songs};

use super::plan::{Place, Places, info, is_melody, language_of};
use super::{
    FileImportFailure, FileKind, FileTransferService, Info, Lyrics, MAX_TOLD, StartFileImport,
    Upload, said,
};
use crate::catalog::file_archive::Entry;
use crate::karaoke_recordings::NewKaraokeRecording;
use crate::media_match::MediaKey;
use crate::stems::StemsOf;

/// Voices come before what is timed by them, and karaoke files before the shift set for them.
const ORDER: [FileKind; 5] = [
    FileKind::Stems,
    FileKind::Karaoke,
    FileKind::Lyrics,
    FileKind::Subtitles,
    FileKind::Recordings,
];
const MAX_LYRICS: usize = 1024 * 1024;
/// A karaoke version can start long after the original; more than this fits no song.
const MAX_SHIFT_MS: i64 = 10 * 60 * 1000;
const MAX_TRANSPOSE: i32 = 12;

/// Unpacks one file to `to`.
async fn unpack(upload: &Arc<Mutex<Upload>>, entry: &Entry, to: PathBuf) -> Result<PathBuf> {
    let (upload, entry) = (upload.clone(), entry.clone());
    tokio::task::spawn_blocking(move || {
        let mut upload =
            upload.lock().map_err(|_| Error::Unavailable("the file cannot be read".into()))?;
        upload.archive.extract(&entry, &to)?;
        Ok(to)
    })
    .await
    .map_err(Error::internal)?
}

impl FileTransferService {
    pub(super) async fn apply(
        &self,
        actor: &Actor,
        id: &str,
        upload: &Arc<Mutex<Upload>>,
        request: &StartFileImport,
    ) -> Result<()> {
        let (media, entries) = {
            let upload =
                upload.lock().map_err(|_| Error::Unavailable("the file cannot be read".into()))?;
            let manifest = &upload.archive.manifest;
            let media: HashMap<u32, MediaKey> =
                manifest.media.iter().map(|m| (m.reference, m.key.clone())).collect();
            (media, manifest.entries.clone())
        };
        let chosen: HashMap<u32, ItemId> =
            request.chosen.iter().map(|c| (c.media, c.item_id)).collect();
        let melodies: HashMap<u32, &Entry> =
            entries.iter().filter(|e| is_melody(e)).map(|e| (e.media, e)).collect();
        let mut wanted: Vec<&Entry> =
            entries.iter().filter(|e| request.kinds.contains(&e.kind) && !is_melody(e)).collect();
        wanted.sort_by_key(|e| ORDER.iter().position(|kind| *kind == e.kind));
        let total = u32::try_from(wanted.len()).unwrap_or(u32::MAX);
        self.report(actor, id, |status| status.total = total);

        let folder = tempfile::Builder::new().prefix("open-").tempdir_in(self.folder().await?)?;
        let mut places = Places::new(self, actor).await?;
        for entry in wanted {
            let Some(key) = media.get(&entry.media) else { continue };
            let info = info(entry);
            let saved = async {
                let place = places.of(key, &info, chosen.get(&entry.media).copied()).await?;
                if !place.takes(entry.kind) {
                    return Ok(false); // Told before the import was started.
                }
                if let Place::Item(item, _) = &place
                    && !self.fits(entry.kind, *item).await?
                {
                    return Ok(false);
                }
                let replace = request.replace.contains(&entry.kind);
                if (!replace || entry.kind == FileKind::Recordings)
                    && places.is_there(entry, &info, &place).await?
                {
                    return Ok(false);
                }
                let melody = melodies.get(&entry.media).copied();
                self.save(actor, upload, folder.path(), entry, melody, key, &info, &place, replace)
                    .await?;
                Ok(true)
            }
            .await;
            self.report(actor, id, |status| {
                status.done += 1;
                match saved {
                    Ok(true) => status.saved += 1,
                    Ok(false) => {}
                    Err(error) if status.failed.len() < MAX_TOLD => {
                        status.failed.push(FileImportFailure {
                            title: key.title.clone(),
                            kind: entry.kind,
                            reason: said(&error),
                        });
                    }
                    Err(_) => status.more_failed += 1,
                }
            });
        }
        tracing::info!(target: "mbl::files", files = total, "files imported");
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn save(
        &self,
        actor: &Actor,
        upload: &Arc<Mutex<Upload>>,
        folder: &Path,
        entry: &Entry,
        melody: Option<&Entry>,
        key: &MediaKey,
        info: &Info,
        place: &Place,
        replace: bool,
    ) -> Result<()> {
        if let Place::Online(song_key) = place {
            let song = OnlineSong {
                key: song_key.clone(),
                title: key.title.clone(),
                artist: key.artist.clone(),
                album: key.album.clone(),
                duration_ms: key.duration_ms.and_then(|ms| u64::try_from(ms).ok()),
                version_of: info.version_of.clone(),
            };
            self.online.import_song(actor, song).await?;
        }
        let file = unpack(upload, entry, folder.join("file")).await?;
        match (entry.kind, place) {
            (FileKind::Karaoke, _) => {
                let bytes = tokio::fs::read(&file).await?;
                let made_by = info.method.filter(|_| entry.file.ends_with(".json"));
                if let Some(method) = made_by {
                    let song = match place {
                        Place::Item(item, _) => Song::Item(*item),
                        Place::Online(key) => Song::Online(key.clone()),
                        _ => return Err(Error::NotFound),
                    };
                    return self.made.import(actor, &song, method, &bytes).await;
                }
                let text = crate::ultrastar::decode(&bytes);
                if text.len() > crate::usdb::MAX_TXT_BYTES {
                    return Err(Error::Validation("the karaoke file is too large".into()));
                }
                let usdb_id = info.usdb_id.filter(|id| *id > 0);
                match place {
                    Place::Item(item, _) => {
                        self.usdb.import(actor, *item, &text, usdb_id, replace).await
                    }
                    Place::Online(key) => {
                        self.online.import_karaoke(actor, key, &text, usdb_id, replace).await
                    }
                    _ => Err(Error::NotFound),
                }
            }
            (FileKind::Lyrics, _) => {
                let lyrics = serde_json::from_slice(&tokio::fs::read(&file).await?)
                    .map_err(|_| Error::Validation("the lyrics are damaged".into()))?;
                self.save_lyrics(actor, place, lyrics).await
            }
            (FileKind::Stems, _) => {
                let song = match place {
                    Place::Item(item, Some(part)) => StemsOf::Track(*item, *part),
                    Place::Online(key) => StemsOf::Video(key),
                    _ => return Err(Error::NotFound),
                };
                let melody =
                    melody.ok_or_else(|| Error::Validation("its notes are missing".into()))?;
                let melody = unpack(upload, melody, folder.join("melody")).await?;
                self.stems.import(actor, song, &file, &tokio::fs::read(&melody).await?).await
            }
            (FileKind::Subtitles, Place::Item(_, Some(part))) => {
                let bytes = tokio::fs::read(&file).await?;
                self.subtitles.import(actor, *part, language_of(info), info.sdh, &bytes).await
            }
            (FileKind::Recordings, _) => {
                let about = info
                    .recording
                    .as_ref()
                    .ok_or_else(|| Error::Validation("the recording is not described".into()))?;
                let (item_id, song_key) = match place {
                    Place::Item(item, _) => (Some(item.0), None),
                    Place::Online(key) => (None, Some(key.clone())),
                    _ => return Err(Error::NotFound),
                };
                let new = NewKaraokeRecording {
                    item_id,
                    song_key,
                    start_ms: about.start_ms,
                    duration_ms: about.duration_ms,
                    with_music: about.with_music,
                    key: about.key,
                    score: about.score,
                };
                let made_at = about.created_at.clamp(0, now_ms());
                let sound = tokio::fs::read(&file).await?;
                self.recordings.keep(actor, new, &about.mime_type, &sound, made_at).await?;
                Ok(())
            }
            _ => Err(Error::NotFound),
        }
    }

    async fn save_lyrics(&self, actor: &Actor, place: &Place, lyrics: Lyrics) -> Result<()> {
        actor.require_admin()?;
        let db = &self.db;
        let text = lyrics.text.filter(|text| !text.trim().is_empty());
        if text.as_ref().is_some_and(|text| text.len() > MAX_LYRICS) {
            return Err(Error::Validation("the lyrics are too long".into()));
        }
        // Where they were found, as far as this server knows the place.
        let provider = lyrics
            .provider
            .as_deref()
            .filter(|known| ["karalyr", "lrclib"].contains(known))
            .unwrap_or("plugin");
        let synced = text.as_deref().is_some_and(|text| crate::lyrics::parse_lrc(text).0);
        let offset = lyrics.offset_ms.filter(|ms| ms.abs() <= MAX_SHIFT_MS);
        match place {
            Place::Item(item, _) => {
                if let Some(text) = text {
                    track_lyrics::save_cached(db, *item, Some(provider), synced, &text, now_ms())
                        .await?;
                }
                if let Some(offset) = offset {
                    crate::lyrics::set_offset(db, actor, *item, offset).await?;
                }
            }
            Place::Online(key) => {
                if let Some(text) = text {
                    online_songs::save_cached(db, key, Some(provider), synced, &text, now_ms())
                        .await?;
                }
                if let Some(offset_ms) = offset {
                    let source = if lyrics.auto { TimingSource::Auto } else { TimingSource::Admin };
                    let transpose =
                        lyrics.transpose.filter(|t| t.abs() <= MAX_TRANSPOSE).unwrap_or(0);
                    online_songs::set_timing(db, key, Timing { offset_ms, transpose, source })
                        .await?;
                }
            }
            _ => return Err(Error::NotFound),
        }
        Ok(())
    }
}
