//! The home's cameras, by way of Frigate.
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mbl_service::cameras::{
    CameraConnectionReport, CameraDay, CameraEvent, CameraEventsQuery, CameraFile, CameraList,
    CameraSettings, CameraViewing, PlayRecording, TestCameraConnection, UpdateCameraSettings,
};
use mbl_stream::hls::{MIME_M4S, MIME_MP4, serve_playlist};
use serde::Deserialize;

use super::stream::{media_cors, media_preflight};
use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    // Cast receivers fetch the video from another origin; nothing else here may be.
    let media = Router::new()
        .route("/api/v1/stream/cameras/{viewing}/{file}", get(file).options(media_preflight))
        .layer(axum::middleware::map_response(media_cors));
    Router::new()
        .route("/api/v1/cameras", get(list))
        .route("/api/v1/cameras/settings", get(settings).put(update_settings))
        .route("/api/v1/cameras/test", post(test))
        .route("/api/v1/cameras/events", get(events))
        .route("/api/v1/cameras/events/{id}/picture", get(event_picture))
        .route("/api/v1/cameras/events/{id}/play", post(play_event))
        .route("/api/v1/cameras/viewings/{viewing}", delete(stop))
        .route("/api/v1/cameras/{id}/still", get(still))
        .route("/api/v1/cameras/{id}/live", post(play_live))
        .route("/api/v1/cameras/{id}/recordings", get(recorded))
        .route("/api/v1/cameras/{id}/recordings/play", post(play_recording))
        .merge(media)
}

/// Pictures from the home must not stay in a cache.
fn private(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    response
}

fn jpeg(picture: Bytes) -> Response {
    private(([(header::CONTENT_TYPE, "image/jpeg")], picture).into_response())
}

