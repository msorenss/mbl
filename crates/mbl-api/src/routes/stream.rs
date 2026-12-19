use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use mbl_core::{Actor, Error, PartId};
use mbl_stream::hls::{
    MIME_M4S, MIME_MP4, parse_segment_filename, serve_playlist, serve_segment_file,
};
use mbl_stream::subtitles::{parse_subtitle_target, serve_subtitle_file};
use serde::Deserialize;

use crate::extract::{RemoteClientIp, SESSION_COOKIE, bearer_token, cookie};
use crate::{ApiError, AppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/stream/direct/{partId}", get(direct).options(media_preflight))
        .route("/api/v1/stream/hls/{session}/master.m3u8", get(hls_master).options(media_preflight))
        .route(
            "/api/v1/stream/hls/{session}/{rendition}/{file}",
            get(hls_rendition_file).options(media_preflight),
        )
        .route("/api/v1/stream/live/{session}/{file}", get(live_file).options(media_preflight))
        .route("/api/v1/stream/subtitles/{partId}/{target}", get(subtitle).options(media_preflight))
        .route("/api/v1/stream/cover/{partId}", get(cover).options(media_preflight))
        .layer(axum::middleware::map_response(media_cors))
}

// Cast receivers fetch media from a different origin. These headers apply only
// to media routes; their existing signed-token/capability checks remain in force.
pub(crate) async fn media_preflight() -> StatusCode {
    StatusCode::NO_CONTENT
}

pub(crate) async fn media_cors(request_headers: HeaderMap, mut response: Response) -> Response {
    let headers = response.headers_mut();
    if let Some(origin) = request_headers.get(header::ORIGIN) {
        if origin
            .to_str()
            .ok()
            .is_some_and(|value| value.starts_with("https://") || value.starts_with("http://"))
        {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
            headers.append(header::VARY, HeaderValue::from_static("Origin"));
        }
    } else {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, HEAD, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Range, Content-Type, Accept-Encoding"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Accept-Ranges, Content-Range, Content-Length"),
    );
    response
}

#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DirectStreamQuery {
    /// Short-lived HMAC-signed stream token (6 h) for players that cannot set headers.
    pub token: Option<String>,
}

#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SubtitleQuery {
    /// Short-lived HMAC-signed stream token (6 h) for players that cannot set headers.
    pub token: Option<String>,
    /// Move the cues to where people speak in the audio (WebVTT only). Off by default; the
    /// first request for a file can take as long as reading the file once.
    #[serde(default)]
    pub sync: bool,
}

/// Stream a media part directly with HTTP `Range` (`206` / `416`) and `HEAD` support.
#[utoipa::path(
    get,
    path = "/api/v1/stream/direct/{partId}",
    tag = "stream",
    params(("partId" = i64, Path), DirectStreamQuery),
    responses(
        (status = 200, description = "Full media stream"),
        (status = 206, description = "Partial byte-range stream"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Path outside library roots"),
        (status = 404, description = "Part not found"),
        (status = 416, description = "Range not satisfiable"),
    )
)]
pub async fn direct(
    State(state): State<AppState>,
    RemoteClientIp(client_ip): RemoteClientIp,
    method: Method,
    Path(part_id): Path<PartId>,
    Query(query): Query<DirectStreamQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let user_agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("-");
    let range_header = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let is_head = method == Method::HEAD;
    let start_time = std::time::Instant::now();
    tracing::info!(
        part_id = part_id.0,
        client_ip = %client_ip,
        user_agent = %user_agent,
        range = ?range_header,
        is_head,
        "Direct stream requested"
    );
    let actor = authenticate_stream(&state, &headers, query.token.as_deref(), part_id).await?;
    let resolved = state.services.stream.resolve_part(&actor, part_id).await?;
    let res = state.services.stream.serve_part(&resolved, range_header, is_head).await;
    let elapsed_ms = start_time.elapsed().as_millis();
    match &res {
        Ok(response) => {
            let status = response.status().as_u16();
            let bytes = response
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("-");
            tracing::info!(
                part_id = part_id.0,
                client_ip = %client_ip,
                status,
                bytes = %bytes,
                elapsed_ms,
                "Direct stream served"
            );
        }
        Err(e) => {
            tracing::warn!(
                part_id = part_id.0,
                client_ip = %client_ip,
                error = %e,
                elapsed_ms,
                "Direct stream failed"
            );
        }
    }
    Ok(res?)
}

