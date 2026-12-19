//! Karaoke rooms: the playing device hosts, others join with a code (see
//! `mbl_service::karaoke`).
use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::karaoke::{
    KaraokeClientMessage, KaraokeMembership, KaraokeRoom, KaraokeServerMessage,
};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use crate::error::ApiError;
use crate::extract::AuthUser;
use crate::routes::syncplay::user_name;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/karaoke/rooms", post(create_room))
        .route("/api/v1/karaoke/rooms/{code}", get(get_room))
        .route("/api/v1/karaoke/rooms/{code}/join", post(join_room))
        .route("/api/v1/karaoke/rooms/{code}/leave", post(leave_room))
        .route("/api/v1/karaoke/rooms/{code}/socket", get(room_socket))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateKaraokeRoomRequest {
    /// The song playing on the host.
    pub item_id: ItemId,
    #[serde(default)]
    pub position_ms: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeMemberRequest {
    pub member_id: String,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeSocketQuery {
    pub member_id: String,
}

/// Opens a karaoke room for the song playing on this device, which becomes the host.
#[utoipa::path(post, path = "/api/v1/karaoke/rooms", operation_id = "create_karaoke_room",
    tag = "karaoke", request_body = CreateKaraokeRoomRequest,
    responses((status = 201, body = KaraokeMembership), (status = 404), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn create_room(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<CreateKaraokeRoomRequest>,
) -> Result<(StatusCode, Json<KaraokeMembership>), ApiError> {
    let name = user_name(&state, &auth).await;
    let membership =
        state.services.karaoke.create(&auth.actor, &name, body.item_id, body.position_ms).await?;
    Ok((StatusCode::CREATED, Json(membership)))
}

/// The room behind a code (404 for a wrong code or a song one may not see).
#[utoipa::path(get, path = "/api/v1/karaoke/rooms/{code}", operation_id = "get_karaoke_room",
    tag = "karaoke", params(("code" = String, Path)),
    responses((status = 200, body = KaraokeRoom), (status = 404)), security(("bearer_auth" = [])))]
pub(crate) async fn get_room(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<KaraokeRoom>, ApiError> {
    Ok(Json(state.services.karaoke.get(&auth.actor, &code).await?))
}

/// Joins a room with its code.
#[utoipa::path(post, path = "/api/v1/karaoke/rooms/{code}/join", operation_id = "join_karaoke_room",
    tag = "karaoke", params(("code" = String, Path)),
    responses((status = 200, body = KaraokeMembership), (status = 404), (status = 409)),
    security(("bearer_auth" = [])))]
pub(crate) async fn join_room(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> Result<Json<KaraokeMembership>, ApiError> {
    let name = user_name(&state, &auth).await;
    Ok(Json(state.services.karaoke.join(&auth.actor, &name, &code).await?))
}

/// Leaves a room; the host leaving closes it.
#[utoipa::path(post, path = "/api/v1/karaoke/rooms/{code}/leave", operation_id = "leave_karaoke_room",
    tag = "karaoke", params(("code" = String, Path)), request_body = KaraokeMemberRequest,
    responses((status = 204), (status = 404)), security(("bearer_auth" = [])))]
pub(crate) async fn leave_room(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
    Json(body): Json<KaraokeMemberRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.karaoke.leave(&auth.actor, &code, &body.member_id)?;
    Ok(StatusCode::NO_CONTENT)
}

/// A member's channel: JSON `KaraokeClientMessage`s in, `KaraokeServerMessage`s out.
#[utoipa::path(get, path = "/api/v1/karaoke/rooms/{code}/socket", operation_id = "karaoke_room_socket",
    tag = "karaoke", params(("code" = String, Path), KaraokeSocketQuery),
    responses((status = 101, description = "Member WebSocket"), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn room_socket(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(code): Path<String>,
    Query(query): Query<KaraokeSocketQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let service = state.services.karaoke.clone();
    let mut connection = service.connect(&auth.actor, &code, &query.member_id)?;
    let ws = ws.protocols([crate::extract::WEBSOCKET_PROTOCOL]);
    Ok(ws.max_message_size(16_384).max_frame_size(16_384).on_upgrade(move |mut socket| async move {
        let mut ping = tokio::time::interval(std::time::Duration::from_secs(20));
        loop {
            tokio::select! {
                () = state.stop.cancelled() => break,
                message = connection.messages.recv() => {
                    let Some(message) = message else { break; };
                    let left = matches!(message, KaraokeServerMessage::Left { .. });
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
                        let Ok(message) = serde_json::from_str::<KaraokeClientMessage>(&text) else { continue; };
                        // A refused message (a member moving the song) is ignored, not fatal.
                        if let Err(mbl_core::Error::NotFound) =
                            service.handle(&auth.actor, &code, &query.member_id, message).await
                        {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                    _ => {}
                },
            }
        }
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
