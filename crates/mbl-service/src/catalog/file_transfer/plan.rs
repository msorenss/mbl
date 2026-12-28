//! Where the files of an import belong on this server.

use std::collections::{BTreeMap, HashMap, HashSet};

use mbl_core::{Actor, ItemId, MediaKind, PartId, Result};
use mbl_db::repo::file_transfer as repo;
use mbl_db::repo::items::{self, ItemFilter};
use mbl_db::repo::karaoke_made::{self, Song};

use super::{
    FileImport, FileImportCandidate, FileImportKind, FileImportNeed, FileImportTitle, FileKind,
    FileTransferService, FileTransferState, Info, MAX_TOLD, kinds_for,
};
use crate::catalog::file_archive::{Entry, Manifest};
use crate::media_match::{MediaIndex, MediaKey, MediaMatch};
use crate::stems::StemsOf;

/// The kinds of files a title has that were not placed, and the ones to choose between.
type Open = (Vec<FileKind>, Vec<ItemId>);

/// The song or film a file is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    /// The part is the file asked for, or one as long.
    Item(ItemId, Option<PartId>),
    Online(String),
    Unsure(Vec<ItemId>),
    Nowhere,
}

/// The library, and which of its titles the caller may open.
pub(super) struct Places<'a> {
    service: &'a FileTransferService,
    filter: ItemFilter,
    all: bool,
    index: MediaIndex,
    open: HashMap<ItemId, bool>,
    /// The other files of the caller's recordings: song, start and when it was made.
    recorded: HashSet<(Option<i64>, Option<String>, i64, i64)>,
}

impl Place {
    /// Whether a file of this kind can be saved here. Subtitles and separated voices are for
    /// one file, not for the title.
    pub fn takes(&self, kind: FileKind) -> bool {
        match self {
            Self::Item(_, part) => {
                part.is_some() || !matches!(kind, FileKind::Stems | FileKind::Subtitles)
            }
            Self::Online(_) => kind != FileKind::Subtitles,
            _ => false,
        }
    }
}

pub(super) fn info(entry: &Entry) -> Info {
    serde_json::from_value(entry.info.clone()).unwrap_or_default()
}

/// The notes of a separated voice travel beside its backing track and count with it.
pub(super) fn is_melody(entry: &Entry) -> bool {
    entry.kind == FileKind::Stems && entry.file.ends_with(".json")
}

/// Artist and album, show and season, or the year.
pub(super) fn detail(key: &MediaKey) -> Option<String> {
    let numbers = key.season.zip(key.episode).map(|(s, e)| format!("S{s:02}E{e:02}"));
    let year = key.show.is_none().then_some(key.year).flatten().map(|y| y.to_string());
    let parts = [&key.artist, &key.album, &key.show, &numbers, &year];
    let text = parts.into_iter().flatten().cloned().collect::<Vec<_>>().join(" · ");
    (!text.is_empty()).then_some(text)
}

impl<'a> Places<'a> {
    pub async fn new(service: &'a FileTransferService, actor: &Actor) -> Result<Self> {
        let filter = ItemFilter::for_user(actor);
        let recorded = service.recordings.files(actor).await?;
        Ok(Self {
            service,
            all: actor.library_access == mbl_core::LibraryAccess::All
                && actor.content_rating_ceiling.is_none(),
            filter,
            index: service.matching.index().await?,
            open: HashMap::new(),
            recorded: recorded
                .into_iter()
                .map(|(r, _)| (r.item_id.map(|i| i.0), r.song_key, r.start_ms, r.created_at))
                .collect(),
        })
    }

    async fn may_open(&mut self, item: ItemId) -> Result<bool> {
        if self.all {
            return Ok(true);
        }
        if let Some(may) = self.open.get(&item) {
            return Ok(*may);
        }
        let may = items::detail(&self.service.db, &self.filter, item).await?.is_some();
        self.open.insert(item, may);
        Ok(may)
    }

