//! Pictures for Jellyfin clients: `/Items/{id}/Images/{type}[/{index}]`.

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use mbl_core::{ArtworkId, Error};

use super::Params;
use super::auth::JfUser;
use super::ids::{IdKind, decode};
use crate::{ApiError, AppState};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/items/{id}/images/{kind}", get(image))
        .route("/items/{id}/images/{kind}/{index}", get(image_at))
}

/// The width to send: `maxWidth`, `width` or `fillWidth`, else a size for the kind.
fn width(params: &Params, kind: &str) -> u32 {
    ["maxwidth", "width", "fillwidth"]
        .iter()
        .find_map(|k| params.int(k))
        .and_then(|w| u32::try_from(w).ok())
        .unwrap_or(match kind {
            "backdrop" | "thumb" => 1280,
            _ => 400,
        })
        .clamp(32, 3840)
}

async fn image(
    state: State<AppState>,
    auth: JfUser,
    headers: HeaderMap,
    Path((id, kind)): Path<(String, String)>,
    params: Params,
) -> Result<Response, ApiError> {
    serve(state, auth, headers, id, kind, params).await
}

async fn image_at(
    state: State<AppState>,
    auth: JfUser,
    headers: HeaderMap,
    Path((id, kind, _index)): Path<(String, String, String)>,
    params: Params,
) -> Result<Response, ApiError> {
    serve(state, auth, headers, id, kind, params).await
}

async fn serve(
    State(state): State<AppState>,
    auth: JfUser,
    headers: HeaderMap,
    id: String,
    kind: String,
    params: Params,
) -> Result<Response, ApiError> {
    let width = width(&params, &kind);
    let quality =
        params.int("quality").and_then(|q| u8::try_from(q).ok()).unwrap_or(85).clamp(30, 95);
    let file = match decode(&id) {
        Some((IdKind::Person, person)) if kind == "primary" => {
            state.services.images.person_photo(&auth.actor, person, width, quality).await?
        }
        Some((IdKind::Collection, c)) => {
            let row = state
                .services
                .collections
                .get_collection(&auth.actor, mbl_core::CollectionId(c))
                .await?
                .ok_or(Error::NotFound)?;
            let art = match kind.as_str() {
                "primary" => row.poster_id,
                "backdrop" | "thumb" => row.backdrop_id,
                _ => None,
            }
            .ok_or(Error::NotFound)?;
            state.services.images.get(&auth.actor, art, width, quality).await?
        }
        Some((IdKind::Playlist, p)) if kind == "primary" => {
            // A playlist shows the picture of its first title that has one.
            let ids =
                state.services.playlists.get_items(&auth.actor, mbl_core::PlaylistId(p)).await?;
            let filter = mbl_db::repo::items::ItemFilter::for_user(&auth.actor);
            let first: Vec<_> = ids.into_iter().take(20).collect();
            let rows = mbl_db::repo::jellyfin::by_ids(&state.db, &filter, &first).await?;
            let art = rows.iter().find_map(|r| r.primary_id).ok_or(Error::NotFound)?;
            state.services.images.get(&auth.actor, ArtworkId(art), width, quality).await?
        }
        Some((IdKind::Item, item)) => {
            let filter = mbl_db::repo::items::ItemFilter::for_user(&auth.actor);
            let row = mbl_db::repo::jellyfin::by_ids(&state.db, &filter, &[mbl_core::ItemId(item)])
                .await?
                .into_iter()
                .next()
                .ok_or(Error::NotFound)?;
            if row.kind == mbl_core::MediaKind::Photo
                && matches!(kind.as_str(), "primary" | "thumb")
            {
                // A photo's picture is the photo itself, made smaller.
                let detail = state.services.items.get(&auth.actor, mbl_core::ItemId(item)).await?;
                let part = detail
                    .versions
                    .iter()
                    .flat_map(|v| v.parts.iter())
                    .find(|p| !p.missing)
                    .ok_or(Error::NotFound)?;
                let resolved = state.services.stream.resolve_part(&auth.actor, part.id).await?;
                state.services.images.photo_file(&resolved.path, width, quality).await?
            } else {
                let art = match kind.as_str() {
                    "primary" => row.primary_id,
                    "backdrop" => row.backdrop_id,
                    "thumb" => row.thumb_id.or(row.backdrop_id),
                    "logo" => row.logo_id,
                    "banner" => row.banner_id,
                    _ => None,
                }
                .ok_or(Error::NotFound)?;
                state.services.images.get(&auth.actor, ArtworkId(art), width, quality).await?
            }
        }
        _ => return Err(Error::NotFound.into()),
    };
    let etag = format!("\"{}-{}-{}\"", file.hash, file.width, file.quality);
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let bytes = tokio::fs::read(&file.path).await.map_err(Error::from)?;
    let mut response = Body::from(bytes).into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/jpeg"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    Ok(response)
}
