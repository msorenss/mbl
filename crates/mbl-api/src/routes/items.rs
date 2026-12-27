//! Browse, detail, search and hubs.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbl_core::{Cursor, ItemId, LibraryId, MediaKind, Paginated, PartId};
use mbl_db::repo::items::{ItemDetail, ItemSummary, ListQuery, SortField, SortOrder};
use mbl_service::karaoke_search::SearchSourceStatus;
use mbl_service::{Hub, PlaybackPreview, PlaybackProfileInput, PlaybackRequest, SearchGroup};
use serde::{Deserialize, Serialize};
use utoipa::IntoParams;

use crate::extract::{AdminUser, AuthUser};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/libraries/{id}/items", get(list))
        .route("/api/v1/items/{id}", get(detail).delete(super::deletion::delete_item))
        .route("/api/v1/items/{id}/deletion", get(super::deletion::preview_deletion))
        .route("/api/v1/items/{id}/children", get(children))
        .route("/api/v1/items/{id}/next-episode", get(next_episode))
        .route("/api/v1/items/{id}/lyrics", get(lyrics))
        .route("/api/v1/items/{id}/lyrics/offset", put(set_lyrics_offset))
        .route("/api/v1/items/{id}/karaoke", get(karaoke))
        .route("/api/v1/system/lyrics", get(lyrics_settings).put(save_lyrics_settings))
        .route("/api/v1/system/lyrics/cache", axum::routing::delete(clear_lyrics_cache))
        .route("/api/v1/items/{id}/snapshot", get(snapshot))
        .route(
            "/api/v1/items/{id}/playback-preview",
            get(playback_preview_get).post(playback_preview_post),
        )
        .route("/api/v1/items/{id}/watched", post(mark_watched).delete(mark_unwatched))
        .route("/api/v1/items/{id}/my-rating", put(set_my_rating))
        .route("/api/v1/search", get(search))
        .route("/api/v1/search/sources", get(everywhere))
        .route("/api/v1/hubs/home", get(home))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Item kind; defaults to the library's top-level items.
    pub kind: Option<MediaKind>,
    pub sort: Option<SortField>,
    pub order: Option<SortOrder>,
    pub genre: Option<String>,
    pub year: Option<i64>,
    pub unwatched: Option<bool>,
    /// Only titles you rated at least this (1–10).
    #[serde(rename = "minMyRating")]
    #[param(rename = "minMyRating")]
    pub min_my_rating: Option<i64>,
    pub cursor: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u32>,
}

/// Your own rating of a title: 1–10, or `null` to remove it.
#[derive(Debug, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyRating {
    pub rating: Option<i64>,
}

/// Rate a title for yourself (1–10) or remove your rating.
#[utoipa::path(put, path = "/api/v1/items/{id}/my-rating", tag = "browse", operation_id = "set_my_rating",
    params(("id" = i64, Path)),
    request_body = MyRating,
    responses((status = 200, body = MyRating), (status = 404), (status = 422)))]
pub(crate) async fn set_my_rating(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
    Json(req): Json<MyRating>,
) -> Result<Json<MyRating>, ApiError> {
    let rating = state.services.items.rate(&auth.actor, id, req.rating).await?;
    Ok(Json(MyRating { rating }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchParams {
    pub q: String,
}

/// Items of a library, paginated.
#[utoipa::path(get, path = "/api/v1/libraries/{id}/items", tag = "browse", operation_id = "list_library_items",
    params(("id" = i64, Path), ListParams),
    responses((status = 200, body = Paginated<ItemSummary>), (status = 404)))]
async fn list(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<LibraryId>,
    Query(p): Query<ListParams>,
) -> Result<Json<Paginated<ItemSummary>>, ApiError> {
    let query = ListQuery {
        kind: p.kind,
        sort: p.sort.unwrap_or_default(),
        order: p.order,
        genre: p.genre,
        year: p.year,
        unwatched: p.unwatched.unwrap_or(false),
        min_my_rating: p.min_my_rating,
        playable: false,
        cursor: p.cursor.map(Cursor),
        limit: p.limit.unwrap_or(50),
    };
    Ok(Json(state.services.items.list(&auth.actor, id, &query).await?))
}

/// Item details with versions, streams, people, genres, artwork and watch state.
#[utoipa::path(get, path = "/api/v1/items/{id}", tag = "browse",
    params(("id" = i64, Path)),
    responses((status = 200, body = ItemDetail), (status = 404)))]
