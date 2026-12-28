//! Browsing use cases. All reads go through [`ItemFilter::for_user`].

use mbl_core::{Actor, Error, ItemId, LibraryId, MediaKind, Paginated, Result};
use mbl_db::Db;
use mbl_db::repo::items::{self, ItemDetail, ItemFilter, ItemSummary, ListQuery};
use mbl_db::repo::libraries::LibrariesRepo;
use serde::Serialize;

use crate::karaoke_made::Song;

const SEARCH_PER_KIND: usize = 10;
const HUB_SIZE: u32 = 20;

#[derive(Debug, Clone)]
pub struct ItemService {
    db: Db,
    /// Orders and selects rating sources for the title page.
    ratings: Option<crate::ratings::RatingsService>,
    plugins: Option<crate::plugin_admin::PluginAdminService>,
    usdb: Option<crate::usdb::UsdbService>,
    made: Option<crate::karaoke_made::KaraokeMadeService>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchGroup {
    pub kind: MediaKind,
    pub items: Vec<ItemSummary>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Hub {
    /// Stable identifier, e.g. `continueWatching` or `recentlyAdded.3`.
    pub key: String,
    pub title: String,
    pub library_id: Option<LibraryId>,
    pub items: Vec<ItemSummary>,
}

impl ItemService {
    pub fn new(db: Db) -> Self {
        Self { db, ratings: None, plugins: None, usdb: None, made: None }
    }

    pub fn with_ratings(mut self, ratings: crate::ratings::RatingsService) -> Self {
        self.ratings = Some(ratings);
        self
    }

    /// Lyrics plugins are asked too.
    pub fn with_plugin_admin(mut self, admin: crate::plugin_admin::PluginAdminService) -> Self {
        self.plugins = Some(admin);
        self
    }

    /// Karaoke files are fetched from USDB when an admin has turned that on.
    pub fn with_usdb(mut self, usdb: crate::usdb::UsdbService) -> Self {
        self.usdb = Some(usdb);
        self
    }

    /// Karaoke files MBL makes itself, for tracks without one.
    pub fn with_made(mut self, made: crate::karaoke_made::KaraokeMadeService) -> Self {
        self.made = Some(made);
        self
    }

    async fn look_on_usdb(&self, actor: &Actor, id: ItemId) {
        if let Some(usdb) = &self.usdb {
            usdb.look_for_track(actor, id).await;
        }
    }

    pub async fn list(
        &self,
        actor: &Actor,
        library: LibraryId,
        query: &ListQuery,
    ) -> Result<Paginated<ItemSummary>> {
        let filter = ItemFilter::for_user(actor);
        if !filter.allows(library)
            || LibrariesRepo::new(self.db.clone()).get(library).await?.is_none()
        {
            return Err(Error::NotFound);
        }
        items::list(&self.db, &filter, library, query).await
    }

    pub async fn get(&self, actor: &Actor, id: ItemId) -> Result<ItemDetail> {
        let mut detail = items::detail(&self.db, &ItemFilter::for_user(actor), id)
            .await?
            .ok_or(Error::NotFound)?;
        if let Some(ratings) = &self.ratings {
            detail.ratings = ratings.for_display(std::mem::take(&mut detail.ratings)).await?;
        }
        Ok(detail)
    }

    /// Sets or removes the viewer's own rating (1–10) of a title they can see.
    pub async fn rate(
        &self,
        actor: &Actor,
        id: ItemId,
        rating: Option<i64>,
    ) -> Result<Option<i64>> {
        if rating.is_some_and(|r| !(1..=10).contains(&r)) {
            return Err(Error::Validation("A rating is 1–10".into()));
        }
        let detail = items::detail(&self.db, &ItemFilter::for_user(actor), id)
            .await?
            .ok_or(Error::NotFound)?;
        if !matches!(
            detail.kind,
            MediaKind::Movie | MediaKind::Show | MediaKind::Season | MediaKind::Episode
        ) {
            return Err(Error::Validation(
                "Only films, shows, seasons and episodes are rated".into(),
            ));
        }
        items::set_my_rating(&self.db, actor.user_id, id, rating, mbl_core::time::now_ms()).await?;
        Ok(rating)
    }

    /// Synced or plain lyrics for a music track (`.lrc` sidecar, embedded tag, or optional
    /// cached online lookup from Karalyr/LRCLIB).
    pub async fn karaoke(
        &self,
        actor: &Actor,
        id: ItemId,
    ) -> Result<crate::ultrastar::KaraokeSong> {
        self.look_on_usdb(actor, id).await;
        let file = crate::lyrics::karaoke_for_item(&self.db, actor, id).await;
        let Some(made) = &self.made else { return file };
        match file {
            Ok(file) => {
                made.replaced(&Song::Item(id)).await?;
                Ok(file)
            }
            Err(Error::NotFound) => made.for_item(actor, id).await?.ok_or(Error::NotFound),
            Err(error) => Err(error),
        }
    }

    pub async fn lyrics(&self, actor: &Actor, id: ItemId) -> Result<crate::lyrics::LyricsResponse> {
        self.look_on_usdb(actor, id).await;
        let mut lyrics =
            crate::lyrics::lyrics_for_item(&self.db, self.plugins.as_ref(), actor, id).await?;
        if let Some(made) = &self.made
            && lyrics.source != crate::lyrics::LyricsSource::UltraStar
        {
            (lyrics.made_with_ai, lyrics.made_rejected) = made.state(&Song::Item(id)).await?;
        }
        Ok(lyrics)
    }

    /// Shifts the track's lyrics and karaoke notes by `offset_ms` (admins; 0 removes it).
    pub async fn set_lyrics_offset(
        &self,
        actor: &Actor,
        id: ItemId,
        offset_ms: i64,
    ) -> Result<i64> {
        crate::lyrics::set_offset(&self.db, actor, id, offset_ms).await
    }

    pub async fn lyrics_settings(&self, actor: &Actor) -> Result<crate::lyrics::LyricsSettings> {
        crate::lyrics::get_settings(&self.db, actor).await
    }

    pub async fn update_lyrics_settings(
        &self,
        actor: &Actor,
        update: crate::lyrics::UpdateLyricsSettings,
    ) -> Result<crate::lyrics::LyricsSettings> {
        crate::lyrics::update_settings(&self.db, actor, update).await
    }

    pub async fn clear_lyrics_cache(&self, actor: &Actor) -> Result<crate::lyrics::LyricsSettings> {
        crate::lyrics::clear_cache(&self.db, actor).await
    }

    pub async fn children(&self, actor: &Actor, id: ItemId) -> Result<Vec<ItemSummary>> {
        let filter = ItemFilter::for_user(actor);
        let parent = mbl_db::repo::media::library_of_item(&self.db, id).await?;
        if !parent.is_some_and(|lib| filter.allows(lib)) {
            return Err(Error::NotFound);
        }
        let rating = mbl_db::repo::access::get_item_content_rating(&self.db, id).await?;
        if !filter.allows_rating(rating.as_deref()) {
            return Err(Error::NotFound);
        }
        items::children(&self.db, &filter, id).await
    }

    /// Hits grouped by kind (first-seen order follows relevance), at most 10 per group.
    pub async fn search(&self, actor: &Actor, query: &str) -> Result<Vec<SearchGroup>> {
        if query.chars().count() > 200 {
            return Err(Error::Validation("query is too long".into()));
        }
        let hits =
            items::search(&self.db, &ItemFilter::for_user(actor), query, SEARCH_PER_KIND).await?;
        let mut groups: Vec<SearchGroup> = Vec::new();
        for hit in hits {
            match groups.iter_mut().find(|g| g.kind == hit.kind) {
                Some(g) => g.items.push(hit),
                None => groups.push(SearchGroup { kind: hit.kind, items: vec![hit] }),
            }
        }
        Ok(groups)
    }

    /// The episode to play from a show or season page: the one after the last finished
    /// episode (resumed when started), else a started one when none is finished, else the
    /// first. `None` when it has no playable episode.
    pub async fn next_episode(&self, actor: &Actor, id: ItemId) -> Result<Option<NextEpisode>> {
        let parent = self.get(actor, id).await?;
        let filter = ItemFilter::for_user(actor);
        let episodes = match parent.kind {
            MediaKind::Show | MediaKind::Season => {
                items::episodes_in_order(&self.db, &filter, id).await?
            }
            // An audiobook continues in the part after the last one listened to.
            MediaKind::Audiobook => items::audiobook_parts_in_order(&self.db, &filter, id).await?,
            _ => {
                return Err(Error::Validation(
                    "only shows, seasons and audiobooks have parts to continue".into(),
                ));
            }
        };
        Ok(pick_next_episode(&episodes).map(|episode| NextEpisode {
            start_ms: episode.view_offset_ms.max(0),
            episode: episode.clone(),
        }))
    }

    /// The episode after (`forward`) or before an episode in its show, in season and episode
    /// order, among the episodes `actor` can see. `None` for the last/first or a non-episode.
    pub async fn adjacent_episode(
        &self,
        actor: &Actor,
        episode: ItemId,
        forward: bool,
    ) -> Result<Option<ItemId>> {
        let detail = self.get(actor, episode).await?;
        if detail.kind != MediaKind::Episode {
            return Ok(None);
        }
        let Some(season) = detail.parent_id else {
            return Ok(None);
        };
        let show = self.get(actor, season).await?.parent_id.unwrap_or(season);
        let episodes =
            items::episodes_in_order(&self.db, &ItemFilter::for_user(actor), show).await?;
        let Some(at) = episodes.iter().position(|e| e.id == episode) else {
            return Ok(None);
        };
        let next = if forward {
            episodes.get(at + 1)
        } else {
            at.checked_sub(1).and_then(|i| episodes.get(i))
        };
        Ok(next.map(|e| e.id))
    }

    /// Titles in the accessible libraries credited to a person (actor, director…).
    pub async fn by_person(
        &self,
        actor: &Actor,
        name: &str,
        limit: usize,
    ) -> Result<Vec<items::PersonCredit>> {
        let name = name.trim();
        if name.chars().count() < 2 || name.chars().count() > 100 {
            return Err(Error::Validation("name must contain 2–100 characters".into()));
        }
        items::by_person(&self.db, &ItemFilter::for_user(actor), name, limit.clamp(1, 50)).await
    }

    /// Continue Watching, Up Next and Recently Added per accessible library; empty hubs are
    /// left out.
    pub async fn home(&self, actor: &Actor) -> Result<Vec<Hub>> {
        let filter = ItemFilter::for_user(actor);
        let mut hubs = vec![
            Hub {
                key: "continueWatching".into(),
                title: "Continue Watching".into(),
                library_id: None,
                items: items::continue_watching(&self.db, &filter, HUB_SIZE).await?,
            },
            Hub {
                key: "upNext".into(),
                title: "Up Next".into(),
                library_id: None,
                items: items::up_next(&self.db, &filter, HUB_SIZE).await?,
            },
        ];
        for lib in LibrariesRepo::new(self.db.clone()).list().await? {
            if !filter.allows(lib.id) {
                continue;
            }
            hubs.push(Hub {
                key: format!("recentlyAdded.{}", lib.id),
                title: format!("Recently added in {}", lib.name),
                library_id: Some(lib.id),
                items: items::recently_added(&self.db, &filter, lib.id, HUB_SIZE).await?,
            });
        }
        hubs.retain(|h| !h.items.is_empty());

        if let Ok(Some(prefs)) = mbl_db::repo::users::UsersRepo::new(self.db.clone())
            .get_preferences(actor.user_id)
            .await
        {
            if !prefs.hidden_hubs.is_empty() {
                hubs.retain(|h| !prefs.hidden_hubs.contains(&h.key));
            }
            if !prefs.home_layout.is_empty() {
                hubs.sort_by_key(|h| {
                    prefs.home_layout.iter().position(|k| k == &h.key).unwrap_or(usize::MAX)
                });
            }
        }

        Ok(hubs)
    }
}

/// The episode to play from a show or season page, with where to start.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NextEpisode {
    pub episode: ItemSummary,
    /// Saved position to resume from, 0 to start from the beginning.
    pub start_ms: i64,
}

/// Picks from episodes in watching order (see [`ItemService::next_episode`]).
fn pick_next_episode(episodes: &[ItemSummary]) -> Option<&ItemSummary> {
    let after_last_watched = episodes.iter().rposition(|e| e.view_count > 0).map_or(0, |at| at + 1);
    if after_last_watched == 0 {
        // Nothing finished: a started episode wins over the first.
        if let Some(started) = episodes.iter().find(|e| e.view_offset_ms > 0) {
            return Some(started);
        }
    }
    // Everything watched starts over.
    episodes.get(after_last_watched).or_else(|| episodes.first())
}

#[cfg(test)]
mod next_episode_tests {
    use super::*;

