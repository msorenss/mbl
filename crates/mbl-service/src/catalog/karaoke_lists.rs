//! Karaoke lists (karaoke K7 Y6c): an account's songs for an evening, library tracks and videos
//! from sites mixed, in order. Each account sees and changes only its own lists. A song is
//! checked when it is added (a track the account may open, a video when WebTV is open to it)
//! and again when it is played; a list can be put in a karaoke room's song queue at once.

use mbl_core::{Actor, Error, ItemId, Result};
use mbl_db::Db;
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::karaoke_lists::{self as repo, NewSong};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::online::OnlineService;

/// Lists one account may have.
pub const MAX_LISTS: i64 = 100;
/// Songs one list may hold.
pub const MAX_SONGS: usize = 200;
const MAX_NAME: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeList {
    pub id: i64,
    pub name: String,
    pub songs: i64,
    pub updated_at_ms: i64,
}

/// A song on a list: a library track (`itemId`) or a video from a site (`songKey`, with its
/// address in `url`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeListSong {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeListDetail {
    #[serde(flatten)]
    pub list: KaraokeList,
    pub entries: Vec<KaraokeListSong>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeListInput {
    pub name: String,
}

/// A song to add: a library track or a video from a site (`youtube:<id>`).
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeSongRef {
    #[serde(default)]
    pub item_id: Option<i64>,
    #[serde(default)]
    pub song_key: Option<String>,
    /// What a video nobody has played yet is called: the found song's title, or the video's
    /// own ("Artist - Song") without `artist`. Not used for a video MBL already knows.
    #[serde(default)]
    pub title: Option<String>,
    /// The found song's artist, together with `title`.
    #[serde(default)]
    pub artist: Option<String>,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeListOrder {
    /// The list's song ids in the new order.
    pub songs: Vec<i64>,
}

/// A song as a room or a list holds it, checked for the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedSong {
    pub item_id: Option<ItemId>,
    pub song_key: Option<String>,
    pub title: String,
    pub artist: Option<String>,
}

#[derive(Clone)]
pub struct KaraokeListService {
    db: Db,
    online: OnlineService,
}

impl std::fmt::Debug for KaraokeListService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KaraokeListService").finish_non_exhaustive()
    }
}

fn clean_name(name: &str) -> Result<String> {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        return Err(Error::Validation("give the list a name".into()));
    }
    Ok(name)
}

fn view(row: repo::ListRow) -> KaraokeList {
    KaraokeList { id: row.id, name: row.name, songs: row.songs, updated_at_ms: row.updated_at }
}

impl KaraokeListService {
    pub fn new(db: Db, online: OnlineService) -> Self {
        Self { db, online }
    }

    /// Songs that will be sung soon: their voices are separated first, when that is turned on.
    pub fn prepare(&self, actor: &Actor, songs: &[CheckedSong]) {
        self.online.prepare_tracks(actor, songs.iter().filter_map(|s| s.item_id).collect());
        self.online.separate_ahead(songs.iter().filter_map(|s| s.song_key.clone()).collect());
    }

    /// A track or video the caller may sing, with its title and artist.
    pub async fn check_song(&self, actor: &Actor, song: &KaraokeSongRef) -> Result<CheckedSong> {
        match (&song.item_id, &song.song_key) {
            (Some(item), None) => {
                let item = ItemId(*item);
                let (title, artist) =
                    repo::track_label(&self.db, &ItemFilter::for_user(actor), item)
                        .await?
                        .ok_or(Error::NotFound)?;
                Ok(CheckedSong { item_id: Some(item), song_key: None, title, artist })
            }
            (None, Some(key)) => {
                let found = self.online.song(actor, key).await?;
                Ok(CheckedSong {
                    item_id: None,
                    song_key: Some(found.key),
                    title: found.title,
                    artist: found.artist,
                })
            }
            _ => Err(Error::Validation("give either itemId or songKey".into())),
        }
    }

    /// Like [`Self::check_song`], and a video nobody has played yet is remembered under the
    /// name it was found with. True when it was new.
    pub async fn song_to_add(
        &self,
        actor: &Actor,
        song: &KaraokeSongRef,
    ) -> Result<(CheckedSong, bool)> {
        let is_new = match (&song.item_id, &song.song_key, &song.title) {
            (None, Some(key), Some(title)) => {
                self.online.remember_found(actor, key, title, song.artist.as_deref()).await?
            }
            _ => false,
        };
        Ok((self.check_song(actor, song).await?, is_new))
    }

    pub async fn lists(&self, actor: &Actor) -> Result<Vec<KaraokeList>> {
        Ok(repo::lists(&self.db, actor.user_id).await?.into_iter().map(view).collect())
    }

    pub async fn create(
        &self,
        actor: &Actor,
        input: KaraokeListInput,
    ) -> Result<KaraokeListDetail> {
        let name = clean_name(&input.name)?;
        if repo::count(&self.db, actor.user_id).await? >= MAX_LISTS {
            return Err(Error::Conflict(format!("an account keeps at most {MAX_LISTS} lists")));
        }
        let id = repo::create(&self.db, actor.user_id, &name, mbl_core::time::now_ms()).await?;
        self.get(actor, id).await
    }

