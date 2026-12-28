//! Finding the same song, film or episode on another server.
//!
//! Item ids differ between servers, so an export describes each item with a [`MediaKey`]: its
//! files, its ids at TMDB, MusicBrainz and so on, and its names. [`MediaIndex::find`] looks for
//! it here, in that order. A match is only `Sure` when nothing speaks against it and no other
//! item fits as well; the rest is left for a person to choose.
//!
//! **Nothing here checks who may see what.** The caller must check every item against what the
//! person may open, and treat one they may not see as not found. That goes for each item in
//! `Unsure` too: such a list never goes straight to a user, as it would tell what the library
//! holds.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use mbl_core::{Error, ItemId, PartId, Result, VersionId};
use mbl_db::Db;
use mbl_db::repo::media_match::{self as repo, MatchFile, MatchItem};
use mbl_db::repo::online_songs;
use serde::{Deserialize, Serialize};

use crate::spotify::matching::{VARIANTS, artist_names, fold, is_various, letters, title_key};

/// Lengths closer than this are the same recording or cut.
const SAME_LENGTH_MS: i64 = 2_000;
/// Files closer than this can share subtitles and voices, which must keep time with them.
const SAME_FILE_LENGTH_MS: i64 = 1_000;
/// The most items an unsure match names.
const MAX_UNSURE: usize = 20;

const TRACK: &str = "track";
const MOVIE: &str = "movie";
const EPISODE: &str = "episode";
const ONLINE: &str = "online";

/// The names in [`MediaKey::external`]. Those of the item itself:
const OWN_IDS: [&str; 4] = ["tmdb", "imdb", "tvdb", "musicbrainz"];
/// An episode's show:
const SHOW_IDS: [&str; 3] = ["showTmdb", "showImdb", "showTvdb"];
/// A track's album (release group) and artist, kept for what may need them later.
const ALBUM_ID: &str = "musicbrainzAlbum";
const ARTIST_ID: &str = "musicbrainzArtist";

/// What an item is, said so that another server can recognise it. No ids of this server, no
/// paths and no account names.
///
/// It is written flat into the manifest of an export, beside a field named `ref`, so no field
/// here may have that name. Files from newer and older servers must be readable: unknown fields
/// are ignored, and missing ones get their default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaKey {
    /// `track`, `movie`, `episode` or `online`.
    pub kind: String,
    pub title: String,
    /// The album's artist, as the library is sorted by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<i64>,
    /// A film's year, or that of an episode's show: two shows can have the same name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// `tmdb`, `imdb`, `tvdb` and `musicbrainz` (the recording) are the item's own; `showTmdb`,
    /// `showImdb`, `showTvdb`, `musicbrainzAlbum` and `musicbrainzArtist` say what it is part
    /// of.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub external: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileKey>,
    /// An online song, for example `youtube:dQw4w9WgXcQ`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
}

/// One file, wherever it lies and whatever it is called.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileKey {
    pub size: i64,
    /// 16 hexadecimal digits; empty when the file has none (recordings from Live TV).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quick_hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaMatch {
    /// This item. `part` is the file asked for, or one of the same length; `None` when there is
    /// no such file or none was asked for.
    Sure {
        item: ItemId,
        part: Option<PartId>,
    },
    /// An online song. It need not have been played here yet.
    Online {
        song_key: String,
    },
    /// It may be one of these, the likeliest first; a person has to choose.
    Unsure(Vec<ItemId>),
    None,
}

#[derive(Clone)]
pub struct MediaMatchService {
    db: Db,
}

impl MediaMatchService {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Describes a track, film or episode.
    pub async fn key_of(&self, item: ItemId) -> Result<MediaKey> {
        self.keys_of(&[item]).await?.remove(&item).ok_or(Error::NotFound)
    }

