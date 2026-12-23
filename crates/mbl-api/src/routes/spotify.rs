//! A person's Spotify playlists made into MBL's own lists, and a remote for Spotify (see `mbl_service::spotify`).

use axum::extract::{Path, Query, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_service::spotify::{
    CALLBACK_PATH, ImportSpotifyPlaylist, STATE_COOKIE, SpotifyCommand, SpotifyDevice,
    SpotifyImported, SpotifyOutcome, SpotifyPlayerState, SpotifyPlayerToken, SpotifyPlaylist,
    SpotifyPlaylistDetail, SpotifySettings, SpotifyStatus, StartedSpotify, UpdateSpotifySettings,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::error::ApiError;
use crate::extract::{AdminUser, AuthUser, SecureCookies};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/spotify", get(get_spotify_settings).put(update_spotify_settings))
        .route("/api/v1/users/me/spotify", get(spotify_status).delete(disconnect_spotify))
        .route("/api/v1/users/me/spotify/connect", post(connect_spotify))
        .route("/api/v1/users/me/spotify/playlists", get(spotify_playlists))
        .route("/api/v1/users/me/spotify/playlists/{id}", get(spotify_playlist))
        .route("/api/v1/users/me/spotify/playlists/{id}/import", post(import_spotify_playlist))
        .route("/api/v1/users/me/spotify/player", get(spotify_player).post(control_spotify))
        .route("/api/v1/users/me/spotify/player/token", post(spotify_player_token))
        .route("/api/v1/users/me/spotify/player/devices", get(spotify_devices))
        .route(CALLBACK_PATH, get(spotify_callback))
}

fn base(state: &AppState, headers: &HeaderMap, extensions: &Extensions) -> String {
    mbl_service::http_base::request_base_url(headers, extensions, &state.info.listen.public_url)
        .unwrap_or_default()
}

fn state_cookie(value: &str, max_age: u64, secure: bool) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{STATE_COOKIE}={value}; Path={CALLBACK_PATH}; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// The server's Spotify app (administrators).
#[utoipa::path(get, path = "/api/v1/system/spotify", operation_id = "get_spotify_settings", tag = "system",
    responses((status = 200, body = SpotifySettings), (status = 403)), security(("bearer_auth" = [])))]
pub(crate) async fn get_spotify_settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
) -> Result<Json<SpotifySettings>, ApiError> {
    let base = base(&state, &headers, &extensions);
    Ok(Json(state.services.spotify.settings(&auth.actor, &base).await?))
}

/// Save or remove the Spotify app's client ID (administrators). A change disconnects everyone.
#[utoipa::path(put, path = "/api/v1/system/spotify", operation_id = "update_spotify_settings", tag = "system",
    request_body = UpdateSpotifySettings,
    responses((status = 200, body = SpotifySettings), (status = 403), (status = 422)), security(("bearer_auth" = [])))]
pub(crate) async fn update_spotify_settings(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    Json(body): Json<UpdateSpotifySettings>,
) -> Result<Json<SpotifySettings>, ApiError> {
    let base = base(&state, &headers, &extensions);
    Ok(Json(state.services.spotify.update_settings(&auth.actor, body, &base).await?))
}

/// My Spotify connection.
#[utoipa::path(get, path = "/api/v1/users/me/spotify", operation_id = "spotify_status", tag = "music",
    responses((status = 200, body = SpotifyStatus)), security(("bearer_auth" = [])))]
pub(crate) async fn spotify_status(
    auth: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
) -> Result<Json<SpotifyStatus>, ApiError> {
    let base = base(&state, &headers, &extensions);
    Ok(Json(state.services.spotify.status(&auth.actor, &base).await?))
}

/// Start connecting my Spotify account: the address to open, and a short state cookie.
#[utoipa::path(post, path = "/api/v1/users/me/spotify/connect", operation_id = "connect_spotify", tag = "music",
    responses((status = 200, body = StartedSpotify), (status = 403), (status = 422)), security(("bearer_auth" = [])))]
pub(crate) async fn connect_spotify(
    auth: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    extensions: Extensions,
    SecureCookies(secure): SecureCookies,
) -> Result<Response, ApiError> {
    let base = base(&state, &headers, &extensions);
    let started = state.services.spotify.start(&auth.actor, &base).await?;
    let cookie = state_cookie(&started.state, 600, secure);
    let mut response = Json(started).into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}

/// Disconnect my Spotify account and delete what MBL keeps about it.
#[utoipa::path(delete, path = "/api/v1/users/me/spotify", operation_id = "disconnect_spotify", tag = "music",
    responses((status = 204)), security(("bearer_auth" = [])))]
pub(crate) async fn disconnect_spotify(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    state.services.spotify.disconnect(&auth.actor).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct SpotifyCallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
}

/// Where Spotify sends the browser back (public). Redirects into the web app.
#[utoipa::path(get, path = "/api/v1/spotify/callback", operation_id = "spotify_callback", tag = "music", security(),
    params(SpotifyCallbackQuery), responses((status = 303)))]
