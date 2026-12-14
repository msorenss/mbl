//! MBL's collections (Jellyfin's `BoxSet`) and playlists for Jellyfin clients, with a
//! virtual "Collections" and "Playlists" view each when the user has any.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::{CollectionId, Error, ItemId, MediaKind, PlaylistId};
use mbl_db::repo::collections::CollectionRow;
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::jellyfin as repo;
use mbl_db::repo::playlists::PlaylistRow;
use mbl_service::collections::{CreateCollectionRequest, CreatePlaylistRequest};
use serde_json::{Value, json};

use super::auth::JfUser;
use super::dto;
use super::ids::{IdKind, decode, encode, expect};
use super::{Params, field};
use crate::{ApiError, AppState};

pub const COLLECTIONS_VIEW: i64 = 1;
pub const PLAYLISTS_VIEW: i64 = 2;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/playlists", post(create_playlist))
        .route("/playlists/{id}", get(playlist))
        .route(
            "/playlists/{id}/items",
            get(playlist_items).post(add_to_playlist).delete(remove_from_playlist),
        )
        .route("/collections", post(create_collection))
        .route("/collections/{id}/items", post(add_to_collection).delete(remove_from_collection))
}

fn empty_user_data(id: &str) -> Value {
    json!({
        "PlaybackPositionTicks": 0,
        "PlayCount": 0,
        "IsFavorite": false,
        "Played": false,
        "Key": id,
        "ItemId": id
    })
}

pub fn view(server_id: &str, which: i64) -> Value {
    let id = encode(IdKind::View, which);
    let (name, kind) = if which == COLLECTIONS_VIEW {
        ("Collections", "boxsets")
    } else {
        ("Playlists", "playlists")
    };
    json!({
        "Name": name,
        "ServerId": server_id,
        "Id": id,
        "Etag": id,
        "Type": "CollectionFolder",
        "IsFolder": true,
        "CollectionType": kind,
        "MediaType": "Unknown",
        "LocationType": "Virtual",
        "ImageTags": {},
        "BackdropImageTags": [],
        "ImageBlurHashes": {},
        "UserData": empty_user_data(&id),
        "ChildCount": 0,
        "PrimaryImageAspectRatio": 16.0 / 9.0
    })
}

/// The virtual views this user has: collections and playlists, when there are any.
pub async fn views(state: &AppState, auth: &JfUser) -> Result<Vec<Value>, ApiError> {
    let mut out = Vec::new();
    if !state.services.collections.list_collections(&auth.actor).await?.is_empty() {
        out.push(view(&state.info.server_id, COLLECTIONS_VIEW));
    }
    if !state.services.playlists.list_playlists(&auth.actor).await?.is_empty() {
        out.push(view(&state.info.server_id, PLAYLISTS_VIEW));
    }
    Ok(out)
}

fn collection_dto(server_id: &str, c: &CollectionRow) -> Value {
    let id = encode(IdKind::Collection, c.id.0);
    let mut v = json!({
        "Name": c.name,
        "SortName": c.name,
        "ServerId": server_id,
        "Id": id,
        "Etag": format!("c{}-{}", c.id.0, c.updated_at),
        "Type": "BoxSet",
        "IsFolder": true,
        "MediaType": "Unknown",
        "LocationType": "FileSystem",
        "DateCreated": dto::iso_from_ms(c.created_at),
        "ChildCount": c.item_count,
        "RecursiveItemCount": c.item_count,
        "ImageTags": {},
        "BackdropImageTags": [],
        "ImageBlurHashes": {},
        "UserData": empty_user_data(&id),
        "ParentId": encode(IdKind::View, COLLECTIONS_VIEW),
        "Genres": [],
        "Tags": [],
        "People": [],
        "Studios": [],
        "ProviderIds": {},
        "PrimaryImageAspectRatio": 2.0 / 3.0,
    });
    if let Some(o) = &c.overview {
        v["Overview"] = json!(o);
    }
    if let Some(p) = c.poster_id {
        v["ImageTags"] = json!({ "Primary": format!("a{}", p.0) });
    }
    if let Some(b) = c.backdrop_id {
        v["BackdropImageTags"] = json!([format!("a{}", b.0)]);
    }
    v
}

