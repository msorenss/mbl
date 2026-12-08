//! Each user's own TMDB account (ratings both ways) and MDBList account (ratings and watch
//! history sent there).

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_service::mdblist_sync::{MdbListAccountStatus, MdbListSyncReport, UpdateMdbListAccount};
use mbl_service::tmdb_account::{RatingSyncReport, TmdbAccountStatus};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/users/me/tmdb", get(tmdb_status).delete(disconnect_tmdb))
        .route("/api/v1/users/me/tmdb/connect", post(connect_tmdb))
        .route("/api/v1/users/me/tmdb/finish", post(finish_tmdb))
        .route("/api/v1/users/me/tmdb/sync", post(sync_tmdb))
        .route(
            "/api/v1/users/me/mdblist",
            get(mdblist_status).put(update_mdblist).delete(disconnect_mdblist),
        )
        .route("/api/v1/users/me/mdblist/sync", post(sync_mdblist))
}

/// Your TMDB account connection.
#[utoipa::path(get, path = "/api/v1/users/me/tmdb", operation_id = "tmdb_account_status", tag = "users",
    responses((status = 200, body = TmdbAccountStatus)), security(("bearer_auth" = [])))]
pub(crate) async fn tmdb_status(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<TmdbAccountStatus>, ApiError> {
    Ok(Json(state.services.tmdb_account.status(&auth.actor).await?))
}

/// Start connecting your TMDB account: approve MBL on the returned themoviedb.org page.
#[utoipa::path(post, path = "/api/v1/users/me/tmdb/connect", operation_id = "connect_tmdb_account", tag = "users",
    responses((status = 200, body = TmdbAccountStatus), (status = 403), (status = 409), (status = 422, description = "No TMDB API key"), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn connect_tmdb(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<TmdbAccountStatus>, ApiError> {
    Ok(Json(state.services.tmdb_account.start_connect(&auth.actor).await?))
}

/// Finish connecting after approving MBL on themoviedb.org.
#[utoipa::path(post, path = "/api/v1/users/me/tmdb/finish", operation_id = "finish_tmdb_account", tag = "users",
    responses((status = 200, body = TmdbAccountStatus), (status = 422, description = "Not approved yet or expired")),
    security(("bearer_auth" = [])))]
pub(crate) async fn finish_tmdb(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<TmdbAccountStatus>, ApiError> {
    Ok(Json(state.services.tmdb_account.finish_connect(&auth.actor).await?))
}

/// Sync your ratings with TMDB now (the server also does it every hour).
#[utoipa::path(post, path = "/api/v1/users/me/tmdb/sync", operation_id = "sync_tmdb_account", tag = "users",
    responses((status = 200, body = RatingSyncReport), (status = 422, description = "Not connected"), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn sync_tmdb(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<RatingSyncReport>, ApiError> {
    Ok(Json(state.services.tmdb_account.sync_mine(&auth.actor).await?))
}

/// Disconnect your TMDB account.
#[utoipa::path(delete, path = "/api/v1/users/me/tmdb", operation_id = "disconnect_tmdb_account", tag = "users",
    responses((status = 204)), security(("bearer_auth" = [])))]
pub(crate) async fn disconnect_tmdb(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.services.tmdb_account.disconnect(&auth.actor).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Your MDBList connection (the API key is never returned).
#[utoipa::path(get, path = "/api/v1/users/me/mdblist", operation_id = "mdblist_account_status", tag = "users",
    responses((status = 200, body = MdbListAccountStatus)), security(("bearer_auth" = [])))]
pub(crate) async fn mdblist_status(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<MdbListAccountStatus>, ApiError> {
    Ok(Json(state.services.mdblist_sync.status(&auth.actor).await?))
}

/// Connect MDBList with your API key, or change what is sent there.
#[utoipa::path(put, path = "/api/v1/users/me/mdblist", operation_id = "update_mdblist_account", tag = "users",
    request_body = UpdateMdbListAccount,
    responses((status = 200, body = MdbListAccountStatus), (status = 403), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn update_mdblist(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Json(body): Json<UpdateMdbListAccount>,
) -> Result<Json<MdbListAccountStatus>, ApiError> {
    Ok(Json(state.services.mdblist_sync.update(&auth.actor, body).await?))
}

/// Send your ratings and watch history to MDBList now (the server also does it every hour).
#[utoipa::path(post, path = "/api/v1/users/me/mdblist/sync", operation_id = "sync_mdblist_account", tag = "users",
    responses((status = 200, body = MdbListSyncReport), (status = 422, description = "Not connected"), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn sync_mdblist(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<MdbListSyncReport>, ApiError> {
    Ok(Json(state.services.mdblist_sync.sync_mine(&auth.actor).await?))
}

/// Disconnect MDBList (forgets your API key).
#[utoipa::path(delete, path = "/api/v1/users/me/mdblist", operation_id = "disconnect_mdblist_account", tag = "users",
    responses((status = 204)), security(("bearer_auth" = [])))]
pub(crate) async fn disconnect_mdblist(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.services.mdblist_sync.disconnect(&auth.actor).await?;
    Ok(StatusCode::NO_CONTENT)
}
