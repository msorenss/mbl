//! Online lyrics (Karalyr, then LRCLIB) behind an admin switch, with a cache per track.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use common::TestApp;
use serde_json::{Value, json};

/// Every request a fake provider saw: (provider, query).
type Seen = Arc<Mutex<Vec<(String, HashMap<String, String>)>>>;

async fn karalyr(State(seen): State<Seen>, Query(q): Query<HashMap<String, String>>) -> Response {
    seen.lock().unwrap().push(("karalyr".into(), q.clone()));
    if q.get("track_name").map(String::as_str) == Some("Word Song") {
        return Json(json!({
            "plainLyrics": "Hello world",
            "syncedLyrics": "[00:01.00]<00:01.00>Hello <00:01.50>world",
            "karalyr": { "has_word_timing": true }
        }))
        .into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "code": 404, "name": "TrackNotFound" }))).into_response()
}

async fn lrclib(State(seen): State<Seen>, Query(q): Query<HashMap<String, String>>) -> Response {
    seen.lock().unwrap().push(("lrclib".into(), q.clone()));
    match q.get("track_name").map(String::as_str) {
        Some("Line Song") => Json(json!({
            "plainLyrics": "First\nSecond",
            "syncedLyrics": "[00:02.00]First\n[00:04.00]Second"
        }))
        .into_response(),
        Some("Timed Song") => Json(json!({
            "syncedLyrics": "[00:01.00]Made up",
            "hasWordSync": true,
            "lyricsfile": "metadata:\n  language: tl\nlines:\n- text: Made up\n  start_ms: 1000\n  \
                           end_ms: 2000\n  words:\n  - text: 'Made '\n    start_ms: 1000\n  - text: \
                           up\n    start_ms: 1420\n"
        }))
        .into_response(),
        Some("Flaky Song") => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        _ => (StatusCode::NOT_FOUND, Json(json!({ "code": 404 }))).into_response(),
    }
}

async fn spawn_providers() -> (String, Seen) {
    let seen: Seen = Arc::default();
    let router = Router::new()
        .route("/k/api/get", get(karalyr))
        .route("/l/api/get", get(lrclib))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, seen)
}

async fn insert_item(
    db: &mbl_db::Db,
    lib: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
    duration_ms: Option<i64>,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, duration_ms, added_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, 1, 1) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title.to_lowercase())
    .bind(duration_ms)
    .fetch_one(&db.write)
    .await
    .unwrap()
}

fn calls(seen: &Seen) -> usize {
    seen.lock().unwrap().len()
}

