#![allow(clippy::unwrap_used)]

//! Karaoke files uploaded from the track page, and a per-track shift for lyrics and notes.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use serde_json::json;

async fn insert_item(
    db: &mbl_db::Db,
    lib: i64,
    kind: &str,
    parent: Option<i64>,
    title: &str,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, duration_ms, added_at, updated_at)
         VALUES (?, ?, ?, ?, lower(?), 5000, 100, 100) RETURNING id",
    )
    .bind(lib)
    .bind(kind)
    .bind(parent)
    .bind(title)
    .bind(title)
    .fetch_one(&db.write)
    .await
    .unwrap()
}

async fn add_file(db: &mbl_db::Db, item: i64, path: &std::path::Path) {
    let version: i64 = sqlx::query_scalar(
        "INSERT INTO media_versions (item_id, container, audio_codec) VALUES (?, 'flac', 'flac') RETURNING id",
    )
    .bind(item)
    .fetch_one(&db.write)
    .await
    .unwrap();
    let probe = json!({
        "container": "flac", "durationMs": 5_000, "size": 64,
        "streams": [{ "index": 0, "kind": "audio", "codec": "flac", "default": true,
                      "forced": false, "channels": 2, "interlaced": false }],
        "chapters": []
    });
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, part_index)
         VALUES (?, ?, 64, 1, 5000, ?, 0)",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .bind(probe.to_string())
    .execute(&db.write)
    .await
    .unwrap();
}

/// A made-up UltraStar file in Windows-1252 (the é), pointed at another file and a video.
fn upload_bytes() -> Vec<u8> {
    let mut bytes = b"#TITLE:Tune\r\n#ARTIST:Band\r\n#MP3:elsewhere.mp3\r\n#VIDEO:clip.mp4\r\n#BPM:300\r\n#GAP:1000\r\n: 0 4 0 la\r\n: 4 4 2 l".to_vec();
    bytes.push(0xe9);
    bytes.extend_from_slice(b"\r\n- 10\r\n: 12 4 4 do\r\nE\r\n");
    bytes
}

async fn upload(app: &TestApp, token: &str, track: i64, query: &str, body: Vec<u8>) -> common::Res {
    let req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/items/{track}/karaoke/file{query}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(body))
        .unwrap();
    app.send(req).await
}

fn first_note_ms(song: &serde_json::Value) -> i64 {
    song["voices"][0]["lines"][0]["notes"][0]["startMs"].as_i64().unwrap()
}

#[tokio::test]
async fn an_uploaded_karaoke_file_is_saved_and_its_timing_can_be_moved() {
    let (app, db, _services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let guest = app.create_user(&admin, "guest").await;
    let music = app.media_dir("Music");
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [music] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let audio = std::path::Path::new(&music).join("song.flac");
    std::fs::write(&audio, b"not really audio").unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Band").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Album").await;
    let track = insert_item(&db, lib, "track", Some(album), "Tune").await;
    add_file(&db, track, &audio).await;

    // Admins only, and only UltraStar files with notes.
    let res = upload(&app, &guest, track, "", upload_bytes()).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = upload(&app, &admin, track, "", b"[00:01.00]just a lyric line\n".to_vec()).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", res.body);
    let res = upload(&app, &admin, track, "", b"#BPM:300\n#GAP:0\nE\n".to_vec()).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", res.body);
    let res = upload(&app, &admin, track, "", vec![b'a'; 600 * 1024]).await;
    assert!(
        matches!(res.status, StatusCode::UNPROCESSABLE_ENTITY | StatusCode::PAYLOAD_TOO_LARGE),
        "{:?}",
        res.status
    );

    let res = upload(&app, &admin, track, "", upload_bytes()).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["file"], "song.txt");
    assert_eq!(res.body["notes"], 3);
    let saved = std::fs::read_to_string(audio.with_extension("txt")).unwrap();
    assert!(saved.contains("#MP3:song.flac"), "{saved}");
    assert!(saved.contains("#AUDIO:song.flac"), "{saved}");
    assert!(!saved.contains("elsewhere.mp3") && !saved.contains("#VIDEO"), "{saved}");
    assert!(saved.contains(": 4 4 2 lé"), "{saved}");

    // A file is there now: only with replace.
    let res = upload(&app, &admin, track, "", upload_bytes()).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    let res = upload(&app, &admin, track, "?replace=true", upload_bytes()).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);

    let karaoke = format!("/api/v1/items/{track}/karaoke");
    let lyrics = format!("/api/v1/items/{track}/lyrics");
    let offset = format!("/api/v1/items/{track}/lyrics/offset");
    let res = app.call(Method::GET, &karaoke, Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(first_note_ms(&res.body), 1000);
    let res = app.call(Method::GET, &lyrics, Some(&guest), None).await;
    assert_eq!(res.body["source"], "ultraStar");
    assert_eq!(res.body["lines"][0]["startMs"], 1000);
    assert_eq!(res.body["offsetMs"], 0);

    // The shift: admins only, within ±30 s, for everyone.
    let res = app.call(Method::PUT, &offset, Some(&guest), Some(json!({ "offsetMs": 500 }))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res =
        app.call(Method::PUT, &offset, Some(&admin), Some(json!({ "offsetMs": 40_000 }))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let res = app.call(Method::PUT, &offset, Some(&admin), Some(json!({ "offsetMs": 500 }))).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["offsetMs"], 500);
    let res = app.call(Method::GET, &lyrics, Some(&guest), None).await;
    assert_eq!(res.body["offsetMs"], 500);
    assert_eq!(res.body["lines"][0]["startMs"], 1500);
    assert_eq!(res.body["lines"][0]["words"][1]["startMs"], 1700);
    let res = app.call(Method::GET, &karaoke, Some(&guest), None).await;
    assert_eq!(first_note_ms(&res.body), 1500);
    assert_eq!(res.body["voices"][0]["lines"][0]["startMs"], 1500);

    // Earlier than the start of the song stops at 0; 0 takes the shift away.
    let res =
        app.call(Method::PUT, &offset, Some(&admin), Some(json!({ "offsetMs": -2000 }))).await;
    assert_eq!(res.status, StatusCode::OK);
    let res = app.call(Method::GET, &karaoke, Some(&guest), None).await;
    assert_eq!(first_note_ms(&res.body), 0);
    app.call(Method::PUT, &offset, Some(&admin), Some(json!({ "offsetMs": 0 }))).await;
    let res = app.call(Method::GET, &lyrics, Some(&guest), None).await;
    assert_eq!(res.body["lines"][0]["startMs"], 1000);
    assert_eq!(res.body["offsetMs"], 0);

    // Not for films.
    let film = insert_item(&db, lib, "movie", None, "Film").await;
    let res = app
        .call(
            Method::PUT,
            &format!("/api/v1/items/{film}/lyrics/offset"),
            Some(&admin),
            Some(json!({ "offsetMs": 100 })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}
