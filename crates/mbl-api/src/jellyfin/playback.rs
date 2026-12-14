//! Playback for Jellyfin clients: `PlaybackInfo` (MBL's own decision: direct play, or HLS
//! from an MBL session), direct streams with Range, HLS through Jellyfin's paths, subtitles
//! and the `Sessions/Playing` reports that keep watch state.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use mbl_core::{Error, ItemId, MediaKind, PartId, StreamKind};
use mbl_playback::{DeviceProfileOverlay, DirectPlayRule, PlayMethod};
use mbl_service::playback::{
    PlaybackProfileInput, PlaybackProgressRequest, PlaybackRequest, PlaybackState,
    PlaybackStopRequest,
};
use serde_json::{Value, json};

use super::auth::JfUser;
use super::ids::{IdKind, decode, encode, expect, ms, ticks};
use super::{Params, field};
use crate::extract::{ClientNetwork, RemoteClientIp};
use crate::{ApiError, AppState};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/items/{id}/playbackinfo", get(playback_info_get).post(playback_info))
        .route("/videos/{id}/{file}", get(video_stream).head(video_stream))
        .route("/audio/{id}/{file}", get(audio_stream).head(audio_stream))
        .route("/videos/{id}/hls/{session}/master.m3u8", get(hls_master))
        .route("/videos/{id}/hls/{session}/{rendition}/{file}", get(hls_file))
        .route("/videos/{id}/{source}/subtitles/{index}/{file}", get(subtitle))
        .route("/videos/{id}/{source}/subtitles/{index}/{start}/{file}", get(subtitle_at))
        .route("/sessions/playing", post(playing))
        .route("/sessions/playing/progress", post(progress))
        .route("/sessions/playing/ping", post(ping))
        .route("/sessions/playing/stopped", post(stopped))
        .route("/videos/activeencodings", delete(stop_encoding))
}

/// Jellyfin container and codec names that mean the same as MBL's (from ffprobe).
fn containers(list: &str) -> Vec<String> {
    let mut out = Vec::new();
    for c in list.split(',').map(|c| c.trim().to_ascii_lowercase()).filter(|c| !c.is_empty()) {
        if c == "mkv" {
            out.push("matroska".to_owned());
        }
        if c == "ts" || c == "mpegts" {
            out.push("mpegts".to_owned());
        }
        out.push(c);
    }
    out
}

const ANY_VIDEO: &[&str] = &["h264", "hevc", "av1", "vp9", "vp8", "mpeg4", "mpeg2video", "vc1"];
const ANY_AUDIO: &[&str] = &[
    "aac",
    "mp3",
    "ac3",
    "eac3",
    "dts",
    "truehd",
    "flac",
    "opus",
    "vorbis",
    "alac",
    "pcm_s16le",
    "pcm_s24le",
    "mp2",
];

fn codecs(list: Option<&str>, any: &[&str]) -> Vec<String> {
    let given: Vec<String> = list
        .unwrap_or_default()
        .split(',')
        .map(|c| c.trim().to_ascii_lowercase())
        .filter(|c| !c.is_empty())
        .collect();
    if given.is_empty() { any.iter().map(|c| (*c).to_owned()).collect() } else { given }
}

/// A Jellyfin `DeviceProfile` as MBL's: its direct-play list over the Android baseline,
/// trusting the client about what it decodes (Jellyfin's codec conditions are not read).
pub fn profile_from(device: Option<&Value>) -> PlaybackProfileInput {
    let rules: Vec<DirectPlayRule> = device
        .and_then(|d| field(d, "DirectPlayProfiles"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let kind = field(p, "Type").and_then(Value::as_str).unwrap_or("Video");
                    let containers = containers(field(p, "Container").and_then(Value::as_str)?);
                    let audio = codecs(field(p, "AudioCodec").and_then(Value::as_str), ANY_AUDIO);
                    let video = if kind.eq_ignore_ascii_case("audio") {
                        Vec::new()
                    } else {
                        codecs(field(p, "VideoCodec").and_then(Value::as_str), ANY_VIDEO)
                    };
                    Some(DirectPlayRule { containers, video_codecs: video, audio_codecs: audio })
                })
                .collect()
        })
        .unwrap_or_default();
    if rules.is_empty() {
        return PlaybackProfileInput::Named("android-exoplayer".into());
    }
    PlaybackProfileInput::Overlay(Box::new(DeviceProfileOverlay {
        name: "jellyfin".into(),
        base: Some("android-exoplayer".into()),
        browser_codecs: None,
        direct_play: Some(rules),
        codec_limits: Some(Vec::new()),
        transcode_target: None,
        subtitles: None,
        max_audio_channels: Some(8),
        max_bitrate: None,
    }))
}

