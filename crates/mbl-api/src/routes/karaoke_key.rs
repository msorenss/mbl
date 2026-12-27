//! Karaoke in another key (`mbl_service::karaoke_key`).

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::karaoke_key::{KeyStatus, KeyTrack};
use serde::Deserialize;

use crate::extract::AuthUser;
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/items/{id}/karaoke/key", post(item_key))
        .route("/api/v1/items/{id}/karaoke/key/audio", get(item_key_audio).head(item_key_audio))
        .route("/api/v1/online/songs/{key}/karaoke/key", post(online_key))
        .route(
            "/api/v1/online/songs/{key}/karaoke/key/audio",
            get(online_key_audio).head(online_key_audio),
        )
}

/// Which sound, and how far from the song's own key.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct KeyQuery {
    /// Semitones from the song's own key: −6 to 6, not 0.
    pub semitones: i8,
    /// `song`, or `backing` once the voice is separated.
    #[param(inline)]
    pub track: KeyTrack,
}

async fn serve(
    path: &std::path::Path,
    method: &Method,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    Ok(mbl_stream::serve_direct_file(path, Some("mp4"), range, *method == Method::HEAD).await?)
}

/// Ask for a track in another key. The server makes the file; ask again every second until the
/// answer is `ready` (or `failed`), as a file nobody asks for any longer is not made.
#[utoipa::path(post, path = "/api/v1/items/{id}/karaoke/key", operation_id = "make_karaoke_key", tag = "browse",
    params(("id" = i64, Path), KeyQuery),
    responses((status = 200, body = KeyStatus), (status = 404), (status = 422)))]
pub(crate) async fn item_key(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
    Query(query): Query<KeyQuery>,
) -> Result<Json<KeyStatus>, ApiError> {
    let keys = &state.services.karaoke_key;
    Ok(Json(keys.status(&auth.actor, id, query.track, query.semitones).await?))
}

/// The track in another key (AAC in MP4) with `Range` support; 404 until it is ready.
#[utoipa::path(get, path = "/api/v1/items/{id}/karaoke/key/audio", operation_id = "get_karaoke_key_audio", tag = "browse",
    params(("id" = i64, Path), KeyQuery),
    responses((status = 200, description = "AAC audio in MP4"), (status = 206, description = "Part of it"), (status = 404), (status = 422)))]
pub(crate) async fn item_key_audio(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    method: Method,
    Path(id): Path<ItemId>,
    Query(query): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let keys = &state.services.karaoke_key;
    let path = keys.audio(&auth.actor, id, query.track, query.semitones).await?;
    serve(&path, &method, &headers).await
}

/// Ask for a video's backing track in another key (`track=backing` only), as for a track.
#[utoipa::path(post, path = "/api/v1/online/songs/{key}/karaoke/key", operation_id = "make_online_song_key", tag = "online",
    params(("key" = String, Path, description = "`youtube:<video id>`"), KeyQuery),
    responses((status = 200, body = KeyStatus), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn online_key(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(key): Path<String>,
    Query(query): Query<KeyQuery>,
) -> Result<Json<KeyStatus>, ApiError> {
    let keys = &state.services.karaoke_key;
    Ok(Json(keys.song_status(&auth.actor, &key, query.track, query.semitones).await?))
}

/// A video's backing track in another key, with `Range` support; 404 until it is ready.
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/karaoke/key/audio", operation_id = "get_online_song_key_audio", tag = "online",
    params(("key" = String, Path, description = "`youtube:<video id>`"), KeyQuery),
    responses((status = 200, description = "AAC audio in MP4"), (status = 206, description = "Part of it"), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn online_key_audio(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    method: Method,
    Path(key): Path<String>,
    Query(query): Query<KeyQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let keys = &state.services.karaoke_key;
    let path = keys.song_audio(&auth.actor, &key, query.track, query.semitones).await?;
    serve(&path, &method, &headers).await
}