/// Read a live HLS capability URL while its authenticated owner's lease remains active.
#[utoipa::path(get, path = "/api/v1/stream/live/{session}/{file}", tag = "stream",
    params(("session" = String, Path), ("file" = String, Path)),
    responses((status = 200, description = "Live HLS playlist or fMP4 media"), (status = 404, description = "Expired lease or unavailable media"), (status = 401, description = "Owner login expired or revoked"), (status = 403, description = "Programme no longer allowed for this profile")))]
pub async fn live_file(
    State(state): State<AppState>,
    RemoteClientIp(client_ip): RemoteClientIp,
    method: Method,
    Path((session, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let user_agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("-");
    let start_time = std::time::Instant::now();
    tracing::info!(
        session = %session,
        file = %file,
        client_ip = %client_ip,
        user_agent = %user_agent,
        "Live file requested"
    );
    let path = state.services.livetv.live_file(&session, &file).await?;
    let mut response = if file == "index.m3u8" {
        let playlist = tokio::fs::read_to_string(&path).await.map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::NotFound
            } else {
                Error::internal(error)
            }
        })?;
        let length = playlist.len();
        let mut response = serve_playlist(playlist);
        response.headers_mut().insert(header::CONTENT_LENGTH, HeaderValue::from(length));
        if method == Method::HEAD {
            *response.body_mut() = axum::body::Body::empty();
        }
        response
    } else {
        mbl_stream::serve_direct_file(
            &path,
            None,
            headers.get(header::RANGE).and_then(|v| v.to_str().ok()),
            method == Method::HEAD,
        )
        .await?
    };
    if file.ends_with(".m4s") {
        response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(MIME_M4S));
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
    let elapsed_ms = start_time.elapsed().as_millis();
    let status = response.status().as_u16();
    let bytes =
        response.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).unwrap_or("-");
    tracing::info!(
        session = %session,
        file = %file,
        client_ip = %client_ip,
        status,
        bytes = %bytes,
        elapsed_ms,
        "Live file served"
    );
    Ok(response)
}

/// Serve the upfront HLS master playlist (`master.m3u8`) for an active transcode/remux session.
#[utoipa::path(
    get,
    path = "/api/v1/stream/hls/{session}/master.m3u8",
    tag = "stream",
    params(("session" = String, Path)),
    responses(
        (status = 200, description = "HLS master playlist", content_type = "application/vnd.apple.mpegurl"),
        (status = 404, description = "Session not found"),
    )
)]
pub async fn hls_master(
    State(state): State<AppState>,
    RemoteClientIp(client_ip): RemoteClientIp,
    headers: HeaderMap,
    Path(session): Path<String>,
) -> Result<Response, ApiError> {
    let user_agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("-");
    tracing::info!(
        session = %session,
        client_ip = %client_ip,
        user_agent = %user_agent,
        "HLS master playlist requested"
    );
    let m3u8 = state.services.stream.hls_master_playlist(&session).await?;
    let variant_count = m3u8.lines().filter(|line| line.starts_with("#EXT-X-STREAM-INF:")).count();
    tracing::info!(
        session = %session,
        client_ip = %client_ip,
        bytes = m3u8.len(),
        variant_count,
        "HLS master playlist served"
    );
    Ok(serve_playlist(m3u8))
}

