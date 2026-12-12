//! Friend accounts across MBL servers (see `mbl_service::friends`).

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mbl_service::friends::{
    AcceptFriendRequest, AcceptFriendResponse, AddFriendServerRequest, Friend, FriendServer,
    FriendSignInCode, FriendTokenRequest, OpenFriendServer, RedeemFriendCodeRequest,
};

use crate::error::ApiError;
use crate::extract::{AuthUser, SecureCookies, client_ip, device_info};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/friends/accept", post(accept_friend))
        .route("/api/v1/friends/sign-in", post(friend_sign_in_code))
        .route("/api/v1/friends/redeem", post(redeem_friend_code))
        .route("/api/v1/friends/leave", post(friend_leaves))
        .route("/api/v1/friends", get(list_friends))
        .route("/api/v1/friends/{id}", delete(remove_friend))
        .route("/api/v1/friends/servers", get(friend_servers).post(add_friend_server))
        .route("/api/v1/friends/servers/{id}", delete(remove_friend_server))
        .route("/api/v1/friends/servers/{id}/open", post(open_friend_server))
}

/// Another MBL redeems a share invite for one of its users (public; limited like sign-in).
#[utoipa::path(post, path = "/api/v1/friends/accept", tag = "friends", security(),
    request_body = AcceptFriendRequest,
    responses((status = 200, body = AcceptFriendResponse), (status = 422), (status = 429)))]
pub async fn accept_friend(
    State(state): State<AppState>,
    extensions: axum::http::Extensions,
    Json(req): Json<AcceptFriendRequest>,
) -> Result<Json<AcceptFriendResponse>, ApiError> {
    state.login_limiter.check(&client_ip(&extensions), "\0friend")?;
    Ok(Json(state.services.friends.accept(req).await?))
}

/// A friend's server trades its token for a one-time sign-in code (public).
#[utoipa::path(post, path = "/api/v1/friends/sign-in", tag = "friends", security(),
    request_body = FriendTokenRequest,
    responses((status = 200, body = FriendSignInCode), (status = 401)))]
pub async fn friend_sign_in_code(
    State(state): State<AppState>,
    Json(req): Json<FriendTokenRequest>,
) -> Result<Json<FriendSignInCode>, ApiError> {
    Ok(Json(state.services.friends.sign_in_code(&req.token).await?))
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FriendSession {
    pub token: String,
}

/// The browser trades the one-time code for a session (public).
#[utoipa::path(post, path = "/api/v1/friends/redeem", tag = "friends", security(),
    request_body = RedeemFriendCodeRequest,
    responses((status = 200, body = FriendSession), (status = 401)))]
pub async fn redeem_friend_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    SecureCookies(secure): SecureCookies,
    Json(req): Json<RedeemFriendCodeRequest>,
) -> Result<Response, ApiError> {
    let device = device_info(&headers, None, None);
    let token = state.services.friends.redeem(req.code.trim(), &device).await?;
    let cookie = super::auth::session_cookie_for(&token, secure);
    let mut response = Json(FriendSession { token }).into_response();
    response.headers_mut().insert(axum::http::header::SET_COOKIE, cookie);
    Ok(response)
}

/// A friend's server says the friend left; their account here goes (public).
#[utoipa::path(post, path = "/api/v1/friends/leave", tag = "friends", security(),
    request_body = FriendTokenRequest,
    responses((status = 204), (status = 401)))]
pub async fn friend_leaves(
    State(state): State<AppState>,
    Json(req): Json<FriendTokenRequest>,
) -> Result<StatusCode, ApiError> {
    state.services.friends.leave(&req.token).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Friends from other servers (administrators).
#[utoipa::path(get, path = "/api/v1/friends", tag = "friends",
    responses((status = 200, body = Vec<Friend>), (status = 403)))]
pub async fn list_friends(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<Friend>>, ApiError> {
    Ok(Json(state.services.friends.list(&auth.actor).await?))
}

/// Ends a friendship: the friend's account here goes (administrators).
#[utoipa::path(delete, path = "/api/v1/friends/{id}", tag = "friends",
    params(("id" = i64, Path, description = "Friend id")),
    responses((status = 204), (status = 403), (status = 404)))]
pub async fn remove_friend(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.services.friends.remove(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Friends' servers this account can open.
#[utoipa::path(get, path = "/api/v1/friends/servers", tag = "friends",
    responses((status = 200, body = Vec<FriendServer>)))]
pub async fn friend_servers(
    State(state): State<AppState>,
    auth: AuthUser,
) -> Result<Json<Vec<FriendServer>>, ApiError> {
    Ok(Json(state.services.friends.servers(&auth.actor).await?))
}

/// Joins a friend's server with the friend link its administrator sent.
#[utoipa::path(post, path = "/api/v1/friends/servers", tag = "friends",
    request_body = AddFriendServerRequest,
    responses((status = 200, body = FriendServer), (status = 403), (status = 422), (status = 503)))]
pub async fn add_friend_server(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    extensions: axum::http::Extensions,
    Json(req): Json<AddFriendServerRequest>,
) -> Result<Json<FriendServer>, ApiError> {
    let me = state.services.auth.me(&auth.actor).await?;
    let own = mbl_service::http_base::request_base_url(
        &headers,
        &extensions,
        &state.info.listen.public_url,
    )
    .and_then(|base| reqwest_host(&base))
    .unwrap_or_else(|| "another MBL".into());
    let server =
        state.services.friends.add_server(&auth.actor, req, &me.display_name, &own).await?;
    Ok(Json(server))
}

fn reqwest_host(base: &str) -> Option<String> {
    base.split("://").nth(1).map(|rest| rest.trim_end_matches('/').to_string())
}

/// A link that opens a friend's server signed in (once, within two minutes).
#[utoipa::path(post, path = "/api/v1/friends/servers/{id}/open", tag = "friends",
    params(("id" = i64, Path, description = "Friend's server id")),
    responses((status = 200, body = OpenFriendServer), (status = 404), (status = 503)))]
pub async fn open_friend_server(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> Result<Json<OpenFriendServer>, ApiError> {
    Ok(Json(state.services.friends.open(&auth.actor, id).await?))
}

/// Leaves a friend's server (tells it, then forgets it here).
#[utoipa::path(delete, path = "/api/v1/friends/servers/{id}", tag = "friends",
    params(("id" = i64, Path, description = "Friend's server id")),
    responses((status = 204), (status = 404)))]
pub async fn remove_friend_server(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.services.friends.remove_server(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
