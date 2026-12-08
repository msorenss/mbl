//! Trakt: the admin's app settings and each user's connection and rating sync.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_service::trakt::{
    TraktOptions, TraktPending, TraktSettings, TraktStatus, TraktSyncReport, UpdateTraktSettings,
};

use crate::error::ApiError;
use crate::extract::{AdminUser, AuthUser};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/trakt", get(get_trakt_settings).put(update_trakt_settings))
        .route(
            "/api/v1/users/me/trakt",
            get(trakt_status).put(update_trakt_options).delete(disconnect_trakt),
        )
        .route("/api/v1/users/me/trakt/connect", post(connect_trakt))
        .route("/api/v1/users/me/trakt/poll", post(poll_trakt))
        .route("/api/v1/users/me/trakt/sync", post(sync_trakt))
}

/// Trakt app settings (admin). The client secret is never returned.
#[utoipa::path(get, path = "/api/v1/system/trakt", operation_id = "get_trakt_settings", tag = "metadata",
    responses((status = 200, body = TraktSettings), (status = 403)), security(("bearer_auth" = [])))]
pub(crate) async fn get_trakt_settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
) -> Result<Json<TraktSettings>, ApiError> {
    Ok(Json(state.services.trakt.get_settings(&auth.actor).await?))
}

/// Save the Trakt app's client id and secret (admin).
#[utoipa::path(put, path = "/api/v1/system/trakt", operation_id = "update_trakt_settings", tag = "metadata",
    request_body = UpdateTraktSettings,
    responses((status = 200, body = TraktSettings), (status = 403), (status = 422)), security(("bearer_auth" = [])))]
pub(crate) async fn update_trakt_settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Json(body): Json<UpdateTraktSettings>,
) -> Result<Json<TraktSettings>, ApiError> {
    Ok(Json(state.services.trakt.update_settings(&auth.actor, body).await?))
}

/// Your Trakt connection.
#[utoipa::path(get, path = "/api/v1/users/me/trakt", operation_id = "trakt_status", tag = "users",
    responses((status = 200, body = TraktStatus)), security(("bearer_auth" = [])))]
pub(crate) async fn trakt_status(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<TraktStatus>, ApiError> {
    Ok(Json(state.services.trakt.status(&auth.actor).await?))
}

/// Start connecting your Trakt account: enter the code on trakt.tv.
#[utoipa::path(post, path = "/api/v1/users/me/trakt/connect", operation_id = "connect_trakt", tag = "users",
    responses((status = 200, body = TraktPending), (status = 403), (status = 422, description = "Trakt is not set up"), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn connect_trakt(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<TraktPending>, ApiError> {
    Ok(Json(state.services.trakt.start_connect(&auth.actor).await?))
}

/// Ask whether the Trakt sign-in is done (call at the given interval).
#[utoipa::path(post, path = "/api/v1/users/me/trakt/poll", operation_id = "poll_trakt", tag = "users",
    responses((status = 200, body = TraktStatus), (status = 422, description = "Expired or declined")),
    security(("bearer_auth" = [])))]
pub(crate) async fn poll_trakt(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<TraktStatus>, ApiError> {
    Ok(Json(state.services.trakt.poll_connect(&auth.actor).await?))
}

/// Sync your ratings (and watch history) with Trakt now (the server also does it every hour).
#[utoipa::path(post, path = "/api/v1/users/me/trakt/sync", operation_id = "sync_trakt", tag = "users",
    responses((status = 200, body = TraktSyncReport), (status = 422, description = "Not connected"), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn sync_trakt(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<TraktSyncReport>, ApiError> {
    Ok(Json(state.services.trakt.sync_mine(&auth.actor).await?))
}

/// Choose whether watch history and scrobbling sync too (ratings always do).
#[utoipa::path(put, path = "/api/v1/users/me/trakt", operation_id = "update_trakt_options", tag = "users",
    request_body = TraktOptions,
    responses((status = 200, body = TraktStatus), (status = 403), (status = 422, description = "Not connected")),
    security(("bearer_auth" = [])))]
pub(crate) async fn update_trakt_options(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Json(body): Json<TraktOptions>,
) -> Result<Json<TraktStatus>, ApiError> {
    Ok(Json(state.services.trakt.set_options(&auth.actor, body).await?))
}

/// Disconnect your Trakt account.
#[utoipa::path(delete, path = "/api/v1/users/me/trakt", operation_id = "disconnect_trakt", tag = "users",
    responses((status = 204)), security(("bearer_auth" = [])))]
pub(crate) async fn disconnect_trakt(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.services.trakt.disconnect(&auth.actor).await?;
    Ok(StatusCode::NO_CONTENT)
}