fn stream_index(v: Option<&Value>) -> Option<u32> {
    v.and_then(Value::as_i64).and_then(|i| u32::try_from(i).ok())
}

async fn playback_info_get(
    state: State<AppState>,
    auth: JfUser,
    net: ClientNetwork,
    headers: HeaderMap,
    path: Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let mut body = serde_json::Map::new();
    for (key, name) in [
        ("maxstreamingbitrate", "MaxStreamingBitrate"),
        ("starttimeticks", "StartTimeTicks"),
        ("audiostreamindex", "AudioStreamIndex"),
        ("subtitlestreamindex", "SubtitleStreamIndex"),
    ] {
        if let Some(v) = params.int(key) {
            body.insert(name.into(), json!(v));
        }
    }
    if let Some(v) = params.get("mediasourceid") {
        body.insert("MediaSourceId".into(), json!(v));
    }
    playback_info(state, auth, net, headers, path, Some(Json(Value::Object(body)))).await
}

async fn playback_info(
    State(state): State<AppState>,
    auth: JfUser,
    ClientNetwork(net): ClientNetwork,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>, ApiError> {
    let body = body.map(|Json(v)| v).unwrap_or(Value::Null);
    let item = expect(&id, IdKind::Item)?;
    let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
    let part = match field(&body, "MediaSourceId").and_then(Value::as_str).and_then(decode) {
        Some((IdKind::Part, p)) => Some(PartId(p)),
        _ => None,
    };
    let start_ms = field(&body, "StartTimeTicks").and_then(Value::as_i64).map(ms).unwrap_or(0);
    let request = PlaybackRequest {
        item_id: ItemId(item),
        part_id: part,
        profile: Some(profile_from(field(&body, "DeviceProfile"))),
        max_bitrate: field(&body, "MaxStreamingBitrate").and_then(Value::as_u64).filter(|b| *b > 0),
        audio_stream_index: stream_index(field(&body, "AudioStreamIndex")),
        // A client that plays the file itself shows its subtitles itself.
        subtitle_stream_index: None,
        start_ms: u64::try_from(start_ms).ok(),
        audio_offset_ms: 0,
        wait_for_ready: false,
        network: Some(match net {
            mbl_remote::NetworkClass::Wan => mbl_service::PlaybackNetwork::Wan,
            mbl_remote::NetworkClass::Tailnet => mbl_service::PlaybackNetwork::TailnetDirect,
            mbl_remote::NetworkClass::Lan => mbl_service::PlaybackNetwork::Lan,
        }),
        device: app_device(&headers),
    };
    let direct_allowed = field(&body, "EnableDirectPlay").and_then(Value::as_bool).unwrap_or(true);
    let preview = state.services.playback.preview(&auth.actor, request.clone()).await?;
    let chosen = preview.part_id;

    let (method, session, transcoding_url) =
        if preview.method == PlayMethod::DirectPlay && direct_allowed {
            (PlayMethod::DirectPlay, None, None)
        } else {
            let mut request = request;
            request.part_id = Some(chosen);
            request.subtitle_stream_index = stream_index(field(&body, "SubtitleStreamIndex"));
            let started = state.services.playback.start(&auth.actor, request).await?;
            let url = format!("/Videos/{id}/hls/{}/master.m3u8", started.session_id);
            (started.method, Some(started.session_id), Some(url))
        };

    let mut sources = Vec::new();
    for version in &detail.versions {
        for p in version.parts.iter().filter(|p| !p.missing) {
            if p.id != chosen {
                continue;
            }
            sources.push(media_source(
                &id,
                &detail,
                version,
                p,
                method,
                transcoding_url.as_deref(),
            ));
        }
    }
    let play_session = session.unwrap_or_else(|| encode(IdKind::Part, chosen.0));
    Ok(Json(json!({ "MediaSources": sources, "PlaySessionId": play_session })))
}

fn media_source(
    item: &str,
    detail: &mbl_db::repo::items::ItemDetail,
    version: &mbl_db::repo::items::Version,
    part: &mbl_db::repo::items::Part,
    method: PlayMethod,
    transcoding_url: Option<&str>,
) -> Value {
    let source = encode(IdKind::Part, part.id.0);
    // ffprobe names formats like "matroska,webm" or "mov,mp4,m4a,3gp,3g2,mj2".
    let container = match version.container.as_deref().unwrap_or_default().split(',').next() {
        Some("matroska") => "mkv".to_owned(),
        Some("mov") => "mp4".to_owned(),
        Some(c) => c.to_owned(),
        None => String::new(),
    };
    let direct = method == PlayMethod::DirectPlay;
    let streams: Vec<Value> =
        part.streams.iter().filter_map(|s| media_stream(item, &source, s, direct)).collect();
    let default_audio = part
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Audio && s.is_default)
        .or_else(|| part.streams.iter().find(|s| s.kind == StreamKind::Audio))
        .map(|s| s.idx);
    let default_subtitle = part
        .streams
        .iter()
        .find(|s| s.kind == StreamKind::Subtitle && (s.is_forced || s.is_default))
        .map_or(-1, |s| s.idx);
    let ext = if container.is_empty() { "mp4" } else { container.as_str() };
    let mut v = json!({
        "Protocol": "File",
        "Id": source,
        "Type": "Default",
        "Container": container,
        "Size": part.size,
        "Name": version.edition.clone().unwrap_or_else(|| detail.title.clone()),
        "IsRemote": false,
        "ETag": source,
        "ReadAtNativeFramerate": false,
        "IgnoreDts": false,
        "IgnoreIndex": false,
        "GenPtsInput": false,
        "SupportsTranscoding": true,
        "SupportsDirectStream": direct,
        "SupportsDirectPlay": direct,
        "IsInfiniteStream": false,
        "UseMostCompatibleTranscodingProfile": false,
        "RequiresOpening": false,
        "RequiresClosing": false,
        "RequiresLooping": false,
        "SupportsProbing": true,
        "VideoType": "VideoFile",
        "MediaStreams": streams,
        "MediaAttachments": [],
        "Formats": [],
        "RequiredHttpHeaders": {},
        "DefaultAudioStreamIndex": default_audio,
        "DefaultSubtitleStreamIndex": default_subtitle,
        "TranscodingSubProtocol": if transcoding_url.is_some() { "hls" } else { "http" },
        "HasSegments": false,
    });
    if let Some(ms) = part.duration_ms.or(detail.duration_ms) {
        v["RunTimeTicks"] = json!(ticks(ms));
    }
    if let Some(bitrate) = version.bitrate {
        v["Bitrate"] = json!(bitrate);
    }
    if direct {
        let root = if detail.kind == MediaKind::Track { "Audio" } else { "Videos" };
        v["DirectStreamUrl"] =
            json!(format!("/{root}/{item}/stream.{ext}?static=true&MediaSourceId={source}"));
    }
    if detail.kind == MediaKind::Track {
        v["VideoType"] = Value::Null;
        v["MediaType"] = json!("Audio");
    }
    if let Some(url) = transcoding_url {
        v["TranscodingUrl"] = json!(url);
        v["TranscodingContainer"] = json!("mp4");
    }
    v
}