    /// Describes many at once. Items of other kinds, and those that do not exist, are left out.
    pub async fn keys_of(&self, items: &[ItemId]) -> Result<HashMap<ItemId, MediaKey>> {
        let mut files = by_item(repo::files(&self.db, Some(items)).await?);
        let items = repo::items(&self.db, Some(items)).await?;
        Ok(items
            .into_iter()
            .map(|item| {
                let files = files.remove(&item.id).unwrap_or_default();
                (item.id, describe(item, &files))
            })
            .collect())
    }

    /// Describes the files of these items, by their number here.
    pub async fn files_of(&self, items: &[ItemId]) -> Result<HashMap<PartId, FileKey>> {
        let files = repo::files(&self.db, Some(items)).await?;
        Ok(files.iter().map(|file| (file.id, file_key(file))).collect())
    }

    /// Describes an online song that has been played here.
    pub async fn key_of_song(&self, song_key: &str) -> Result<MediaKey> {
        let song = online_songs::song(&self.db, song_key).await?.ok_or(Error::NotFound)?;
        Ok(MediaKey {
            kind: ONLINE.into(),
            title: song.title,
            artist: song.artist,
            album: song.album,
            duration_ms: song.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
            song_key: Some(song.key),
            ..MediaKey::default()
        })
    }

    /// The library read once, to look up any number of keys in.
    pub async fn index(&self) -> Result<MediaIndex> {
        let files = repo::files(&self.db, None).await?;
        Ok(MediaIndex::new(repo::items(&self.db, None).await?, files))
    }

    /// Looks up one key. For more than one, use [`Self::index`]: this reads the whole library.
    pub async fn find(&self, key: &MediaKey, part: Option<&FileKey>) -> Result<MediaMatch> {
        if key.kind == ONLINE {
            return Ok(online(key));
        }
        Ok(self.index().await?.find(key, part))
    }
}

fn online(key: &MediaKey) -> MediaMatch {
    match &key.song_key {
        Some(song) if crate::online::songs::video_id(song).is_some() => {
            MediaMatch::Online { song_key: song.clone() }
        }
        _ => MediaMatch::None,
    }
}

fn by_item(files: Vec<MatchFile>) -> HashMap<ItemId, Vec<MatchFile>> {
    let mut out: HashMap<ItemId, Vec<MatchFile>> = HashMap::new();
    for file in files {
        out.entry(file.item_id).or_default().push(file);
    }
    out
}

fn known(ms: Option<i64>) -> Option<i64> {
    ms.filter(|ms| *ms > 0)
}

/// How long each version is, all its files together. A version with a file of unknown length is
/// left out. The item's own length is used when no version has one.
fn lengths(item: &MatchItem, files: &[MatchFile]) -> Vec<i64> {
    let mut versions: Vec<(VersionId, Option<i64>)> = Vec::new();
    for file in files {
        let length = known(file.duration_ms);
        match versions.iter_mut().find(|(id, _)| *id == file.version_id) {
            Some((_, sum)) => *sum = sum.zip(length).map(|(a, b)| a + b),
            None => versions.push((file.version_id, length)),
        }
    }
    let mut out: Vec<i64> = versions.into_iter().filter_map(|(_, sum)| sum).collect();
    if out.is_empty() {
        out.extend(known(item.duration_ms));
    }
    out
}

fn file_key(file: &MatchFile) -> FileKey {
    FileKey {
        size: file.size,
        quick_hash: file.quick_hash.as_deref().map(hex).unwrap_or_default(),
        duration_ms: known(file.duration_ms),
    }
}