    /// A new list with these songs, in order, up to [`MAX_SONGS`]; songs the caller may not
    /// sing are left out.
    pub async fn create_with_songs(
        &self,
        actor: &Actor,
        name: &str,
        songs: &[KaraokeSongRef],
    ) -> Result<KaraokeListDetail> {
        let mut checked = Vec::new();
        for song in songs {
            if checked.len() == MAX_SONGS {
                break;
            }
            match self.check_song(actor, song).await {
                Ok(song) => checked.push(song),
                Err(Error::NotFound | Error::Forbidden) => {}
                Err(error) => return Err(error),
            }
        }
        let list = self.create(actor, KaraokeListInput { name: name.to_owned() }).await?.list;
        self.prepare(actor, &checked);
        for song in checked {
            let new = NewSong {
                item_id: song.item_id,
                song_key: song.song_key,
                title: song.title,
                artist: song.artist,
            };
            repo::add(&self.db, list.id, &new, mbl_core::time::now_ms()).await?;
        }
        self.get(actor, list.id).await
    }

    /// One of the caller's lists with its songs.
    pub async fn get(&self, actor: &Actor, id: i64) -> Result<KaraokeListDetail> {
        let list = repo::list(&self.db, actor.user_id, id).await?.ok_or(Error::NotFound)?;
        let entries = repo::songs(&self.db, id)
            .await?
            .into_iter()
            .map(|s| KaraokeListSong {
                id: s.id,
                item_id: s.item_id.map(|i| i.0),
                url: s
                    .song_key
                    .as_deref()
                    .and_then(crate::online::songs::video_id)
                    .map(|v| format!("https://www.youtube.com/watch?v={v}")),
                song_key: s.song_key,
                title: s.title,
                artist: s.artist,
            })
            .collect();
        Ok(KaraokeListDetail { list: view(list), entries })
    }

    pub async fn rename(
        &self,
        actor: &Actor,
        id: i64,
        input: KaraokeListInput,
    ) -> Result<KaraokeListDetail> {
        let name = clean_name(&input.name)?;
        if !repo::rename(&self.db, actor.user_id, id, &name, mbl_core::time::now_ms()).await? {
            return Err(Error::NotFound);
        }
        self.get(actor, id).await
    }

    pub async fn delete(&self, actor: &Actor, id: i64) -> Result<()> {
        if repo::delete(&self.db, actor.user_id, id).await? { Ok(()) } else { Err(Error::NotFound) }
    }

    /// Adds a song the caller may sing at the end of their list.
    pub async fn add(
        &self,
        actor: &Actor,
        id: i64,
        song: KaraokeSongRef,
    ) -> Result<KaraokeListDetail> {
        let list = repo::list(&self.db, actor.user_id, id).await?.ok_or(Error::NotFound)?;
        if list.songs >= MAX_SONGS as i64 {
            return Err(Error::Conflict(format!("a list holds at most {MAX_SONGS} songs")));
        }
        let (song, is_new) = self.song_to_add(actor, &song).await?;
        let new = NewSong {
            item_id: song.item_id,
            song_key: song.song_key,
            title: song.title,
            artist: song.artist,
        };
        repo::add(&self.db, id, &new, mbl_core::time::now_ms()).await?;
        // A video just found may never be sung: its voice waits until a room queues it.
        if !is_new {
            self.online.prepare_tracks(actor, new.item_id.into_iter().collect());
            self.online.separate_ahead(new.song_key.into_iter().collect());
        }
        self.get(actor, id).await
    }

    pub async fn remove(&self, actor: &Actor, id: i64, song: i64) -> Result<KaraokeListDetail> {
        repo::list(&self.db, actor.user_id, id).await?.ok_or(Error::NotFound)?;
        if !repo::remove(&self.db, id, song, mbl_core::time::now_ms()).await? {
            return Err(Error::NotFound);
        }
        self.get(actor, id).await
    }

    pub async fn reorder(
        &self,
        actor: &Actor,
        id: i64,
        order: KaraokeListOrder,
    ) -> Result<KaraokeListDetail> {
        repo::list(&self.db, actor.user_id, id).await?.ok_or(Error::NotFound)?;
        let songs: Vec<i64> = order.songs.into_iter().take(MAX_SONGS).collect();
        repo::reorder(&self.db, id, &songs, mbl_core::time::now_ms()).await?;
        self.get(actor, id).await
    }

    /// The caller's list as songs for a room's queue, each checked again (songs they may no
    /// longer sing are left out).
    pub async fn songs_to_sing(&self, actor: &Actor, id: i64) -> Result<Vec<CheckedSong>> {
        let detail = self.get(actor, id).await?;
        let mut out = Vec::with_capacity(detail.entries.len());
        for entry in detail.entries {
            let song = KaraokeSongRef {
                item_id: entry.item_id,
                song_key: entry.song_key,
                ..Default::default()
            };
            if let Ok(checked) = self.check_song(actor, &song).await {
                out.push(checked);
            }
        }
        Ok(out)
    }
}
