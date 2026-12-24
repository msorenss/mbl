//! Singers' own karaoke recordings (see `mbl_service::karaoke_recordings`).

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::Error;
use mbl_service::karaoke_recordings::{
    KaraokeRecording, KaraokeRecordingSettings, KaraokeRecordings, MAX_UPLOAD, NewKaraokeRecording,
    RecordingsQuery, UpdateKaraokeRecording, too_large,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::error::ApiError;
use crate::extract::{AdminUser, AuthUser};
use crate::routes::downloads::content_disposition;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/karaoke/recordings", get(list).post(add))
        .route("/api/v1/karaoke/recordings/settings", get(settings).put(set_settings))
        .route("/api/v1/karaoke/recordings/{id}", axum::routing::patch(update).delete(remove))
        .route("/api/v1/karaoke/recordings/{id}/audio", get(audio).head(audio))
}

/// The caller's own recordings, or those accounts share (of songs the caller may open).
#[utoipa::path(get, path = "/api/v1/karaoke/recordings", operation_id = "list_karaoke_recordings",
    tag = "karaoke", params(RecordingsQuery),
    responses((status = 200, body = KaraokeRecordings), (status = 401)),
    security(("bearer_auth" = [])))]
pub(crate) async fn list(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<RecordingsQuery>,
) -> Result<Json<KaraokeRecordings>, ApiError> {
    Ok(Json(state.services.karaoke_recordings.list(&auth.actor, query).await?))
}

/// Saves a recording: the sound is the body and its type the `Content-Type` (`audio/webm`,
/// `audio/ogg` or `audio/mp4`), at most 32 MB and half an hour. A 413 has the code
/// `recording_too_large` (this one is too big) or `recordings_full` (the account's space is
/// used up); 403 means that recordings are turned off.
#[utoipa::path(post, path = "/api/v1/karaoke/recordings", operation_id = "add_karaoke_recording",
    tag = "karaoke", params(NewKaraokeRecording),
    request_body(content = Vec<u8>, content_type = "audio/webm"),
    responses((status = 201, body = KaraokeRecording), (status = 401), (status = 403),
        (status = 404), (status = 413, description = "`recording_too_large` or `recordings_full`"),
        (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn add(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(new): Query<NewKaraokeRecording>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<KaraokeRecording>), ApiError> {
    let recordings = &state.services.karaoke_recordings;
    let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
    let length = text(header::CONTENT_LENGTH).and_then(|v| v.parse().ok());
    recordings.check_room(&auth.actor, length).await?;
    let sound = axum::body::to_bytes(body, MAX_UPLOAD).await.map_err(|e| {
        // Over the limit, or a connection that broke off (which reads no answer).
        tracing::debug!(error = %e, "a karaoke recording was not received");
        too_large()
    })?;
    let kind = text(header::CONTENT_TYPE).unwrap_or("");
    let saved = recordings.add(&auth.actor, new, kind, &sound).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

/// Shares one's own recording with the server's accounts that may open its song, or stops it.
#[utoipa::path(patch, path = "/api/v1/karaoke/recordings/{id}",
    operation_id = "update_karaoke_recording", tag = "karaoke", params(("id" = i64, Path)),
    request_body = UpdateKaraokeRecording,
    responses((status = 200, body = KaraokeRecording), (status = 401), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn update(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(change): Json<UpdateKaraokeRecording>,
) -> Result<Json<KaraokeRecording>, ApiError> {
    Ok(Json(state.services.karaoke_recordings.update(&auth.actor, id, change).await?))
}

/// Deletes one's own recording; admins may delete a shared one.
#[utoipa::path(delete, path = "/api/v1/karaoke/recordings/{id}",
    operation_id = "delete_karaoke_recording", tag = "karaoke", params(("id" = i64, Path)),
    responses((status = 204), (status = 401), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.services.karaoke_recordings.delete(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct RecordingAudioQuery {
    /// `m4a`: AAC in MP4, for players without WebM or Ogg (converted once and kept).
    #[serde(default)]
    format: Option<String>,
    /// `1`: as a file to save, named by the song.
    #[serde(default)]
    download: Option<String>,
}

/// A recording's sound, with `Range` support.
#[utoipa::path(get, path = "/api/v1/karaoke/recordings/{id}/audio",
    operation_id = "get_karaoke_recording_audio", tag = "karaoke",
    params(("id" = i64, Path), RecordingAudioQuery),
    responses((status = 200, description = "The sound, as the recording's `mimeType`"),
        (status = 206, description = "Part of it"), (status = 401), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn audio(
    auth: AuthUser,
    State(state): State<AppState>,
    method: Method,
    Path(id): Path<i64>,
    Query(query): Query<RecordingAudioQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let m4a = match query.format.as_deref() {
        None => false,
        Some("m4a") => true,
        Some(_) => return Err(Error::Validation("format is m4a or left out".into()).into()),
    };
    let file = state.services.karaoke_recordings.audio(&auth.actor, id, m4a).await?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let head = method == Method::HEAD;
    let mut res = mbl_stream::serve_direct_file(&file.path, None, range, head).await?;
    let answer = res.headers_mut();
    if let Ok(kind) = HeaderValue::from_str(&file.mime_type) {
        answer.insert(header::CONTENT_TYPE, kind);
    }
    // Somebody else's upload: never anything but sound to a browser, and never cached for long.
    answer.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    answer.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    if query.download.as_deref().is_some_and(|d| d == "1" || d == "true")
        && let Ok(name) = HeaderValue::from_str(&content_disposition(&file.name))
    {
        answer.insert(header::CONTENT_DISPOSITION, name);
    }
    Ok(res)
}

/// How much each account may keep (admins).
#[utoipa::path(get, path = "/api/v1/karaoke/recordings/settings",
    operation_id = "get_karaoke_recording_settings", tag = "karaoke",
    responses((status = 200, body = KaraokeRecordingSettings), (status = 401), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<KaraokeRecordingSettings>, ApiError> {
    Ok(Json(state.services.karaoke_recordings.settings(&auth.actor).await?))
}

/// Sets how much each account may keep; 0 turns recordings off (admins).
#[utoipa::path(put, path = "/api/v1/karaoke/recordings/settings",
    operation_id = "set_karaoke_recording_settings", tag = "karaoke",
    request_body = KaraokeRecordingSettings,
    responses((status = 200, body = KaraokeRecordingSettings), (status = 401), (status = 403),
        (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn set_settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(change): Json<KaraokeRecordingSettings>,
) -> Result<Json<KaraokeRecordingSettings>, ApiError> {
    Ok(Json(state.services.karaoke_recordings.set_settings(&auth.actor, change).await?))
}