fn playlist_dto(server_id: &str, p: &PlaylistRow, media_type: &str, count: usize) -> Value {
    let id = encode(IdKind::Playlist, p.id.0);
    json!({
        "Name": p.name,
        "SortName": p.name,
        "ServerId": server_id,
        "Id": id,
        "Etag": format!("p{}-{}", p.id.0, p.updated_at),
        "Type": "Playlist",
        "IsFolder": true,
        "MediaType": media_type,
        "LocationType": "FileSystem",
        "DateCreated": dto::iso_from_ms(p.created_at),
        "ChildCount": count,
        "RecursiveItemCount": count,
        "ImageTags": {},
        "BackdropImageTags": [],
        "ImageBlurHashes": {},
        "UserData": empty_user_data(&id),
        "ParentId": encode(IdKind::View, PLAYLISTS_VIEW),
        "Genres": [],
        "Tags": [],
        "People": [],
        "Studios": [],
        "ProviderIds": {},
        "PrimaryImageAspectRatio": 1.0,
    })
}

/// The playlist's media type from its first title: `Audio` for music, else `Video`.
async fn playlist_media_type(state: &AppState, auth: &JfUser, ids: &[ItemId]) -> &'static str {
    let filter = ItemFilter::for_user(&auth.actor);
    match ids.first() {
        Some(first) => match repo::by_ids(&state.db, &filter, &[*first]).await {
            Ok(rows) if rows.first().is_some_and(|r| r.kind == MediaKind::Track) => "Audio",
            _ => "Video",
        },
        None => "Audio",
    }
}

pub async fn collections(state: &AppState, auth: &JfUser) -> Result<Vec<Value>, ApiError> {
    let rows = state.services.collections.list_collections(&auth.actor).await?;
    let mut out = Vec::new();
    for c in &rows {
        // The count the user sees: what the collection holds that they may watch.
        let mut c = c.clone();
        c.item_count =
            i64::try_from(state.services.collections.get_items(&auth.actor, c.id).await?.len())
                .unwrap_or(0);
        out.push(collection_dto(&state.info.server_id, &c));
    }
    Ok(out)
}

pub async fn playlists(state: &AppState, auth: &JfUser) -> Result<Vec<Value>, ApiError> {
    let rows = state.services.playlists.list_playlists(&auth.actor).await?;
    let mut out = Vec::new();
    for p in &rows {
        let ids = state.services.playlists.get_items(&auth.actor, p.id).await?;
        let media = playlist_media_type(state, auth, &ids).await;
        out.push(playlist_dto(&state.info.server_id, p, media, ids.len()));
    }
    Ok(out)
}

/// `/Items/{id}` for a view, collection or playlist; `None` for other ids.
pub async fn detail(state: &AppState, auth: &JfUser, id: &str) -> Result<Option<Value>, ApiError> {
    Ok(match decode(id) {
        Some((IdKind::View, which)) if which == COLLECTIONS_VIEW || which == PLAYLISTS_VIEW => {
            Some(view(&state.info.server_id, which))
        }
        Some((IdKind::Collection, c)) => {
            let row = state
                .services
                .collections
                .get_collection(&auth.actor, CollectionId(c))
                .await?
                .ok_or(Error::NotFound)?;
            Some(collection_dto(&state.info.server_id, &row))
        }
        Some((IdKind::Playlist, p)) => {
            let row = state
                .services
                .playlists
                .get_playlist(&auth.actor, PlaylistId(p))
                .await?
                .ok_or(Error::NotFound)?;
            let ids = state.services.playlists.get_items(&auth.actor, row.id).await?;
            let media = playlist_media_type(state, auth, &ids).await;
            Some(playlist_dto(&state.info.server_id, &row, media, ids.len()))
        }
        _ => None,
    })
}

/// The children of a view, collection or playlist as a Jellyfin result page; `None` for
/// other parents.
pub async fn children(
    state: &AppState,
    auth: &JfUser,
    parent: &str,
    params: &Params,
) -> Result<Option<Value>, ApiError> {
    let start = params.int("startindex").and_then(|s| usize::try_from(s).ok()).unwrap_or(0);
    let limit = params.int("limit").and_then(|l| usize::try_from(l).ok()).unwrap_or(usize::MAX);
    let page = |all: Vec<Value>| {
        let total = i64::try_from(all.len()).unwrap_or(0);
        let items = all.into_iter().skip(start).take(limit).collect();
        dto::result(items, total, u32::try_from(start).unwrap_or(0))
    };
    Ok(match decode(parent) {
        Some((IdKind::View, COLLECTIONS_VIEW)) => Some(page(collections(state, auth).await?)),
        Some((IdKind::View, PLAYLISTS_VIEW)) => Some(page(playlists(state, auth).await?)),
        Some((IdKind::Collection, c)) => {
            let ids = state.services.collections.get_items(&auth.actor, CollectionId(c)).await?;
            Some(page(titles(state, auth, &ids, None).await?))
        }
        Some((IdKind::Playlist, p)) => {
            let ids = state.services.playlists.get_items(&auth.actor, PlaylistId(p)).await?;
            Some(page(titles(state, auth, &ids, Some(p)).await?))
        }
        _ => None,
    })
}

