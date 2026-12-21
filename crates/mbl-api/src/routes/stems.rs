//! Karaoke K6: the singer apart from the backing with HTDemucs (`mbl_service::stems`).

use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::stems::{StemStatus, VideoStemsSetting};

use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/items/{id}/karaoke/stems", get(status).post(request))
        .route("/api/v1/items/{id}/karaoke/backing", get(backing).head(backing))
        .route("/api/v1/karaoke/video-stems", get(video_stems).put(set_video_stems))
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

/// Whether admins may separate the voice of videos from sites (karaoke K7 Y5; off by default,
/// as it fetches a video's sound once), and whether the engine is installed.
#[utoipa::path(get, path = "/api/v1/karaoke/video-stems", operation_id = "get_video_stems_setting", tag = "browse",
    responses((status = 200, body = VideoStemsSetting), (status = 401)))]
pub(crate) async fn video_stems(
    State(state): State<AppState>,
    AuthUser(_auth): AuthUser,
) -> Json<VideoStemsSetting> {
    Json(state.services.stems.video_stems().await)
}

/// Turn voice separation for videos on or off (admins).
#[utoipa::path(put, path = "/api/v1/karaoke/video-stems", operation_id = "set_video_stems_setting", tag = "browse",
    request_body = VideoStemsSetting,
    responses((status = 200, body = VideoStemsSetting), (status = 403)))]
pub(crate) async fn set_video_stems(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(body): Json<VideoStemsSetting>,
) -> Result<Json<VideoStemsSetting>, ApiError> {
    Ok(Json(state.services.stems.set_video_stems(&auth.actor, body.enabled).await?))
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
