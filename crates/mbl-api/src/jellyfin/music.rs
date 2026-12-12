//! Music for Jellyfin clients: artists, lyrics and instant mixes. Albums and tracks are
//! ordinary items (`/Items?ParentId=…`, `/Audio/{id}/universal`).

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::{Error, ItemId, MediaKind};
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::jellyfin::{self as repo, JfQuery, JfSort, Scope};
use serde_json::{Value, json};

use super::Params;
use super::auth::JfUser;
use super::dto;
use super::ids::{IdKind, expect, ticks};
use crate::{ApiError, AppState};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/artists", get(artists))
        .route("/artists/albumartists", get(artists))
        .route("/artists/{name}", get(artist_by_name))
        .route("/audio/{id}/lyrics", get(lyrics))
        .route("/items/{id}/instantmix", get(instant_mix))
        .route("/songs/{id}/instantmix", get(instant_mix))
        .route("/albums/{id}/instantmix", get(instant_mix))
        .route("/artists/{id}/instantmix", get(instant_mix))
        .route("/playlists/{id}/instantmix", get(instant_mix))
}

async fn artists(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let mut q = super::items::query_of(&state, &params).await?;
    q.kinds = vec![MediaKind::Artist];
    q.exclude_kinds.clear();
    q.recursive = true;
    let filter = ItemFilter::for_user(&auth.actor);
    let (rows, total) = repo::query(&state.db, &filter, &q).await?;
    let items = rows.iter().map(|r| dto::item(&state.info.server_id, r)).collect();
    Ok(Json(dto::result(items, total, q.start)))
}

async fn artist_by_name(
    State(state): State<AppState>,
    auth: JfUser,
    Path(name): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let q = JfQuery {
        recursive: true,
        kinds: vec![MediaKind::Artist],
        search: Some(name.clone()),
        limit: Some(50),
        ..JfQuery::default()
    };
    let (rows, _) = repo::query(&state.db, &filter, &q).await?;
    // Paths are lowercased; names match without regard to case.
    let row = rows.iter().find(|r| r.title.eq_ignore_ascii_case(&name)).ok_or(Error::NotFound)?;
    Ok(Json(dto::item(&state.info.server_id, row)))
}

/// Jellyfin's `LyricDto`: lines with a start in ticks when the lyrics are synced.
async fn lyrics(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = expect(&id, IdKind::Item)?;
    let found = state.services.items.lyrics(&auth.actor, ItemId(id)).await?;
    let lines: Vec<Value> = found
        .lines
        .iter()
        .map(|l| {
            let mut line = json!({ "Text": l.text });
            if let Some(ms) = l.start_ms.and_then(|m| i64::try_from(m).ok()) {
                line["Start"] = json!(ticks(ms));
            }
            line
        })
        .collect();
    Ok(Json(json!({ "Metadata": { "IsSynced": found.synced }, "Lyrics": lines })))
}

/// Tracks by the same artist (the track's, album's or the artist itself), shuffled.
async fn instant_mix(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let id = expect(&id, IdKind::Item)?;
    let filter = ItemFilter::for_user(&auth.actor);
    let row = repo::by_ids(&state.db, &filter, &[ItemId(id)])
        .await?
        .into_iter()
        .next()
        .ok_or(Error::NotFound)?;
    let artist = match row.kind {
        MediaKind::Artist => row.id,
        MediaKind::Album => row.parent_id.unwrap_or(row.id),
        MediaKind::Track => row.grandparent_id.or(row.parent_id).unwrap_or(row.id),
        _ => return Err(Error::NotFound.into()),
    };
    let limit = params.int("limit").and_then(|l| u32::try_from(l).ok()).unwrap_or(100).min(200);
    // Tracks that sound alike, once the music is analysed.
    if let Ok(radio) = state.services.music.radio(&auth.actor, ItemId(id), limit as usize).await
        && radio.sonic
        && !radio.items.is_empty()
    {
        let ids: Vec<ItemId> = radio.items.iter().map(|s| s.id).collect();
        let mut rows = repo::by_ids(&state.db, &filter, &ids).await?;
        rows.sort_by_key(|r| ids.iter().position(|i| i.0 == r.id).unwrap_or(usize::MAX));
        let total = rows.len() as i64;
        let items = rows.iter().map(|r| dto::item(&state.info.server_id, r)).collect();
        return Ok(Json(dto::result(items, total, 0)));
    }
    let q = JfQuery {
        scope: Some(Scope::Item(ItemId(artist))),
        recursive: true,
        kinds: vec![MediaKind::Track],
        sort: vec![(JfSort::Random, false)],
        limit: Some(limit),
        ..JfQuery::default()
    };
    let (rows, total) = repo::query(&state.db, &filter, &q).await?;
    let items = rows.iter().map(|r| dto::item(&state.info.server_id, r)).collect();
    Ok(Json(dto::result(items, total.min(i64::from(limit)), 0)))
}
