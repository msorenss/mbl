//! The smaller calls Jellyfin apps make (found in Findroid's and Streamyfin's code):
//! media segments (intro/credits), suggestions, user data in one call, downloads, Quick
//! Connect approval from an app, and harmless answers for what MBL does not offer through
//! this layer (Live TV, remote sessions, studios, upcoming episodes, theme songs).

use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use mbl_core::{Error, ItemId, MediaKind, PartId};
use mbl_db::repo::items::ItemFilter;
use mbl_db::repo::jellyfin::{self as repo, JfQuery, JfSort};
use serde_json::{Value, json};

use super::auth::JfUser;
use super::dto;
use super::ids::{IdKind, expect, ticks};
use super::{Params, field};
use crate::{ApiError, AppState};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/mediasegments/{id}", get(media_segments))
        .route("/items/suggestions", get(suggestions))
        .route("/users/{uid}/suggestions", get(suggestions_for))
        .route("/useritems/{id}/userdata", get(get_user_data).post(set_user_data))
        .route("/users/{uid}/items/{id}/userdata", get(get_user_data_for).post(set_user_data_for))
        .route("/items/{id}/download", get(download))
        .route("/quickconnect/authorize", post(authorize_quick_connect))
        .route("/getutctime", get(utc_time))
        .route("/users/configuration", post(no_content))
        .route("/users/{uid}/configuration", post(no_content_for))
        .route("/devices/options", post(no_content))
        .route("/localization/cultures", get(cultures))
        .route("/sessions", get(sessions))
        .route("/studios", get(empty_result))
        .route("/shows/upcoming", get(empty_result))
        .route("/items/{id}/themesongs", get(theme_songs))
        .route("/items/{id}/themevideos", get(theme_videos))
        .route("/items/{id}/thememedia", get(theme_media))
        .route("/livetv/channels", get(empty_result))
        .route("/livetv/programs", get(empty_result).post(empty_result))
        .route("/livetv/programs/recommended", get(empty_result))
        .route("/livetv/info", get(live_tv_info))
        .route("/livestreams/close", post(no_content))
        .route("/livetv/{*rest}", get(empty_result))
        .route("/playback/bitratetest", get(bitrate_test))
        .route("/videos/{id}/additionalparts", get(empty_result_of))
        .route("/items/{id}/images", get(no_image_infos))
        .route("/localization/parentalratings", get(parental_ratings))
        .route("/localization/countries", get(empty_list))
        .route("/library/mediafolders", get(media_folders))
}

async fn empty_result_of(_auth: JfUser, Path(_id): Path<String>) -> Json<Value> {
    Json(dto::result(Vec::new(), 0, 0))
}

async fn no_image_infos(_auth: JfUser, Path(_id): Path<String>) -> Json<Value> {
    Json(json!([]))
}

async fn empty_list(_auth: JfUser) -> Json<Value> {
    Json(json!([]))
}

/// Bytes for the app's speed test (Swiftfin's automatic quality), at most 10 MB.
async fn bitrate_test(_auth: JfUser, params: Params) -> Response {
    use axum::response::IntoResponse;
    let size = params.int("size").and_then(|s| usize::try_from(s).ok()).unwrap_or(102_400);
    let body = vec![0u8; size.min(10_000_000)];
    ([(axum::http::header::CONTENT_TYPE, "application/octet-stream")], body).into_response()
}

async fn parental_ratings(_auth: JfUser) -> Json<Value> {
    let list: Vec<Value> = [("G", 0), ("PG", 10), ("PG-13", 13), ("R", 17), ("NC-17", 18)]
        .iter()
        .map(|(name, value)| json!({ "Name": name, "Value": value }))
        .collect();
    Json(Value::Array(list))
}

async fn media_folders(
    State(state): State<AppState>,
    auth: JfUser,
) -> Result<Json<Value>, ApiError> {
    let libs = state.services.libraries.list(&auth.actor).await?;
    let items: Vec<Value> =
        libs.iter().map(|l| dto::library_view(&state.info.server_id, l)).collect();
    let total = i64::try_from(items.len()).unwrap_or(0);
    Ok(Json(dto::result(items, total, 0)))
}

async fn no_content(_auth: JfUser) -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn no_content_for(_auth: JfUser, Path(_uid): Path<String>) -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn empty_result(_auth: JfUser) -> Json<Value> {
    Json(dto::result(Vec::new(), 0, 0))
}

