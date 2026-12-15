//! OpenSubsonic API compatibility (`/rest/*`) (M7.4).
//! Compatible with standard Subsonic and OpenSubsonic clients (Symfonium, Feishin, DSub, etc.).

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use mbl_core::{Actor, Error, ItemId, LibraryKind, MediaKind, PlaylistId};

use crate::extract::{ClientNetwork, client_ip};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::AppState;

const SUBSONIC_VERSION: &str = "1.16.1";
const SERVER_VERSION: &str = "0.6.0";

#[derive(Debug, Clone, Deserialize)]
pub struct SubsonicParams {
    pub u: Option<String>, // username
    pub p: Option<String>, // password
    pub t: Option<String>, // token = md5(password + salt)
    pub s: Option<String>, // salt
    pub v: Option<String>, // client version
    pub c: Option<String>, // client name
    pub f: Option<String>, // "json" or "xml"
    pub id: Option<String>,
    pub query: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/rest/{action}", get(subsonic_handler).post(subsonic_handler))
}

/// A Subsonic error: its code and message.
type Failure = (i32, String);

fn failure(code: i32, message: impl Into<String>) -> Failure {
    (code, message.into())
}

async fn subsonic_handler(
    State(state): State<AppState>,
    Path(action): Path<String>,
    Query(params): Query<SubsonicParams>,
    ClientNetwork(network): ClientNetwork,
    extensions: axum::http::Extensions,
) -> Response {
    let action = action.trim_end_matches(".view");
    let is_json = params.f.as_deref() == Some("json");

    // Ping doesn't require authentication in some clients or can succeed if unauthenticated
    if action == "ping" && params.u.is_none() {
        return make_response(is_json, json!({}));
    }
    let ip = client_ip(&extensions);
    let result = match authenticate(&state, &params, &ip, network.is_wan()).await {
        Ok(actor) => answer(&state, &actor, action, &params).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(body) => make_response(is_json, body),
        Err((code, message)) => make_error(is_json, code, &message),
    }
}

async fn answer(
    state: &AppState,
    actor: &Actor,
    action: &str,
    params: &SubsonicParams,
) -> Result<Value, Failure> {
    match action {
        "ping" | "scrobble" | "star" | "unstar" => Ok(json!({})),
        "getLicense" => Ok(json!({
            "license": {
                "valid": true,
                "email": "user@mbl.local",
                "licenseExpires": "2099-01-01T00:00:00Z"
            }
        })),
        "getMusicFolders" => Ok(music_folders(state, actor).await),
        "getArtists" | "getIndexes" => Ok(artists(state, actor).await),
        "getArtist" => Ok(artist(state, actor, required_id(params)?).await),
        "getAlbum" => Ok(album(state, actor, required_id(params)?).await),
        "getSong" => song(state, actor, required_id(params)?).await,
        "search3" => Ok(search3(state, actor, params.query.as_deref().unwrap_or("")).await),
        "getPlaylists" => Ok(playlists(state, actor).await),
        "getPlaylist" => playlist(state, actor, required_id(params)?).await,
        _ => Err(failure(0, format!("Unsupported action: {action}"))),
    }
}

/// The `id` parameter; one that is not a number names nothing (id 0).
fn required_id(params: &SubsonicParams) -> Result<i64, Failure> {
    let id =
        params.id.as_deref().ok_or_else(|| failure(10, "Required parameter is missing: id"))?;
    Ok(id.parse().unwrap_or(0))
}

async fn music_folders(state: &AppState, actor: &Actor) -> Value {
    let libs = state.services.libraries.list(actor).await.unwrap_or_default();
    let folders: Vec<Value> = libs
        .into_iter()
        .filter(|l| l.kind == LibraryKind::Music)
        .map(|l| json!({ "id": l.id.0, "name": l.name }))
        .collect();
    json!({ "musicFolders": { "musicFolder": folders } })
}

async fn artists(state: &AppState, actor: &Actor) -> Value {
    let groups = state.services.items.search(actor, "").await.unwrap_or_default();
    let artists: Vec<Value> = groups
        .into_iter()
        .filter(|g| g.kind == MediaKind::Artist)
        .flat_map(|g| g.items)
        .map(|it| json!({ "id": it.id.0, "name": it.title, "albumCount": 1 }))
        .collect();
    json!({ "artists": { "index": [{ "name": "Artists", "artist": artists }] } })
}

