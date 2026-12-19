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
