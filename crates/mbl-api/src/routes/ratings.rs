//! Rating sources (MDBList: IMDb, Rotten Tomatoes, Metacritic, Letterboxd, ...).

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_service::ratings::{RatingsSettings, RatingsTest, UpdateRatingsSettings};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/ratings", get(get_ratings_settings).put(update_ratings_settings))
        .route("/api/v1/system/ratings/test", post(test_ratings_key))
}

/// Rating settings (admin). The MDBList key is never returned.
#[utoipa::path(get, path = "/api/v1/system/ratings", operation_id = "get_ratings_settings", tag = "metadata",
    responses((status = 200, body = RatingsSettings), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn get_ratings_settings(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<RatingsSettings>, ApiError> {
    Ok(Json(state.services.ratings.get_settings(&auth.actor).await?))
}

/// Save the MDBList key, the daily budget and the sources shown on the title page (admin).
/// A new key starts fetching ratings.
#[utoipa::path(put, path = "/api/v1/system/ratings", operation_id = "update_ratings_settings", tag = "metadata",
    request_body = UpdateRatingsSettings,
    responses((status = 200, body = RatingsSettings), (status = 403), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn update_ratings_settings(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<UpdateRatingsSettings>,
) -> Result<Json<RatingsSettings>, ApiError> {
    Ok(Json(state.services.ratings.update_settings(&auth.actor, body).await?))
}

/// Check the stored MDBList key (admin).
#[utoipa::path(post, path = "/api/v1/system/ratings/test", operation_id = "test_ratings_key", tag = "metadata",
    responses((status = 200, body = RatingsTest), (status = 403), (status = 422, description = "No key"),
        (status = 503, description = "MDBList refused the key or is unreachable")),
    security(("bearer_auth" = [])))]
pub(crate) async fn test_ratings_key(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<RatingsTest>, ApiError> {
    Ok(Json(state.services.ratings.test(&auth.actor).await?))
}
