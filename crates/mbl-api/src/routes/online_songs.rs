//! Songs played from a site (YouTube videos) for lyrics and karaoke (plan K7). The key is the
//! one a playback answer's `song` names, e.g. `youtube:dQw4w9WgXcQ`.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mbl_core::online::OnlineSong;
use mbl_service::usdb::{UsdbSaved, UsdbVideoMatch, UseUsdbSong};

use crate::extract::{AdminUser, AuthUser};
use crate::routes::items::LyricsOffset;
use crate::routes::usdb::{RejectQuery, UploadQuery};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/online/songs/lookup", post(lookup_online_songs))
        .route("/api/v1/online/songs/{key}", get(online_song))
        .route("/api/v1/online/songs/{key}/versions", get(online_song_versions))
        .route("/api/v1/online/songs/{key}/lyrics", get(online_song_lyrics))
        .route(
            "/api/v1/online/songs/{key}/lyrics/offset",
            put(set_online_song_offset).post(find_online_song_offset),
        )
        .route("/api/v1/online/songs/{key}/karaoke", get(online_song_karaoke))
        .route("/api/v1/online/songs/{key}/karaoke/scores", get(online_song_high_scores))
        .route(
            "/api/v1/online/songs/{key}/karaoke/stems",
            get(online_song_stems).post(separate_online_song),
        )
        .route(
            "/api/v1/online/songs/{key}/karaoke/backing",
            get(online_song_backing).head(online_song_backing),
        )
        .route(
            "/api/v1/online/songs/{key}/karaoke/usdb",
            get(find_online_song_usdb).post(use_online_song_usdb).delete(reject_online_song_usdb),
        )
        .route(
            "/api/v1/online/songs/{key}/karaoke/file",
            post(upload_online_song_karaoke)
                .layer(axum::extract::DefaultBodyLimit::max(1024 * 1024)),
        )
}

/// Whether the video's voice is separated from its backing, on its way, or can be (Y5).
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/karaoke/stems", operation_id = "get_online_song_stems", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, body = mbl_service::stems::StemStatus), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn online_song_stems(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<mbl_service::stems::StemStatus>, ApiError> {
    Ok(Json(state.services.online.song_stems(&auth.actor, &key).await?))
}

/// Separate the video's voice in the background (admins, when voice separation for videos is
/// turned on): the server fetches the video's sound once through the extractor plugin.
#[utoipa::path(post, path = "/api/v1/online/songs/{key}/karaoke/stems", operation_id = "separate_online_song", tag = "online",
    params(("key" = String, Path), super::stems::SeparateQuery),
    responses((status = 202, body = mbl_service::stems::StemStatus), (status = 403), (status = 404), (status = 422), (status = 502)),
    security(("bearer_auth" = [])))]
pub(crate) async fn separate_online_song(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
    axum::extract::Query(query): axum::extract::Query<super::stems::SeparateQuery>,
) -> Result<(axum::http::StatusCode, Json<mbl_service::stems::StemStatus>), ApiError> {
    let status = state.services.online.separate_song(&auth.actor, &key, query.model).await?;
    Ok((axum::http::StatusCode::ACCEPTED, Json(status)))
}

/// The video's backing track (its sound without the singer, AAC in MP4) with `Range` support.
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/karaoke/backing", operation_id = "get_online_song_backing", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, description = "AAC audio in MP4"), (status = 206, description = "Part of it"), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn online_song_backing(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    method: axum::http::Method,
    Path(key): Path<String>,
    headers: axum::http::HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let path = state.services.online.song_backing(&auth.actor, &key).await?;
    let range = headers.get(axum::http::header::RANGE).and_then(|v| v.to_str().ok());
    Ok(mbl_stream::serve_direct_file(&path, Some("mp4"), range, method == axum::http::Method::HEAD)
        .await?)
}