fn describe(item: MatchItem, files: &[MatchFile]) -> MediaKey {
    let external = external(&item);
    let duration_ms = lengths(&item, files).first().copied();
    let mut key = MediaKey {
        title: item.title,
        duration_ms,
        external,
        files: files.iter().map(file_key).collect(),
        ..MediaKey::default()
    };
    match item.kind.as_str() {
        TRACK => {
            key.artist = item.top_title;
            key.album = item.parent_title;
        }
        EPISODE => {
            key.show = item.top_title;
            key.season = item.season;
            key.episode = item.idx;
            key.year = item.top_year;
        }
        _ => key.year = item.year,
    }
    key.kind = item.kind;
    key
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An item's ids elsewhere, under the names of [`MediaKey::external`].
fn external(item: &MatchItem) -> BTreeMap<String, String> {
    let number = |id: Option<i64>| id.filter(|id| *id > 0).map(|id| id.to_string());
    let text = |id: &Option<String>| id.as_deref().map(str::trim).map(str::to_lowercase);
    let mut ids = vec![
        ("tmdb", number(item.tmdb_id)),
        ("tvdb", number(item.tvdb_id)),
        ("imdb", text(&item.imdb_id)),
        ("musicbrainz", text(&item.musicbrainz_id)),
    ];
    match item.kind.as_str() {
        TRACK => ids.extend([
            (ALBUM_ID, text(&item.parent_musicbrainz_id)),
            (ARTIST_ID, text(&item.top_musicbrainz_id)),
        ]),
        EPISODE => ids.extend([
            ("showTmdb", number(item.top_tmdb_id)),
            ("showTvdb", number(item.top_tvdb_id)),
            ("showImdb", text(&item.top_imdb_id)),
        ]),
        _ => {}
    }
    ids.into_iter()
        .filter_map(|(name, id)| Some((name.to_owned(), id.filter(|id| !id.is_empty())?)))
        .collect()
}

/// A name for comparing: letters and digits, without accents and capitals. A name of only
/// signs ("???") keeps them.
fn plain(name: &str) -> String {
    let folded = fold(name);
    let letters = letters(&folded);
    if letters.is_empty() { folded.trim().to_owned() } else { letters }
}

/// Whether two titles that have the same words also say the same of the recording: `false` for
/// "Song" and "Song (2011 Remaster)", which may keep time differently. Guests do not count, as
/// some files name them in the title and others with the artist.
fn title_without_guests(title: &str) -> String {
    let is_guest = |text: &str| {
        let first = text.split(|c: char| !c.is_alphanumeric()).find(|w| !w.is_empty());
        first.is_some_and(|w| ["feat", "ft", "featuring"].contains(&w))
    };
    let mut out = String::new();
    // Pieces begin at a bracket or a dash; a guest without either lasts until the next piece.
    let folded = fold(title).replace(" - ", "\u{1}");
    for piece in folded.split(['(', '[', ')', ']', '\u{1}']) {
        let mut end = piece.len();
        for (at, _) in piece.match_indices(' ') {
            if is_guest(&piece[at..]) {
                end = at;
                break;
            }
        }
        if !is_guest(piece) {
            out.push_str(&piece[..end]);
            out.push(' ');
        }
    }
    plain(&out)
}

/// "live", "remix" and so on in an album's name, whose songs are then other recordings.
fn recording_words(album: Option<&str>) -> BTreeSet<String> {
    let folded = fold(album.unwrap_or_default());
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| VARIANTS.contains(w))
        .map(str::to_owned)
        .collect()
}

/// The album's artist without guests: "nobody" for "Nobody feat. Someone".
fn main_artist(name: &str) -> String {
    let folded = fold(name);
    let cut = [" feat. ", " feat ", " ft. ", " ft ", " featuring "]
        .iter()
        .filter_map(|guest| folded.find(guest))
        .min();
    artist_names(&folded[..cut.unwrap_or(folded.len())]).into_iter().next().unwrap_or_default()
}

type Hash = (i64, Vec<u8>);

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() != 16 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(text, 16).ok().map(|n| n.to_be_bytes().to_vec())
}

struct Entry {
    item: MatchItem,
    external: BTreeMap<String, String>,
    /// The files that are there.
    files: Vec<MatchFile>,
    lengths: Vec<i64>,
}

/// How well the length agrees.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Length {
    Same,
    Unknown,
    Other,
}

impl Entry {
    /// Compares whole versions, and single files for those in several parts.
    fn length(&self, key: &MediaKey) -> Length {
        match self.apart(key) {
            None => Length::Unknown,
            Some(ms) if ms <= SAME_LENGTH_MS => Length::Same,
            Some(_) => Length::Other,
        }
    }

