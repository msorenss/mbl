//! Karaoke recordings over REST: kept per account, shared within the server, limited in size.
#![allow(clippy::unwrap_used)]

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const URL: &str = "/api/v1/karaoke/recordings";

/// Two seconds of a made-up tone, as an app would record it.
async fn tone(codec: &str, format: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tone");
    let done = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
        .args(["-metadata", "title=Secret", "-c:a", codec, "-f", format])
        .arg(&file)
        .status()
        .await
        .unwrap();
    assert!(done.success());
    std::fs::read(file).unwrap()
}

async fn upload(
    app: &TestApp,
    token: &str,
    query: &str,
    kind: &str,
    sound: Vec<u8>,
) -> common::Res {
    app.send(
        Request::post(format!("{URL}?{query}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, kind)
            .header(header::CONTENT_LENGTH, sound.len())
            .body(Body::from(sound))
            .unwrap(),
    )
    .await
}

async fn sound(
    app: &TestApp,
    token: &str,
    path: &str,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let request = Request::get(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.router.clone().oneshot(request).await.unwrap();
    let (parts, body) = res.into_parts();
    (parts.status, parts.headers, body.collect().await.unwrap().to_bytes().to_vec())
}

async fn list(app: &TestApp, token: &str, scope: &str) -> Value {
    let res = app.call(Method::GET, &format!("{URL}?scope={scope}"), Some(token), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    res.body
}

async fn song(app: &TestApp, db: &mbl_db::Db, admin: &str) -> (i64, i64) {
    let lib = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(admin),
            Some(json!({ "name": "Music", "kind": "music", "paths": [app.media_dir("Music")] })),
        )
        .await;
    let lib = lib.body["id"].as_i64().unwrap();
    let mut parent: Option<i64> = None;
    for (kind, title) in [("artist", "Nobody"), ("album", "Songs"), ("track", "First Tune")] {
        parent = sqlx::query_scalar(
            "INSERT INTO media_items (library_id, kind, parent_id, title, sort_title, added_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 100, 100) RETURNING id",
        )
        .bind(lib)
        .bind(kind)
        .bind(parent)
        .bind(title)
        .bind(title)
        .fetch_one(&db.write)
        .await
        .unwrap();
    }
    (lib, parent.unwrap())
}

#[tokio::test]
async fn a_recording_is_the_singers_own_until_it_is_shared() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    let bo = app.create_user(&admin, "bo").await;
    let (_, track) = song(&app, &db, &admin).await;

    let query =
        format!("itemId={track}&startMs=5000&durationMs=99&withMusic=true&key=-3&score=20000");
    let res =
        upload(&app, &anna, &query, "audio/webm;codecs=opus", tone("libopus", "webm").await).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    let made = res.body;
    let id = made["id"].as_i64().unwrap();
    assert_eq!(made["title"], "First Tune");
    assert_eq!(made["artist"], "Nobody");
    assert_eq!(made["itemId"], track);
    assert_eq!(made["mimeType"], "audio/webm");
    assert_eq!(made["startMs"], 5000);
    assert_eq!(made["key"], -3);
    assert_eq!(made["score"], 10_000, "a score is at most 10 000");
    assert_eq!((&made["mine"], &made["shared"]), (&json!(true), &json!(false)));
    let length = made["durationMs"].as_i64().unwrap();
    assert!((1_800..=2_200).contains(&length), "measured, not believed: {length}");

    // Hers alone, whoever asks.
    let mine = list(&app, &anna, "mine").await;
    assert_eq!(mine["recordings"].as_array().unwrap().len(), 1);
    assert_eq!(mine["recordings"][0]["key"], -3);
    assert_eq!(mine["usedBytes"], made["sizeBytes"]);
    assert_eq!(mine["maxBytes"], 500_000_000);
    let audio = format!("{URL}/{id}/audio");
    for other in [&bo, &admin] {
        assert_eq!(list(&app, other, "shared").await["recordings"], json!([]));
        assert_eq!(sound(&app, other, &audio).await.0, StatusCode::NOT_FOUND);
        for (method, body) in
            [(Method::PATCH, Some(json!({ "shared": true }))), (Method::DELETE, None)]
        {
            let res = app.call(method, &format!("{URL}/{id}"), Some(other), body).await;
            assert_eq!(res.status, StatusCode::NOT_FOUND);
        }
    }

    // The sound without what the app wrote about itself, in parts, and as AAC.
    let (status, headers, whole) = sound(&app, &anna, &format!("{audio}?download=1")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/webm");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let name = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(name.contains("Nobody - First Tune.webm"), "{name}");
    assert_eq!(whole.len() as i64, made["sizeBytes"].as_i64().unwrap());
    assert!(!whole.windows(6).any(|w| w == b"Secret"));
    let part = app
        .send(
            Request::get(&audio)
                .header(header::AUTHORIZATION, format!("Bearer {anna}"))
                .header(header::RANGE, "bytes=0-9")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    let (status, headers, aac) = sound(&app, &anna, &format!("{audio}?format=m4a")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mp4");
    assert_eq!(&aac[4..8], b"ftyp");
    assert_eq!(
        sound(&app, &anna, &format!("{audio}?format=exe")).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Shared: Bo hears it, but it is still Anna's to share. An admin may take it away.
    let res = app
        .call(Method::PATCH, &format!("{URL}/{id}"), Some(&anna), Some(json!({ "shared": true })))
        .await;
    assert_eq!(res.body["shared"], true);
    let shared = list(&app, &bo, "shared").await;
    assert_eq!(shared["recordings"][0]["mine"], false);
    assert_eq!(shared["recordings"][0]["ownerName"], "anna");
    assert_eq!(shared["usedBytes"], 0);
    assert_eq!(sound(&app, &bo, &audio).await.0, StatusCode::OK);
    let res = app.call(Method::DELETE, &format!("{URL}/{id}"), Some(&bo), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // The song goes: nobody but Anna can tell what it was, so only she keeps it.
    sqlx::query("DELETE FROM media_items WHERE id = ?")
        .bind(track)
        .execute(&db.write)
        .await
        .unwrap();
    assert_eq!(list(&app, &bo, "shared").await["recordings"], json!([]));
    assert_eq!(sound(&app, &bo, &audio).await.0, StatusCode::NOT_FOUND);
    assert_eq!(list(&app, &anna, "mine").await["recordings"][0]["itemId"], 0);
    assert_eq!(sound(&app, &anna, &audio).await.0, StatusCode::OK);

    // Her account goes, and with it the files.
    let folder =
        std::path::Path::new(&mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap())
            .parent()
            .unwrap()
            .join("karaoke-recordings");
    let files = || std::fs::read_dir(&folder).unwrap().count();
    assert_eq!(files(), 2, "the recording and its AAC copy, and no leftovers");
    sqlx::query("DELETE FROM users WHERE username = 'anna'").execute(&db.write).await.unwrap();
    services.karaoke_recordings.sweep().await.unwrap();
    assert_eq!(files(), 0);
}

#[tokio::test]
async fn only_sound_that_fits_is_kept() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    let (_, track) = song(&app, &db, &admin).await;
    let query = format!("itemId={track}");
    let aac = tone("aac", "adts").await;

    // Not sound, a playlist that would open other files, another type, or no song.
    let playlist = b"#EXTM3U\n#EXTINF:1,\nfile:///etc/passwd\n".to_vec();
    for (query, kind, body) in [
        (query.as_str(), "audio/webm", b"<script>alert(1)</script>".to_vec()),
        (query.as_str(), "audio/mp4", playlist),
        (query.as_str(), "text/html", aac.clone()),
        ("startMs=0", "audio/webm", aac.clone()),
        (&format!("{query}&key=7"), "audio/webm", tone("libopus", "webm").await),
    ] {
        let res = upload(&app, &anna, query, kind, body).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{kind}: {}", res.body);
    }
    let res = upload(&app, &anna, "itemId=424242", "audio/webm", aac).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Two different reasons for a 413.
    let huge = vec![0; 32 * 1024 * 1024 + 1];
    let res = upload(&app, &anna, &query, "audio/webm", huge).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(res.body["error"]["code"], "recording_too_large");
    let settings = format!("{URL}/settings");
    let limit =
        |mb: u32| app.call(Method::PUT, &settings, Some(&admin), Some(json!({ "limitMb": mb })));
    assert_eq!(limit(1).await.status, StatusCode::OK);
    let made = upload(&app, &anna, &query, "audio/ogg", tone("libopus", "ogg").await).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["key"], 0, "apps that say nothing sang in the song's own key");
    sqlx::query("UPDATE karaoke_recordings SET size_bytes = 999999")
        .execute(&db.write)
        .await
        .unwrap();
    let res = upload(&app, &anna, &query, "audio/ogg", tone("libopus", "ogg").await).await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(res.body["error"]["code"], "recordings_full");

    // Turned off: what is there stays, nothing new is taken. Only admins decide.
    assert_eq!(limit(0).await.status, StatusCode::OK);
    let res = upload(&app, &anna, &query, "audio/ogg", vec![1]).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let mine = list(&app, &anna, "mine").await;
    assert_eq!(mine["maxBytes"], 0);
    let id = mine["recordings"][0]["id"].as_i64().unwrap();
    let res = app.call(Method::PUT, &settings, Some(&anna), Some(json!({ "limitMb": 9 }))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::DELETE, &format!("{URL}/{id}"), Some(&anna), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(list(&app, &anna, "mine").await["usedBytes"], 0);
}