/// Marks video addresses (search results, history) with what MBL has for each: a karaoke
/// file, lyrics, a separated voice, a best score, a USDB file made for it (karaoke K7 Y6a).
/// Reads only what the server keeps; at most 100 addresses; videos with nothing are left out.
#[utoipa::path(post, path = "/api/v1/online/songs/lookup", operation_id = "lookup_online_songs", tag = "online",
    request_body = mbl_service::online::songs::SongLookupInput,
    responses((status = 200, body = mbl_service::online::songs::SongLookup), (status = 401), (status = 403), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn lookup_online_songs(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Json(input): Json<mbl_service::online::songs::SongLookupInput>,
) -> Result<Json<mbl_service::online::songs::SongLookup>, ApiError> {
    Ok(Json(state.services.online.lookup_songs(&auth.actor, input).await?))
}

/// A song someone played in WebTV: its title, artist and length (WebTV viewers).
#[utoipa::path(get, path = "/api/v1/online/songs/{key}", operation_id = "get_online_song", tag = "online",
    params(("key" = String, Path, description = "`youtube:<video id>`")),
    responses((status = 200, body = OnlineSong), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn online_song(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<OnlineSong>, ApiError> {
    Ok(Json(state.services.online.song(&auth.actor, &key).await?))
}

/// Karaoke versions of the song on YouTube, found with WebTV's search (karaoke K7 Y7d). One that
/// is played borrows this song's lyrics and karaoke file, lined up by the music.
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/versions", operation_id = "find_online_song_versions", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, body = Vec<mbl_service::online::versions::KaraokeVersion>), (status = 401), (status = 403), (status = 404), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn online_song_versions(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<Vec<mbl_service::online::versions::KaraokeVersion>>, ApiError> {
    Ok(Json(state.services.online.karaoke_versions(&auth.actor, &key).await?))
}

/// The song's lyrics: the karaoke file's syllables, else online lyrics when they are turned on
/// (Karalyr, then LRCLIB), with the song's timing shift applied. `itemId` is 0.
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/lyrics", operation_id = "get_online_song_lyrics", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, body = mbl_service::LyricsResponse), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn online_song_lyrics(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<mbl_service::LyricsResponse>, ApiError> {
    Ok(Json(state.services.online.song_lyrics(&auth.actor, &key).await?))
}

/// The song's karaoke notes from its UltraStar file (not found without one). `itemId` is 0.
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/karaoke", operation_id = "get_online_song_karaoke", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, body = mbl_service::KaraokeSong), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn online_song_karaoke(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<mbl_service::KaraokeSong>, ApiError> {
    Ok(Json(state.services.online.song_karaoke(&auth.actor, &key).await?))
}

/// The song's saved karaoke high scores from rooms, best first.
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/karaoke/scores", operation_id = "get_online_song_high_scores", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, body = Vec<mbl_service::karaoke::KaraokeHighScore>), (status = 401), (status = 403), (status = 404)),
    security(("bearer_auth" = [])))]
pub(crate) async fn online_song_high_scores(
    AuthUser(auth): AuthUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<Vec<mbl_service::karaoke::KaraokeHighScore>>, ApiError> {
    Ok(Json(state.services.karaoke.song_high_scores(&auth.actor, &key).await?))
}

/// Shifts the song's lyrics and karaoke notes for everyone, for a video whose intro differs
/// from the record's (admin only; within ±30 s, or ±180 s for a karaoke version).
#[utoipa::path(put, path = "/api/v1/online/songs/{key}/lyrics/offset", operation_id = "set_online_song_lyrics_offset", tag = "online",
    params(("key" = String, Path)),
    request_body = LyricsOffset,
    responses((status = 200, body = LyricsOffset), (status = 403), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn set_online_song_offset(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
    Json(body): Json<LyricsOffset>,
) -> Result<Json<LyricsOffset>, ApiError> {
    let offset_ms =
        state.services.online.set_song_offset(&auth.actor, &key, body.offset_ms).await?;
    Ok(Json(LyricsOffset { offset_ms }))
}

/// Finds the shift by matching the notes of the video's karaoke file, or without one its timed
/// lyrics, with its separated voice, and uses it in place of the one that is set (admin only).
/// MBL does this by itself the first time a video has a file and a voice, and before it makes a
/// karaoke file; 422 when the voice is missing or nothing fits.
#[utoipa::path(post, path = "/api/v1/online/songs/{key}/lyrics/offset", operation_id = "find_online_song_lyrics_offset", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, body = LyricsOffset), (status = 403), (status = 404), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn find_online_song_offset(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<LyricsOffset>, ApiError> {
    let offset_ms = state.services.online.find_song_offset(&auth.actor, &key).await?;
    Ok(Json(LyricsOffset { offset_ms }))
}

/// Saves an uploaded UltraStar `.txt` for the song in MBL's data folder (admin only). The body
/// is the file itself (UTF-8 or Windows-1252, at most 512 KiB).
#[utoipa::path(post, path = "/api/v1/online/songs/{key}/karaoke/file", operation_id = "upload_online_song_karaoke_file", tag = "online",
    params(("key" = String, Path), UploadQuery),
    request_body(content = String, content_type = "text/plain"),
    responses((status = 200, body = UsdbSaved), (status = 403), (status = 404), (status = 409), (status = 413), (status = 422)),
    security(("bearer_auth" = [])))]
