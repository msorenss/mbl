//! Karaoke rooms: the playing device hosts, others join with a code (see
//! `mbl_service::karaoke`).
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::ItemId;
use mbl_service::karaoke::{
    Caller, KaraokeClientMessage, KaraokeConnection, KaraokeGuestMembership, KaraokeHighScore,
    KaraokeMembership, KaraokeRoom, KaraokeServerMessage, KaraokeService,
};
use mbl_service::karaoke_history::{
    KaraokeHistory, KaraokeHistoryQuery, KaraokeTop, KaraokeTopQuery,
};
use mbl_service::karaoke_search::{
    KaraokeSearchAnswer, KaraokeSearchQuery, KaraokeSourceStatus, KaraokeVideo, KaraokeVideoQuery,
};
use mbl_service::song_book::SongBook;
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
        .route("/api/v1/karaoke/rooms/{code}/guest", post(join_as_guest))
        .route("/api/v1/karaoke/guest", get(guest_room))
        .route("/api/v1/karaoke/guest/leave", post(guest_leave))
        .route("/api/v1/karaoke/guest/lyrics", get(guest_lyrics))
        .route("/api/v1/karaoke/guest/song", get(guest_song))
        .route("/api/v1/karaoke/guest/info", get(guest_info))
        .route("/api/v1/karaoke/guest/cover", get(guest_cover))
        .route("/api/v1/karaoke/guest/socket", get(guest_socket))
        .route("/api/v1/items/{id}/karaoke/scores", get(high_scores))
        .route("/api/v1/karaoke/book", get(song_book))
        .route("/api/v1/karaoke/search", get(search))
        .route("/api/v1/karaoke/search/sources", get(search_sources))
        .route("/api/v1/karaoke/search/videos", get(search_videos))
        .route("/api/v1/karaoke/history", get(history))
        .route("/api/v1/karaoke/top", get(top))
        .route("/api/v1/karaoke/book/sweep", post(sweep_song_book))
        .route("/api/v1/karaoke/lists", get(lists).post(create_list))
        .route("/api/v1/karaoke/lists/{id}", get(get_list).patch(rename_list).delete(delete_list))
        .route("/api/v1/karaoke/lists/{id}/songs", post(add_list_song))
        .route("/api/v1/karaoke/lists/{id}/songs/{song}", axum::routing::delete(remove_list_song))
        .route("/api/v1/karaoke/lists/{id}/order", axum::routing::put(reorder_list))
}

use mbl_service::karaoke_lists::{
    KaraokeList, KaraokeListDetail, KaraokeListInput, KaraokeListOrder, KaraokeSongRef,
};

/// The caller's karaoke lists (karaoke K7 Y6c), the latest changed first.
#[utoipa::path(get, path = "/api/v1/karaoke/lists", operation_id = "list_karaoke_lists",
    tag = "karaoke", responses((status = 200, body = [KaraokeList])),
    security(("bearer_auth" = [])))]