    /// Where a file belongs. `chosen` counts only when the title may be that one.
    pub async fn of(
        &mut self,
        key: &MediaKey,
        info: &Info,
        chosen: Option<ItemId>,
    ) -> Result<Place> {
        let part = info.part.as_ref();
        Ok(match self.index.find(key, part) {
            // What the caller may not open is as if it were not here.
            MediaMatch::Sure { item, part } if self.may_open(item).await? => {
                Place::Item(item, part)
            }
            MediaMatch::Online { song_key } => Place::Online(song_key),
            MediaMatch::Unsure(all) => {
                let mut open = Vec::new();
                for item in all {
                    if self.may_open(item).await? {
                        open.push(item);
                    }
                }
                match chosen {
                    Some(item) if open.contains(&item) => {
                        Place::Item(item, part.and_then(|part| self.index.part_of(item, part)))
                    }
                    _ if open.is_empty() => Place::Nowhere,
                    _ => Place::Unsure(open),
                }
            }
            _ => Place::Nowhere,
        })
    }

    /// Whether the song or film has such a file already.
    pub async fn is_there(&self, entry: &Entry, info: &Info, place: &Place) -> Result<bool> {
        let service = self.service;
        let db = &service.db;
        let song = match place {
            Place::Item(item, _) => Song::Item(*item),
            Place::Online(key) => Song::Online(key.clone()),
            _ => return Ok(false),
        };
        Ok(match (entry.kind, place) {
            (FileKind::Karaoke, _) => {
                let file = match &song {
                    Song::Item(item) => service.has_karaoke_file(*item).await?,
                    Song::Online(key) => service.online.has_karaoke_file(key).await,
                };
                // One MBL made gives way to a real one; one that was rejected stays away.
                let made = info.method.is_some()
                    && karaoke_made::get(db, &song)
                        .await?
                        .is_some_and(|made| made.rejected || made.lines.is_some());
                file || made
            }
            (FileKind::Lyrics, Place::Item(item, _)) => repo::has_lyrics(db, *item).await?,
            (FileKind::Lyrics, Place::Online(key)) => repo::has_online_lyrics(db, key).await?,
            (FileKind::Stems, Place::Item(item, Some(part))) => {
                service.stems.has(StemsOf::Track(*item, *part)).await
            }
            (FileKind::Stems, Place::Online(key)) => service.stems.has(StemsOf::Video(key)).await,
            (FileKind::Subtitles, Place::Item(_, Some(part))) => {
                repo::subtitle_languages(db, *part).await?.into_iter().any(|(language, sdh)| {
                    language.as_deref().unwrap_or("und") == language_of(info) && sdh == info.sdh
                })
            }
            (FileKind::Recordings, _) => info.recording.as_ref().is_some_and(|r| {
                let (item, key) = match &song {
                    Song::Item(item) => (Some(item.0), None),
                    Song::Online(key) => (None, Some(key.clone())),
                };
                self.recorded.contains(&(item, key, r.start_ms, r.created_at))
            }),
            _ => false,
        })
    }
}

pub(super) fn language_of(info: &Info) -> &str {
    info.language.as_deref().unwrap_or("und")
}

impl FileTransferService {
    async fn has_karaoke_file(&self, item: ItemId) -> Result<bool> {
        let parts = mbl_db::repo::media::parts_for_item(&self.db, item).await?;
        let Some(audio) = parts.into_iter().next().map(|part| part.path) else {
            return Ok(false);
        };
        let find = move || mbl_parser::ultrastar::find_file(std::path::Path::new(&audio)).is_some();
        tokio::task::spawn_blocking(find).await.map_err(mbl_core::Error::internal)
    }

    /// Whether the item can have files of this kind.
    pub(super) async fn fits(&self, kind: FileKind, item: ItemId) -> Result<bool> {
        let detail = items::detail(&self.db, &ItemFilter::everything(), item).await?;
        Ok(detail.is_some_and(|d| match kind {
            FileKind::Subtitles => matches!(d.kind, MediaKind::Movie | MediaKind::Episode),
            _ => d.kind == MediaKind::Track,
        }))
    }