pub(crate) async fn upload_online_song_karaoke(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<UploadQuery>,
    body: axum::body::Bytes,
) -> Result<Json<UsdbSaved>, ApiError> {
    Ok(Json(
        state.services.online.upload_song_karaoke(&auth.actor, &key, &body, query.replace).await?,
    ))
}

/// USDB songs that may be the video's karaoke file (admin only; needs the server's USDB
/// account): a search by the song's artist and title, with the videos each song's page links
/// to. Those that link to this very video come first (`sameVideo`), so their timing fits it.
#[utoipa::path(get, path = "/api/v1/online/songs/{key}/karaoke/usdb", operation_id = "find_online_song_usdb_files", tag = "online",
    params(("key" = String, Path)),
    responses((status = 200, body = Vec<UsdbVideoMatch>), (status = 403), (status = 404), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn find_online_song_usdb(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
) -> Result<Json<Vec<UsdbVideoMatch>>, ApiError> {
    let song = state.services.online.song(&auth.actor, &key).await?;
    let video = mbl_service::online::songs::video_id(&song.key).unwrap_or_default().to_owned();
    let artist = song.artist.clone().unwrap_or_default();
    Ok(Json(state.services.usdb.find_for_video(&auth.actor, &artist, &song.title, &video).await?))
}

/// Fetches a USDB song's karaoke file and keeps it as the video's (admin only).
#[utoipa::path(post, path = "/api/v1/online/songs/{key}/karaoke/usdb", operation_id = "use_online_song_usdb_file", tag = "online",
    params(("key" = String, Path)),
    request_body = UseUsdbSong,
    responses((status = 200, body = UsdbSaved), (status = 403), (status = 404), (status = 409), (status = 422), (status = 503)),
    security(("bearer_auth" = [])))]
pub(crate) async fn use_online_song_usdb(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
    Json(choice): Json<UseUsdbSong>,
) -> Result<Json<UsdbSaved>, ApiError> {
    // The song must exist before USDB is asked.
    state.services.online.song(&auth.actor, &key).await?;
    let text = state.services.usdb.song_text(&auth.actor, choice.song_id).await?;
    Ok(Json(
        state
            .services
            .online
            .use_usdb_text(&auth.actor, &key, choice.song_id, &text, choice.replace)
            .await?,
    ))
}

/// Takes away the video's karaoke file from USDB (admin only), and does not fetch that one for it
/// again by itself. The next one that fits is looked for when the song's lyrics or notes are asked
/// for; a file can still be chosen or uploaded by hand.
#[utoipa::path(delete, path = "/api/v1/online/songs/{key}/karaoke/usdb", operation_id = "reject_online_song_usdb_file", tag = "online",
    params(("key" = String, Path), RejectQuery),
    responses((status = 204), (status = 403), (status = 404, description = "The video does not use that file")),
    security(("bearer_auth" = [])))]
pub(crate) async fn reject_online_song_usdb(
    AdminUser(auth): AdminUser,
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<RejectQuery>,
) -> Result<axum::http::StatusCode, ApiError> {
    state.services.online.reject_usdb_file(&auth.actor, &key, query.song_id).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
