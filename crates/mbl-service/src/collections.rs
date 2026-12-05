//! Collections and Playlists service layer (M7.6).

use mbl_core::{Actor, CollectionId, Error, ItemId, PlaylistId, Result};
use mbl_db::Db;
pub use mbl_db::repo::m7::{CollectionRow, PlaylistRow};
use mbl_db::repo::{items::visible_ids, m7};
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
        let id = m7::create_collection(
            &self.db,
            &req.name,
            req.overview.as_deref(),
            req.is_smart.unwrap_or(false),
            req.smart_filter.as_deref(),
        )
        .await?;

        m7::get_collection(&self.db, id).await?.ok_or(Error::NotFound)
    }

    pub async fn get_collection(
        &self,
        actor: &Actor,
        id: CollectionId,
    ) -> Result<Option<CollectionRow>> {
        let mut row = m7::get_collection(&self.db, id).await?;
        if let Some(ref mut collection) = row {
            collection.item_count = self.get_items(actor, id).await?.len() as i64;
        }
        Ok(row)
    }

    pub async fn list_collections(&self, actor: &Actor) -> Result<Vec<CollectionRow>> {
        let mut rows = m7::list_collections(&self.db).await?;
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
        if !m7::update_collection(&self.db, id, &req.name, req.overview.as_deref()).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn delete_collection(&self, actor: &Actor, id: CollectionId) -> Result<()> {
        actor.require_admin()?;
        if !m7::delete_collection(&self.db, id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn add_item(&self, actor: &Actor, id: CollectionId, item_id: ItemId) -> Result<()> {
        actor.require_admin()?;
        m7::get_collection(&self.db, id).await?.ok_or(Error::NotFound)?;
        require_visible_item(&self.db, actor, item_id).await?;
        m7::add_item_to_collection(&self.db, id, item_id).await
    }

    pub async fn remove_item(
        &self,
        actor: &Actor,
        id: CollectionId,
        item_id: ItemId,
    ) -> Result<()> {
        actor.require_admin()?;
        if !m7::remove_item_from_collection(&self.db, id, item_id).await? {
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
        m7::get_collection(&self.db, id).await?.ok_or(Error::NotFound)?;
        let ids = m7::get_collection_item_ids(&self.db, id).await?;
        let visible = visible_ids(&self.db, actor, &ids).await?.into_iter().collect();
        let rows: Vec<(ItemId, ItemId)> = ids.iter().map(|i| (*i, *i)).collect();
        let order = reorder_slots(&rows, &visible, &req.item_ids)?;
        m7::set_collection_order(&self.db, id, &order).await
    }

    pub async fn get_items(&self, actor: &Actor, id: CollectionId) -> Result<Vec<ItemId>> {
        m7::get_collection(&self.db, id).await?.ok_or(Error::NotFound)?;
        let ids = m7::get_collection_item_ids(&self.db, id).await?;
        visible_ids(&self.db, actor, &ids).await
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
        let id = m7::create_playlist(
            &self.db,
            user_id,
            &req.name,
            req.is_public.unwrap_or(false),
            req.is_smart.unwrap_or(false),
            req.smart_filter.as_deref(),
        )
        .await?;

        m7::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)
    }

    pub async fn get_playlist(&self, actor: &Actor, id: PlaylistId) -> Result<Option<PlaylistRow>> {
        let mut row = m7::get_playlist(&self.db, id).await?;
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
        let mut rows = m7::list_playlists_for_user(&self.db, actor.user_id).await?;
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
        let pl = m7::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }

        if !m7::update_playlist(&self.db, id, &req.name, req.is_public).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn delete_playlist(&self, actor: &Actor, id: PlaylistId) -> Result<()> {
        let pl = m7::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }

        if !m7::delete_playlist(&self.db, id).await? {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    pub async fn add_item(&self, actor: &Actor, id: PlaylistId, item_id: ItemId) -> Result<()> {
        let pl = m7::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        require_visible_item(&self.db, actor, item_id).await?;
        m7::add_item_to_playlist(&self.db, id, item_id).await
    }

    pub async fn remove_item(&self, actor: &Actor, id: PlaylistId, item_id: ItemId) -> Result<()> {
        let pl = m7::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        if !m7::remove_item_from_playlist(&self.db, id, item_id).await? {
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
        let pl = m7::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        let rows = m7::playlist_rows(&self.db, id).await?;
        let ids: Vec<ItemId> = rows.iter().map(|(_, item)| *item).collect();
        let visible = visible_ids(&self.db, actor, &ids).await?.into_iter().collect();
        let order = reorder_slots(&rows, &visible, &req.item_ids)?;
        m7::set_playlist_order(&self.db, id, &order).await
    }

    pub async fn get_items(&self, actor: &Actor, id: PlaylistId) -> Result<Vec<ItemId>> {
        let pl = m7::get_playlist(&self.db, id).await?.ok_or(Error::NotFound)?;
        if !pl.is_public && !actor.is_admin && actor.user_id != pl.user_id {
            return Err(Error::Forbidden);
        }
        let ids = m7::get_playlist_item_ids(&self.db, id).await?;
        visible_ids(&self.db, actor, &ids).await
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