async fn artist(state: &AppState, actor: &Actor, id: i64) -> Value {
    let item = state.services.items.get(actor, ItemId(id)).await.ok();
    let name = item.map(|it| it.title).unwrap_or_else(|| "Artist".into());
    let children = state.services.items.children(actor, ItemId(id)).await.unwrap_or_default();
    let albums: Vec<Value> = children
        .into_iter()
        .map(|al| {
            json!({ "id": al.id.0, "name": al.title, "artist": name, "artistId": id, "year": al.year })
        })
        .collect();
    json!({
        "artist": { "id": id, "name": name, "albumCount": albums.len(), "album": albums }
    })
}

async fn album(state: &AppState, actor: &Actor, id: i64) -> Value {
    let item = state.services.items.get(actor, ItemId(id)).await.ok();
    let album_name = item.as_ref().map(|it| it.title.clone()).unwrap_or_else(|| "Album".into());
    let year = item.as_ref().and_then(|it| it.year);
    let children = state.services.items.children(actor, ItemId(id)).await.unwrap_or_default();
    let songs: Vec<Value> = children
        .into_iter()
        .map(|tr| {
            json!({
                "id": tr.id.0,
                "parent": id,
                "title": tr.title,
                "album": album_name,
                "artist": "Artist",
                "year": year,
                "duration": tr.duration_ms.unwrap_or(0) / 1000,
                "contentType": "audio/flac",
                "suffix": "flac",
                "isDir": false,
            })
        })
        .collect();
    json!({
        "album": {
            "id": id,
            "name": album_name,
            "artist": "Artist",
            "songCount": songs.len(),
            "duration": 0,
            "song": songs,
        }
    })
}

async fn song(state: &AppState, actor: &Actor, id: i64) -> Result<Value, Failure> {
    let tr = state
        .services
        .items
        .get(actor, ItemId(id))
        .await
        .map_err(|_| failure(70, "Data not found"))?;
    Ok(json!({
        "song": {
            "id": tr.id.0,
            "title": tr.title,
            "album": "Album",
            "artist": "Artist",
            "duration": tr.duration_ms.unwrap_or(0) / 1000,
            "contentType": "audio/flac",
            "suffix": "flac",
            "isDir": false,
        }
    }))
}

async fn search3(state: &AppState, actor: &Actor, query: &str) -> Value {
    let groups = state.services.items.search(actor, query).await.unwrap_or_default();
    let (mut artists, mut albums, mut songs) = (Vec::new(), Vec::new(), Vec::new());
    for it in groups.into_iter().flat_map(|g| g.items) {
        match it.kind {
            MediaKind::Artist => artists.push(json!({ "id": it.id.0, "name": it.title })),
            MediaKind::Album => {
                albums.push(json!({ "id": it.id.0, "name": it.title, "artist": "Artist" }))
            }
            MediaKind::Track => songs.push(json!({
                "id": it.id.0,
                "title": it.title,
                "artist": "Artist",
                "album": "Album",
                "duration": it.duration_ms.unwrap_or(0) / 1000,
            })),
            _ => {}
        }
    }
    json!({ "searchResult3": { "artist": artists, "album": albums, "song": songs } })
}

fn playlist_json(p: &mbl_db::repo::playlists::PlaylistRow) -> Value {
    json!({
        "id": p.id.0,
        "name": p.name,
        "songCount": p.item_count,
        "public": p.is_public,
        "created": p.created_at,
    })
}

async fn playlists(state: &AppState, actor: &Actor) -> Value {
    let lists = state.services.playlists.list_playlists(actor).await.unwrap_or_default();
    let lists: Vec<Value> = lists.iter().map(playlist_json).collect();
    json!({ "playlists": { "playlist": lists } })
}

async fn playlist(state: &AppState, actor: &Actor, id: i64) -> Result<Value, Failure> {
    let list = state.services.playlists.get_playlist(actor, PlaylistId(id)).await.ok().flatten();
    let list = list.ok_or_else(|| failure(70, "Data not found"))?;
    Ok(json!({ "playlist": playlist_json(&list) }))
}

