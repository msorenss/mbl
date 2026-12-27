//! Public internet title discovery and bounded source inspection.
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use mbl_core::online::{OnlineRecentSearch, OnlineSavedVideo, OnlineSearchResponse, OnlineSource};
use mbl_service::online::host_of;
use serde::Deserialize;
use utoipa::ToSchema;

use crate::{
    ApiError, AppState,
    extract::{AuthUser, ClientNetwork},
};

#[derive(Deserialize)]
pub struct SearchQuery {
    q: String,
}

#[derive(Deserialize, ToSchema)]
pub struct InspectOnlineSourceRequest {
    pub url: String,
}

#[derive(Deserialize, ToSchema)]
pub struct StartOnlinePlaybackRequest {
    pub url: String,
    /// The song the viewer chose in the karaoke search: lyrics are looked up for it.
    #[serde(default)]
    pub song: Option<mbl_core::online::ChosenSong>,
    /// The Cast profile of the receiver that will show it, by the same names as for the
    /// library's videos: MBL then picks a stream it takes. Nothing is re-encoded.
    #[serde(default)]
    pub profile: Option<String>,
}

#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct OnlineStreamQuery {
    /// The playback's `castToken`, for a player that cannot send a sign-in (a Chromecast). A
    /// sign-in token is taken too, for older apps.
    pub token: Option<String>,
}

/// Tells the statistics page which device and network a playback is watched on.
async fn note_device(
    state: &AppState,
    id: &str,
    network: ClientNetwork,
    headers: &axum::http::HeaderMap,
) {
    let device = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .and_then(mbl_service::stats::device_from_user_agent);
    let network = match network.0 {
        mbl_remote::NetworkClass::Wan => "wan",
        mbl_remote::NetworkClass::Tailnet => "tailnet",
        mbl_remote::NetworkClass::Lan => "lan",
    };
    state.services.online.note_device(id, device, network).await;
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/online/search", get(search_online_sources))
        .route("/api/v1/online/inspect", post(inspect_online_source))
        .route("/api/v1/online/thumbnails/{key}", get(online_thumbnail))
        .route("/api/v1/online/searxng/check", post(check_searxng))
        .route("/api/v1/online/youtube/check", post(check_youtube))
        .route("/api/v1/online/other-uploads", get(other_uploads))
        .route("/api/v1/online/history", get(online_history))
        .route("/api/v1/online/saved", get(saved_videos).post(save_video))
        .route("/api/v1/online/saved/{id}", axum::routing::delete(remove_saved_video))
        .route("/api/v1/online/searches", get(recent_searches).delete(forget_searches))
        .route("/api/v1/online/series", get(find_online_series))
        .route("/api/v1/online/series/{tmdbId}/seasons/{season}", get(online_series_season))
        .route("/api/v1/online/series/play", post(play_online_episode))
        .route("/api/v1/online/series/recent", get(recent_online_series))
        .route("/api/v1/online/series/recent/{tmdbId}", axum::routing::delete(forget_online_series))
        .route("/api/v1/online/playback", post(start_online))
        .route(
            "/api/v1/online/playback/{id}",
            axum::routing::patch(progress_online).delete(stop_online),
        )
        .route(
            "/api/v1/online/playback/{id}/index.m3u8",
            get(online_manifest).options(crate::routes::stream::media_preflight),
        )
        .route(
            "/api/v1/online/playback/{id}/subtitles/{file}",
            get(online_subtitle).options(crate::routes::stream::media_preflight),
        )
        .route(
            "/api/v1/online/playback/{id}/resource/{index}",
            get(online_resource).options(crate::routes::stream::media_preflight),
        )
        .layer(axum::middleware::map_response(crate::routes::stream::media_cors))
}

#[utoipa::path(get,path="/api/v1/online/search",tag="online",
    params(("q"=String,Query,description="Title to search for across the public web (2–160 characters)")),
    responses((status=200,body=OnlineSearchResponse),(status=401),(status=403,description="Unrated internet content is unavailable to restricted profiles"),(status=422,description="Search titles must contain 2–160 characters"),(status=429),(status=503)),
    security(("bearer_auth"=[])))]
