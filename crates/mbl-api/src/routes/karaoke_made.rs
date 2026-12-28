//! Karaoke files MBL makes itself (`mbl_service::karaoke_made`).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::karaoke_made::{KaraokeMadeSetting, Song};
use serde::Deserialize;

use crate::extract::AdminUser;
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/karaoke/made", get(setting).put(set))
        .route(
            "/api/v1/items/{id}/karaoke/made",
            axum::routing::delete(reject_item).post(allow_item),
        )
        .route(
            "/api/v1/online/songs/{key}/karaoke/made",
            axum::routing::delete(reject_song).post(allow_song),
        )
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetKaraokeMade {
    pub enabled: bool,
}

/// Whether MBL makes karaoke files itself for songs without one (admins; off from the start),
/// and how many it has made.
#[utoipa::path(get, path = "/api/v1/karaoke/made", operation_id = "get_karaoke_made_setting", tag = "karaoke",
    responses((status = 200, body = KaraokeMadeSetting), (status = 403)))]
pub(crate) async fn setting(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<KaraokeMadeSetting>, ApiError> {
    Ok(Json(state.services.karaoke_made.setting(&auth.actor).await?))
}

/// Turns it on or off (admins; a model for voice separation must be installed).
#[utoipa::path(put, path = "/api/v1/karaoke/made", operation_id = "set_karaoke_made_setting", tag = "karaoke",
    request_body = SetKaraokeMade,
    responses((status = 200, body = KaraokeMadeSetting), (status = 403), (status = 422)))]
pub(crate) async fn set(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(body): Json<SetKaraokeMade>,
) -> Result<Json<KaraokeMadeSetting>, ApiError> {
    Ok(Json(state.services.karaoke_made.set(&auth.actor, body.enabled).await?))
}

/// Takes away the karaoke file MBL made for the track, for everyone (admins). It is not made
/// again until the method is better, or an admin asks for it.
#[utoipa::path(delete, path = "/api/v1/items/{id}/karaoke/made", operation_id = "reject_made_karaoke_file", tag = "karaoke",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 403), (status = 404, description = "The track has no made file")))]
pub(crate) async fn reject_item(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
) -> Result<StatusCode, ApiError> {
    state.services.items.get(&auth.actor, id).await?;
    state.services.karaoke_made.reject(&auth.actor, &Song::Item(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets MBL make the track's karaoke file again (admins), the next time it is opened.
#[utoipa::path(post, path = "/api/v1/items/{id}/karaoke/made", operation_id = "allow_made_karaoke_file", tag = "karaoke",
    params(("id" = i64, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub(crate) async fn allow_item(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
) -> Result<StatusCode, ApiError> {
    state.services.items.get(&auth.actor, id).await?;
    state.services.karaoke_made.allow(&auth.actor, &Song::Item(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The same as for a track, for a video from a site (admins).
#[utoipa::path(delete, path = "/api/v1/online/songs/{key}/karaoke/made", operation_id = "reject_online_song_made_file", tag = "online",
    params(("key" = String, Path)),
    responses((status = 204), (status = 403), (status = 404, description = "The video has no made file")))]
pub(crate) async fn reject_song(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    let song = state.services.online.song(&auth.actor, &key).await?;
    state.services.karaoke_made.reject(&auth.actor, &Song::Online(song.key)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets MBL make the video's karaoke file again (admins).
#[utoipa::path(post, path = "/api/v1/online/songs/{key}/karaoke/made", operation_id = "allow_online_song_made_file", tag = "online",
    params(("key" = String, Path)),
    responses((status = 204), (status = 403), (status = 404)))]
pub(crate) async fn allow_song(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    let song = state.services.online.song(&auth.actor, &key).await?;
    state.services.karaoke_made.allow(&auth.actor, &Song::Online(song.key)).await?;
    Ok(StatusCode::NO_CONTENT)
}