fn media_stream(
    item: &str,
    source: &str,
    s: &mbl_db::repo::items::Stream,
    direct: bool,
) -> Option<Value> {
    let kind = match s.kind {
        StreamKind::Video => "Video",
        StreamKind::Audio => "Audio",
        StreamKind::Subtitle => "Subtitle",
        StreamKind::Attachment => return None,
    };
    let image = mbl_stream::subtitles::is_image_subtitle(&s.codec);
    let text = s.kind == StreamKind::Subtitle && !image;
    let (range, range_type) = match s.hdr.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("hdr10") | Some("hdr10+") => ("HDR", "HDR10"),
        Some("hlg") => ("HDR", "HLG"),
        Some(d) if d.starts_with("dolby") || d == "dv" => ("HDR", "DOVI"),
        _ => ("SDR", "SDR"),
    };
    let label = [s.language.as_deref(), s.title.as_deref()]
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join(" - ");
    let mut v = json!({
        "Codec": s.codec,
        "Type": kind,
        "Index": s.idx,
        "IsDefault": s.is_default,
        "IsForced": s.is_forced,
        "IsHearingImpaired": false,
        "IsInterlaced": false,
        "IsOriginal": false,
        "IsExternal": false,
        "IsTextSubtitleStream": text,
        "SupportsExternalStream": text,
        "VideoRange": range,
        "VideoRangeType": range_type,
        "AudioSpatialFormat": "None",
        "DisplayTitle": if label.is_empty() { s.codec.to_uppercase() } else { label },
    });
    if let Some(l) = &s.language {
        v["Language"] = json!(l);
    }
    if let Some(t) = &s.title {
        v["Title"] = json!(t);
    }
    if let Some(w) = s.width {
        v["Width"] = json!(w);
    }
    if let Some(h) = s.height {
        v["Height"] = json!(h);
    }
    if let Some(c) = s.channels {
        v["Channels"] = json!(c);
    }
    if s.kind == StreamKind::Subtitle {
        if text {
            v["DeliveryMethod"] = json!(if direct { "Embed" } else { "External" });
            v["DeliveryUrl"] =
                json!(format!("/Videos/{item}/{source}/Subtitles/{}/0/Stream.vtt", s.idx));
        } else {
            v["DeliveryMethod"] = json!(if direct { "Embed" } else { "Encode" });
        }
    }
    Some(v)
}

