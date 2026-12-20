//! Karaoke K6: the singer apart from the backing with HTDemucs (`mbl_service::stems`).

use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::stems::StemStatus;

use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/items/{id}/karaoke/stems", get(status).post(request))
        .route("/api/v1/items/{id}/karaoke/backing", get(backing).head(backing))
}

/// Whether the track's vocals have been separated, are on their way, or can be.
#[utoipa::path(get, path = "/api/v1/items/{id}/karaoke/stems", operation_id = "get_karaoke_stems", tag = "browse",
    params(("id" = i64, Path)),
    responses((status = 200, body = StemStatus), (status = 404)))]
pub(crate) async fn status(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<Json<StemStatus>, ApiError> {
    Ok(Json(state.services.stems.status(&auth.actor, id).await?))
}

/// Separate the singer from the backing in the background (admin only; HTDemucs and ONNX
/// Runtime must be installed on the AI page).
#[utoipa::path(post, path = "/api/v1/items/{id}/karaoke/stems", operation_id = "separate_karaoke_stems", tag = "browse",
    params(("id" = i64, Path)),
    responses((status = 202, body = StemStatus), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn request(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
) -> Result<(StatusCode, Json<StemStatus>), ApiError> {
    Ok((StatusCode::ACCEPTED, Json(state.services.stems.request(&auth.actor, id).await?)))
}

/// The backing track (the song without its singer, AAC in MP4) with `Range` support.
#[utoipa::path(get, path = "/api/v1/items/{id}/karaoke/backing", operation_id = "get_karaoke_backing", tag = "browse",
    params(("id" = i64, Path)),
    responses((status = 200, description = "AAC audio in MP4"), (status = 206, description = "Part of it"), (status = 404)))]
pub(crate) async fn backing(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    method: Method,
    Path(id): Path<ItemId>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let path = state.services.stems.backing(&auth.actor, id).await?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    Ok(mbl_stream::serve_direct_file(&path, Some("mp4"), range, method == Method::HEAD).await?)
}
