//! Songs played from a site (YouTube videos) for lyrics, karaoke files and rooms (plan K7).
#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

const KEY: &str = "youtube:Sj_9CiNkkn4";
const TXT: &str = "#TITLE:Waterloo\n#ARTIST:ABBA\n#MP3:waterloo.mp3\n#BPM:300\n#GAP:1000\n\
: 0 4 5 My\n: 4 4 7  my\n- 10\n: 12 4 5 At\n: 16 4 4  Wa\nE\n";

/// Posts the UltraStar file as the body, as the web's upload does.
async fn post_text(app: &TestApp, path: &str, token: &str) -> common::Res {
    let request = axum::http::Request::builder()
        .method(Method::POST)
        .uri(path)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "text/plain")
        .body(axum::body::Body::from(TXT))
        .unwrap();
    app.send(request).await
}

#[tokio::test]
async fn a_played_video_gets_a_karaoke_file_timing_and_a_room() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    // As playing the video would have saved it.
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
         VALUES (?, 'Waterloo', 'ABBA', 166000, 1)",
    )
    .bind(KEY)
    .execute(&db.write)
    .await
    .unwrap();

    let song =
        app.call(Method::GET, &format!("/api/v1/online/songs/{KEY}"), Some(&anna), None).await;
    assert_eq!(song.status, StatusCode::OK, "{}", song.body);
    assert_eq!(song.body["artist"], "ABBA");
    assert_eq!(song.body["durationMs"], 166_000);
    // Only songs someone played, and only keys MBL makes.
    for key in ["youtube:AAAAAAAAAAA", "youtube:..%2F..%2Fx", "vimeo:Sj_9CiNkkn4"] {
        let res =
            app.call(Method::GET, &format!("/api/v1/online/songs/{key}"), Some(&anna), None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{key}");
    }

    // Only admins upload a file; a second one asks before replacing.
    let upload = format!("/api/v1/online/songs/{KEY}/karaoke/file");
    let refused = post_text(&app, &upload, &anna).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let saved = post_text(&app, &upload, &admin).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["notes"], 4);
    let again = post_text(&app, &upload, &admin).await;
    assert_eq!(again.status, StatusCode::CONFLICT);

    let lyrics = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/lyrics"), Some(&anna), None)
        .await;
    assert_eq!(lyrics.status, StatusCode::OK, "{}", lyrics.body);
    assert_eq!(lyrics.body["source"], "ultraStar");
    assert_eq!(lyrics.body["songKey"], KEY);
    assert_eq!(lyrics.body["itemId"], 0);
    let first = lyrics.body["lines"][0]["startMs"].as_i64().unwrap();
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(notes.status, StatusCode::OK, "{}", notes.body);
    assert_eq!(notes.body["songKey"], KEY);

    // A longer intro in the video: the admin moves the words later.
    let offset = format!("/api/v1/online/songs/{KEY}/lyrics/offset");
    let res = app.call(Method::PUT, &offset, Some(&anna), Some(json!({"offsetMs": 500}))).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::PUT, &offset, Some(&admin), Some(json!({"offsetMs": 500}))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let moved = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/lyrics"), Some(&anna), None)
        .await;
    assert_eq!(moved.body["offsetMs"], 500);
    assert_eq!(moved.body["lines"][0]["startMs"].as_i64().unwrap(), first + 500);

    // A room sings along with the video.
    let created = app
        .call(Method::POST, "/api/v1/karaoke/rooms", Some(&admin), Some(json!({"songKey": KEY})))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["room"]["title"], "ABBA – Waterloo");
    assert_eq!(created.body["room"]["clock"]["songKey"], KEY);
    assert_eq!(created.body["room"]["clock"]["itemId"], 0);
    let code = created.body["room"]["code"].as_str().unwrap();
    let joined = app
        .call(Method::POST, &format!("/api/v1/karaoke/rooms/{code}/join"), Some(&anna), None)
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let unknown = app
        .call(
            Method::POST,
            "/api/v1/karaoke/rooms",
            Some(&admin),
            Some(json!({"songKey": "youtube:AAAAAAAAAAA"})),
        )
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let scores = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke/scores"), Some(&anna), None)
        .await;
    assert_eq!(scores.status, StatusCode::OK, "{}", scores.body);
    assert_eq!(scores.body, json!([]));
}