/// The part to stream: `MediaSourceId`, else the item's first playable part.
async fn part_for(
    state: &AppState,
    auth: &JfUser,
    item: &str,
    params: &Params,
) -> Result<PartId, ApiError> {
    if let Some((IdKind::Part, p)) = params.get("mediasourceid").and_then(decode) {
        return Ok(PartId(p));
    }
    let item = expect(item, IdKind::Item)?;
    let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
    detail
        .versions
        .iter()
        .flat_map(|v| v.parts.iter())
        .find(|p| !p.missing)
        .map(|p| p.id)
        .ok_or_else(|| Error::NotFound.into())
}

pub(super) async fn direct(
    state: &AppState,
    auth: &JfUser,
    method: &Method,
    headers: &HeaderMap,
    item: &str,
    params: &Params,
) -> Result<Response, ApiError> {
    let part = part_for(state, auth, item, params).await?;
    let resolved = state.services.stream.resolve_part(&auth.actor, part).await?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    Ok(state.services.stream.serve_part(&resolved, range, *method == Method::HEAD).await?)
}

async fn video_stream(
    State(state): State<AppState>,
    auth: JfUser,
    method: Method,
    headers: HeaderMap,
    Path((id, file)): Path<(String, String)>,
    params: Params,
) -> Result<Response, ApiError> {
    if file != "stream" && !file.starts_with("stream.") {
        return Err(Error::NotFound.into());
    }
    direct(&state, &auth, &method, &headers, &id, &params).await
}

async fn audio_stream(
    State(state): State<AppState>,
    auth: JfUser,
    method: Method,
    headers: HeaderMap,
    Path((id, file)): Path<(String, String)>,
    params: Params,
) -> Result<Response, ApiError> {
    if file != "stream" && !file.starts_with("stream.") && file != "universal" {
        return Err(Error::NotFound.into());
    }
    let item = expect(&id, IdKind::Item)?;
    let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
    if detail.kind != MediaKind::Track {
        return Err(Error::NotFound.into());
    }
    direct(&state, &auth, &method, &headers, &id, &params).await
}