    /// What an import of this file would do.
    pub(super) async fn preview(
        &self,
        actor: &Actor,
        id: String,
        manifest: &Manifest<MediaKey>,
    ) -> Result<FileImport> {
        let mut places = Places::new(self, actor).await?;
        let keys: HashMap<u32, &MediaKey> =
            manifest.media.iter().map(|m| (m.reference, &m.key)).collect();
        let mut kinds: Vec<FileImportKind> = Vec::new();
        // By number in the file; the ones to choose between hold their candidates.
        let mut titles: BTreeMap<u32, Open> = BTreeMap::new();
        for kind in kinds_for(actor) {
            let mut count =
                FileImportKind { kind: *kind, new: 0, there: 0, unsure: 0, not_found: 0 };
            let entries = manifest.entries.iter().filter(|e| e.kind == *kind && !is_melody(e));
            for entry in entries {
                let Some(key) = keys.get(&entry.media) else { continue };
                let info = info(entry);
                let place = places.of(key, &info, None).await?;
                let open = match &place {
                    Place::Unsure(items) => {
                        count.unsure += 1;
                        items.clone()
                    }
                    place if place.takes(*kind) => {
                        if places.is_there(entry, &info, place).await? {
                            count.there += 1;
                        } else {
                            count.new += 1;
                        }
                        continue;
                    }
                    _ => {
                        count.not_found += 1;
                        Vec::new()
                    }
                };
                let title = titles.entry(entry.media).or_default();
                if !title.0.contains(kind) {
                    title.0.push(*kind);
                }
                if title.1.is_empty() {
                    title.1 = open;
                }
            }
            if count.new + count.there + count.unsure + count.not_found > 0 {
                kinds.push(count);
            }
        }
        let mut needs = Vec::new();
        let has = |of: &dyn Fn(&Entry) -> bool| actor.is_admin && manifest.entries.iter().any(of);
        if has(&|e| e.kind == FileKind::Lyrics) && !crate::lyrics::online_is_on(&self.db).await? {
            needs.push(FileImportNeed::OnlineLyrics);
        }
        if has(&|e| info(e).method.is_some()) && !crate::karaoke_made::is_on(&self.db).await? {
            needs.push(FileImportNeed::KaraokeMade);
        }
        let more = titles.len().saturating_sub(MAX_TOLD);
        let mut titles: Vec<_> = titles.into_iter().collect();
        titles.sort_by_key(|(_, (_, candidates))| candidates.is_empty());
        titles.truncate(MAX_TOLD);
        let titles = self.name(titles, &keys).await?;
        Ok(FileImport {
            id,
            state: FileTransferState::Ready,
            made_at: manifest.created_at,
            total: kinds.iter().map(|k| k.new + k.there + k.unsure + k.not_found).sum(),
            kinds,
            needs,
            titles,
            more_titles: u32::try_from(more).unwrap_or(u32::MAX),
            done: 0,
            saved: 0,
            failed: Vec::new(),
            more_failed: 0,
            error: None,
        })
    }

    async fn name(
        &self,
        titles: Vec<(u32, Open)>,
        keys: &HashMap<u32, &MediaKey>,
    ) -> Result<Vec<FileImportTitle>> {
        let mut wanted: Vec<ItemId> = titles.iter().flat_map(|(_, (_, c))| c).copied().collect();
        wanted.sort_unstable_by_key(|id| id.0);
        wanted.dedup();
        let mut here = HashMap::new();
        for some in wanted.chunks(500) {
            here.extend(self.matching.keys_of(some).await?);
        }
        Ok(titles
            .into_iter()
            .filter_map(|(media, (kinds, candidates))| {
                let key = keys.get(&media)?;
                Some(FileImportTitle {
                    media,
                    title: key.title.clone(),
                    detail: detail(key),
                    kinds,
                    candidates: candidates
                        .into_iter()
                        .filter_map(|item_id| {
                            let key = here.get(&item_id)?;
                            Some(FileImportCandidate {
                                item_id,
                                title: key.title.clone(),
                                detail: detail(key),
                            })
                        })
                        .collect(),
                })
            })
            .collect())
    }
}
