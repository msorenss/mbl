//! Radio and mixes from sonic analysis (see `mbl_service::music`).

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::music::{DEFAULT_LIMIT, MixInfo, MusicAnalysisStatus, MusicList};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/music/radio", get(radio))
        .route("/api/v1/music/mixes", get(mixes))
        .route("/api/v1/music/mixes/{id}", get(mix))
        .route("/api/v1/music/analysis", get(status).post(analyze))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RadioQuery {
    /// A track, album or artist the radio starts from.
    pub seed: i64,
    /// Tracks (default 50, at most 200).
    pub limit: Option<usize>,
}

/// Tracks that sound like a track, an album or an artist.
#[utoipa::path(get, path = "/api/v1/music/radio", tag = "music", params(RadioQuery),
    responses((status = 200, body = MusicList), (status = 404), (status = 422)))]
pub async fn radio(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<RadioQuery>,
) -> Result<Json<MusicList>, ApiError> {
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
    Ok(Json(state.services.music.radio(&auth.actor, ItemId(q.seed), limit).await?))
}

/// The mixes there are enough analysed tracks for.
#[utoipa::path(get, path = "/api/v1/music/mixes", tag = "music",
    responses((status = 200, body = Vec<MixInfo>)))]
pub async fn mixes(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<MixInfo>>, ApiError> {
    Ok(Json(state.services.music.mixes(&auth.actor).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MixQuery {
    /// Tracks (default 50, at most 200).
    pub limit: Option<usize>,
}

/// The tracks of one mix (`for-you`, `discover`, `upbeat`, `calm`), different each time.
#[utoipa::path(get, path = "/api/v1/music/mixes/{id}", tag = "music",
    params(("id" = String, Path), MixQuery),
    responses((status = 200, body = MusicList), (status = 404)))]
pub async fn mix(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<String>,
    Query(q): Query<MixQuery>,
) -> Result<Json<MusicList>, ApiError> {
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
    Ok(Json(state.services.music.mix(&auth.actor, &id, limit).await?))
}

/// How many of the music tracks the signed-in person may hear are analysed.
#[utoipa::path(get, path = "/api/v1/music/analysis", tag = "music",
    responses((status = 200, body = MusicAnalysisStatus)))]
pub async fn status(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<MusicAnalysisStatus>, ApiError> {
    Ok(Json(state.services.music.status(&auth.actor).await?))
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisQueued {
    /// Music libraries queued.
    pub libraries: usize,
}

/// Queues sonic analysis of every music library (admins).
#[utoipa::path(post, path = "/api/v1/music/analysis", tag = "music",
    responses((status = 202, body = AnalysisQueued), (status = 403)))]
pub async fn analyze(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<(StatusCode, Json<AnalysisQueued>), ApiError> {
    let libraries = state.services.music.analyze_all(&auth.actor).await?;
    Ok((StatusCode::ACCEPTED, Json(AnalysisQueued { libraries })))
}