#[tokio::test]
async fn online_lyrics_are_off_by_default_then_fetched_once_and_cached() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let (base, seen) = spawn_providers().await;

    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await;
    assert_eq!(lib.status, StatusCode::CREATED, "{:?}", lib.body);
    let lib = lib.body["id"].as_i64().unwrap();
    let artist = insert_item(&db, lib, "artist", None, "The Band", None).await;
    let album = insert_item(&db, lib, "album", Some(artist), "First Album", None).await;
    let line_song = insert_item(&db, lib, "track", Some(album), "Line Song", Some(212_400)).await;
    let word_song = insert_item(&db, lib, "track", Some(album), "Word Song", Some(180_000)).await;
    let unknown = insert_item(&db, lib, "track", Some(album), "Nobody Knows", None).await;
    let flaky = insert_item(&db, lib, "track", Some(album), "Flaky Song", None).await;
    let lyrics = |id: i64| format!("/api/v1/items/{id}/lyrics");

    // Off by default: nothing leaves the server.
    let settings = app.call(Method::GET, "/api/v1/system/lyrics", Some(&admin), None).await;
    assert_eq!(settings.status, StatusCode::OK, "{:?}", settings.body);
    assert_eq!(settings.body["enabled"], false);
    assert_eq!(settings.body["karalyrUrl"], "https://karalyr.com");
    assert_eq!(settings.body["lrclibUrl"], "https://lrclib.net");
    let res = app.call(Method::GET, &lyrics(line_song), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(calls(&seen), 0);

    // Only admins see or change the settings.
    let refused = app.call(Method::GET, "/api/v1/system/lyrics", Some(&viewer), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let refused = app
        .call(Method::PUT, "/api/v1/system/lyrics", Some(&viewer), Some(json!({ "enabled": true })))
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let bad = app
        .call(
            Method::PUT,
            "/api/v1/system/lyrics",
            Some(&admin),
            Some(json!({ "enabled": true, "karalyrUrl": "ftp://example.com", "lrclibUrl": "" })),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", bad.body);

    let saved = app
        .call(
            Method::PUT,
            "/api/v1/system/lyrics",
            Some(&admin),
            Some(json!({ "enabled": true, "karalyrUrl": format!("{base}/k/"), "lrclibUrl": format!("{base}/l") })),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    assert_eq!(saved.body["karalyrUrl"], format!("{base}/k"));

    // Karalyr misses, LRCLIB has line-synced lyrics; the query names artist, album and length.
    let res = app.call(Method::GET, &lyrics(line_song), Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["source"], "lrclib");
    assert_eq!(res.body["synced"], true);
    assert_eq!(res.body["lines"][1], json!({ "startMs": 4000, "text": "Second" }));
    {
        let seen = seen.lock().unwrap();
        let names: Vec<&str> = seen.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, ["karalyr", "lrclib"]);
        let q = &seen[1].1;
        assert_eq!(q["track_name"], "Line Song");
        assert_eq!(q["artist_name"], "The Band");
        assert_eq!(q["album_name"], "First Album");
        assert_eq!(q["duration"], "212");
    }
    // The second time comes from the cache.
    let again = app.call(Method::GET, &lyrics(line_song), Some(&admin), None).await;
    assert_eq!(again.body["source"], "lrclib");
    assert_eq!(calls(&seen), 2);

    // Karalyr's word timings reach the player.
    let res = app.call(Method::GET, &lyrics(word_song), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["source"], "karalyr");
    let words = &res.body["lines"][0]["words"];
    assert_eq!(words.as_array().map(Vec::len), Some(2), "{words:?}");
    assert_eq!(words[1]["startMs"], 1500);
    assert_eq!(calls(&seen), 3, "a synced Karalyr hit does not ask LRCLIB");

    // A clean miss everywhere is remembered; a provider error is not.
    let miss = app.call(Method::GET, &lyrics(unknown), Some(&admin), None).await;
    assert_eq!(miss.status, StatusCode::NOT_FOUND);
    let before = calls(&seen);
    let miss = app.call(Method::GET, &lyrics(unknown), Some(&admin), None).await;
    assert_eq!(miss.status, StatusCode::NOT_FOUND);
    assert_eq!(calls(&seen), before, "a remembered miss asks nobody");
    let flaky_res = app.call(Method::GET, &lyrics(flaky), Some(&admin), None).await;
    assert_eq!(flaky_res.status, StatusCode::NOT_FOUND);
    let before = calls(&seen);
    app.call(Method::GET, &lyrics(flaky), Some(&admin), None).await;
    assert_eq!(calls(&seen), before + 2, "an error is asked again next time");

    let settings = app.call(Method::GET, "/api/v1/system/lyrics", Some(&admin), None).await;
    assert_eq!(settings.body["cachedTracks"], 2);
    assert_eq!(settings.body["cacheMisses"], 1);

    // Clearing forgets hits and misses.
    let cleared = app.call(Method::DELETE, "/api/v1/system/lyrics/cache", Some(&admin), None).await;
    assert_eq!(cleared.status, StatusCode::OK, "{:?}", cleared.body);
    assert_eq!(cleared.body["cachedTracks"], 0);
    assert_eq!(cleared.body["cacheMisses"], 0);
    let refused =
        app.call(Method::DELETE, "/api/v1/system/lyrics/cache", Some(&viewer), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    // Turned off again: cached or not, nothing is fetched or served from online sources.
    app.call(Method::GET, &lyrics(line_song), Some(&admin), None).await;
    let off = app
        .call(
            Method::PUT,
            "/api/v1/system/lyrics",
            Some(&admin),
            Some(json!({ "enabled": false, "karalyrUrl": format!("{base}/k"), "lrclibUrl": format!("{base}/l") })),
        )
        .await;
    assert_eq!(off.body["enabled"], Value::Bool(false));
    let before = calls(&seen);
    let res = app.call(Method::GET, &lyrics(line_song), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(calls(&seen), before);
}

/// An external lyrics plugin: timed words for one song, plain ones for another, and a fault.
async fn plugin(
    State(seen): State<Arc<Mutex<Vec<Value>>>>,
    headers: axum::http::HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    assert_eq!(headers["authorization"], "Bearer lyrics-token");
    seen.lock().unwrap().push(request.clone());
    Json(match request["input"]["title"].as_str() {
        Some("Plugin Song") => json!({ "ok": { "text": "[00:03.00]From the plugin" } }),
        Some("Plain Song") => json!({ "ok": { "text": "Without times" } }),
        Some("Broken Song") => json!({ "error": { "code": "unavailable", "message": "down" } }),
        _ => json!({ "error": { "code": "not_found", "message": "none" } }),
    })
    .into_response()
}

#[tokio::test]
async fn lyrics_plugins_are_asked_after_the_built_in_sources() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let (base, built_in) = spawn_providers().await;
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let router =
        Router::new().route("/v1/call", axum::routing::post(plugin)).with_state(asked.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let plugin_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let music = app.media_dir("Music");
    let library = json!({ "name": "Music", "kind": "music", "paths": [music] });
    let lib = app.call(Method::POST, "/api/v1/libraries", Some(&admin), Some(library)).await;
    let lib = lib.body["id"].as_i64().unwrap();
    let artist = insert_item(&db, lib, "artist", None, "The Band", None).await;
    let album = insert_item(&db, lib, "album", Some(artist), "First Album", None).await;
    let mut ids = Vec::new();
    for title in ["Plugin Song", "Plain Song", "Broken Song", "Nobody Knows", "Line Song"] {
        ids.push(insert_item(&db, lib, "track", Some(album), title, Some(60_000)).await);
    }
    let [timed, plain, broken, unknown, line_song] = ids[..] else { panic!("five songs") };
    let get = async |id: i64| {
        app.call(Method::GET, &format!("/api/v1/items/{id}/lyrics"), Some(&admin), None).await
    };
    let settings = json!({
        "enabled": true, "karalyrUrl": format!("{base}/k"), "lrclibUrl": format!("{base}/l")
    });
    app.call(Method::PUT, "/api/v1/system/lyrics", Some(&admin), Some(settings)).await;
    // Remembered as a song without lyrics before there is a plugin.
    assert_eq!(get(timed).await.status, StatusCode::NOT_FOUND);

    let manifest = "id = \"se.example.lyrics\"\nname = \"Lyrics\"\nversion = \"1.0.0\"\nabi = 1\nkind = \"external\"\ncapabilities = [\"lyrics\"]\n";
    let added = app
        .call(
            Method::POST,
            "/api/v1/plugin-host/plugins/external",
            Some(&admin),
            Some(json!({ "manifest": manifest, "baseUrl": plugin_url, "token": "lyrics-token" })),
        )
        .await;
    assert!(added.status.is_success(), "{:?}", added.body);
    assert_eq!(added.body["unusedCapabilities"], json!([]));

    // The new plugin is asked about it, after both built-in sources, and only once.
    let res = get(timed).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["source"], "plugin");
    assert_eq!(res.body["synced"], true);
    assert_eq!(res.body["lines"][0], json!({ "startMs": 3000, "text": "From the plugin" }));
    assert_eq!(get(timed).await.body["source"], "plugin");
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0]["capability"], "lyrics");
        let song = json!({
            "title": "Plugin Song", "artist": "The Band", "album": "First Album",
            "durationMs": 60_000
        });
        assert_eq!(asked[0]["input"], song);
    }
    let res = get(plain).await;
    assert_eq!((&res.body["source"], &res.body["synced"]), (&json!("plugin"), &json!(false)));

    // Timed lyrics from a built-in source need no plugin.
    let before = asked.lock().unwrap().len();
    assert_eq!(get(line_song).await.body["source"], "lrclib");
    assert_eq!(asked.lock().unwrap().len(), before);

    // A miss is remembered; a plugin's fault is not.
    assert_eq!(get(unknown).await.status, StatusCode::NOT_FOUND);
    let before = calls(&built_in);
    assert_eq!(get(unknown).await.status, StatusCode::NOT_FOUND);
    assert_eq!(calls(&built_in), before);
    assert_eq!(get(broken).await.status, StatusCode::NOT_FOUND);
    let before = calls(&built_in);
    assert_eq!(get(broken).await.status, StatusCode::NOT_FOUND);
    assert_eq!(calls(&built_in), before + 2);

    // Off means off for plugins too.
    let off = json!({ "enabled": false, "karalyrUrl": "", "lrclibUrl": "" });
    app.call(Method::PUT, "/api/v1/system/lyrics", Some(&admin), Some(off)).await;
    let before = asked.lock().unwrap().len();
    assert_eq!(get(broken).await.status, StatusCode::NOT_FOUND);
    assert_eq!(asked.lock().unwrap().len(), before);
}