    fn episode(id: i64, view_count: i64, view_offset_ms: i64) -> ItemSummary {
        ItemSummary {
            id: ItemId(id),
            library_id: LibraryId(1),
            kind: MediaKind::Episode,
            parent_id: None,
            title: format!("E{id}"),
            year: None,
            idx: Some(id),
            parent_idx: Some(1),
            rating: None,
            duration_ms: None,
            added_at: 0,
            poster_id: None,
            poster_hash: None,
            poster_blurhash: None,
            backdrop_id: None,
            view_offset_ms,
            view_count,
            my_rating: None,
            thumb_id: None,
            summary: None,
            air_date: None,
            imdb_rating: None,
        }
    }

    fn picked(episodes: &[ItemSummary]) -> Option<i64> {
        pick_next_episode(episodes).map(|e| e.id.0)
    }

    #[test]
    fn the_next_episode_follows_what_was_watched() {
        // Nothing watched: the first.
        assert_eq!(picked(&[episode(1, 0, 0), episode(2, 0, 0)]), Some(1));
        // Finished 1 and 2: the third.
        assert_eq!(picked(&[episode(1, 1, 0), episode(2, 1, 0), episode(3, 0, 0)]), Some(3));
        // Halfway through the one after the last finished: resume it.
        assert_eq!(picked(&[episode(1, 1, 0), episode(2, 0, 90_000)]), Some(2));
        // Nothing finished but episode 3 started: episode 3.
        assert_eq!(picked(&[episode(1, 0, 0), episode(2, 0, 0), episode(3, 0, 5_000)]), Some(3));
        // An old rewatch in progress earlier does not pull playback back.
        assert_eq!(picked(&[episode(1, 0, 5_000), episode(2, 1, 0), episode(3, 0, 0)]), Some(3));
        // Everything watched: start over.
        assert_eq!(picked(&[episode(1, 1, 0), episode(2, 1, 0)]), Some(1));
        assert_eq!(picked(&[]), None);
    }
}