pub async fn search_online_sources(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<OnlineSearchResponse>, ApiError> {
    tracing::info!(target: "mbl::online", user_id = auth.actor.user_id.0, "WebTV search requested");
    match state.services.online.search(&auth.actor, &query.q).await {
        Ok(res) => {
            state.services.online.note_search(&auth.actor, &res.query).await;
            tracing::info!(
                target: "mbl::online",
                user_id = auth.actor.user_id.0,
                provider = %res.provider,
                results = res.results.len(),
                indexed = res.indexed.len(),
                warning = ?res.warning,
                "WebTV search completed successfully"
            );
            Ok(Json(res))
        }
        Err(e) => {
            tracing::warn!(target: "mbl::online", user_id = auth.actor.user_id.0, error = %e, "WebTV search failed");
            Err(e.into())
        }
    }
}

/// The picture of a WebTV source (its `thumbnail`) as a JPEG at most 480 wide, fetched by MBL.
/// 404 when there is none, or when the server has forgotten the search it came from.
#[utoipa::path(get, path = "/api/v1/online/thumbnails/{key}", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, content_type = "image/jpeg"), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub async fn online_thumbnail(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    axum::extract::Path(key): axum::extract::Path<String>,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    let picture = state.services.online.thumbnail(&auth.actor, &key).await?;
    Ok((
        [("content-type", "image/jpeg"), ("cache-control", "private, max-age=86400")],
        picture.as_ref().clone(),
    ))
}

/// SearXNG to test, or none for the saved address (or the usual local one).
#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct CheckSearxngRequest {
    #[serde(default)]
    pub url: Option<String>,
}

/// Starts a known, short YouTube video the way WebTV does and stops it again, to see whether
/// YouTube works (admins). It takes some seconds.
#[utoipa::path(post, path = "/api/v1/online/youtube/check", operation_id = "check_youtube", tag = "online",
    responses((status = 200, body = mbl_service::online::setup::YoutubeCheck), (status = 401), (status = 403)),
    security(("bearer_auth" = [])))]
pub async fn check_youtube(
    crate::extract::AdminUser(auth): crate::extract::AdminUser,
    State(state): State<AppState>,
) -> Result<Json<mbl_service::online::setup::YoutubeCheck>, ApiError> {
    Ok(Json(state.services.online.check_youtube(&auth).await?))
}

#[derive(Debug, serde::Deserialize)]
pub struct OtherUploadsQuery {
    url: String,
    #[serde(default)]
    title: String,
}

/// Other uploads of a YouTube video that does not play, found with WebTV's search.
#[utoipa::path(get, path = "/api/v1/online/other-uploads", operation_id = "find_other_uploads", tag = "online",
    params(("url" = String, Query, description = "The video that does not play"),
           ("title" = Option<String>, Query, description = "Its title; not needed for a song someone played before")),
    responses((status = 200, body = Vec<mbl_service::online::versions::OtherUpload>), (status = 401), (status = 403), (status = 422), (status = 429), (status = 503)),
    security(("bearer_auth" = [])))]
pub async fn other_uploads(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Query(query): Query<OtherUploadsQuery>,
) -> Result<Json<Vec<mbl_service::online::versions::OtherUpload>>, ApiError> {
    let online = &state.services.online;
    Ok(Json(online.other_uploads(&auth.actor, &query.url, &query.title).await?))
}

/// One test search through SearXNG, for the setup guide (admins).
#[utoipa::path(post, path = "/api/v1/online/searxng/check", operation_id = "check_searxng", tag = "online",
    request_body = CheckSearxngRequest,
    responses((status = 200, body = mbl_service::online::setup::SearxngCheck), (status = 401), (status = 403), (status = 422)),
    security(("bearer_auth" = [])))]
pub async fn check_searxng(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Json(request): Json<CheckSearxngRequest>,
) -> Result<Json<mbl_service::online::setup::SearxngCheck>, ApiError> {
    Ok(Json(state.services.online.check_searxng(&auth.actor, request.url.as_deref()).await?))
}

#[utoipa::path(post,path="/api/v1/online/inspect",tag="online",
    request_body=InspectOnlineSourceRequest,
    responses((status=200,body=OnlineSource),(status=401),(status=403),(status=422,description="Only public HTTP(S) source addresses are allowed"),(status=429),(status=503)),
    security(("bearer_auth"=[])))]
pub async fn inspect_online_source(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Json(request): Json<InspectOnlineSourceRequest>,
) -> Result<Json<OnlineSource>, ApiError> {
    tracing::info!(target: "mbl::online", user_id = auth.actor.user_id.0, host = %host_of(&request.url), "WebTV source inspection requested");
    match state.services.online.inspect(&auth.actor, &request.url).await {
        Ok(source) => {
            tracing::info!(
                target: "mbl::online",
                host = %host_of(&request.url),
                availability = ?source.availability,
                has_media = source.media_url.is_some(),
                detail = %source.detail,
                "WebTV source inspection completed"
            );
            Ok(Json(source))
        }
        Err(e) => {
            tracing::warn!(target: "mbl::online", host = %host_of(&request.url), error = %e, "WebTV source inspection failed");
            Err(e.into())
        }
    }
}