pub(crate) async fn lists(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<KaraokeList>>, ApiError> {
    Ok(Json(state.services.karaoke_lists.lists(&auth.actor).await?))
}

/// A new, empty karaoke list.
#[utoipa::path(post, path = "/api/v1/karaoke/lists", operation_id = "create_karaoke_list",
    tag = "karaoke", request_body = KaraokeListInput,
    responses((status = 201, body = KaraokeListDetail), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn create_list(
    auth: AuthUser,
    State(state): State<AppState>,
    Json(input): Json<KaraokeListInput>,
) -> Result<(StatusCode, Json<KaraokeListDetail>), ApiError> {
    Ok((StatusCode::CREATED, Json(state.services.karaoke_lists.create(&auth.actor, input).await?)))
}

/// One of the caller's karaoke lists with its songs.
#[utoipa::path(get, path = "/api/v1/karaoke/lists/{id}", operation_id = "get_karaoke_list",
    tag = "karaoke", params(("id" = i64, Path)),
    responses((status = 200, body = KaraokeListDetail), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn get_list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<KaraokeListDetail>, ApiError> {
    Ok(Json(state.services.karaoke_lists.get(&auth.actor, id).await?))
}

/// Renames a karaoke list.
#[utoipa::path(patch, path = "/api/v1/karaoke/lists/{id}", operation_id = "rename_karaoke_list",
    tag = "karaoke", params(("id" = i64, Path)), request_body = KaraokeListInput,
    responses((status = 200, body = KaraokeListDetail), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn rename_list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<KaraokeListInput>,
) -> Result<Json<KaraokeListDetail>, ApiError> {
    Ok(Json(state.services.karaoke_lists.rename(&auth.actor, id, input).await?))
}

/// Deletes a karaoke list.
#[utoipa::path(delete, path = "/api/v1/karaoke/lists/{id}", operation_id = "delete_karaoke_list",
    tag = "karaoke", params(("id" = i64, Path)),
    responses((status = 204), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn delete_list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.services.karaoke_lists.delete(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Adds a library track (`itemId`) or a video (`songKey`) the caller may sing to the end of
/// the list.
#[utoipa::path(post, path = "/api/v1/karaoke/lists/{id}/songs", operation_id = "add_karaoke_list_song",
    tag = "karaoke", params(("id" = i64, Path)), request_body = KaraokeSongRef,
    responses((status = 200, body = KaraokeListDetail), (status = 404), (status = 409), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn add_list_song(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(song): Json<KaraokeSongRef>,
) -> Result<Json<KaraokeListDetail>, ApiError> {
    Ok(Json(state.services.karaoke_lists.add(&auth.actor, id, song).await?))
}

/// Takes a song off the list.
#[utoipa::path(delete, path = "/api/v1/karaoke/lists/{id}/songs/{song}",
    operation_id = "remove_karaoke_list_song", tag = "karaoke",
    params(("id" = i64, Path), ("song" = i64, Path)),
    responses((status = 200, body = KaraokeListDetail), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn remove_list_song(
    auth: AuthUser,
    State(state): State<AppState>,
    Path((id, song)): Path<(i64, i64)>,
) -> Result<Json<KaraokeListDetail>, ApiError> {
    Ok(Json(state.services.karaoke_lists.remove(&auth.actor, id, song).await?))
}

/// Puts the list's songs in a new order.
#[utoipa::path(put, path = "/api/v1/karaoke/lists/{id}/order", operation_id = "reorder_karaoke_list",
    tag = "karaoke", params(("id" = i64, Path)), request_body = KaraokeListOrder,
    responses((status = 200, body = KaraokeListDetail), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn reorder_list(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(order): Json<KaraokeListOrder>,
) -> Result<Json<KaraokeListDetail>, ApiError> {
    Ok(Json(state.services.karaoke_lists.reorder(&auth.actor, id, order).await?))
}

/// Header that carries a karaoke guest's token.
const GUEST_HEADER: &str = "x-mbl-karaoke-guest";

fn guest_token(headers: &HeaderMap) -> String {
    headers.get(GUEST_HEADER).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned()
}

/// The token from a `guest.<token>` entry in `Sec-WebSocket-Protocol` (pages cannot set
/// headers on a WebSocket).
fn websocket_guest(headers: &HeaderMap) -> String {
    headers
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .find_map(|p| p.trim().strip_prefix("guest."))
        .unwrap_or_default()
        .to_owned()
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct KaraokeGuestRequest {
    /// The name shown on the leaderboard.
    pub name: String,
}

fn no_item() -> ItemId {
    ItemId(0)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateKaraokeRoomRequest {
    /// The song playing on the host (0 with `songKey`).
    #[serde(default = "no_item")]
    pub item_id: ItemId,
    /// A video from a site the host plays instead, e.g. `youtube:dQw4w9WgXcQ` (as a playback
    /// answer's `song.key` names it).
    #[serde(default)]
    pub song_key: Option<String>,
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
    let membership = state
        .services
        .karaoke
        .create_for(&auth.actor, &name, body.item_id, body.song_key, body.position_ms)
        .await?;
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
    state.services.karaoke.leave(&Caller::User(auth.actor.clone()), &code, &body.member_id)?;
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
    let caller = Caller::User(auth.actor.clone());
    let connection = service.connect(&caller, &code, &query.member_id)?;
    let ws = ws.protocols([crate::extract::WEBSOCKET_PROTOCOL]);
    let session = Some((auth.session_id.0, auth.actor.user_id.0));
    Ok(ws.max_message_size(16_384).max_frame_size(16_384).on_upgrade(move |socket| {
        serve(socket, state, service, connection, caller, code, query.member_id, session)
    }))
}

/// Joins a room without an account, when its host lets guests in. Limited like sign-in.
#[utoipa::path(post, path = "/api/v1/karaoke/rooms/{code}/guest",
    operation_id = "join_karaoke_room_as_guest", tag = "karaoke",
    params(("code" = String, Path)), request_body = KaraokeGuestRequest,
    responses((status = 201, body = KaraokeGuestMembership),
        (status = 404, description = "Wrong code, or the host does not let guests in"),
        (status = 409), (status = 422), (status = 429)))]
pub(crate) async fn join_as_guest(
    State(state): State<AppState>,
    extensions: axum::http::Extensions,
    Path(code): Path<String>,
    Json(body): Json<KaraokeGuestRequest>,
) -> Result<(StatusCode, Json<KaraokeGuestMembership>), ApiError> {
    state.login_limiter.check(&crate::extract::client_ip(&extensions), "\0karaoke")?;
    Ok((StatusCode::CREATED, Json(state.services.karaoke.join_guest(&code, &body.name)?)))
}

/// The room a guest is in.
#[utoipa::path(get, path = "/api/v1/karaoke/guest", operation_id = "get_karaoke_guest_room",
    tag = "karaoke", params(("x-mbl-karaoke-guest" = String, Header, description = "Guest token")),
    responses((status = 200, body = KaraokeRoom), (status = 401)))]
pub(crate) async fn guest_room(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<KaraokeRoom>, ApiError> {
    Ok(Json(state.services.karaoke.guest_room(&guest_token(&headers))?))
}

/// A guest leaves the room.
#[utoipa::path(post, path = "/api/v1/karaoke/guest/leave", operation_id = "leave_karaoke_room_as_guest",
    tag = "karaoke", params(("x-mbl-karaoke-guest" = String, Header, description = "Guest token")),
    responses((status = 204), (status = 401)))]
pub(crate) async fn guest_leave(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let token = guest_token(&headers);
    let (code, member) = state.services.karaoke.guest(&token)?;
    state.services.karaoke.leave(&Caller::Guest(token), &code, &member)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The lyrics of the song the guest's room is on (as its host sees them).
#[utoipa::path(get, path = "/api/v1/karaoke/guest/lyrics", operation_id = "get_karaoke_guest_lyrics",
    tag = "karaoke", params(("x-mbl-karaoke-guest" = String, Header, description = "Guest token")),
    responses((status = 200, body = mbl_service::LyricsResponse), (status = 401), (status = 404)))]
pub(crate) async fn guest_lyrics(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<mbl_service::LyricsResponse>, ApiError> {
    let (host, item, song) = state.services.karaoke.guest_song(&guest_token(&headers))?;
    Ok(Json(match song {
        Some(key) => state.services.online.song_lyrics(&host, &key).await?,
        None => state.services.items.lyrics(&host, item).await?,
    }))
}

/// The pitch bars of the song the guest's room is on.
#[utoipa::path(get, path = "/api/v1/karaoke/guest/song", operation_id = "get_karaoke_guest_song",
    tag = "karaoke", params(("x-mbl-karaoke-guest" = String, Header, description = "Guest token")),
    responses((status = 200, body = mbl_service::KaraokeSong), (status = 401), (status = 404)))]
pub(crate) async fn guest_song(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<mbl_service::KaraokeSong>, ApiError> {
    let (host, item, song) = state.services.karaoke.guest_song(&guest_token(&headers))?;
    Ok(Json(match song {
        Some(key) => state.services.online.song_karaoke(&host, &key).await?,
        None => super::items::karaoke_song(&state, &host, item).await?,
    }))
}

/// What a following device shows under the song: its artist and album (or the authors and
/// book) and its length.
#[derive(Debug, Clone, serde::Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KaraokeTitleInfo {
    pub item_id: ItemId,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: Option<i64>,
}

/// The song the guest's room is on: title, artist, album and length, seen as the host.
#[utoipa::path(get, path = "/api/v1/karaoke/guest/info", operation_id = "get_karaoke_guest_info",
    tag = "karaoke", params(("x-mbl-karaoke-guest" = String, Header, description = "Guest token")),
    responses((status = 200, body = KaraokeTitleInfo), (status = 401), (status = 404)))]
pub(crate) async fn guest_info(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<KaraokeTitleInfo>, ApiError> {
    let (host, item, song) = state.services.karaoke.guest_song(&guest_token(&headers))?;
    if let Some(key) = song {
        let song = state.services.online.song(&host, &key).await?;
        return Ok(Json(KaraokeTitleInfo {
            item_id: item,
            title: song.title,
            artist: song.artist,
            album: song.album,
            duration_ms: song.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
        }));
    }
    let detail = state.services.items.get(&host, item).await?;
    let parent = match detail.parent_id {
        Some(id) => state.services.items.get(&host, id).await.ok(),
        None => None,
    };
    let (artist, album) = if detail.kind == mbl_core::MediaKind::Track {
        let artist = match parent.as_ref().and_then(|p| p.parent_id) {
            Some(id) => state.services.items.get(&host, id).await.ok().map(|a| a.title),
            None => None,
        };
        (artist, parent.map(|p| p.title))
    } else {
        let authors = (!detail.authors.is_empty()).then(|| detail.authors.join(", "));
        (authors, parent.map(|p| p.title))
    };
    Ok(Json(KaraokeTitleInfo {
        item_id: item,
        title: detail.title,
        artist,
        album,
        duration_ms: detail.duration_ms,
    }))
}

/// The cover of the song the guest's room is on (its album's or book's), as a JPEG.
#[utoipa::path(get, path = "/api/v1/karaoke/guest/cover", operation_id = "get_karaoke_guest_cover",
    tag = "karaoke", params(("x-mbl-karaoke-guest" = String, Header, description = "Guest token")),
    responses((status = 200, content_type = "image/jpeg"), (status = 401), (status = 404)))]