pub(crate) async fn spotify_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    SecureCookies(secure): SecureCookies,
    Query(q): Query<SpotifyCallbackQuery>,
) -> Response {
    let cookie = super::oidc::cookie(&headers, STATE_COOKIE);
    let outcome = state
        .services
        .spotify
        .callback(q.state.as_deref(), q.code.as_deref(), q.error.as_deref(), cookie.as_deref())
        .await;
    let location = match outcome {
        SpotifyOutcome::Connected => "/spotify".to_owned(),
        SpotifyOutcome::Failed(reason) => format!("/spotify?problem={reason}"),
    };
    let mut response = StatusCode::SEE_OTHER.into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::LOCATION,
        HeaderValue::from_str(&location).unwrap_or(HeaderValue::from_static("/spotify")),
    );
    headers.insert(header::SET_COOKIE, state_cookie("", 0, secure));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response
}

/// My saved songs and playlists on Spotify.
#[utoipa::path(get, path = "/api/v1/users/me/spotify/playlists", operation_id = "spotify_playlists", tag = "music",
    responses((status = 200, body = Vec<SpotifyPlaylist>), (status = 409), (status = 503)), security(("bearer_auth" = [])))]
pub(crate) async fn spotify_playlists(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<SpotifyPlaylist>>, ApiError> {
    Ok(Json(state.services.spotify.playlists(&auth.actor).await?))
}

/// The songs of one of my Spotify playlists, and which of them MBL has to play or to sing.
#[utoipa::path(get, path = "/api/v1/users/me/spotify/playlists/{id}", operation_id = "spotify_playlist", tag = "music",
    params(("id" = String, Path, description = "Spotify's playlist id, or `saved`")),
    responses((status = 200, body = SpotifyPlaylistDetail), (status = 409), (status = 422), (status = 503)), security(("bearer_auth" = [])))]
pub(crate) async fn spotify_playlist(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SpotifyPlaylistDetail>, ApiError> {
    Ok(Json(state.services.spotify.playlist(&auth.actor, &id).await?))
}

/// Make an MBL playlist or karaoke list of the songs MBL has from a Spotify playlist.
#[utoipa::path(post, path = "/api/v1/users/me/spotify/playlists/{id}/import", operation_id = "import_spotify_playlist", tag = "music",
    params(("id" = String, Path)), request_body = ImportSpotifyPlaylist,
    responses((status = 200, body = SpotifyImported), (status = 409), (status = 422), (status = 503)), security(("bearer_auth" = [])))]
pub(crate) async fn import_spotify_playlist(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ImportSpotifyPlaylist>,
) -> Result<Json<SpotifyImported>, ApiError> {
    Ok(Json(state.services.spotify.import(&auth.actor, &id, body).await?))
}

/// What Spotify plays for me, on any device.
#[utoipa::path(get, path = "/api/v1/users/me/spotify/player", operation_id = "spotify_player", tag = "music",
    responses((status = 200, body = SpotifyPlayerState), (status = 409), (status = 429), (status = 503)), security(("bearer_auth" = [])))]
pub(crate) async fn spotify_player(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<SpotifyPlayerState>, ApiError> {
    Ok(Json(state.services.spotify.player(&auth.actor).await?))
}

/// One press on the Spotify remote (needs Spotify Premium).
#[utoipa::path(post, path = "/api/v1/users/me/spotify/player", operation_id = "control_spotify", tag = "music",
    request_body = SpotifyCommand,
    responses((status = 204), (status = 409, description = "Nothing to control, or not allowed right now"),
        (status = 422), (status = 429), (status = 503)), security(("bearer_auth" = [])))]
pub(crate) async fn control_spotify(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(body): Json<SpotifyCommand>,
) -> Result<StatusCode, ApiError> {
    state.services.spotify.command(&auth.actor, body).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// My devices with Spotify open.
#[utoipa::path(get, path = "/api/v1/users/me/spotify/player/devices", operation_id = "spotify_devices", tag = "music",
    responses((status = 200, body = Vec<SpotifyDevice>), (status = 409), (status = 429), (status = 503)), security(("bearer_auth" = [])))]
pub(crate) async fn spotify_devices(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<SpotifyDevice>>, ApiError> {
    Ok(Json(state.services.spotify.devices(&auth.actor).await?))
}

/// Access to Spotify for its own player in my browser, where an administrator allows it.
#[utoipa::path(post, path = "/api/v1/users/me/spotify/player/token", operation_id = "spotify_player_token", tag = "music",
    responses((status = 200, body = SpotifyPlayerToken), (status = 409, description = "Turned off, or not approved on Spotify"),
        (status = 503)), security(("bearer_auth" = [])))]
pub(crate) async fn spotify_player_token(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, ApiError> {
    let token = state.services.spotify.player_token(&auth.actor).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(token)))
}
