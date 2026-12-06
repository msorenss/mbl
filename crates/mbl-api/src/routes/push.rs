//! Web push: the server's key, a browser subscribing to notices and a test notice.
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_service::push::{PushStatus, PushTestResult, SubscribeRequest, UnsubscribeRequest};

use crate::extract::AuthUser;
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/push", get(push_status))
        .route("/api/v1/push/subscriptions", post(subscribe_push).delete(unsubscribe_push))
        .route("/api/v1/push/test", post(test_push))
}

/// The server's push key and your devices that get notices.
#[utoipa::path(get, path = "/api/v1/push", tag = "users", operation_id = "push_status",
    responses((status = 200, body = PushStatus), (status = 401)))]
pub(crate) async fn push_status(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<PushStatus>, ApiError> {
    Ok(Json(state.services.push.status(&auth.actor).await?))
}

/// Get notices on this browser (the browser's `PushSubscription`).
#[utoipa::path(post, path = "/api/v1/push/subscriptions", tag = "users", operation_id = "subscribe_push",
    request_body = SubscribeRequest,
    responses((status = 204), (status = 401), (status = 422, description = "Not a push service MBL sends to, or bad keys")))]
pub(crate) async fn subscribe_push(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<SubscribeRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.push.subscribe(&auth.actor, req).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Stop notices on a browser of yours.
#[utoipa::path(delete, path = "/api/v1/push/subscriptions", tag = "users", operation_id = "unsubscribe_push",
    request_body = UnsubscribeRequest,
    responses((status = 204), (status = 401)))]
pub(crate) async fn unsubscribe_push(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(req): Json<UnsubscribeRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.push.unsubscribe(&auth.actor, &req.endpoint).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Send a test notice to every browser of yours that gets notices.
#[utoipa::path(post, path = "/api/v1/push/test", tag = "users", operation_id = "test_push",
    responses((status = 200, body = PushTestResult), (status = 401), (status = 409, description = "No device has notices turned on")))]
pub(crate) async fn test_push(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<PushTestResult>, ApiError> {
    Ok(Json(state.services.push.test(&auth.actor).await?))
}
