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

#[tokio::test]
async fn search_results_are_marked_with_what_mbl_has_for_each_video() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
         VALUES (?, 'Waterloo', 'ABBA', 166000, 1), ('youtube:BBBBBBBBBBB', 'Plain', NULL, NULL, 1)",
    )
    .bind(KEY)
    .execute(&db.write)
    .await
    .unwrap();
    // Waterloo: a karaoke file, synced lyrics and a score; a USDB page names a third video.
    let saved = post_text(&app, &format!("/api/v1/online/songs/{KEY}/karaoke/file"), &admin).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    sqlx::query(
        "INSERT INTO online_lyrics_cache (song_key, provider, synced, lyrics, fetched_at)
         VALUES (?, 'lrclib', 1, '[00:01.00]My my', 1)",
    )
    .bind(KEY)
    .execute(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO online_karaoke_scores (song_key, user_id, name, score, sung_at)
         VALUES (?, NULL, 'Anna', 8123, 1), (?, NULL, 'Bo', 6000, 2)",
    )
    .bind(KEY)
    .bind(KEY)
    .execute(&db.write)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO usdb_song_videos (usdb_id, videos, fetched_at) VALUES (42, 'xx CCCCCCCCCCC', 1)",
    )
    .execute(&db.write)
    .await
    .unwrap();

    let body = json!({ "urls": [
        "https://www.youtube.com/watch?v=Sj_9CiNkkn4&t=5",
        "https://youtu.be/Sj_9CiNkkn4",
        "https://www.youtube.com/watch?v=BBBBBBBBBBB",
        "https://www.youtube.com/watch?v=CCCCCCCCCCC",
        "https://www.youtube.com/watch?v=DDDDDDDDDDD",
        "https://example.com/video.mp4",
    ]});
    let res = app.call(Method::POST, "/api/v1/online/songs/lookup", Some(&anna), Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let songs = res.body["songs"].as_array().unwrap();
    // The same video twice counts once; videos with nothing and other sites are left out.
    assert_eq!(songs.len(), 2, "{songs:?}");
    let waterloo = &songs[0];
    assert_eq!(waterloo["url"], "https://www.youtube.com/watch?v=Sj_9CiNkkn4&t=5");
    assert_eq!(waterloo["songKey"], KEY);
    assert_eq!(waterloo["known"], true);
    assert_eq!(waterloo["artist"], "ABBA");
    assert_eq!(waterloo["karaokeFile"], true);
    assert_eq!(waterloo["notes"]["source"], "upload", "{waterloo}");
    assert_eq!(waterloo["lyrics"], true);
    assert_eq!(waterloo["syncedLyrics"], true);
    assert_eq!(waterloo["voiceSeparated"], false);
    assert_eq!(waterloo["bestScore"], 8123);
    assert_eq!(waterloo["usdbFile"], false);
    let usdb = &songs[1];
    assert_eq!(usdb["songKey"], "youtube:CCCCCCCCCCC");
    assert_eq!(usdb["known"], false);
    assert_eq!(usdb["usdbFile"], true);
    assert_eq!(usdb["karaokeFile"], false);

    let many: Vec<String> =
        (0..101).map(|i| format!("https://www.youtube.com/watch?v=AAAAAAAA{i:03}")).collect();
    let res = app
        .call(
            Method::POST,
            "/api/v1/online/songs/lookup",
            Some(&anna),
            Some(json!({ "urls": many })),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);
    let res = app
        .call(Method::POST, "/api/v1/online/songs/lookup", None, Some(json!({ "urls": [] })))
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}