async fn detail(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<Json<ItemDetail>, ApiError> {
    Ok(Json(state.services.items.get(&auth.actor, id).await?))
}

/// Seasons, episodes, albums or tracks under an item.
#[utoipa::path(get, path = "/api/v1/items/{id}/children", tag = "browse",
    params(("id" = i64, Path)),
    responses((status = 200, body = Vec<ItemSummary>), (status = 404)))]
async fn children(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<Json<Vec<ItemSummary>>, ApiError> {
    Ok(Json(state.services.items.children(&auth.actor, id).await?))
}

/// The episode to play from a show or season: the one after the last finished episode
/// (resumed when started), else a started one, else the first. 204 when it has no playable
/// episode.
#[utoipa::path(get, path = "/api/v1/items/{id}/next-episode", tag = "browse",
    params(("id" = i64, Path)),
    responses(
        (status = 200, body = mbl_service::items::NextEpisode),
        (status = 204, description = "No playable episode"),
        (status = 404),
        (status = 422, description = "Not a show or season")
    ))]
async fn next_episode(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    Ok(match state.services.items.next_episode(&auth.actor, id).await? {
        Some(next) => Json(next).into_response(),
        None => axum::http::StatusCode::NO_CONTENT.into_response(),
    })
}

/// Lyrics for a music track: a sidecar `.lrc` (synced), the embedded lyrics tag, or (when an
/// admin turned it on) lyrics fetched online and cached.
#[utoipa::path(get, path = "/api/v1/items/{id}/lyrics", tag = "browse",
    params(("id" = i64, Path)),
    responses((status = 200, body = mbl_service::LyricsResponse), (status = 404)))]
pub(crate) async fn lyrics(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<Json<mbl_service::LyricsResponse>, ApiError> {
    Ok(Json(state.services.items.lyrics(&auth.actor, id).await?))
}

/// Karaoke notes for a music track: an UltraStar file (a `.txt` next to the audio) with each
/// syllable's time, length and pitch, line by line, one voice or two for a duet; otherwise the
/// melody found in the vocals HTDemucs separated (`fromVocals`, no syllables).
#[utoipa::path(get, path = "/api/v1/items/{id}/karaoke", operation_id = "get_item_karaoke", tag = "browse",
    params(("id" = i64, Path)),
    responses((status = 200, body = mbl_service::KaraokeSong), (status = 404)))]
pub(crate) async fn karaoke(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<Json<mbl_service::KaraokeSong>, ApiError> {
    Ok(Json(karaoke_song(&state, &auth.actor, id).await?))
}

/// The UltraStar file's notes, else the melody from the separated vocals.
pub(crate) async fn karaoke_song(
    state: &AppState,
    actor: &mbl_core::Actor,
    id: ItemId,
) -> Result<mbl_service::KaraokeSong, mbl_core::Error> {
    match state.services.items.karaoke(actor, id).await {
        Err(mbl_core::Error::NotFound) => state.services.stems.song(actor, id).await,
        other => other,
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LyricsOffset {
    /// Milliseconds the lyrics and karaoke notes move (positive: later; 0 removes the shift).
    pub offset_ms: i64,
}

/// Shifts a track's lyrics and karaoke notes for everyone, for files timed to another
/// recording (admin only; within ±30 s).
#[utoipa::path(put, path = "/api/v1/items/{id}/lyrics/offset", operation_id = "set_lyrics_offset", tag = "browse",
    params(("id" = i64, Path)),
    request_body = LyricsOffset,
    responses((status = 200, body = LyricsOffset), (status = 403), (status = 404), (status = 422)))]
pub(crate) async fn set_lyrics_offset(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Path(id): Path<ItemId>,
    Json(body): Json<LyricsOffset>,
) -> Result<Json<LyricsOffset>, ApiError> {
    let offset_ms = state.services.items.set_lyrics_offset(&auth.actor, id, body.offset_ms).await?;
    Ok(Json(LyricsOffset { offset_ms }))
}

/// Online lyrics lookup (Karalyr, then LRCLIB) and its cache (admin only).
#[utoipa::path(get, path = "/api/v1/system/lyrics", operation_id = "get_lyrics_settings", tag = "system",
    responses((status = 200, body = mbl_service::LyricsSettings), (status = 403)))]
