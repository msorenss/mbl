//! Karaoke K6: the singer apart from the backing with HTDemucs (`mbl_service::stems`).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::stems::{
    ChooseStemModel, SeparatedVideos, StemModelId, StemModels, StemStatus, UpdateVideoStems,
    VideoStemsSetting,
};
use serde::Deserialize;

use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/items/{id}/karaoke/stems", get(status).post(request))
        .route("/api/v1/items/{id}/karaoke/backing", get(backing).head(backing))
        .route("/api/v1/karaoke/stem-models", get(stem_models).put(choose_stem_model))
        .route("/api/v1/karaoke/stem-models/{model}/measure", post(measure_stem_model))
        .route("/api/v1/karaoke/video-stems", get(video_stems).put(set_video_stems))
        .route("/api/v1/karaoke/video-stems/videos", get(separated_videos))
        .route(
            "/api/v1/karaoke/video-stems/videos/{key}",
            axum::routing::delete(remove_separated_video),
        )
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

/// Which model a separation is made with.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct SeparateQuery {
    /// `fast` or `best`; the one in use when left out. A finished separation is made again when
    /// it was made with the other model.
    #[param(inline)]
    pub model: Option<StemModelId>,
}

/// The models for voice separation with their time and memory, and the one in use (admins).
#[utoipa::path(get, path = "/api/v1/karaoke/stem-models", operation_id = "get_stem_models", tag = "browse",
    responses((status = 200, body = StemModels), (status = 403)))]
pub(crate) async fn stem_models(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<StemModels>, ApiError> {
    Ok(Json(state.services.stems.models(&auth.actor).await?))
}

/// Choose the model for new separations (admins; it must be installed).
#[utoipa::path(put, path = "/api/v1/karaoke/stem-models", operation_id = "choose_stem_model", tag = "browse",
    request_body = ChooseStemModel,
    responses((status = 200, body = StemModels), (status = 403), (status = 422)))]
pub(crate) async fn choose_stem_model(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(body): Json<ChooseStemModel>,
) -> Result<Json<StemModels>, ApiError> {
    Ok(Json(state.services.stems.choose_model(&auth.actor, body.model).await?))
}

/// Measure how fast a model is on this computer, with a few seconds of noise (admins). Answers
/// when done, within a minute on a Raspberry Pi 5.
#[utoipa::path(post, path = "/api/v1/karaoke/stem-models/{model}/measure", operation_id = "measure_stem_model", tag = "browse",
    params(("model" = StemModelId, Path)),
    responses((status = 200, body = StemModels), (status = 403), (status = 409), (status = 422)))]
pub(crate) async fn measure_stem_model(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(model): Path<StemModelId>,
) -> Result<Json<StemModels>, ApiError> {
    Ok(Json(state.services.stems.measure_model(&auth.actor, model).await?))
}

/// Separate the singer from the backing in the background (admin only; a model for voice
/// separation must be installed on the AI page).
#[utoipa::path(post, path = "/api/v1/items/{id}/karaoke/stems", operation_id = "separate_karaoke_stems", tag = "browse",
    params(("id" = i64, Path), SeparateQuery),
    responses((status = 202, body = StemStatus), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn request(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
    Query(query): Query<SeparateQuery>,
) -> Result<(StatusCode, Json<StemStatus>), ApiError> {
    let status = state.services.stems.request(&auth.actor, id, query.model).await?;
    Ok((StatusCode::ACCEPTED, Json(status)))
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

/// The separated videos with their size and when they were last played (admins).
#[utoipa::path(get, path = "/api/v1/karaoke/video-stems/videos", operation_id = "list_separated_videos", tag = "browse",
    responses((status = 200, body = SeparatedVideos), (status = 403)))]
pub(crate) async fn separated_videos(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<SeparatedVideos>, ApiError> {
    Ok(Json(state.services.stems.separated_videos(&auth.actor).await?))
}

/// Remove a video's backing track and notes (admins); it can be separated again.
#[utoipa::path(delete, path = "/api/v1/karaoke/video-stems/videos/{key}", operation_id = "remove_separated_video", tag = "browse",
    params(("key" = String, Path, description = "`youtube:<video id>`")),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
pub(crate) async fn remove_separated_video(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.stems.remove_video(&auth.actor, &key).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Change voice separation for videos: on or off, ahead of time, and the size limit (admins).
#[utoipa::path(put, path = "/api/v1/karaoke/video-stems", operation_id = "set_video_stems_setting", tag = "browse",
    request_body = UpdateVideoStems,
    responses((status = 200, body = VideoStemsSetting), (status = 403)))]
pub(crate) async fn set_video_stems(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(body): Json<UpdateVideoStems>,
) -> Result<Json<VideoStemsSetting>, ApiError> {
    Ok(Json(state.services.stems.set_video_stems(&auth.actor, body).await?))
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