/// Signs the client in with its user name and password (`p`, plain or `enc:` + hex).
///
/// Token sign-in (`t` = md5(password + salt)) needs the password in plain text on the
/// server; MBL keeps only Argon2 hashes, so it answers code 41 and clients fall back to a
/// password ("legacy authentication" in some). Attempts count against the sign-in limit, the
/// user's library permissions and age limit apply, and accounts with two-step sign-in are
/// refused (see `AuthService::subsonic_actor`).
async fn authenticate(
    state: &AppState,
    params: &SubsonicParams,
    ip: &str,
    is_wan: bool,
) -> Result<Actor, Failure> {
    let Some(username) = params.u.as_deref() else {
        return Err(failure(10, "Required parameter is missing: u"));
    };
    let Some(password) = params.p.as_deref() else {
        if params.t.is_some() {
            return Err(failure(
                41,
                "Token authentication is not supported; sign in with the password",
            ));
        }
        return Err(failure(10, "Required parameter is missing: p"));
    };
    let password = decode_password(password).ok_or_else(|| failure(40, WRONG_PASSWORD))?;
    let limiter = &state.login_limiter;
    state
        .services
        .auth
        .subsonic_actor(username, &password, is_wan, || limiter.check(ip, username))
        .await
        .map_err(|error| match error {
            Error::RateLimited { retry_after_secs } => {
                failure(0, format!("Too many sign-in attempts; try again in {retry_after_secs} s"))
            }
            Error::Forbidden => failure(
                50,
                "Admin accounts sign in to Subsonic apps only at home or over Tailscale",
            ),
            _ => failure(40, WRONG_PASSWORD),
        })
}

const WRONG_PASSWORD: &str = "Wrong username or password";

/// A Subsonic password: plain, or `enc:` followed by its UTF-8 bytes in hex.
fn decode_password(p: &str) -> Option<String> {
    let Some(hex) = p.strip_prefix("enc:") else {
        return Some(p.to_owned());
    };
    if hex.len() % 2 != 0 {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect();
    String::from_utf8(bytes?).ok()
}

fn make_response(is_json: bool, body: Value) -> Response {
    if is_json {
        let mut resp_obj = serde_json::Map::new();
        resp_obj.insert("status".into(), Value::String("ok".into()));
        resp_obj.insert("version".into(), Value::String(SUBSONIC_VERSION.into()));
        resp_obj.insert("type".into(), Value::String("mbl".into()));
        resp_obj.insert("serverVersion".into(), Value::String(SERVER_VERSION.into()));
        resp_obj.insert("openSubsonic".into(), Value::Bool(true));

        if let Value::Object(map) = body {
            for (k, v) in map {
                resp_obj.insert(k, v);
            }
        }

        let full = json!({ "subsonic-response": resp_obj });
        ([(axum::http::header::CONTENT_TYPE, "application/json")], full.to_string()).into_response()
    } else {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<subsonic-response xmlns="http://subsonic.org/restapi" status="ok" version="{}" type="mbl" serverVersion="{}" openSubsonic="true"/>"#,
            SUBSONIC_VERSION, SERVER_VERSION
        );
        ([(axum::http::header::CONTENT_TYPE, "text/xml; charset=utf-8")], xml).into_response()
    }
}

fn make_error(is_json: bool, code: i32, message: &str) -> Response {
    if is_json {
        let full = json!({
            "subsonic-response": {
                "status": "failed",
                "version": SUBSONIC_VERSION,
                "type": "mbl",
                "serverVersion": SERVER_VERSION,
                "openSubsonic": true,
                "error": {
                    "code": code,
                    "message": message,
                }
            }
        });
        ([(axum::http::header::CONTENT_TYPE, "application/json")], full.to_string()).into_response()
    } else {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<subsonic-response xmlns="http://subsonic.org/restapi" status="failed" version="{}" type="mbl" serverVersion="{}" openSubsonic="true">
  <error code="{}" message="{}"/>
</subsonic-response>"#,
            SUBSONIC_VERSION, SERVER_VERSION, code, message
        );
        ([(axum::http::header::CONTENT_TYPE, "text/xml; charset=utf-8")], xml).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_plain_or_hex_after_enc() {
        assert_eq!(decode_password("sesame").as_deref(), Some("sesame"));
        assert_eq!(decode_password("enc:736573616d65").as_deref(), Some("sesame"));
        assert_eq!(decode_password("enc:7"), None);
        assert_eq!(decode_password("enc:zz"), None);
        assert_eq!(decode_password("enc:").as_deref(), Some(""));
    }
}