pub(crate) async fn guest_cover(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (host, item, song) = state.services.karaoke.guest_song(&guest_token(&headers))?;
    if song.is_some() {
        // A video has no cover in the library; the page shows the room's title instead.
        return Err(mbl_core::Error::NotFound.into());
    }
    crate::routes::images::title_cover(&state, &host, item, 320, &headers).await
}

/// A guest's channel, like a member's; the token goes as `guest.<token>` in
/// `Sec-WebSocket-Protocol`.
#[utoipa::path(get, path = "/api/v1/karaoke/guest/socket", operation_id = "karaoke_guest_socket",
    tag = "karaoke", responses((status = 101, description = "Guest WebSocket"), (status = 401)))]
pub(crate) async fn guest_socket(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let token = websocket_guest(&headers);
    let service = state.services.karaoke.clone();
    let (code, member) = service.guest(&token)?;
    let caller = Caller::Guest(token);
    let connection = service.connect(&caller, &code, &member)?;
    let ws = ws.protocols([crate::extract::WEBSOCKET_PROTOCOL]);
    Ok(ws.max_message_size(16_384).max_frame_size(16_384).on_upgrade(move |socket| {
        serve(socket, state, service, connection, caller, code, member, None)
    }))
}

/// A song's saved karaoke high scores, best first.
#[utoipa::path(get, path = "/api/v1/items/{id}/karaoke/scores", operation_id = "get_karaoke_high_scores",
    tag = "karaoke", params(("id" = i64, Path)),
    responses((status = 200, body = Vec<KaraokeHighScore>), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn high_scores(
    auth: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<ItemId>,
) -> Result<Json<Vec<KaraokeHighScore>>, ApiError> {
    Ok(Json(state.services.karaoke.high_scores(&auth.actor, id).await?))
}

/// The songs sung in karaoke rooms the caller was in, the latest first, 50 a page.
#[utoipa::path(get, path = "/api/v1/karaoke/history", operation_id = "get_karaoke_history",
    tag = "karaoke", params(KaraokeHistoryQuery), responses((status = 200, body = KaraokeHistory)),
    security(("bearer_auth" = [])))]
