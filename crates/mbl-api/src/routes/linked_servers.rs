//! Linked MBL servers: their players, remote control and playing from their libraries.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mbl_service::linked_servers::{
    AddLinkedServerRequest, LinkedCastProgress, LinkedCastRequest, LinkedCastStream,
    LinkedContinueWatching, LinkedItem, LinkedPlayRequest, LinkedPlayerCommand, LinkedServer,
    LinkedServerView, MyLinkedServer, SetLinkedTokenRequest,
};
use serde::Deserialize;

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/linked-servers", get(list_linked_servers).post(add_linked_server))
        .route("/api/v1/system/linked-servers/{id}", delete(remove_linked_server))
        .route("/api/v1/linked-servers", get(linked_server_overview))
        .route("/api/v1/linked-servers/names", get(linked_server_names))
        .route("/api/v1/linked-servers/mine", get(my_linked_servers))
        .route("/api/v1/linked-servers/continue-watching", get(linked_continue_watching))
        .route("/api/v1/linked-servers/{id}/cast", post(start_linked_cast))
        .route("/api/v1/linked-servers/{id}/cast/{session}", post(linked_cast_progress))
        .route(
            "/api/v1/linked-servers/{id}/my-token",
            axum::routing::put(set_my_linked_token).delete(remove_my_linked_token),
        )
        .route("/api/v1/linked-servers/{id}/search", get(search_linked_server))
        .route("/api/v1/linked-servers/{id}/players/{player}/command", post(command_linked_player))
        .route("/api/v1/linked-servers/{id}/players/{player}/play", post(play_on_linked_player))
        .route("/api/v1/linked-servers/{id}/players/{player}/comments", get(linked_player_comments))
}