#[utoipa::path(post,path="/api/v1/online/playback",tag="online",request_body=StartOnlinePlaybackRequest,
 responses((status=200,body=mbl_core::online::OnlinePlayback),(status=401),(status=403),(status=422),(status=429),(status=503)),security(("bearer_auth"=[])))]
pub async fn start_online(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    network: ClientNetwork,
    headers: axum::http::HeaderMap,
    Json(request): Json<StartOnlinePlaybackRequest>,
) -> Result<Json<mbl_core::online::OnlinePlayback>, ApiError> {
    tracing::info!(target: "mbl::online", user_id = auth.actor.user_id.0, host = %host_of(&request.url), "WebTV playback session requested");
    match state.services.online.start_for(&auth, &request.url, request.song, request.profile).await
    {
        Ok(playback) => {
            tracing::info!(
                target: "mbl::online",
                session_id = %playback.id,
                is_hls = playback.hls,
                position = playback.position,
                "WebTV playback session started"
            );
            note_device(&state, &playback.id, network, &headers).await;
            Ok(Json(playback))
        }
        Err(e) => {
            tracing::warn!(target: "mbl::online", host = %host_of(&request.url), error = %e, "WebTV playback start failed");
            Err(e.into())
        }
    }
}
#[utoipa::path(patch,path="/api/v1/online/playback/{id}",tag="online",params(("id"=String,Path)),request_body=mbl_core::online::OnlineProgress,
 responses((status=204),(status=401),(status=403),(status=404),(status=422)),security(("bearer_auth"=[])))]
pub async fn progress_online(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(progress): Json<mbl_core::online::OnlineProgress>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.services.online.online_progress(&auth, &id, progress).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
#[utoipa::path(delete,path="/api/v1/online/playback/{id}",tag="online",params(("id"=String,Path)),responses((status=204),(status=401),(status=403),(status=404)),security(("bearer_auth"=[])))]
pub async fn stop_online(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    tracing::info!(target: "mbl::online", session_id = %id, user_id = auth.actor.user_id.0, "stopping WebTV playback session");
    state.services.online.stop_online(&auth, &id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
async fn authenticate_online_stream(
    state: &AppState,
    id: &str,
    headers: &axum::http::HeaderMap,
    query_token: Option<&str>,
) -> mbl_core::Result<mbl_service::Authenticated> {
    let query_token = query_token.map(str::trim).filter(|t| !t.is_empty());
    if let Some(tok) = query_token
        && let Some(viewer) = state.services.online.cast_viewer(id, tok).await
    {
        return Ok(viewer);
    }
    if let Some(tok) = crate::extract::bearer_token(headers) {
        return state.services.auth.authenticate(&tok).await;
    }
    if let Some(tok) = crate::extract::cookie(headers, crate::extract::SESSION_COOKIE) {
        return state.services.auth.authenticate(&tok).await;
    }
    if let Some(tok) = query_token {
        return state.services.auth.authenticate(tok).await;
    }
    Err(mbl_core::Error::Unauthorized)
}

#[utoipa::path(
    get,
    path = "/api/v1/online/playback/{id}/index.m3u8",
    tag = "online",
    params(("id" = String, Path), OnlineStreamQuery),
    responses((status = 200, body = String), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = []))
)]
pub async fn online_manifest(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Query(query): Query<OnlineStreamQuery>,
    headers: axum::http::HeaderMap,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    let auth = authenticate_online_stream(&state, &id, &headers, query.token.as_deref()).await?;
    let is_cast = query.token.is_some();
    tracing::info!(
        target: "mbl::online",
        session_id = %id,
        user_id = auth.actor.user_id.0,
        cast = is_cast,
        "serving WebTV HLS manifest"
    );
    let body = state.services.online.online_manifest(&auth, &id, query.token.as_deref()).await?;
    Ok(([("content-type", "application/vnd.apple.mpegurl"), ("cache-control", "no-store")], body))
}