pub(crate) async fn lyrics_settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<mbl_service::LyricsSettings>, ApiError> {
    Ok(Json(state.services.items.lyrics_settings(&auth.actor).await?))
}

/// Turns online lyrics lookup on or off and sets the providers' addresses (admin only).
#[utoipa::path(put, path = "/api/v1/system/lyrics", operation_id = "save_lyrics_settings", tag = "system",
    request_body = mbl_service::UpdateLyricsSettings,
    responses((status = 200, body = mbl_service::LyricsSettings), (status = 403), (status = 422)))]
pub(crate) async fn save_lyrics_settings(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
    Json(update): Json<mbl_service::UpdateLyricsSettings>,
) -> Result<Json<mbl_service::LyricsSettings>, ApiError> {
    Ok(Json(state.services.items.update_lyrics_settings(&auth.actor, update).await?))
}

/// Forgets every lyric fetched online, including tracks remembered as having none (admin only).
#[utoipa::path(delete, path = "/api/v1/system/lyrics/cache", operation_id = "clear_lyrics_cache", tag = "system",
    responses((status = 200, body = mbl_service::LyricsSettings), (status = 403)))]
pub(crate) async fn clear_lyrics_cache(
    State(state): State<AppState>,
    AdminUser(auth): AdminUser,
) -> Result<Json<mbl_service::LyricsSettings>, ApiError> {
    Ok(Json(state.services.items.clear_lyrics_cache(&auth.actor).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SnapshotQuery {
    /// Position in milliseconds; rounded down to 10 seconds.
    pub at: i64,
}

/// A JPEG of the video at a position, for "Continue watching": where the viewer stopped.
#[utoipa::path(get, path = "/api/v1/items/{id}/snapshot", tag = "browse",
    operation_id = "item_snapshot",
    params(("id" = i64, Path), SnapshotQuery),
    responses((status = 200, content_type = "image/jpeg"), (status = 404), (status = 503)))]
pub(crate) async fn snapshot(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
    Query(q): Query<SnapshotQuery>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let jpeg = state.services.stream.snapshot(&auth.actor, id, q.at).await?;
    Ok((
        [
            (axum::http::header::CONTENT_TYPE, "image/jpeg"),
            (axum::http::header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        jpeg,
    )
        .into_response())
}

/// Title search grouped by kind, at most 10 per group.
#[utoipa::path(get, path = "/api/v1/search", tag = "browse", params(SearchParams),
    responses((status = 200, body = Vec<SearchGroup>)))]
async fn search(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Query(p): Query<SearchParams>,
) -> Result<Json<Vec<SearchGroup>>, ApiError> {
    Ok(Json(state.services.items.search(&auth.actor, &p.q).await?))
}

/// Where a search can look beside the libraries (karaoke and WebTV), in the order to show it, and
/// why a place is closed. Each is asked by itself, at the address its id names, and when the user
/// asks for it rather than while they type: the words leave the server. What the user has turned
/// off is in their preferences, `hiddenSearchSources`.
#[utoipa::path(get, path = "/api/v1/search/sources", operation_id = "list_search_sources",
    tag = "browse", responses((status = 200, body = [SearchSourceStatus])),
    security(("bearer_auth" = [])))]
pub(crate) async fn everywhere(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<Vec<SearchSourceStatus>>, ApiError> {
    Ok(Json(state.services.karaoke_search.everywhere(&auth.actor).await?))
}

/// Home screen hubs: Continue Watching, Up Next, Recently Added per library.
#[utoipa::path(get, path = "/api/v1/hubs/home", tag = "browse",
    responses((status = 200, body = Vec<Hub>)))]