/// Titles in list order. Playlist entries carry `PlaylistItemId` (the title's id: MBL
/// removes a title from a playlist by title).
async fn titles(
    state: &AppState,
    auth: &JfUser,
    ids: &[ItemId],
    playlist: Option<i64>,
) -> Result<Vec<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let rows = repo::by_ids(&state.db, &filter, ids).await?;
    Ok(rows
        .iter()
        .map(|r| {
            let mut v = dto::item(&state.info.server_id, r);
            if playlist.is_some() {
                v["PlaylistItemId"] = json!(encode(IdKind::Item, r.id));
            }
            v
        })
        .collect())
}

fn item_ids(params: &Params, key: &str) -> Vec<ItemId> {
    params
        .list(key)
        .iter()
        .filter_map(|id| match decode(id) {
            Some((IdKind::Item, i)) => Some(ItemId(i)),
            _ => None,
        })
        .collect()
}

// --- Playlists ---

async fn playlist(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let p = expect(&id, IdKind::Playlist)?;
    let row = state
        .services
        .playlists
        .get_playlist(&auth.actor, PlaylistId(p))
        .await?
        .ok_or(Error::NotFound)?;
    let ids = state.services.playlists.get_items(&auth.actor, row.id).await?;
    let media = playlist_media_type(&state, &auth, &ids).await;
    Ok(Json(json!({
        "OpenAccess": row.is_public,
        "Shares": [],
        "ItemIds": ids.iter().map(|i| encode(IdKind::Item, i.0)).collect::<Vec<_>>(),
        "Name": row.name,
        "MediaType": media,
    })))
}

async fn playlist_items(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    expect(&id, IdKind::Playlist)?;
    let page = children(&state, &auth, &id, &params).await?.ok_or(Error::NotFound)?;
    Ok(Json(page))
}

async fn create_playlist(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    let body = body.map(|Json(v)| v).unwrap_or(Value::Null);
    let name = field(&body, "Name")
        .and_then(Value::as_str)
        .or_else(|| params.get("name"))
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| Error::Validation("a playlist needs a name".into()))?
        .to_owned();
    let mut ids: Vec<ItemId> = field(&body, "Ids")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter_map(|i| match decode(i) {
                    Some((IdKind::Item, i)) => Some(ItemId(i)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    ids.extend(item_ids(&params, "ids"));
    let row = state
        .services
        .playlists
        .create_playlist(
            &auth.actor,
            CreatePlaylistRequest {
                name,
                is_public: field(&body, "IsPublic").and_then(Value::as_bool),
                is_smart: None,
                smart_filter: None,
            },
        )
        .await?;
    for id in ids {
        state.services.playlists.add_item(&auth.actor, row.id, id).await?;
    }
    Ok(Json(json!({ "Id": encode(IdKind::Playlist, row.id.0) })))
}

async fn add_to_playlist(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<StatusCode, ApiError> {
    let p = PlaylistId(expect(&id, IdKind::Playlist)?);
    for item in item_ids(&params, "ids") {
        state.services.playlists.add_item(&auth.actor, p, item).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_from_playlist(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<StatusCode, ApiError> {
    let p = PlaylistId(expect(&id, IdKind::Playlist)?);
    for item in item_ids(&params, "entryids") {
        state.services.playlists.remove_item(&auth.actor, p, item).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

// --- Collections (changes need an administrator, as in MBL) ---

async fn create_collection(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let name = params
        .get("name")
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .ok_or_else(|| Error::Validation("a collection needs a name".into()))?
        .to_owned();
    let row = state
        .services
        .collections
        .create_collection(
            &auth.actor,
            CreateCollectionRequest { name, overview: None, is_smart: None, smart_filter: None },
        )
        .await?;
    for id in item_ids(&params, "ids") {
        state.services.collections.add_item(&auth.actor, row.id, id).await?;
    }
    Ok(Json(json!({ "Id": encode(IdKind::Collection, row.id.0) })))
}

async fn add_to_collection(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<StatusCode, ApiError> {
    let c = CollectionId(expect(&id, IdKind::Collection)?);
    for item in item_ids(&params, "ids") {
        state.services.collections.add_item(&auth.actor, c, item).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_from_collection(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<StatusCode, ApiError> {
    let c = CollectionId(expect(&id, IdKind::Collection)?);
    for item in item_ids(&params, "ids") {
        state.services.collections.remove_item(&auth.actor, c, item).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}