async fn hls_master(
    state: State<AppState>,
    ip: RemoteClientIp,
    headers: HeaderMap,
    Path((_id, session)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    crate::routes::stream::hls_master(state, ip, headers, Path(session)).await
}

async fn hls_file(
    state: State<AppState>,
    ip: RemoteClientIp,
    headers: HeaderMap,
    Path((_id, session, rendition, file)): Path<(String, String, String, String)>,
) -> Result<Response, ApiError> {
    crate::routes::stream::hls_rendition_file(state, ip, headers, Path((session, rendition, file)))
        .await
}

async fn subtitle(
    State(state): State<AppState>,
    auth: JfUser,
    Path((_id, source, index, _file)): Path<(String, String, u32, String)>,
) -> Result<Response, ApiError> {
    let part = expect(&source, IdKind::Part)?;
    let path = state
        .services
        .stream
        .resolve_subtitle(
            &auth.actor,
            PartId(part),
            index,
            mbl_stream::subtitles::SubtitleFormat::Vtt,
            false,
        )
        .await?;
    Ok(mbl_stream::subtitles::serve_subtitle_file(
        &path,
        mbl_stream::subtitles::SubtitleFormat::Vtt,
    )
    .await?)
}

async fn subtitle_at(
    state: State<AppState>,
    auth: JfUser,
    Path((id, source, index, _start, file)): Path<(String, String, u32, String, String)>,
) -> Result<Response, ApiError> {
    subtitle(state, auth, Path((id, source, index, file))).await
}

// --- Reports ---

struct Report {
    item: Option<i64>,
    session: Option<String>,
    position_ms: Option<u64>,
    paused: bool,
}

fn report(body: &Value) -> Report {
    Report {
        item: field(body, "ItemId").and_then(Value::as_str).and_then(|i| match decode(i) {
            Some((IdKind::Item, id)) => Some(id),
            _ => None,
        }),
        session: field(body, "PlaySessionId").and_then(Value::as_str).map(str::to_owned),
        position_ms: field(body, "PositionTicks")
            .and_then(Value::as_i64)
            .map(ms)
            .and_then(|m| u64::try_from(m).ok()),
        paused: field(body, "IsPaused").and_then(Value::as_bool).unwrap_or(false),
    }
}

/// MBL's own session for this report, if it has one (transcoded playback).
fn mbl_session(state: &AppState, auth: &JfUser, r: &Report) -> Option<String> {
    let id = r.session.as_deref()?;
    state.services.playback.get_session(&auth.actor, id).map(|_| id.to_owned())
}

/// A play without an MBL session (the client plays the file itself), kept until it stops so
/// it can go into the watch history for the statistics page.
struct DirectPlay {
    started_at: i64,
    last_at: i64,
    played_ms: i64,
    paused: bool,
    device: Option<String>,
    network: &'static str,
}

static DIRECT_PLAYS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(i64, i64), DirectPlay>>,
> = std::sync::LazyLock::new(Default::default);

/// `Findroid · Pixel 8` from the app's `MediaBrowser` header.
pub(super) fn app_device(headers: &HeaderMap) -> Option<String> {
    let info = super::auth::client_info(headers);
    let name = match (info.client, info.device) {
        (Some(c), Some(d)) => format!("{c} · {d}"),
        (Some(c), None) => c,
        (None, Some(d)) => d,
        (None, None) => return None,
    };
    Some(name.chars().take(120).collect())
}

fn network_name(net: mbl_remote::NetworkClass) -> &'static str {
    match net {
        mbl_remote::NetworkClass::Wan => "wan",
        mbl_remote::NetworkClass::Tailnet => "tailnet",
        mbl_remote::NetworkClass::Lan => "lan",
    }
}

/// Counts time since the last report as played unless the app was paused (≤ 30 s a gap).
fn note_direct_play(auth: &JfUser, r: &Report, device: Option<String>, network: &'static str) {
    let Some(item) = r.item else { return };
    let now = mbl_core::time::now_ms();
    let Ok(mut plays) = DIRECT_PLAYS.lock() else { return };
    // A play nobody stopped for six hours is dropped.
    plays.retain(|_, p| now - p.last_at < 6 * 60 * 60 * 1000);
    let play = plays.entry((auth.actor.user_id.0, item)).or_insert(DirectPlay {
        started_at: now,
        last_at: now,
        played_ms: 0,
        paused: r.paused,
        device,
        network,
    });
    if !play.paused {
        play.played_ms += (now - play.last_at).clamp(0, 30_000);
    }
    play.last_at = now;
    play.paused = r.paused;
}