#[utoipa::path(
    get, path = "/api/v1/cameras", tag = "cameras", operation_id = "list_cameras",
    responses((status = 200, description = "The cameras this account may see", body = CameraList)),
    security(("bearer_auth" = []))
)]
pub(crate) async fn list(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<CameraList>, ApiError> {
    Ok(Json(state.services.cameras.list(&auth.actor).await?))
}

#[utoipa::path(
    get, path = "/api/v1/cameras/settings", tag = "cameras", operation_id = "get_camera_settings",
    responses((status = 200, description = "How Frigate is reached and who may see its cameras", body = CameraSettings), (status = 403, description = "Administrators only")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<CameraSettings>, ApiError> {
    Ok(Json(state.services.cameras.settings(&auth.actor).await?))
}

#[utoipa::path(
    put, path = "/api/v1/cameras/settings", tag = "cameras", operation_id = "update_camera_settings",
    request_body = UpdateCameraSettings,
    responses((status = 200, description = "Saved; whoever is watching starts again", body = CameraSettings), (status = 403, description = "Administrators only"), (status = 422, description = "An address or the password is missing or wrong")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn update_settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(update): Json<UpdateCameraSettings>,
) -> Result<Json<CameraSettings>, ApiError> {
    Ok(Json(state.services.cameras.update_settings(&auth.actor, update).await?))
}

#[utoipa::path(
    post, path = "/api/v1/cameras/test", tag = "cameras", operation_id = "test_camera_connection",
    request_body = TestCameraConnection,
    responses((status = 200, description = "Frigate answered", body = CameraConnectionReport), (status = 403, description = "Administrators only"), (status = 503, description = "Frigate did not answer or refused the sign-in")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn test(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(input): Json<TestCameraConnection>,
) -> Result<Json<CameraConnectionReport>, ApiError> {
    Ok(Json(state.services.cameras.test(&auth.actor, input).await?))
}

#[derive(Deserialize)]
pub(crate) struct StillQuery {
    height: Option<u32>,
}

#[utoipa::path(
    get, path = "/api/v1/cameras/{id}/still", tag = "cameras", operation_id = "camera_still",
    params(("id" = String, Path), ("height" = Option<u32>, Query, description = "Height wanted; the nearest of a few sizes is sent")),
    responses((status = 200, description = "The latest picture", body = [u8], content_type = "image/jpeg"), (status = 403, description = "Not for this account"), (status = 404, description = "No such camera")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn still(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<StillQuery>,
) -> Result<Response, ApiError> {
    Ok(jpeg(state.services.cameras.still(&auth.actor, &id, query.height).await?))
}

#[utoipa::path(
    get, path = "/api/v1/cameras/events", tag = "cameras", operation_id = "camera_events",
    params(CameraEventsQuery),
    responses((status = 200, description = "What Frigate saw, latest first", body = Vec<CameraEvent>), (status = 403, description = "Not for this account")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn events(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<CameraEventsQuery>,
) -> Result<Json<Vec<CameraEvent>>, ApiError> {
    Ok(Json(state.services.cameras.events(&auth.actor, query).await?))
}

#[derive(Deserialize)]
pub(crate) struct PictureQuery {
    #[serde(default)]
    large: bool,
}

#[utoipa::path(
    get, path = "/api/v1/cameras/events/{id}/picture", tag = "cameras", operation_id = "camera_event_picture",
    params(("id" = String, Path), ("large" = Option<bool>, Query, description = "The whole picture instead of the cut-out")),
    responses((status = 200, description = "The event's picture", body = [u8], content_type = "image/jpeg"), (status = 403, description = "Not for this account"), (status = 404, description = "No picture")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn event_picture(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<PictureQuery>,
) -> Result<Response, ApiError> {
    Ok(jpeg(state.services.cameras.event_picture(&auth.actor, &id, query.large).await?))
}

#[derive(Deserialize)]
pub(crate) struct RecordedQuery {
    timezone: Option<String>,
}

#[utoipa::path(
    get, path = "/api/v1/cameras/{id}/recordings", tag = "cameras", operation_id = "camera_recordings",
    params(("id" = String, Path), ("timezone" = Option<String>, Query, description = "IANA name, e.g. Europe/Stockholm; UTC when left out")),
    responses((status = 200, description = "Days and hours with recordings, latest day first", body = Vec<CameraDay>), (status = 403, description = "Not for this account"), (status = 404, description = "No such camera")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn recorded(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<RecordedQuery>,
) -> Result<Json<Vec<CameraDay>>, ApiError> {
    let days = state.services.cameras.recorded(&auth.actor, &id, query.timezone.as_deref()).await?;
    Ok(Json(days))
}

#[derive(Deserialize)]
pub(crate) struct LiveQuery {
    #[serde(default)]
    small: bool,
}

#[utoipa::path(
    post, path = "/api/v1/cameras/{id}/live", tag = "cameras", operation_id = "play_camera_live",
    params(("id" = String, Path), ("small" = Option<bool>, Query, description = "The smaller stream, when the camera has one")),
    responses((status = 200, description = "The live picture is ready. It is let go 30 seconds after the last file was fetched", body = CameraViewing), (status = 403, description = "Not for this account"), (status = 404, description = "No such camera"), (status = 503, description = "No live stream; show stills")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn play_live(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<LiveQuery>,
) -> Result<Json<CameraViewing>, ApiError> {
    let cameras = &state.services.cameras;
    Ok(Json(cameras.play_live(&auth.actor, auth.session_id, &id, query.small).await?))
}

#[utoipa::path(
    post, path = "/api/v1/cameras/events/{id}/play", tag = "cameras", operation_id = "play_camera_event",
    params(("id" = String, Path)),
    responses((status = 200, description = "The event's recording", body = CameraViewing), (status = 403, description = "Not for this account"), (status = 404, description = "Nothing recorded")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn play_event(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<CameraViewing>, ApiError> {
    Ok(Json(state.services.cameras.play_event(&auth.actor, auth.session_id, &id).await?))
}

#[utoipa::path(
    post, path = "/api/v1/cameras/{id}/recordings/play", tag = "cameras", operation_id = "play_camera_recording",
    params(("id" = String, Path)), request_body = PlayRecording,
    responses((status = 200, description = "What was recorded in that time", body = CameraViewing), (status = 403, description = "Not for this account"), (status = 404, description = "Nothing recorded"), (status = 422, description = "Longer than a day, or in the future")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn play_recording(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(part): Json<PlayRecording>,
) -> Result<Json<CameraViewing>, ApiError> {
    let cameras = &state.services.cameras;
    Ok(Json(cameras.play_recording(&auth.actor, auth.session_id, &id, part).await?))
}

#[utoipa::path(
    delete, path = "/api/v1/cameras/viewings/{viewing}", tag = "cameras", operation_id = "stop_camera",
    params(("viewing" = String, Path)),
    responses((status = 204, description = "Stopped, or gone already")),
    security(("bearer_auth" = []))
)]
pub(crate) async fn stop(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(viewing): Path<String>,
) -> StatusCode {
    state.services.cameras.stop(auth.session_id, &viewing).await;
    StatusCode::NO_CONTENT
}

/// A viewing's playlist or media. The address is the key, so it must not be logged.
#[utoipa::path(
    get, path = "/api/v1/stream/cameras/{viewing}/{file}", tag = "cameras", operation_id = "camera_file",
    params(("viewing" = String, Path), ("file" = String, Path)),
    responses((status = 200, description = "HLS playlist or media"), (status = 401, description = "The login that started it is gone"), (status = 403, description = "The account may no longer see the cameras"), (status = 404, description = "Not watched any more, or no such file"))
)]
pub(crate) async fn file(
    State(state): State<AppState>,
    method: Method,
    Path((viewing, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let mut response = match state.services.cameras.file(&viewing, &name).await? {
        CameraFile::Playlist(playlist) => serve_playlist(playlist),
        CameraFile::Path(path) => {
            let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
            mbl_stream::serve_direct_file(&path, None, range, method == Method::HEAD).await?
        }
        CameraFile::Remote(answer) => {
            let length = answer.content_length();
            let mut response = Response::new(Body::from_stream(answer.bytes_stream()));
            if let Some(length) = length {
                response.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(length));
            }
            response
        }
    };
    let kind = match name.rsplit('.').next() {
        Some("m4s") => Some(MIME_M4S),
        Some("mp4") => Some(MIME_MP4),
        Some("ts") => Some("video/mp2t"),
        Some("vtt") => Some("text/vtt"),
        _ => None,
    };
    if let Some(kind) = kind {
        response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    }
    if method == Method::HEAD {
        *response.body_mut() = Body::empty();
    }
    Ok(private(response))
}