/// A title's theme songs (`theme`) or backdrop videos (`backdrop`) as Jellyfin's theme media.
async fn themes(state: &AppState, auth: &JfUser, id: &str, kind: &str) -> Result<Value, ApiError> {
    let item = expect(id, IdKind::Item)?;
    let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
    let audio = kind == "theme";
    let items: Vec<Value> = detail
        .extras
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| {
            json!({
                "Id": super::ids::encode(IdKind::Item, e.id.0),
                "Name": e.title,
                "ServerId": state.info.server_id,
                "Type": if audio { "Audio" } else { "Video" },
                "MediaType": if audio { "Audio" } else { "Video" },
                "IsFolder": false,
                "ParentId": id,
                "RunTimeTicks": e.duration_ms.map(ticks),
                "ExtraType": if audio { "ThemeSong" } else { "ThemeVideo" },
            })
        })
        .collect();
    let total = items.len();
    Ok(json!({ "Items": items, "TotalRecordCount": total, "StartIndex": 0, "OwnerId": id }))
}

async fn theme_songs(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(themes(&state, &auth, &id, "theme").await?))
}

async fn theme_videos(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(themes(&state, &auth, &id, "backdrop").await?))
}

async fn theme_media(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let songs = themes(&state, &auth, &id, "theme").await?;
    let videos = themes(&state, &auth, &id, "backdrop").await?;
    Ok(Json(json!({
        "ThemeSongsResult": songs,
        "ThemeVideosResult": videos,
        "SoundtrackSongsResult": { "Items": [], "TotalRecordCount": 0, "StartIndex": 0, "OwnerId": id }
    })))
}

async fn live_tv_info(_auth: JfUser) -> Json<Value> {
    Json(json!({ "Services": [], "IsEnabled": false, "EnabledUsers": [] }))
}

async fn sessions(_auth: JfUser) -> Json<Value> {
    // Remote control of other sessions is not offered through this layer.
    Json(json!([]))
}

async fn utc_time() -> Json<Value> {
    let now = dto::iso_from_ms(mbl_core::time::now_ms());
    Json(json!({ "RequestReceptionTime": now, "ResponseTransmissionTime": now }))
}

async fn cultures() -> Json<Value> {
    let list: Vec<Value> = [
        ("English", "en", "eng"),
        ("Swedish", "sv", "swe"),
        ("German", "de", "deu"),
        ("French", "fr", "fra"),
        ("Spanish", "es", "spa"),
    ]
    .iter()
    .map(|(name, two, three)| {
        json!({
            "Name": name,
            "DisplayName": name,
            "TwoLetterISOLanguageName": two,
            "ThreeLetterISOLanguageName": three,
            "ThreeLetterISOLanguageNames": [three]
        })
    })
    .collect();
    Json(Value::Array(list))
}

/// A segment id: a GUID made from the item and the segment's place in the list.
fn segment_id(item: i64, n: usize) -> String {
    format!("6d626c0a{n:08x}{item:016x}")
}