/// Writes a finished direct play to the watch history.
async fn finish_direct_play(state: &AppState, auth: &JfUser, r: &Report) -> Result<(), ApiError> {
    let Some(item) = r.item else { return Ok(()) };
    let now = mbl_core::time::now_ms();
    let play = DIRECT_PLAYS.lock().ok().and_then(|mut p| p.remove(&(auth.actor.user_id.0, item)));
    let Some(play) = play else { return Ok(()) };
    let played =
        play.played_ms + if play.paused { 0 } else { (now - play.last_at).clamp(0, 30_000) };
    let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
    state
        .services
        .jellyfin
        .record_play(
            &auth.actor,
            mbl_db::repo::watch::NewWatchHistory {
                user_id: auth.actor.user_id,
                item_id: ItemId(item),
                started_at: play.started_at,
                stopped_at: now,
                method: "directPlay",
                client: Some("jellyfin"),
                network: play.network,
                device: play.device.as_deref(),
                position_ms: r.position_ms.and_then(|p| i64::try_from(p).ok()),
                duration_ms: detail.duration_ms.filter(|d| *d > 0),
                played_ms: Some(played),
                reasons: None,
            },
        )
        .await?;
    Ok(())
}

/// Progress without an MBL session (the client plays the file itself).
async fn record(state: &AppState, auth: &JfUser, r: &Report) -> Result<(), ApiError> {
    let (Some(item), Some(position)) = (r.item, r.position_ms) else {
        return Ok(());
    };
    let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
    let duration = detail.duration_ms.and_then(|d| u64::try_from(d).ok()).unwrap_or(0);
    if duration > 0 {
        state
            .services
            .watch
            .record_progress(&auth.actor, ItemId(item), position, duration, false)
            .await?;
    }
    Ok(())
}

async fn on_progress(
    state: &AppState,
    auth: &JfUser,
    headers: &HeaderMap,
    net: mbl_remote::NetworkClass,
    body: &Value,
) -> Result<StatusCode, ApiError> {
    let r = report(body);
    if mbl_session(state, auth, &r).is_none() {
        note_direct_play(auth, &r, app_device(headers), network_name(net));
    }
    match mbl_session(state, auth, &r) {
        Some(session) => {
            let req = PlaybackProgressRequest {
                position_ms: r.position_ms.unwrap_or(0),
                state: if r.paused { PlaybackState::Paused } else { PlaybackState::Playing },
                subtitle_stream_index: None,
            };
            state.services.playback.progress(&auth.actor, &session, req).await?;
        }
        None => record(state, auth, &r).await?,
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn playing(
    State(state): State<AppState>,
    auth: JfUser,
    ClientNetwork(net): ClientNetwork,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    on_progress(&state, &auth, &headers, net, &body).await
}

async fn progress(
    State(state): State<AppState>,
    auth: JfUser,
    ClientNetwork(net): ClientNetwork,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    on_progress(&state, &auth, &headers, net, &body).await
}

async fn ping(_auth: JfUser) -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn stopped(
    State(state): State<AppState>,
    auth: JfUser,
    Json(body): Json<Value>,
) -> Result<StatusCode, ApiError> {
    let r = report(&body);
    match mbl_session(&state, &auth, &r) {
        Some(session) => {
            let req = PlaybackStopRequest { position_ms: r.position_ms };
            state.services.playback.stop(&auth.actor, &session, req).await?;
        }
        None => {
            record(&state, &auth, &r).await?;
            finish_direct_play(&state, &auth, &r).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn stop_encoding(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<StatusCode, ApiError> {
    if let Some(session) = params.get("playsessionid")
        && state.services.playback.get_session(&auth.actor, session).is_some()
    {
        state
            .services
            .playback
            .stop(&auth.actor, session, PlaybackStopRequest { position_ms: None })
            .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jellyfin_profiles_become_direct_play_rules() {
        let profile = json!({
            "DirectPlayProfiles": [
                { "Container": "mkv,mp4", "VideoCodec": "h264,hevc", "AudioCodec": "", "Type": "Video" },
                { "Container": "flac", "Type": "Audio" }
            ]
        });
        let PlaybackProfileInput::Overlay(overlay) = profile_from(Some(&profile)) else {
            panic!("overlay expected");
        };
        let rules = overlay.direct_play.unwrap();
        assert_eq!(rules[0].containers, vec!["matroska", "mkv", "mp4"]);
        assert_eq!(rules[0].video_codecs, vec!["h264", "hevc"]);
        assert!(rules[0].audio_codecs.contains(&"truehd".to_owned()));
        assert!(rules[1].video_codecs.is_empty());
        assert!(matches!(profile_from(None), PlaybackProfileInput::Named(_)));
    }
}
