//! Watching together: groups that play one title in step (see `mbl_service::syncplay`).

use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::syncplay::{
    WatchClientMessage, WatchGroup, WatchGroupSummary, WatchMembership, WatchServerMessage,
};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/syncplay/groups", get(list_groups).post(create_group))
        .route("/api/v1/syncplay/groups/{id}", get(get_group).delete(end_group))
        .route("/api/v1/syncplay/groups/{id}/join", post(join_group))
        .route("/api/v1/syncplay/groups/{id}/leave", post(leave_group))
        .route("/api/v1/syncplay/groups/{id}/queue", put(set_group_queue))
        .route("/api/v1/syncplay/groups/{id}/settings", put(set_group_settings))
        .route("/api/v1/syncplay/groups/{id}/socket", get(group_socket))
}

/// The name others see for this account.
pub(crate) async fn user_name(state: &AppState, auth: &AuthUser) -> String {
    sqlx::query_scalar::<_, String>(
        "SELECT CASE WHEN TRIM(display_name) <> '' THEN display_name ELSE username END
         FROM users WHERE id = ?",
    )
    .bind(auth.actor.user_id.0)
    .fetch_optional(&state.db.read)
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| "Viewer".into())
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateWatchGroupRequest {
    /// Shown in the list of groups; empty gives "<your name> · <title>".
    #[serde(default)]
    pub name: String,
    /// Titles to play in order (episodes, tracks, films), 1–500.
    pub queue: Vec<ItemId>,
    /// Where in the queue to start.
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub start_ms: i64,
    /// Only the host (and admins) may play, pause and seek.
    #[serde(default)]
    pub only_host_controls: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchMemberRequest {
    /// From joining or creating the group.
    pub member_id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetWatchQueueRequest {
    pub member_id: String,
    pub queue: Vec<ItemId>,
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub start_ms: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WatchGroupSettingsRequest {
    pub only_host_controls: bool,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct WatchSocketQuery {
    pub member_id: String,
}

/// Groups one may join: those whose current title one may see.
#[utoipa::path(get, path = "/api/v1/syncplay/groups",
    responses((status = 200, body = Vec<WatchGroupSummary>)), security(("bearer_auth" = [])))]
pub(crate) async fn list_groups(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<WatchGroupSummary>>, ApiError> {
    Ok(Json(state.services.syncplay.list(&auth.actor).await?))
}

/// Starts a group with the caller as host and first member.
#[utoipa::path(post, path = "/api/v1/syncplay/groups", request_body = CreateWatchGroupRequest,
    responses((status = 201, body = WatchMembership), (status = 404), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn create_group(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<CreateWatchGroupRequest>,
) -> Result<(StatusCode, Json<WatchMembership>), ApiError> {
    let name = user_name(&state, &auth).await;
    let membership = state
        .services
        .syncplay
        .create(
            &auth.actor,
            &name,
            &body.name,
            body.queue,
            body.index,
            body.start_ms,
            body.only_host_controls,
        )
        .await?;
    Ok((StatusCode::CREATED, Json(membership)))
}

#[utoipa::path(get, path = "/api/v1/syncplay/groups/{id}", params(("id" = String, Path)),
    responses((status = 200, body = WatchGroup), (status = 404)), security(("bearer_auth" = [])))]
pub(crate) async fn get_group(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WatchGroup>, ApiError> {
    Ok(Json(state.services.syncplay.get(&auth.actor, &id).await?))
}

/// Ends a group (its host or an admin).
#[utoipa::path(delete, path = "/api/v1/syncplay/groups/{id}", params(("id" = String, Path)),
    responses((status = 204), (status = 403), (status = 404)), security(("bearer_auth" = [])))]
pub(crate) async fn end_group(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state.services.syncplay.end(&auth.actor, &id)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post, path = "/api/v1/syncplay/groups/{id}/join", params(("id" = String, Path)),
    responses((status = 200, body = WatchMembership), (status = 404), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn join_group(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<WatchMembership>, ApiError> {
    let name = user_name(&state, &auth).await;
    Ok(Json(state.services.syncplay.join(&auth.actor, &name, &id).await?))
}

#[utoipa::path(post, path = "/api/v1/syncplay/groups/{id}/leave", params(("id" = String, Path)),
    request_body = WatchMemberRequest, responses((status = 204), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn leave_group(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<WatchMemberRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.syncplay.leave(&auth.actor, &id, &body.member_id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves the group to other titles. Members who may not see the new title leave.
#[utoipa::path(put, path = "/api/v1/syncplay/groups/{id}/queue", params(("id" = String, Path)),
    request_body = SetWatchQueueRequest,
    responses((status = 200, body = WatchGroup), (status = 403), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn set_group_queue(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetWatchQueueRequest>,
) -> Result<Json<WatchGroup>, ApiError> {
    Ok(Json(
        state
            .services
            .syncplay
            .set_queue(&auth.actor, &id, &body.member_id, body.queue, body.index, body.start_ms)
            .await?,
    ))
}

#[utoipa::path(put, path = "/api/v1/syncplay/groups/{id}/settings", params(("id" = String, Path)),
    request_body = WatchGroupSettingsRequest,
    responses((status = 204), (status = 403), (status = 404)), security(("bearer_auth" = [])))]
pub(crate) async fn set_group_settings(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<WatchGroupSettingsRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.syncplay.set_settings(&auth.actor, &id, body.only_host_controls)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A member's channel: JSON `WatchClientMessage`s in, `WatchServerMessage`s out.
#[utoipa::path(get, path = "/api/v1/syncplay/groups/{id}/socket",
    params(("id" = String, Path), WatchSocketQuery),
    responses((status = 101, description = "Member WebSocket"), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn group_socket(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<WatchSocketQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let service = state.services.syncplay.clone();
    let mut connection = service.connect(&auth.actor, &id, &query.member_id)?;
    let ws = ws.protocols([crate::extract::WEBSOCKET_PROTOCOL]);
    Ok(ws.max_message_size(16_384).max_frame_size(16_384).on_upgrade(move |mut socket| async move {
        let mut ping = tokio::time::interval(std::time::Duration::from_secs(20));
        loop {
            tokio::select! {
                () = state.stop.cancelled() => break,
                message = connection.messages.recv() => {
                    let Some(message) = message else { break; };
                    let left = matches!(message, WatchServerMessage::Left { .. });
                    let Ok(json) = serde_json::to_string(&message) else { break; };
                    if socket.send(Message::Text(json.into())).await.is_err() || left { break; }
                },
                _ = ping.tick() => {
                    let active = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ? AND user_id = ? AND expires_at > ?)")
                        .bind(auth.session_id.0).bind(auth.actor.user_id.0).bind(mbl_core::time::now_ms())
                        .fetch_one(&state.db.read).await.unwrap_or(false);
                    if !active || socket.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
                },
                incoming = socket.recv() => match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let Ok(message) = serde_json::from_str::<WatchClientMessage>(&text) else { continue; };
                        if service.handle(&auth.actor, &id, &query.member_id, message).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                    _ => {}
                },
            }
        }
        // Close properly, so the last message (why the member left) is read before the
        // connection goes; a dropped socket can reset it first (Windows does).
        let close = axum::extract::ws::CloseFrame { code: 1000, reason: "".into() };
        if socket.send(Message::Close(Some(close))).await.is_ok() {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while let Some(Ok(message)) = socket.recv().await {
                    if matches!(message, Message::Close(_)) {
                        break;
                    }
                }
            })
            .await;
        }
    }))
}