pub(crate) async fn history(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<KaraokeHistoryQuery>,
) -> Result<Json<KaraokeHistory>, ApiError> {
    Ok(Json(state.services.karaoke_history.history(&auth.actor, query).await?))
}

/// Karaoke top lists over a week, a month or all time: the best singers, the most sung songs
/// and the caller's own best per song.
#[utoipa::path(get, path = "/api/v1/karaoke/top", operation_id = "get_karaoke_top",
    tag = "karaoke", params(KaraokeTopQuery), responses((status = 200, body = KaraokeTop)),
    security(("bearer_auth" = [])))]
pub(crate) async fn top(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<KaraokeTopQuery>,
) -> Result<Json<KaraokeTop>, ApiError> {
    Ok(Json(state.services.karaoke_history.top(&auth.actor, query).await?))
}

/// Every song the caller can sing (tracks and videos), with where its notes and lyrics come
/// from. Opening it starts a sweep over the music folders when the last one is old.
#[utoipa::path(get, path = "/api/v1/karaoke/book", operation_id = "get_karaoke_song_book",
    tag = "karaoke", responses((status = 200, body = SongBook)),
    security(("bearer_auth" = [])))]
pub(crate) async fn song_book(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<SongBook>, ApiError> {
    Ok(Json(state.services.song_book.book(&auth.actor).await?))
}

/// Where the karaoke search can look, in the order to show it, and why a source is closed.
#[utoipa::path(get, path = "/api/v1/karaoke/search/sources", operation_id = "list_karaoke_search_sources",
    tag = "karaoke", responses((status = 200, body = [KaraokeSourceStatus])),
    security(("bearer_auth" = [])))]