/// Linked servers (admin). Tokens are never returned.
#[utoipa::path(get, path = "/api/v1/system/linked-servers", tag = "linked-servers",
    responses((status = 200, body = [LinkedServer]), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn list_linked_servers(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<LinkedServer>>, ApiError> {
    Ok(Json(state.services.linked_servers.list(&auth.actor).await?))
}

/// Link another MBL (admin). The token is checked against it first.
#[utoipa::path(post, path = "/api/v1/system/linked-servers", tag = "linked-servers",
    request_body = AddLinkedServerRequest,
    responses((status = 200, body = LinkedServer), (status = 403), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn add_linked_server(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<AddLinkedServerRequest>,
) -> Result<Json<LinkedServer>, ApiError> {
    Ok(Json(state.services.linked_servers.add(&auth.actor, body).await?))
}

/// Remove a link (admin). Revoke the token on the other server as well.
#[utoipa::path(delete, path = "/api/v1/system/linked-servers/{id}", tag = "linked-servers",
    params(("id" = String, Path)),
    responses((status = 204), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_linked_server(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.linked_servers.remove(&auth.actor, &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Linked servers you may use, with their players right now.
#[utoipa::path(get, path = "/api/v1/linked-servers", tag = "linked-servers",
    responses((status = 200, body = [LinkedServerView])),
    security(("bearer_auth" = [])))]
pub(crate) async fn linked_server_overview(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<LinkedServerView>>, ApiError> {
    Ok(Json(state.services.linked_servers.overview(&auth.actor).await?))
}

/// Linked servers you may use, by name and address only (for switching servers).
#[utoipa::path(get, path = "/api/v1/linked-servers/names", tag = "linked-servers",
    responses((status = 200, body = [LinkedServer])),
    security(("bearer_auth" = [])))]
pub(crate) async fn linked_server_names(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<LinkedServer>>, ApiError> {
    Ok(Json(state.services.linked_servers.names(&auth.actor).await?))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LinkedSearchQuery {
    pub q: String,
}

/// Search a linked server's library.
#[utoipa::path(get, path = "/api/v1/linked-servers/{id}/search", tag = "linked-servers",
    params(("id" = String, Path), LinkedSearchQuery),
    responses((status = 200, body = [LinkedItem]), (status = 404), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn search_linked_server(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<LinkedSearchQuery>,
) -> Result<Json<Vec<LinkedItem>>, ApiError> {
    Ok(Json(state.services.linked_servers.search(&auth.actor, &id, &query.q).await?))
}

/// Pause, resume, stop, seek or set the volume on a linked server's player.
#[utoipa::path(post, path = "/api/v1/linked-servers/{id}/players/{player}/command",
    tag = "linked-servers",
    params(("id" = String, Path), ("player" = String, Path)),
    request_body = LinkedPlayerCommand,
    responses((status = 204), (status = 404), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn command_linked_player(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, player)): Path<(String, String)>,
    Json(body): Json<LinkedPlayerCommand>,
) -> Result<StatusCode, ApiError> {
    state.services.linked_servers.command(&auth.actor, &id, &player, body).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Play a title from the linked server's library on one of its players.
#[utoipa::path(post, path = "/api/v1/linked-servers/{id}/players/{player}/play",
    tag = "linked-servers",
    params(("id" = String, Path), ("player" = String, Path)),
    request_body = LinkedPlayRequest,
    responses((status = 204), (status = 404), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn play_on_linked_player(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, player)): Path<(String, String)>,
    Json(body): Json<LinkedPlayRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.linked_servers.play(&auth.actor, &id, &player, body).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What companions say about what a linked server's player plays.
#[utoipa::path(get, path = "/api/v1/linked-servers/{id}/players/{player}/comments",
    tag = "linked-servers",
    params(("id" = String, Path), ("player" = String, Path),
        crate::routes::players::PlayerCommentsQuery),
    responses((status = 200, body = mbl_service::PlayerComments), (status = 404), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn linked_player_comments(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, player)): Path<(String, String)>,
    Query(query): Query<crate::routes::players::PlayerCommentsQuery>,
) -> Result<Json<mbl_service::PlayerComments>, ApiError> {
    Ok(Json(
        state
            .services
            .linked_servers
            .player_comments(&auth.actor, &id, &player, query.after_id)
            .await?,
    ))
}

/// Linked servers you may use, and whether you added your own token on each.
#[utoipa::path(get, path = "/api/v1/linked-servers/mine", tag = "linked-servers",
    responses((status = 200, body = [MyLinkedServer])),
    security(("bearer_auth" = [])))]
pub(crate) async fn my_linked_servers(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<MyLinkedServer>>, ApiError> {
    Ok(Json(state.services.linked_servers.mine(&auth.actor).await?))
}

/// What you have started on each linked server ("Continue watching" there), read with your own
/// token on it (administrators: the link's token when they have none).
#[utoipa::path(get, path = "/api/v1/linked-servers/continue-watching", tag = "linked-servers",
    responses((status = 200, body = [LinkedContinueWatching])),
    security(("bearer_auth" = [])))]
pub(crate) async fn linked_continue_watching(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<LinkedContinueWatching>>, ApiError> {
    Ok(Json(state.services.linked_servers.continue_watching(&auth.actor).await?))
}

/// Save your own token on a linked server (made there while signed in as yourself, scope read).
/// It is checked first and never shown again.
#[utoipa::path(put, path = "/api/v1/linked-servers/{id}/my-token", tag = "linked-servers",
    params(("id" = String, Path)),
    request_body = SetLinkedTokenRequest,
    responses((status = 204), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn set_my_linked_token(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetLinkedTokenRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.linked_servers.set_own_token(&auth.actor, &id, Some(&body.token)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Forget your own token on a linked server.
#[utoipa::path(delete, path = "/api/v1/linked-servers/{id}/my-token", tag = "linked-servers",
    params(("id" = String, Path)),
    responses((status = 204), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_my_linked_token(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.linked_servers.set_own_token(&auth.actor, &id, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Start a stream of a linked server's title for a Cast receiver this browser's sender controls.
/// The receiver plays from the linked server.
#[utoipa::path(post, path = "/api/v1/linked-servers/{id}/cast", tag = "linked-servers",
    params(("id" = String, Path)),
    request_body = LinkedCastRequest,
    responses((status = 200, body = LinkedCastStream), (status = 404), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn start_linked_cast(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<LinkedCastRequest>,
) -> Result<Json<LinkedCastStream>, ApiError> {
    Ok(Json(state.services.linked_servers.cast_start(&auth.actor, &id, body).await?))
}

/// Report a linked cast stream's position (keeps it open), or end it with `stop`.
#[utoipa::path(post, path = "/api/v1/linked-servers/{id}/cast/{session}", tag = "linked-servers",
    params(("id" = String, Path), ("session" = String, Path)),
    request_body = LinkedCastProgress,
    responses((status = 204), (status = 404), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn linked_cast_progress(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, session)): Path<(String, String)>,
    Json(body): Json<LinkedCastProgress>,
) -> Result<StatusCode, ApiError> {
    state.services.linked_servers.cast_progress(&auth.actor, &id, &session, body).await?;
    Ok(StatusCode::NO_CONTENT)
}