#[utoipa::path(
    get,
    path = "/api/v1/online/playback/{id}/resource/{index}",
    tag = "online",
    params(("id" = String, Path), ("index" = usize, Path), OnlineStreamQuery),
    responses(
        (status = 200, description = "Validated bounded HLS segment or initialization bytes"),
        (status = 401),
        (status = 403),
        (status = 404),
        (status = 429),
        (status = 503)
    ),
    security(("bearer_auth" = []))
)]
pub async fn online_resource(
    State(state): State<AppState>,
    axum::extract::Path((id, index)): axum::extract::Path<(String, usize)>,
    Query(query): Query<OnlineStreamQuery>,
    headers: axum::http::HeaderMap,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    let auth = authenticate_online_stream(&state, &id, &headers, query.token.as_deref()).await?;
    let body = state.services.online.online_resource(&auth, &id, index).await?;
    tracing::debug!(
        target: "mbl::online",
        session_id = %id,
        segment_index = index,
        bytes = body.len(),
        "served WebTV HLS resource segment"
    );
    Ok(([("content-type", "application/octet-stream"), ("cache-control", "no-store")], body))
}

#[utoipa::path(
    get,
    path = "/api/v1/online/playback/{id}/subtitles/{file}",
    tag = "online",
    params(("id" = String, Path), ("file" = String, Path, description = "`{n}.vtt`, or `lyrics.vtt` for the timed lyrics of the song that plays"), OnlineStreamQuery),
    responses(
        (status = 200, description = "A subtitle the site offers, as WebVTT", content_type = "text/vtt"),
        (status = 401),
        (status = 404)
    ),
    security(("bearer_auth" = []))
)]
pub async fn online_subtitle(
    State(state): State<AppState>,
    axum::extract::Path((id, file)): axum::extract::Path<(String, String)>,
    Query(query): Query<OnlineStreamQuery>,
    headers: axum::http::HeaderMap,
) -> Result<impl axum::response::IntoResponse, ApiError> {
    let name = file.strip_suffix(".vtt").ok_or(mbl_core::Error::NotFound)?;
    let auth = authenticate_online_stream(&state, &id, &headers, query.token.as_deref()).await?;
    let text = if name == "lyrics" {
        state.services.online.online_lyrics_vtt(&auth, &id).await?
    } else {
        let index = name.parse().map_err(|_| mbl_core::Error::NotFound)?;
        state.services.online.online_subtitle(&auth, &id, index).await?.as_str().to_owned()
    };
    Ok((
        [("content-type", "text/vtt; charset=utf-8"), ("cache-control", "private, no-store")],
        text,
    ))
}

/// The videos this account saved, latest first. They need a check or a start as search results do.
#[utoipa::path(get, path = "/api/v1/online/saved", tag = "online",
    responses((status = 200, body = Vec<OnlineSavedVideo>), (status = 401), (status = 403), (status = 503)),
    security(("bearer_auth" = [])))]
pub async fn saved_videos(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<OnlineSavedVideo>>, ApiError> {
    Ok(Json(state.services.online.saved_videos(&auth.actor).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveVideoRequest {
    /// The page, as in a search result's `url`.
    pub url: String,
    /// The title shown for it; MBL's own is used when it has one.
    #[serde(default)]
    pub title: Option<String>,
}

/// Saves a video to the account. Saving it again changes nothing in the order.
#[utoipa::path(post, path = "/api/v1/online/saved", tag = "online", request_body = SaveVideoRequest,
    responses((status = 200, body = OnlineSavedVideo), (status = 401), (status = 403), (status = 422, description = "Not a public address, or 500 videos are saved already"), (status = 503)),
    security(("bearer_auth" = [])))]
pub async fn save_video(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Json(request): Json<SaveVideoRequest>,
) -> Result<Json<OnlineSavedVideo>, ApiError> {
    let online = &state.services.online;
    Ok(Json(online.save_video(&auth.actor, &request.url, request.title.as_deref()).await?))
}

/// Removes a saved video; `id` is its source's `id`.
#[utoipa::path(delete, path = "/api/v1/online/saved/{id}", tag = "online", params(("id" = String, Path)),
    responses((status = 204), (status = 401), (status = 404)),
    security(("bearer_auth" = [])))]
pub async fn remove_saved_video(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.services.online.remove_saved_video(&auth.actor, &id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// What this account searched for in WebTV, latest first (at most 20). No one else sees it.
#[utoipa::path(get, path = "/api/v1/online/searches", tag = "online",
    responses((status = 200, body = Vec<OnlineRecentSearch>), (status = 401), (status = 403)),
    security(("bearer_auth" = [])))]
pub async fn recent_searches(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<OnlineRecentSearch>>, ApiError> {
    Ok(Json(state.services.online.recent_searches(&auth.actor).await?))
}

#[derive(Debug, Deserialize)]
pub struct ForgetSearchesQuery {
    #[serde(default)]
    q: Option<String>,
}

/// Forgets one search, or all of them without `q`.
#[utoipa::path(delete, path = "/api/v1/online/searches", tag = "online",
    params(("q" = Option<String>, Query, description = "The search to forget; all of them when left out")),
    responses((status = 204), (status = 401)),
    security(("bearer_auth" = [])))]
