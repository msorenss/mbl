//! Deleting films, shows, seasons and episodes from disk (admin).

use axum::Json;
use axum::extract::{Path, Query, State};
use mbl_core::ItemId;
use mbl_service::deletion::{DeletionPlan, DeletionResult};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::error::ApiError;
use crate::extract::AdminUser;
use crate::state::AppState;

/// What deleting a title would remove: files, whole folders, space and catalogue entries, or
/// why it cannot be deleted.
#[utoipa::path(get, path = "/api/v1/items/{id}/deletion", operation_id = "preview_item_deletion", tag = "library",
    params(("id" = i64, Path, description = "Film, show, season or episode")),
    responses((status = 200, body = DeletionPlan), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn preview_deletion(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<ItemId>,
) -> Result<Json<DeletionPlan>, ApiError> {
    Ok(Json(state.services.deletion.preview(&auth.actor, id).await?))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct DeleteItemQuery {
    /// Also stop Radarr/Sonarr monitoring the title (when they have it), so it is not
    /// downloaded again. If that fails, nothing is deleted.
    #[serde(default)]
    unmonitor: bool,
}

/// Delete a title's files from disk and remove it from the library. Seasons and shows left
/// empty go too. This cannot be undone.
#[utoipa::path(delete, path = "/api/v1/items/{id}", operation_id = "delete_item", tag = "library",
    params(("id" = i64, Path, description = "Film, show, season or episode"), DeleteItemQuery),
    responses((status = 200, body = DeletionResult), (status = 403), (status = 404),
        (status = 409, description = "Cannot be deleted, or a file could not be removed"),
        (status = 503, description = "Radarr/Sonarr did not stop monitoring; nothing was deleted")),
    security(("bearer_auth" = [])))]
pub(crate) async fn delete_item(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(id): Path<ItemId>,
    Query(query): Query<DeleteItemQuery>,
) -> Result<Json<DeletionResult>, ApiError> {
    Ok(Json(state.services.deletion.delete(&auth.actor, id, query.unmonitor).await?))
}