/// Serve a rendition's media playlist (`index.m3u8`), fMP4 initialization segment (`init.mp4`),
/// or numbered media segment (`{n}.m4s`).
#[utoipa::path(
    get,
    path = "/api/v1/stream/hls/{session}/{rendition}/{file}",
    tag = "stream",
    params(
        ("session" = String, Path),
        ("rendition" = String, Path),
        ("file" = String, Path, description = "`index.m3u8`, `init.mp4`, or `{n}.m4s`"),
    ),
    responses(
        (status = 200, description = "HLS media playlist or fMP4 segment"),
        (status = 404, description = "Session or rendition not found"),
        (status = 422, description = "Invalid segment filename"),
        (status = 503, description = "Transcoder unavailable or timed out"),
    )
)]
pub async fn hls_rendition_file(
    State(state): State<AppState>,
    RemoteClientIp(client_ip): RemoteClientIp,
    headers: HeaderMap,
    Path((session, rendition, file)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    let user_agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("-");
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let start_time = std::time::Instant::now();
    let variant_index = rendition.parse::<u32>().ok();
    let stream_asset = match file.as_str() {
        "index.m3u8" => "playlist",
        "init.mp4" => "init",
        _ => "segment",
    };
    tracing::info!(
        session = %session,
        rendition = %rendition,
        file = %file,
        client_ip = %client_ip,
        user_agent = %user_agent,
        ?range,
        "HLS rendition file requested"
    );
    let mut segment_number = None;
    let res: Result<Response, ApiError> = async {
        match file.as_str() {
            "index.m3u8" => {
                let m3u8 = state.services.stream.hls_media_playlist(&session, &rendition).await?;
                Ok(serve_playlist(m3u8))
            }
            "init.mp4" => {
                let path = state.services.stream.hls_init_segment(&session, &rendition).await?;
                Ok(serve_segment_file(&path, MIME_MP4).await?)
            }
            other => {
                let seg_num = parse_segment_filename(other)?;
                segment_number = Some(seg_num);
                let path =
                    state.services.stream.hls_media_segment(&session, &rendition, seg_num).await?;
                Ok(serve_segment_file(&path, MIME_M4S).await?)
            }
        }
    }
    .await;
    let elapsed_ms = start_time.elapsed().as_millis();
    match &res {
        Ok(response) => {
            let status = response.status().as_u16();
            let bytes = response
                .headers()
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("-");
            tracing::info!(
                session = %session,
                rendition = %rendition,
                file = %file,
                client_ip = %client_ip,
                status,
                bytes = %bytes,
                elapsed_ms,
                stream_asset,
                segment_number,
                variant_index,
                "HLS rendition file served"
            );
        }
        Err(e) => {
            tracing::warn!(
                session = %session,
                rendition = %rendition,
                file = %file,
                client_ip = %client_ip,
                error = ?e,
                elapsed_ms,
                stream_asset,
                segment_number,
                variant_index,
                "HLS rendition file failed"
            );
        }
    }
    res
}

/// Convert an embedded or external subtitle stream to WebVTT (`{streamIndex}.vtt`) or serve raw
/// ASS (`{streamIndex}.ass`), caching converted files on disk.
#[utoipa::path(
    get,
    path = "/api/v1/stream/subtitles/{partId}/{target}",
    tag = "stream",
    params(
        ("partId" = i64, Path),
        ("target" = String, Path, description = "`{streamIndex}.vtt` or `{streamIndex}.ass`"),
        SubtitleQuery,
    ),
    responses(
        (status = 200, description = "Converted WebVTT or raw ASS subtitle track"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Path outside library roots"),
        (status = 404, description = "Part or subtitle stream not found"),
        (status = 422, description = "Unsupported subtitle target or image subtitle"),
        (status = 503, description = "FFmpeg conversion failed"),
    )
)]
pub async fn subtitle(
    State(state): State<AppState>,
    Path((part_id, target)): Path<(PartId, String)>,
    Query(query): Query<SubtitleQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let actor = authenticate_stream(&state, &headers, query.token.as_deref(), part_id).await?;
    let (stream_index, format) = parse_subtitle_target(&target)?;
    let path = state
        .services
        .stream
        .resolve_subtitle(&actor, part_id, stream_index, format, query.sync)
        .await?;
    Ok(serve_subtitle_file(&path, format).await?)
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CoverQuery {
    /// The stream token from the playback answer's `coverUrl`.
    pub token: Option<String>,
    /// Width; snaps to fixed widths like other images (default 600).
    pub w: Option<u32>,
}

/// The cover of a part's title (its own poster, else its album's or show's) as a JPEG, for a
/// Cast receiver or speaker that cannot send a sign-in: the playback answer's `coverUrl` carries
/// the stream token. 404 when the title has no cover.
#[utoipa::path(get, path = "/api/v1/stream/cover/{partId}", tag = "stream", operation_id = "get_stream_cover",
    params(("partId" = i64, Path), CoverQuery),
    responses((status = 200, content_type = "image/jpeg"), (status = 304), (status = 401), (status = 404)))]