    fn apart(&self, key: &MediaKey) -> Option<i64> {
        let theirs: Vec<i64> = known(key.duration_ms)
            .into_iter()
            .chain(key.files.iter().filter_map(|f| known(f.duration_ms)))
            .collect();
        self.lengths
            .iter()
            .flat_map(|ours| theirs.iter().map(move |t| ours.saturating_sub(*t).saturating_abs()))
            .min()
    }

    /// Whether the two have different ids at the same place, among `names`.
    fn contradicts(&self, key: &MediaKey, names: &[&str]) -> bool {
        // One that agrees outweighs one that does not: places merge and split their entries.
        let mut other = false;
        for name in names {
            match (key.external.get(*name), self.external.get(*name)) {
                (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => return false,
                (Some(_), Some(_)) => other = true,
                _ => {}
            }
        }
        other
    }

    fn shares_id(&self, key: &MediaKey, names: &[&str]) -> bool {
        names.iter().any(|name| {
            matches!((key.external.get(*name), self.external.get(*name)),
                (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
        })
    }

    /// The file asked for, or the one nearest to it in length.
    fn part(&self, wanted: Option<&FileKey>) -> Option<PartId> {
        let wanted = wanted?;
        if let Some(hash) = unhex(&wanted.quick_hash)
            && let Some(same) = self
                .files
                .iter()
                .find(|f| f.size == wanted.size && f.quick_hash.as_deref() == Some(hash.as_slice()))
        {
            return Some(same.id);
        }
        let length = known(wanted.duration_ms)?;
        self.files
            .iter()
            .filter_map(|f| {
                let apart = known(f.duration_ms)?.saturating_sub(length).saturating_abs();
                (apart <= SAME_FILE_LENGTH_MS).then_some((apart, f.id))
            })
            .min()
            .map(|(_, id)| id)
    }
}

/// The library, ready to look up keys in. It does not see later changes.
pub struct MediaIndex {
    entries: Vec<Entry>,
    by_file: HashMap<Hash, Vec<usize>>,
    /// Kind, name of the id, id.
    by_id: HashMap<(String, String, String), Vec<usize>>,
    /// Kind and the title of a track or film, the show of an episode.
    by_name: HashMap<(String, String), Vec<usize>>,
}

/// The names an item can be looked up by.
fn names(kind: &str, titles: &[Option<&str>]) -> HashSet<(String, String)> {
    titles
        .iter()
        .flatten()
        .map(|title| if kind == TRACK { title_key(title).0 } else { plain(title) })
        .filter(|name| !name.is_empty())
        .map(|name| (kind.to_owned(), name))
        .collect()
}

impl MediaIndex {
    fn new(items: Vec<MatchItem>, files: Vec<MatchFile>) -> Self {
        let mut files = by_item(files.into_iter().filter(|f| !f.missing).collect());
        let mut index = Self {
            entries: Vec::with_capacity(items.len()),
            by_file: HashMap::new(),
            by_id: HashMap::new(),
            by_name: HashMap::new(),
        };
        for item in items {
            // Without a file there is nothing to play it with.
            let Some(files) = files.remove(&item.id) else { continue };
            let at = index.entries.len();
            for file in &files {
                // Files without a hash are never the same file, whatever their size.
                if let Some(hash) = file.quick_hash.as_ref().filter(|h| !h.is_empty()) {
                    index.by_file.entry((file.size, hash.clone())).or_default().push(at);
                }
            }
            let external = external(&item);
            for (name, id) in &external {
                if OWN_IDS.contains(&name.as_str()) || SHOW_IDS.contains(&name.as_str()) {
                    let place = (item.kind.clone(), name.clone(), id.clone());
                    index.by_id.entry(place).or_default().push(at);
                }
            }
            let titles = if item.kind == EPISODE {
                [&item.top_title, &item.top_original_title, &item.top_scan_name]
                    .map(|t| t.as_deref())
            } else {
                [Some(item.title.as_str()), item.original_title.as_deref(), None]
            };
            for name in names(&item.kind, &titles) {
                index.by_name.entry(name).or_default().push(at);
            }
            let lengths = lengths(&item, &files);
            index.entries.push(Entry { item, external, files, lengths });
        }
        index
    }

    /// Finds the item for `key`, and its file for `part`.
    pub fn find(&self, key: &MediaKey, part: Option<&FileKey>) -> MediaMatch {
        if key.kind == ONLINE {
            return online(key);
        }
        if ![TRACK, MOVIE, EPISODE].contains(&key.kind.as_str()) {
            return MediaMatch::None;
        }
        // The same file, the one asked for first.
        let mut same_file = self.with_files(part.into_iter());
        if same_file.is_empty() {
            same_file = self.with_files(key.files.iter());
        }
        if !same_file.is_empty() {
            return self.choose(key, part, &same_file, &[]);
        }

        let by_id = self.with_ids(key, &OWN_IDS);
        let (sure, unsure): (Vec<usize>, Vec<usize>) =
            by_id.iter().partition(|at| self.entries[**at].length(key) == Length::Same);
        if !sure.is_empty() {
            return self.choose(key, part, &sure, &unsure);
        }

        let (sure, mut maybe) = match key.kind.as_str() {
            TRACK => self.songs(key),
            MOVIE => self.films(key),
            _ => self.episodes(key),
        };
        maybe.extend(by_id.into_iter().filter(|at| !sure.contains(at)));
        self.choose(key, part, &sure, &maybe)
    }

    /// The item's file for `part`, for an item somebody chose among the unsure ones.
    pub fn part_of(&self, item: ItemId, part: &FileKey) -> Option<PartId> {
        self.entries.iter().find(|entry| entry.item.id == item)?.part(Some(part))
    }

    fn with_files<'a>(&self, files: impl Iterator<Item = &'a FileKey>) -> Vec<usize> {
        let mut out = Vec::new();
        for file in files {
            let found = unhex(&file.quick_hash).and_then(|h| self.by_file.get(&(file.size, h)));
            for at in found.into_iter().flatten() {
                if !out.contains(at) {
                    out.push(*at);
                }
            }
        }
        out
    }

    fn with_ids(&self, key: &MediaKey, names: &[&str]) -> Vec<usize> {
        let mut out = Vec::new();
        for name in names {
            let Some(id) = key.external.get(*name) else { continue };
            let place = (key.kind.clone(), (*name).to_owned(), id.trim().to_lowercase());
            for at in self.by_id.get(&place).into_iter().flatten() {
                if !out.contains(at) {
                    out.push(*at);
                }
            }
        }
        out
    }

    fn named(&self, key: &MediaKey, title: &str) -> Vec<usize> {
        names(&key.kind, &[Some(title)])
            .iter()
            .filter_map(|name| self.by_name.get(name))
            .flatten()
            .copied()
            .collect()
    }

    /// Songs that are certainly the one, and those that may be.
    fn songs(&self, key: &MediaKey) -> (Vec<usize>, Vec<usize>) {
        let (mut sure, mut maybe) = (Vec::new(), Vec::new());
        let Some(artist) = key.artist.as_deref() else { return (sure, maybe) };
        let artists = artist_names(artist);
        let (_, variants) = title_key(&key.title);
        let title = title_without_guests(&key.title);
        let main = main_artist(artist);
        let album = key.album.as_deref();
        for at in self.named(key, &key.title) {
            let entry = &self.entries[at];
            let Some(theirs) = entry.item.top_title.as_deref() else { continue };
            let names = artist_names(theirs);
            // Another recording is another song.
            if title_key(&entry.item.title).1 != variants
                || !names.iter().any(|name| artists.contains(name))
            {
                continue;
            }
            let their_album = entry.item.parent_title.as_deref();
            let same_album = album.map(plain) == their_album.map(plain);
            let certain = entry.length(key) == Length::Same
                && main_artist(theirs) == main
                && title_without_guests(&entry.item.title) == title
                && recording_words(album) == recording_words(their_album)
                // On a collection the singer is not known.
                && (!is_various(&artists) || same_album)
                && !entry.contradicts(key, &OWN_IDS);
            if certain { &mut sure } else { &mut maybe }.push(at);
        }
        (sure, maybe)
    }

    fn films(&self, key: &MediaKey) -> (Vec<usize>, Vec<usize>) {
        self.named(key, &key.title).into_iter().partition(|at| {
            let entry = &self.entries[*at];
            entry.item.year == key.year
                && entry.length(key) == Length::Same
                && !entry.contradicts(key, &OWN_IDS)
        })
    }

    fn episodes(&self, key: &MediaKey) -> (Vec<usize>, Vec<usize>) {
        let mut found = self.with_ids(key, &SHOW_IDS);
        for at in key.show.iter().flat_map(|show| self.named(key, show)) {
            if !found.contains(&at) {
                found.push(at);
            }
        }
        found.retain(|at| {
            let item = &self.entries[*at].item;
            item.season == key.season
                && item.idx == key.episode
                // Daily shows have no numbers; their title is the date.
                && (key.episode.is_some() || plain(&item.title) == plain(&key.title))
        });
        found.into_iter().partition(|at| {
            let entry = &self.entries[*at];
            let same_show = entry.shares_id(key, &SHOW_IDS)
                || (key.year.is_some() && entry.item.top_year == key.year);
            let years_differ =
                key.year.zip(entry.item.top_year).is_some_and(|(ours, theirs)| ours != theirs);
            !entry.contradicts(key, &SHOW_IDS)
                && !entry.contradicts(key, &OWN_IDS)
                // The name alone can belong to two shows.
                && (same_show || (!years_differ && entry.length(key) == Length::Same))
        })
    }

    /// One of `sure`, or all that it may be.
    fn choose(
        &self,
        key: &MediaKey,
        part: Option<&FileKey>,
        sure: &[usize],
        maybe: &[usize],
    ) -> MediaMatch {
        let mut left = sure.to_vec();
        if left.len() > 1 {
            // Two editions of an album, two episodes in one file, a film in two libraries.
            left.retain(|at| self.agrees(*at, key));
        }
        if let [only] = left.as_slice() {
            let entry = &self.entries[*only];
            return MediaMatch::Sure { item: entry.item.id, part: entry.part(part) };
        }
        let mut all: Vec<usize> = sure.iter().chain(maybe).copied().collect();
        let mut seen = HashSet::new();
        all.retain(|at| seen.insert(*at));
        // Stable, so the sure ones stay first among equals.
        all.sort_by_key(|at| {
            let entry = &self.entries[*at];
            (!sure.contains(at), !self.agrees(*at, key), entry.apart(key).unwrap_or(i64::MAX))
        });
        all.truncate(MAX_UNSURE);
        if all.is_empty() {
            MediaMatch::None
        } else {
            MediaMatch::Unsure(all.into_iter().map(|at| self.entries[at].item.id).collect())
        }
    }

    /// Whether the names around the item agree too: album and artist, season and episode, year.
    fn agrees(&self, at: usize, key: &MediaKey) -> bool {
        let item = &self.entries[at].item;
        let same = |a: Option<&str>, b: Option<&str>| a.map(plain) == b.map(plain);
        if item.kind != key.kind {
            return false;
        }
        match key.kind.as_str() {
            TRACK => {
                same(item.parent_title.as_deref(), key.album.as_deref())
                    && same(item.top_title.as_deref(), key.artist.as_deref())
                    && plain(&item.title) == plain(&key.title)
            }
            EPISODE => {
                item.season == key.season
                    && item.idx == key.episode
                    && (self.entries[at].shares_id(key, &SHOW_IDS)
                        || same(item.top_title.as_deref(), key.show.as_deref()))
            }
            _ => plain(&item.title) == plain(&key.title) && item.year == key.year,
        }
    }
}

#[cfg(test)]
mod tests;
