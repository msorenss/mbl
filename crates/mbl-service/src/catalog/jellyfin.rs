//! Reads and writes for the Jellyfin-compatible API (`mbl-api::jellyfin`).
//!
//! Every list is filtered through the viewer's libraries and age limit here, so a new
//! Jellyfin route cannot forget it.

use mbl_core::{Actor, Error, ItemId, LibraryId, MediaKind, PartId, Result};
use mbl_db::Db;
use mbl_db::repo::items::{ItemDetail, ItemFilter};
use mbl_db::repo::jellyfin::{self as repo, JfItem, JfQuery};
use mbl_db::repo::markers::{MarkerRow, MarkersRepo};
use mbl_db::repo::settings::SettingsRepo;
use mbl_db::repo::watch::{self, NewWatchHistory};

/// The setting that turns the Jellyfin-compatible API on.
pub const ENABLED_KEY: &str = "jellyfin_api_enabled";

#[derive(Clone, Debug)]
pub struct JellyfinService {
    db: Db,
}

impl JellyfinService {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Whether the admin turned the Jellyfin-compatible API on.
    pub async fn enabled(&self) -> bool {
        SettingsRepo::new(self.db.clone())
            .get(ENABLED_KEY)
            .await
            .ok()
            .flatten()
            .is_some_and(|v| v == "true")
    }

    /// The names of these genres (tags of kind genre); unknown ids are left out.
    pub async fn genre_names(&self, ids: &[i64]) -> Result<Vec<String>> {
        repo::genre_names(&self.db, ids).await
    }

    /// Whether the viewer may see this library.
    pub fn may_see_library(&self, actor: &Actor, library: LibraryId) -> bool {
        ItemFilter::for_user(actor).allows(library)
    }

    /// One page of titles and the total.
    pub async fn query(&self, actor: &Actor, q: &JfQuery) -> Result<(Vec<JfItem>, i64)> {
        repo::query(&self.db, &ItemFilter::for_user(actor), q).await
    }

    /// The titles with these ids that the viewer may see.
    pub async fn by_ids(&self, actor: &Actor, ids: &[ItemId]) -> Result<Vec<JfItem>> {
        repo::by_ids(&self.db, &ItemFilter::for_user(actor), ids).await
    }

    /// One title, or not found when it does not exist or the viewer may not see it.
    pub async fn item(&self, actor: &Actor, id: ItemId) -> Result<JfItem> {
        self.by_ids(actor, &[id]).await?.into_iter().next().ok_or(Error::NotFound)
    }

    /// Started titles, last watched first.
    pub async fn resume(
        &self,
        actor: &Actor,
        library: Option<LibraryId>,
        kinds: &[MediaKind],
        limit: u32,
    ) -> Result<Vec<JfItem>> {
        repo::resume(&self.db, &ItemFilter::for_user(actor), library, kinds, limit).await
    }

    /// Recently added titles.
    pub async fn latest(
        &self,
        actor: &Actor,
        library: Option<LibraryId>,
        kinds: &[MediaKind],
        played: Option<bool>,
        limit: u32,
    ) -> Result<Vec<JfItem>> {
        repo::latest(&self.db, &ItemFilter::for_user(actor), library, kinds, played, limit).await
    }

    /// The next episode of shows the viewer is watching.
    pub async fn next_up(
        &self,
        actor: &Actor,
        show: Option<ItemId>,
        limit: u32,
    ) -> Result<Vec<JfItem>> {
        repo::next_up(&self.db, &ItemFilter::for_user(actor), show, limit).await
    }

    /// Genres with their number of visible titles.
    pub async fn genres(
        &self,
        actor: &Actor,
        library: Option<LibraryId>,
        kinds: &[MediaKind],
    ) -> Result<Vec<(i64, String, i64)>> {
        repo::genres(&self.db, &ItemFilter::for_user(actor), library, kinds).await
    }

    /// A person credited on a visible title: id, name and whether a photo exists.
    pub async fn person(&self, actor: &Actor, person: i64) -> Result<Option<(i64, String, bool)>> {
        repo::person(&self.db, &ItemFilter::for_user(actor), person).await
    }

    /// People credited on visible titles, optionally matching a search.
    pub async fn people(
        &self,
        actor: &Actor,
        search: Option<&str>,
        limit: u32,
    ) -> Result<Vec<(i64, String, bool)>> {
        repo::people(&self.db, &ItemFilter::for_user(actor), search, limit).await
    }

    /// Marks or unmarks a title as the viewer's favourite.
    pub async fn set_favorite(&self, actor: &Actor, item: ItemId, favorite: bool) -> Result<()> {
        repo::set_favorite(&self.db, actor.user_id.0, item, favorite).await
    }

    /// What Jellyfin's media segments are made from: MBL's detected markers for the title and
    /// the chapter list (JSON) of its first present part. Takes the detail from
    /// [`ItemService::get`](crate::ItemService::get), which checked the viewer may see it.
    pub async fn segment_sources(&self, detail: &ItemDetail) -> (Vec<MarkerRow>, Option<String>) {
        let markers =
            MarkersRepo::new(self.db.clone()).list_for_item(detail.id).await.unwrap_or_default();
        let part: Option<PartId> =
            detail.versions.iter().flat_map(|v| v.parts.iter()).find(|p| !p.missing).map(|p| p.id);
        let chapters = match part {
            Some(part) => mbl_db::repo::media::part_chapters(&self.db, part).await.ok().flatten(),
            None => None,
        };
        (markers, chapters)
    }

    /// Records a finished play the client streamed itself, as the viewer.
    pub async fn record_play(&self, actor: &Actor, entry: NewWatchHistory<'_>) -> Result<()> {
        watch::insert_history(&self.db, &NewWatchHistory { user_id: actor.user_id, ..entry })
            .await
            .map(|_| ())
    }
}