pub async fn cover(
    State(state): State<AppState>,
    Path(part_id): Path<PartId>,
    Query(query): Query<CoverQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let actor = authenticate_stream(&state, &headers, query.token.as_deref(), part_id).await?;
    let part = state.services.stream.resolve_part(&actor, part_id).await?;
    let item = state.services.items.get(&actor, part.item_id).await?;
    let poster = |list: &[mbl_db::repo::items::ArtworkInfo]| {
        list.iter()
            .filter(|a| a.kind == "poster")
            .max_by_key(|a| (a.selected, a.hash.is_some()))
            .map(|a| a.id)
    };
    let id = poster(&item.artwork)
        .or_else(|| poster(&item.inherited_artwork))
        .ok_or(mbl_core::Error::NotFound)?;
    let q = crate::routes::images::ImageQuery {
        w: Some(query.w.unwrap_or(600)),
        q: None,
        v: None,
        blur: None,
    };
    let mut response =
        crate::routes::images::image_response(&state, &actor, id, &q, &headers).await?;
    // The receiver's page is on Google's origin.
    response
        .headers_mut()
        .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    Ok(response)
}

async fn authenticate_stream(
    state: &AppState,
    headers: &HeaderMap,
    query_token: Option<&str>,
    part_id: PartId,
) -> mbl_core::Result<Actor> {
    if let Some(tok) = bearer_token(headers) {
        return Ok(state.services.auth.authenticate(&tok).await?.actor);
    }
    if let Some(tok) = cookie(headers, SESSION_COOKIE) {
        return Ok(state.services.auth.authenticate(&tok).await?.actor);
    }
    if let Some(tok) = query_token.map(str::trim).filter(|t| !t.is_empty()) {
        return state.services.auth.authenticate_stream_token(tok, part_id).await;
    }
    Err(Error::Unauthorized)
}

pub async fn limit_wan(
    State(state): State<AppState>,
    crate::extract::ClientNetwork(network): crate::extract::ClientNetwork,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    use futures_util::StreamExt;
    let media =
        request.method() == Method::GET && request.uri().path().starts_with("/api/v1/stream/");
    let response = next.run(request).await;
    if !media || !network.is_wan() || !response.status().is_success() {
        return response;
    }
    let bandwidth = state.services.remote.bandwidth().clone();
    let (parts, body) = response.into_parts();
    let stream = body
        .into_data_stream()
        .flat_map(|result| {
            let chunks: Vec<Result<axum::body::Bytes, axum::Error>> = match result {
                Ok(data) => (0..data.len())
                    .step_by(65_536)
                    .map(|offset| Ok(data.slice(offset..(offset + 65_536).min(data.len()))))
                    .collect(),
                Err(error) => vec![Err(error)],
            };
            futures_util::stream::iter(chunks)
        })
        .then(move |chunk| {
            let bandwidth = bandwidth.clone();
            async move {
                if let Ok(data) = &chunk {
                    bandwidth.throttle(data.len()).await;
                }
                chunk
            }
        });
    Response::from_parts(parts, axum::body::Body::from_stream(stream))
}