pub(crate) async fn search_sources(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<KaraokeSourceStatus>>, ApiError> {
    Ok(Json(state.services.karaoke_search.sources(&auth.actor).await?))
}

/// Searches one source for songs to sing: at most 50, within 25 seconds. A source that is
/// closed or fails answers 200 with a `warning` and what it found.
#[utoipa::path(get, path = "/api/v1/karaoke/search", operation_id = "search_karaoke",
    tag = "karaoke", params(KaraokeSearchQuery),
    responses((status = 200, body = KaraokeSearchAnswer), (status = 400), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn search(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<KaraokeSearchQuery>,
) -> Result<Json<KaraokeSearchAnswer>, ApiError> {
    Ok(Json(state.services.karaoke_search.search(&auth.actor, query).await?))
}

/// Videos to sing a song to, the best first and at most 12; an empty list when there are none.
#[utoipa::path(get, path = "/api/v1/karaoke/search/videos", operation_id = "find_karaoke_videos",
    tag = "karaoke", params(KaraokeVideoQuery),
    responses((status = 200, body = [KaraokeVideo]), (status = 403), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn search_videos(
    auth: AuthUser,
    State(state): State<AppState>,
    Query(query): Query<KaraokeVideoQuery>,
) -> Result<Json<Vec<KaraokeVideo>>, ApiError> {
    Ok(Json(state.services.karaoke_search.videos(&auth.actor, query).await?))
}

/// Looks through the music folders for karaoke files and lyrics again now (admins).
#[utoipa::path(post, path = "/api/v1/karaoke/book/sweep", operation_id = "sweep_karaoke_song_book",
    tag = "karaoke", responses((status = 200, body = SongBook), (status = 403)),
    security(("bearer_auth" = [])))]
pub(crate) async fn sweep_song_book(
    auth: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<SongBook>, ApiError> {
    Ok(Json(state.services.song_book.sweep_now(&auth.actor).await?))
}

/// Runs a member's socket until the room ends, the member leaves, or (for an account) the
/// session is signed out.
#[allow(clippy::too_many_arguments)]
async fn serve(
    mut socket: WebSocket,
    state: AppState,
    service: KaraokeService,
    mut connection: KaraokeConnection,
    caller: Caller,
    code: String,
    member: String,
    session: Option<(i64, i64)>,
) {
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
                let active = match session {
                    Some((session, user)) => sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ? AND user_id = ? AND expires_at > ?)")
                        .bind(session).bind(user).bind(mbl_core::time::now_ms())
                        .fetch_one(&state.db.read).await.unwrap_or(false),
                    None => true,
                };
                if !active || socket.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    let Ok(message) = serde_json::from_str::<KaraokeClientMessage>(&text) else { continue; };
                    // A refused message (a member moving the song) is ignored, not fatal.
                    if let Err(mbl_core::Error::NotFound) =
                        service.handle(&caller, &code, &member, message).await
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
}