/// Intro and credits (MBL's detected markers and chapter names) as Jellyfin's media
/// segments, which apps offer to skip.
async fn media_segments(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let item = expect(&id, IdKind::Item)?;
    let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
    let mut found: Vec<(&'static str, i64, i64)> = Vec::new();
    let markers = mbl_db::repo::markers::MarkersRepo::new(state.db.clone())
        .list_for_item(ItemId(item))
        .await
        .unwrap_or_default();
    for m in markers {
        let kind = match m.kind.as_str() {
            "intro" => "Intro",
            "credits" => "Outro",
            "recap" => "Recap",
            _ => continue,
        };
        found.push((kind, m.start_ms, m.end_ms));
    }
    let part: Option<PartId> =
        detail.versions.iter().flat_map(|v| v.parts.iter()).find(|p| !p.missing).map(|p| p.id);
    if let Some(part) = part
        && let Ok(Some(raw)) = mbl_db::repo::media::part_chapters(&state.db, part).await
    {
        let chapters: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
        for c in chapters {
            let title = c["title"].as_str().unwrap_or("").to_ascii_lowercase();
            let kind = if title.contains("intro") || title.contains("opening") {
                "Intro"
            } else if title.contains("credit") || title.contains("ending") {
                "Outro"
            } else {
                continue;
            };
            let (start, end) =
                (c["startMs"].as_i64().unwrap_or(0), c["endMs"].as_i64().unwrap_or(0));
            if !found.iter().any(|(k, s, _)| *k == kind && (s - start).abs() <= 1_000) {
                found.push((kind, start, end));
            }
        }
    }
    found.sort_by_key(|(_, start, _)| *start);
    let items: Vec<Value> = found
        .iter()
        .filter(|(_, s, e)| e > s)
        .enumerate()
        .map(|(n, (kind, start, end))| {
            json!({
                "Id": segment_id(item, n),
                "ItemId": id,
                "Type": kind,
                "StartTicks": ticks(*start),
                "EndTicks": ticks(*end)
            })
        })
        .collect();
    let total = i64::try_from(items.len()).unwrap_or(0);
    Ok(Json(dto::result(items, total, 0)))
}

/// Unwatched films and series in random order.
async fn suggestions(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let mut kinds: Vec<MediaKind> =
        params.list("type").iter().flat_map(|t| dto::kinds_for(t).iter().copied()).collect();
    if kinds.is_empty() {
        kinds = vec![MediaKind::Movie, MediaKind::Show];
    }
    let limit = params.int("limit").and_then(|l| u32::try_from(l).ok()).unwrap_or(20).min(100);
    let q = JfQuery {
        recursive: true,
        kinds,
        played: Some(false),
        sort: vec![(JfSort::Random, false)],
        limit: Some(limit),
        ..JfQuery::default()
    };
    let filter = ItemFilter::for_user(&auth.actor);
    let (rows, _) = repo::query(&state.db, &filter, &q).await?;
    let total = i64::try_from(rows.len()).unwrap_or(0);
    let items = rows.iter().map(|r| dto::item(&state.info.server_id, r)).collect();
    Ok(Json(dto::result(items, total, 0)))
}

async fn suggestions_for(
    state: State<AppState>,
    auth: JfUser,
    Path(_uid): Path<String>,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    suggestions(state, auth, params).await
}

async fn user_data(state: &AppState, auth: &JfUser, item: i64) -> Result<Json<Value>, ApiError> {
    let filter = ItemFilter::for_user(&auth.actor);
    let row = repo::by_ids(&state.db, &filter, &[ItemId(item)])
        .await?
        .into_iter()
        .next()
        .ok_or(Error::NotFound)?;
    Ok(Json(dto::user_data(&row)))
}

async fn get_user_data(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    user_data(&state, &auth, expect(&id, IdKind::Item)?).await
}

async fn get_user_data_for(
    state: State<AppState>,
    auth: JfUser,
    Path((_uid, id)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    get_user_data(state, auth, Path(id)).await
}

/// `UpdateUserItemDataDto`: played, favourite and position in one call.
async fn set_user_data(
    State(state): State<AppState>,
    auth: JfUser,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let item = expect(&id, IdKind::Item)?;
    // Checks access before anything changes.
    let _ = user_data(&state, &auth, item).await?;
    if let Some(played) = field(&body, "Played").and_then(Value::as_bool) {
        if played {
            state.services.watch.mark_watched(&auth.actor, ItemId(item)).await?;
        } else {
            state.services.watch.mark_unwatched(&auth.actor, ItemId(item)).await?;
        }
    }
    if let Some(favorite) = field(&body, "IsFavorite").and_then(Value::as_bool) {
        repo::set_favorite(&state.db, auth.actor.user_id.0, ItemId(item), favorite).await?;
    }
    if let Some(position) = field(&body, "PlaybackPositionTicks")
        .and_then(Value::as_i64)
        .map(super::ids::ms)
        .and_then(|m| u64::try_from(m).ok())
    {
        let detail = state.services.items.get(&auth.actor, ItemId(item)).await?;
        let duration = detail.duration_ms.and_then(|d| u64::try_from(d).ok()).unwrap_or(0);
        if duration > 0 {
            state
                .services
                .watch
                .record_progress(&auth.actor, ItemId(item), position, duration, false)
                .await?;
        }
    }
    user_data(&state, &auth, item).await
}

async fn set_user_data_for(
    state: State<AppState>,
    auth: JfUser,
    Path((_uid, id)): Path<(String, String)>,
    body: Json<Value>,
) -> Result<Json<Value>, ApiError> {
    set_user_data(state, auth, Path(id), body).await
}

/// The original file, as Jellyfin's download does (same access as streaming).
async fn download(
    State(state): State<AppState>,
    auth: JfUser,
    method: Method,
    headers: HeaderMap,
    Path(id): Path<String>,
    params: Params,
) -> Result<Response, ApiError> {
    super::playback::direct(&state, &auth, &method, &headers, &id, &params).await
}

/// An app that is signed in approves another device's Quick Connect code.
async fn authorize_quick_connect(
    State(state): State<AppState>,
    auth: JfUser,
    params: Params,
) -> Result<Json<Value>, ApiError> {
    let code = params.get("code").ok_or_else(|| Error::Validation("code is required".into()))?;
    state.services.intelligence.quick_connect_authorize(&auth.actor, code).await?;
    Ok(Json(json!(true)))
}