async fn home(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<Json<Vec<Hub>>, ApiError> {
    Ok(Json(state.services.items.home(&auth.actor).await?))
}

/// Mark an item (or show/season, cascading to episodes) watched.
#[utoipa::path(post, path = "/api/v1/items/{id}/watched", tag = "watch",
    params(("id" = i64, Path)),
    responses((status = 204, description = "Marked watched"), (status = 404)))]
pub async fn mark_watched(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<StatusCode, ApiError> {
    state.services.watch.mark_watched(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Mark an item (or show/season, cascading to episodes) unwatched.
#[utoipa::path(delete, path = "/api/v1/items/{id}/watched", tag = "watch",
    params(("id" = i64, Path)),
    responses((status = 204, description = "Marked unwatched"), (status = 404)))]
pub async fn mark_unwatched(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
) -> Result<StatusCode, ApiError> {
    state.services.watch.mark_unwatched(&auth.actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PlaybackPreviewQuery {
    /// Built-in profile name ("chrome", "firefox", "safari") or serialized JSON profile.
    pub profile: Option<String>,
    pub part_id: Option<PartId>,
    pub max_bitrate: Option<u64>,
    pub audio_stream_index: Option<u32>,
    pub audio_offset_ms: Option<i64>,
    pub subtitle_stream_index: Option<u32>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackPreviewRequestBody {
    pub part_id: Option<PartId>,
    pub profile: Option<PlaybackProfileInput>,
    pub max_bitrate: Option<u64>,
    pub audio_stream_index: Option<u32>,
    pub audio_offset_ms: Option<i64>,
    pub subtitle_stream_index: Option<u32>,
}

/// Preview playback decision (Direct Play vs Direct Stream vs Transcode) without starting a session.
#[utoipa::path(get, path = "/api/v1/items/{id}/playback-preview", tag = "playback", operation_id = "preview_playback_get",
    params(("id" = i64, Path), PlaybackPreviewQuery),
    responses((status = 200, body = PlaybackPreview), (status = 404)))]
async fn playback_preview_get(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
    Query(q): Query<PlaybackPreviewQuery>,
) -> Result<Json<PlaybackPreview>, ApiError> {
    let profile_input = match q.profile {
        Some(s) if s.trim().starts_with('{') => {
            serde_json::from_str::<PlaybackProfileInput>(&s).ok()
        }
        Some(name) => Some(PlaybackProfileInput::Named(name)),
        None => None,
    };
    let preview = state
        .services
        .playback
        .preview(
            &auth.actor,
            PlaybackRequest {
                item_id: id,
                part_id: q.part_id,
                profile: profile_input,
                max_bitrate: q.max_bitrate,
                audio_stream_index: q.audio_stream_index,
                audio_offset_ms: q.audio_offset_ms.unwrap_or(0),
                subtitle_stream_index: q.subtitle_stream_index,
                start_ms: None,
                wait_for_ready: false,
                network: None,
                device: None,
            },
        )
        .await?;
    Ok(Json(preview))
}

/// Preview playback decision with custom dynamic client device profile body.
#[utoipa::path(post, path = "/api/v1/items/{id}/playback-preview", tag = "playback", operation_id = "preview_playback_post",
    params(("id" = i64, Path)),
    request_body = PlaybackPreviewRequestBody,
    responses((status = 200, body = PlaybackPreview), (status = 404)))]
async fn playback_preview_post(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Path(id): Path<ItemId>,
    Json(body): Json<PlaybackPreviewRequestBody>,
) -> Result<Json<PlaybackPreview>, ApiError> {
    let preview = state
        .services
        .playback
        .preview(
            &auth.actor,
            PlaybackRequest {
                item_id: id,
                part_id: body.part_id,
                profile: body.profile,
                max_bitrate: body.max_bitrate,
                audio_stream_index: body.audio_stream_index,
                audio_offset_ms: body.audio_offset_ms.unwrap_or(0),
                subtitle_stream_index: body.subtitle_stream_index,
                start_ms: None,
                wait_for_ready: false,
                network: None,
                device: None,
            },
        )
        .await?;
    Ok(Json(preview))
}
