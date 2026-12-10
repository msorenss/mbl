//! The statistics page: plays per user, title, device and delivery.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use mbl_service::stats::{Statistics, StatsQuery};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/v1/stats", get(get_statistics))
}

/// Playback statistics for the last `days`. Administrators see everyone (or one user with
/// `userId`); members see only their own.
#[utoipa::path(get, path = "/api/v1/stats", operation_id = "get_statistics", tag = "system",
    params(StatsQuery),
    responses((status = 200, body = Statistics), (status = 403, description = "A member asked for someone else")),
    security(("bearer_auth" = [])))]
pub(crate) async fn get_statistics(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(q): Query<StatsQuery>,
) -> Result<Json<Statistics>, ApiError> {
    Ok(Json(state.services.stats.get(&auth.actor, &q).await?))
}