pub async fn forget_searches(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Query(query): Query<ForgetSearchesQuery>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.services.online.forget_searches(&auth.actor, query.q.as_deref()).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[utoipa::path(get,path="/api/v1/online/history",tag="online",responses((status=200,body=Vec<mbl_core::online::OnlineHistoryEntry>),(status=401),(status=403),(status=503)),security(("bearer_auth"=[])))]
pub async fn online_history(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<mbl_core::online::OnlineHistoryEntry>>, ApiError> {
    Ok(Json(state.services.online.online_history(&auth.actor).await?))
}

#[utoipa::path(get, path = "/api/v1/online/series", operation_id = "find_online_series", tag = "online",
    params(("q" = String, Query, description = "Show title (2–160 characters)")),
    responses((status = 200, body = [mbl_core::online::OnlineSeriesHit]), (status = 401), (status = 403),
        (status = 422, description = "Invalid title, or no TMDB key"), (status = 503)),
    security(("bearer_auth" = [])))]
pub async fn find_online_series(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<mbl_core::online::OnlineSeriesHit>>, ApiError> {
    Ok(Json(state.services.online.find_series(&auth.actor, &query.q).await?))
}

#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SeasonQuery {
    /// Ask the providers again instead of using the 30-minute cache.
    #[serde(default)]
    pub refresh: bool,
}

/// One season's episodes (from TMDB) with the sources each provider found. Sources are not
/// verified until played.
#[utoipa::path(get, path = "/api/v1/online/series/{tmdbId}/seasons/{season}", operation_id = "online_series_season", tag = "online",
    params(("tmdbId" = i64, Path, description = "TMDB show id"), ("season" = u32, Path, description = "Season number"), SeasonQuery),
    responses((status = 200, body = mbl_core::online::OnlineSeason), (status = 401), (status = 403), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub async fn online_series_season(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    axum::extract::Path((tmdb_id, season)): axum::extract::Path<(i64, u32)>,
    Query(query): Query<SeasonQuery>,
) -> Result<Json<mbl_core::online::OnlineSeason>, ApiError> {
    let season =
        state.services.online.series_season(&auth.actor, tmdb_id, season, query.refresh).await?;
    tracing::info!(
        target: "mbl::online",
        user_id = auth.actor.user_id.0,
        tmdb_id,
        season = season.season,
        episodes = season.episodes.len(),
        found = season.episodes.iter().filter(|e| !e.sources.is_empty()).count(),
        "WebTV season sources"
    );
    Ok(Json(season))
}

/// Play one episode source; the provider resolves its page when needed and every address is
/// verified like any other online source.
#[utoipa::path(post, path = "/api/v1/online/series/play", operation_id = "play_online_episode", tag = "online",
    request_body = mbl_core::online::PlayOnlineEpisode,
    responses((status = 200, body = mbl_core::online::OnlinePlayback), (status = 401), (status = 403), (status = 422), (status = 429), (status = 503)),
    security(("bearer_auth" = [])))]
pub async fn play_online_episode(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    network: ClientNetwork,
    headers: axum::http::HeaderMap,
    Json(request): Json<mbl_core::online::PlayOnlineEpisode>,
) -> Result<Json<mbl_core::online::OnlinePlayback>, ApiError> {
    let playback = state.services.online.play_episode(&auth, request).await?;
    note_device(&state, &playback.id, network, &headers).await;
    Ok(Json(playback))
}

/// Shows the viewer watched in WebTV "By series", latest first (the "Online series" row on Home).
#[utoipa::path(get, path = "/api/v1/online/series/recent", operation_id = "recent_online_series", tag = "online",
    responses((status = 200, body = Vec<mbl_core::online::OnlineRecentSeries>), (status = 401), (status = 403), (status = 503)),
    security(("bearer_auth" = [])))]
pub async fn recent_online_series(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<mbl_core::online::OnlineRecentSeries>>, ApiError> {
    Ok(Json(state.services.online.recent_series(&auth.actor).await?))
}

/// Take a show off the viewer's "Online series" row.
#[utoipa::path(delete, path = "/api/v1/online/series/recent/{tmdbId}", operation_id = "forget_online_series", tag = "online",
    params(("tmdbId" = i64, Path)),
    responses((status = 204), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub async fn forget_online_series(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    axum::extract::Path(tmdb_id): axum::extract::Path<i64>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.services.online.forget_series(&auth.actor, tmdb_id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