#[tokio::test]
async fn lrclibs_word_times_are_used_also_for_lyrics_kept_before() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let (base, seen) = spawn_providers().await;
    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await;
    let lib = lib.body["id"].as_i64().unwrap();
    let artist = insert_item(&db, lib, "artist", None, "The Band", None).await;
    let album = insert_item(&db, lib, "album", Some(artist), "First Album", None).await;
    let mut songs = Vec::new();
    for title in ["Timed Song", "Line Song", "Flaky Song"] {
        songs.push(insert_item(&db, lib, "track", Some(album), title, None).await);
    }
    let fresh = insert_item(&db, lib, "track", Some(album), "Timed Song", None).await;
    app.call(
        Method::PUT,
        "/api/v1/system/lyrics",
        Some(&admin),
        Some(json!({ "enabled": true, "karalyrUrl": "", "lrclibUrl": format!("{base}/l") })),
    )
    .await;
    for id in &songs {
        mbl_db::repo::lyrics::save_cached(
            &db,
            mbl_core::ItemId(*id),
            Some("lrclib"),
            true,
            "[00:01.00]Kept before",
            1,
        )
        .await
        .unwrap();
    }
    // Asked about once each; the second time everything comes from the cache.
    for asked in [4, 4] {
        for (id, text, words) in [
            (songs[0], "Made up", 2),
            (fresh, "Made up", 2),
            (songs[1], "Kept before", 0),
            (songs[2], "Kept before", 0),
        ] {
            let path = format!("/api/v1/items/{id}/lyrics");
            let res = app.call(Method::GET, &path, Some(&admin), None).await;
            assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
            assert_eq!(res.body["source"], "lrclib");
            let line = &res.body["lines"][0];
            assert_eq!(line["text"], text);
            assert_eq!(line["words"].as_array().map_or(0, Vec::len), words);
            if words > 0 {
                assert_eq!(line["words"][1]["startMs"], 1420);
            }
        }
        assert_eq!(calls(&seen), asked);
    }
}
