//! Collections and Playlists service layer (M7.6).

use mbl_core::{Actor, CollectionId, Error, ItemId, PlaylistId, Result};
use mbl_db::Db;
use mbl_db::repo::items::{ItemFilter, visible_ids};
use mbl_db::repo::{collections, playlists};

pub use mbl_db::repo::collections::CollectionRow;
pub use mbl_db::repo::playlists::PlaylistRow;
pub use mbl_db::repo::smart::{SmartRules, SmartSort, WatchedRule};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateCollectionRequest {
    pub name: String,
    pub overview: Option<String>,
    pub is_smart: Option<bool>,
    pub smart_filter: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCollectionRequest {
    pub name: String,
    pub overview: Option<String>,
    /// New rules for a smart collection (JSON of [`SmartRules`]); leave out to keep them.
    #[serde(default)]
    pub smart_filter: Option<String>,
}

/// A new order for the items of a collection or playlist, as the caller sees them.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReorderItemsRequest {
    /// Every item the caller sees, once per time it is in the list, in the new order.
    pub item_ids: Vec<ItemId>,
}

/// The rows (`key`, item) in their new order. Rows of items the caller may see take the
/// requested order in the places those rows had; rows the caller cannot see (another library or
/// a higher age rating) stay where they are, so nobody moves what they cannot see. The request
/// must name exactly the visible rows' items, with repeats as often as in the list.
fn reorder_slots<K: Copy>(
    rows: &[(K, ItemId)],
    visible: &std::collections::HashSet<ItemId>,
    requested: &[ItemId],
) -> Result<Vec<K>> {
    use std::collections::{HashMap, VecDeque};
    let mut free: HashMap<ItemId, VecDeque<K>> = HashMap::new();
    let mut slots = Vec::new();
    for (index, (key, item)) in rows.iter().enumerate() {
        if visible.contains(item) {
            free.entry(*item).or_default().push_back(*key);
            slots.push(index);
        }
    }
    let mismatch =
        || Error::Validation("The new order must list exactly the items in the list".into());
    if requested.len() != slots.len() {
        return Err(mismatch());
    }
    let mut order: Vec<K> = rows.iter().map(|(key, _)| *key).collect();
    for (slot, item) in slots.into_iter().zip(requested) {
        order[slot] = free.get_mut(item).and_then(VecDeque::pop_front).ok_or_else(mismatch)?;
    }
    Ok(order)
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatePlaylistRequest {
    pub name: String,
    pub is_public: Option<bool>,
    pub is_smart: Option<bool>,
    pub smart_filter: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlaylistRequest {
    pub name: String,
    pub is_public: bool,
    /// New rules for a smart playlist (JSON of [`SmartRules`]); leave out to keep them.
    #[serde(default)]
    pub smart_filter: Option<String>,
}

/// Checked rules as stored JSON, or `None` for an ordinary list.
fn smart_json(is_smart: bool, filter: Option<&str>) -> Result<Option<String>> {
    if !is_smart {
        return Ok(None);
    }
    let rules = SmartRules::parse(filter.unwrap_or("{}"))?;
    Ok(Some(rules.to_json()))
}

/// The titles of a list: its rules for a smart list (for this viewer), otherwise its items.
async fn list_items(
    db: &Db,
    actor: &Actor,
    smart: Option<&str>,
    stored: Vec<ItemId>,
) -> Result<Vec<ItemId>> {
    match smart {
        Some(json) => {
            let rules = SmartRules::parse(json).unwrap_or_default();
            mbl_db::repo::smart::smart_ids(db, &ItemFilter::for_user(actor), &rules).await
        }
        None => visible_ids(db, actor, &stored).await,
    }
}

fn not_for_smart() -> Error {
    Error::Validation("A smart list fills itself; change its rules instead".into())
}

#[derive(Debug, Clone)]
pub struct CollectionService {
    db: Arc<Db>,
}

impl CollectionService {
    pub fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    pub async fn create_collection(
        &self,
        actor: &Actor,
        req: CreateCollectionRequest,
    ) -> Result<CollectionRow> {
        actor.require_admin()?;
        let is_smart = req.is_smart.unwrap_or(false);
        let filter = smart_json(is_smart, req.smart_filter.as_deref())?;
        let id = collections::create_collection(
            &self.db,
            &req.name,
            req.overview.as_deref(),
            is_smart,
            filter.as_deref(),
        )
        .await?;

        self.get_collection(actor, id).await?.ok_or(Error::NotFound)
    }

    pub async fn get_collection(
        &self,
        actor: &Actor,
        id: CollectionId,
    ) -> Result<Option<CollectionRow>> {
        let mut row = collections::get_collection(&self.db, id).await?;
        if let Some(ref mut collection) = row {
            collection.item_count = self.get_items(actor, id).await?.len() as i64;
        }
        Ok(row)
    }

    pub async fn list_collections(&self, actor: &Actor) -> Result<Vec<CollectionRow>> {
        let mut rows = collections::list_collections(&self.db).await?;
        for row in &mut rows {
            row.item_count = self.get_items(actor, row.id).await?.len() as i64;
        }
        Ok(rows)
    }

    pub async fn update_collection(
        &self,
        actor: &Actor,
        id: CollectionId,
        req: UpdateCollectionRequest,
    ) -> Result<()> {
        actor.require_admin()?;
        let current = collections::get_collection(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !collections::update_collection(&self.db, id, &req.name, req.overview.as_deref()).await?
        {
            return Err(Error::NotFound);
        }
        if let Some(filter) = req.smart_filter.as_deref() {
            if !current.is_smart {
                return Err(Error::Validation("This collection is not a smart collection".into()));
            }
            let json = smart_json(true, Some(filter))?;
            collections::set_collection_smart_filter(&self.db, id, json.as_deref()).await?;
        }
        Ok(())
    }

    pub async fn delete_collection(&self, actor: &Actor, id: CollectionId) -> Result<()> {
        actor.require_admin()?;
        if !collections::delete_collection(&self.db, id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn add_item(&self, actor: &Actor, id: CollectionId, item_id: ItemId) -> Result<()> {
        actor.require_admin()?;
        if collections::get_collection(&self.db, id).await?.ok_or(Error::NotFound)?.is_smart {
            return Err(not_for_smart());
        }
        require_visible_item(&self.db, actor, item_id).await?;
        collections::add_item_to_collection(&self.db, id, item_id).await
    }

    pub async fn remove_item(
        &self,
        actor: &Actor,
        id: CollectionId,
        item_id: ItemId,
    ) -> Result<()> {
        actor.require_admin()?;
        if !collections::remove_item_from_collection(&self.db, id, item_id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// Put the collection's items in a new order (admins).
    pub async fn reorder(
        &self,
        actor: &Actor,
        id: CollectionId,
        req: ReorderItemsRequest,
    ) -> Result<()> {
        actor.require_admin()?;
        if collections::get_collection(&self.db, id).await?.ok_or(Error::NotFound)?.is_smart {
            return Err(not_for_smart());
        }
        let ids = collections::get_collection_item_ids(&self.db, id).await?;
        let visible = visible_ids(&self.db, actor, &ids).await?.into_iter().collect();
        let rows: Vec<(ItemId, ItemId)> = ids.iter().map(|i| (*i, *i)).collect();
        let order = reorder_slots(&rows, &visible, &req.item_ids)?;
        collections::set_collection_order(&self.db, id, &order).await
    }

    pub async fn get_items(&self, actor: &Actor, id: CollectionId) -> Result<Vec<ItemId>> {
        let row = collections::get_collection(&self.db, id).await?.ok_or(Error::NotFound)?;
        let smart = row.is_smart.then(|| row.smart_filter.clone().unwrap_or_default());
        let stored = if smart.is_some() {
            Vec::new()
        } else {
            collections::get_collection_item_ids(&self.db, id).await?
        };
        list_items(&self.db, actor, smart.as_deref(), stored).await
    }
}

#[derive(Debug, Clone)]
pub struct PlaylistService {
    db: Arc<Db>,
}

impl PlaylistService {
    pub fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    pub async fn create_playlist(
        &self,
        actor: &Actor,
        req: CreatePlaylistRequest,
    ) -> Result<PlaylistRow> {
        let user_id = actor.user_id;
        let is_smart = req.is_smart.unwrap_or(false);
        let filter = smart_json(is_smart, req.smart_filter.as_deref())?;
        let id = playlists::create_playlist(
            &self.db,
            user_id,
            &req.name,
            req.is_public.unwrap_or(false),
            is_smart,
            filter.as_deref(),
        )
        .await?;

        self.get_playlist(actor, id).await?.ok_or(Error::NotFound)
    }

    pub async fn get_playlist(&self, actor: &Actor, id: PlaylistId) -> Result<Option<PlaylistRow>> {
        let mut row = playlists::get_playlist(&self.db, id).await?;
        if let Some(ref pl) = row
            && !pl.is_public
            && !actor.is_admin
            && actor.user_id != pl.user_id
        {
            return Err(Error::Forbidden);
        }
        if let Some(ref mut playlist) = row {
            playlist.item_count = self.get_items(actor, id).await?.len() as i64;
        }
        Ok(row)
    }

    pub async fn list_playlists(&self, actor: &Actor) -> Result<Vec<PlaylistRow>> {
        let mut rows = playlists::list_playlists_for_user(&self.db, actor.user_id).await?;
        for row in &mut rows {
            row.item_count = self.get_items(actor, row.id).await?.len() as i64;
        }
        Ok(rows)
    }

    pub async fn update_playlist(
        &self,
        actor: &Actor,
        id: PlaylistId,
        req: UpdatePlaylistRequest,
    ) -> Result<()> {
        let pl = playlists::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }

        if !playlists::update_playlist(&self.db, id, &req.name, req.is_public).await? {
            return Err(Error::NotFound);
        }
        if let Some(filter) = req.smart_filter.as_deref() {
            if !pl.is_smart {
                return Err(Error::Validation("This playlist is not a smart playlist".into()));
            }
            let json = smart_json(true, Some(filter))?;
            playlists::set_playlist_smart_filter(&self.db, id, json.as_deref()).await?;
        }
        Ok(())
    }

    pub async fn delete_playlist(&self, actor: &Actor, id: PlaylistId) -> Result<()> {
        let pl = playlists::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }

        if !playlists::delete_playlist(&self.db, id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn add_item(&self, actor: &Actor, id: PlaylistId, item_id: ItemId) -> Result<()> {
        let pl = playlists::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        if pl.is_smart {
            return Err(not_for_smart());
        }
        require_visible_item(&self.db, actor, item_id).await?;
        playlists::add_item_to_playlist(&self.db, id, item_id).await
    }

    /// A new private playlist with these items, in order; items the caller may not open are
    /// left out.
    pub async fn create_with_items(
        &self,
        actor: &Actor,
        name: &str,
        items: &[ItemId],
    ) -> Result<PlaylistRow> {
        let visible: std::collections::HashSet<ItemId> =
            visible_ids(&self.db, actor, items).await?.into_iter().collect();
        let items: Vec<ItemId> = items.iter().copied().filter(|i| visible.contains(i)).collect();
        let id =
            playlists::create_playlist(&self.db, actor.user_id, name, false, false, None).await?;
        playlists::add_items_to_playlist(&self.db, id, &items).await?;
        self.get_playlist(actor, id).await?.ok_or(Error::NotFound)
    }

    pub async fn remove_item(&self, actor: &Actor, id: PlaylistId, item_id: ItemId) -> Result<()> {
        let pl = playlists::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        if !playlists::remove_item_from_playlist(&self.db, id, item_id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// Put the playlist's items in a new order (its owner or an admin).
    pub async fn reorder(
        &self,
        actor: &Actor,
        id: PlaylistId,
        req: ReorderItemsRequest,
    ) -> Result<()> {
        let pl = playlists::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        if pl.is_smart {
            return Err(not_for_smart());
        }
        let rows = playlists::playlist_rows(&self.db, id).await?;
        let ids: Vec<ItemId> = rows.iter().map(|(_, item)| *item).collect();
        let visible = visible_ids(&self.db, actor, &ids).await?.into_iter().collect();
        let order = reorder_slots(&rows, &visible, &req.item_ids)?;
        playlists::set_playlist_order(&self.db, id, &order).await
    }

    pub async fn get_items(&self, actor: &Actor, id: PlaylistId) -> Result<Vec<ItemId>> {
        let pl = playlists::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !pl.is_public && !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        let smart = pl.is_smart.then(|| pl.smart_filter.clone().unwrap_or_default());
        let stored = if smart.is_some() {
            Vec::new()
        } else {
            playlists::get_playlist_item_ids(&self.db, id).await?
        };
        list_items(&self.db, actor, smart.as_deref(), stored).await
    }
}

async fn require_visible_item(db: &Db, actor: &Actor, id: ItemId) -> Result<()> {
    if visible_ids(db, actor, &[id]).await?.is_empty() {
        return Err(Error::NotFound);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn ids(list: &[i64]) -> Vec<ItemId> {
        list.iter().map(|i| ItemId(*i)).collect()
    }

    #[test]
    fn visible_items_move_and_hidden_ones_stay() {
        // Rows 10..14 hold items 1, 2, 9 (hidden), 3, 1 (a repeat).
        let rows: Vec<(i64, ItemId)> = vec![
            (10, ItemId(1)),
            (11, ItemId(2)),
            (12, ItemId(9)),
            (13, ItemId(3)),
            (14, ItemId(1)),
        ];
        let visible: HashSet<ItemId> = ids(&[1, 2, 3]).into_iter().collect();
        let order = reorder_slots(&rows, &visible, &ids(&[3, 1, 2, 1])).unwrap();
        assert_eq!(order, vec![13, 10, 12, 11, 14]);
    }

    #[test]
    fn the_order_must_name_exactly_the_visible_items() {
        let rows: Vec<(i64, ItemId)> = vec![(1, ItemId(1)), (2, ItemId(2)), (3, ItemId(9))];
        let visible: HashSet<ItemId> = ids(&[1, 2]).into_iter().collect();
        assert!(reorder_slots(&rows, &visible, &ids(&[2])).is_err());
        assert!(reorder_slots(&rows, &visible, &ids(&[2, 2])).is_err());
        // A hidden item cannot be named, even in the right count.
        assert!(reorder_slots(&rows, &visible, &ids(&[9, 1])).is_err());
        assert!(reorder_slots(&rows, &visible, &ids(&[2, 1, 9])).is_err());
    }
}
