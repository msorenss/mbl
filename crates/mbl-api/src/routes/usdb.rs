//! UltraStar files from USDB with an admin's own account (`mbl_service::usdb`).

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::usdb::{
    UpdateUsdbSettings, UsdbSaved, UsdbSettings, UsdbSignIn, UsdbSong, UseUsdbSong,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::AdminUser;
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/usdb", get(settings).put(save_settings))
        .route("/api/v1/system/usdb/test", post(test))
        .route("/api/v1/karaoke/usdb/search", get(search))
        .route("/api/v1/karaoke/usdb/chart", get(chart))
        .route("/api/v1/karaoke/usdb/{id}/videos", get(song_videos))
        .route("/api/v1/items/{id}/karaoke/usdb", post(use_song).delete(reject_file))
        .route(
            "/api/v1/items/{id}/karaoke/file",
            post(upload).layer(axum::extract::DefaultBodyLimit::max(1024 * 1024)),
        )
}

/// The USDB account karaoke files are fetched with (admin only; the password is never sent).
#[utoipa::path(get, path = "/api/v1/system/usdb", operation_id = "get_usdb_settings", tag = "system",
    responses((status = 200, body = UsdbSettings), (status = 403)))]
pub(crate) async fn settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<UsdbSettings>, ApiError> {
    Ok(Json(state.services.usdb.settings(&auth.actor).await?))
}

/// Stores or removes the USDB account (admin only). `"<set>"` or no password keeps the old one.
#[utoipa::path(put, path = "/api/v1/system/usdb", operation_id = "save_usdb_settings", tag = "system",
    request_body = UpdateUsdbSettings,
    responses((status = 200, body = UsdbSettings), (status = 403), (status = 422)))]
pub(crate) async fn save_settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(update): Json<UpdateUsdbSettings>,
) -> Result<Json<UsdbSettings>, ApiError> {
    Ok(Json(state.services.usdb.update_settings(&auth.actor, update).await?))
}

/// Signs in to USDB with the stored account and tells who USDB greets (admin only).
#[utoipa::path(post, path = "/api/v1/system/usdb/test", operation_id = "test_usdb_sign_in", tag = "system",
    responses((status = 200, body = UsdbSignIn), (status = 403), (status = 422), (status = 503)))]
pub(crate) async fn test(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<UsdbSignIn>, ApiError> {
    Ok(Json(state.services.usdb.test(&auth.actor).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UsdbSearchQuery {
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub title: String,
}

/// Searches USDB by artist and title (admin only; at most 50 songs, newest change first).
#[utoipa::path(get, path = "/api/v1/karaoke/usdb/search", operation_id = "search_usdb", tag = "browse",
    params(UsdbSearchQuery),
    responses((status = 200, body = Vec<UsdbSong>), (status = 403), (status = 422), (status = 503)))]
pub(crate) async fn search(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Query(query): Query<UsdbSearchQuery>,
) -> Result<Json<Vec<UsdbSong>>, ApiError> {
    Ok(Json(state.services.usdb.search(&auth.actor, &query.artist, &query.title).await?))
}

/// A USDB list: the most viewed, best rated or latest songs, in a language or from an edition,
/// marked with what MBL has (admin only: it uses their account; a list is read from USDB once
/// in three hours).
#[utoipa::path(get, path = "/api/v1/karaoke/usdb/chart", operation_id = "get_usdb_chart", tag = "browse",
    params(mbl_service::usdb::UsdbChartQuery),
    responses((status = 200, body = mbl_service::usdb::UsdbChart), (status = 403), (status = 422), (status = 503)))]
pub(crate) async fn chart(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Query(query): Query<mbl_service::usdb::UsdbChartQuery>,
) -> Result<Json<mbl_service::usdb::UsdbChart>, ApiError> {
    Ok(Json(state.services.usdb.chart(&auth.actor, query).await?))
}

/// The YouTube videos a USDB song's page links to, in page order (admin only; a page is read
/// once a month at most). Most songs embed the video their file was made for.
#[utoipa::path(get, path = "/api/v1/karaoke/usdb/{id}/videos", operation_id = "get_usdb_song_videos", tag = "browse",
    params(("id" = i64, Path, description = "USDB's song id")),
    responses((status = 200, body = Vec<String>), (status = 403), (status = 404), (status = 422), (status = 503)))]
pub(crate) async fn song_videos(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<i64>,
) -> Result<Json<Vec<String>>, ApiError> {
    Ok(Json(state.services.usdb.song_videos(&auth.actor, id).await?))
}

/// Fetches a USDB song's karaoke file and saves it next to the track's audio (admin only).
#[utoipa::path(post, path = "/api/v1/items/{id}/karaoke/usdb", operation_id = "use_usdb_karaoke_file", tag = "browse",
    params(("id" = i64, Path)),
    request_body = UseUsdbSong,
    responses((status = 200, body = UsdbSaved), (status = 403), (status = 404), (status = 409), (status = 422), (status = 503)))]
pub(crate) async fn use_song(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
    Json(choice): Json<UseUsdbSong>,
) -> Result<Json<UsdbSaved>, ApiError> {
    Ok(Json(state.services.usdb.use_song(&auth.actor, id, choice).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub(crate) struct RejectQuery {
    /// The USDB song the file is from (`usdbFile` in the lyrics).
    pub song_id: i64,
}

/// Takes away the karaoke file MBL fetched for the track from USDB by itself (admin only), and
/// does not fetch that one for it again. The next one that fits is looked for when the track's
/// lyrics or notes are asked for; a file can still be chosen or uploaded by hand.
#[utoipa::path(delete, path = "/api/v1/items/{id}/karaoke/usdb", operation_id = "reject_usdb_karaoke_file", tag = "browse",
    params(("id" = i64, Path), RejectQuery),
    responses((status = 204), (status = 403), (status = 404, description = "The track does not use that file")))]
pub(crate) async fn reject_file(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
    Query(query): Query<RejectQuery>,
) -> Result<StatusCode, ApiError> {
    state.services.usdb.reject_for_track(&auth.actor, id, query.song_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub(crate) struct UploadQuery {
    /// Write over a karaoke file that is already next to the track.
    #[serde(default)]
    pub replace: bool,
}

/// Saves an uploaded UltraStar `.txt` next to the track's audio (admin only). The body is the
/// file itself (UTF-8 or Windows-1252, at most 512 KiB); it is pointed at the track's audio.
#[utoipa::path(post, path = "/api/v1/items/{id}/karaoke/file", operation_id = "upload_karaoke_file", tag = "browse",
    params(("id" = i64, Path), UploadQuery),
    request_body(content = String, content_type = "text/plain"),
    responses((status = 200, body = UsdbSaved), (status = 403), (status = 404), (status = 409), (status = 413), (status = 422)))]
pub(crate) async fn upload(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
    Query(query): Query<UploadQuery>,
    body: axum::body::Bytes,
) -> Result<Json<UsdbSaved>, ApiError> {
    Ok(Json(state.services.usdb.upload(&auth.actor, id, &body, query.replace).await?))
}
