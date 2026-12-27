//! Subtitle search and download against a fake OpenSubtitles: the file lands next to the video
//! and becomes a track at once.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::Query;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::routing::{get, post};
use common::{TestApp, seed_playback_fixtures};
use serde_json::{Value, json};
use std::collections::HashMap;

const SRT: &str = "1\n00:00:01,000 --> 00:00:03,000\nHej där\n";

/// Records search parameters and download tokens.
async fn fake_opensubtitles() -> (String, Arc<Mutex<Vec<String>>>) {
    fake_opensubtitles_serving(SRT.to_owned()).await
}

/// As [`fake_opensubtitles`], with `srt` as the downloaded file.
async fn fake_opensubtitles_serving(srt: String) -> (String, Arc<Mutex<Vec<String>>>) {
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let (s1, s2) = (seen.clone(), seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let link = format!("{base}/file.srt");
    let router = Router::new()
        .route(
            "/subtitles",
            get(move |h: HeaderMap, Query(q): Query<HashMap<String, String>>| {
                let seen = s1.clone();
                async move {
                    assert_eq!(h.get("api-key").unwrap(), "key");
                    let mut keys: Vec<String> = q.iter().map(|(k, v)| format!("{k}={v}")).collect();
                    keys.sort();
                    seen.lock().unwrap().push(keys.join("&"));
                    axum::Json(json!({ "data": [
                        { "id": "1", "attributes": { "language": "sv", "release": "Heat.1995.BluRay",
                          "download_count": 10, "ratings": 8.0, "hearing_impaired": false,
                          "files": [{ "file_id": 7, "file_name": "heat.srt" }] } },
                        { "id": "2", "attributes": { "language": "sv", "release": "Heat.WEB",
                          "download_count": 99, "files": [{ "file_id": 8, "file_name": "heat2.srt" }] } }
                    ]}))
                }
            }),
        )
        .route(
            "/login",
            post(|axum::Json(b): axum::Json<Value>| async move {
                assert_eq!(b["username"], "anna");
                axum::Json(json!({ "token": "jwt" }))
            }),
        )
        .route(
            "/download",
            post(move |h: HeaderMap, axum::Json(b): axum::Json<Value>| {
                let seen = s2.clone();
                let link = link.clone();
                async move {
                    let auth = h.get("authorization").map(|v| v.to_str().unwrap().to_owned());
                    seen.lock().unwrap().push(format!("download {} {:?}", b["file_id"], auth));
                    axum::Json(json!({ "link": link, "file_name": "heat.srt", "remaining": 4 }))
                }
            }),
        )
        .route("/file.srt", get(move || async move { srt }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, seen)
}

#[tokio::test]
async fn a_downloaded_subtitle_becomes_a_track() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let viewer = app.create_user(&admin, "viewer").await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    sqlx::query("UPDATE media_items SET tmdb_id = 949 WHERE id = ?")
        .bind(seeded.movie_id)
        .execute(&db.write)
        .await
        .unwrap();
    let search = format!("/api/v1/items/{}/subtitles/search?language=sv", seeded.movie_id);

    // Not set up yet.
    let res = app.call(Method::GET, "/api/v1/subtitles/status", Some(&viewer), None).await;
    assert_eq!(res.body["available"], false);
    let res = app.call(Method::GET, &search, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.body);

    let (base, seen) = fake_opensubtitles().await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("opensubtitles_base_url", &base)
        .await
        .unwrap();
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/opensubtitles",
            Some(&admin),
            Some(json!({ "apiKey": "key", "username": "anna", "password": "secret" })),
        )
        .await;
    assert_eq!(res.body, json!({ "hasApiKey": true, "username": "anna", "hasPassword": true }));
    let res = app.call(Method::GET, "/api/v1/system/opensubtitles", Some(&viewer), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::POST, "/api/v1/system/opensubtitles/test", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.body);

    // Search: by TMDB ID, most downloaded first.
    let res = app.call(Method::GET, &search, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body[0]["fileId"], 8);
    assert_eq!(res.body[1]["release"], "Heat.1995.BluRay");
    assert!(
        seen.lock().unwrap().iter().any(|q| q == "languages=sv&tmdb_id=949"),
        "{:?}",
        seen.lock().unwrap()
    );
    let res = app
        .call(
            Method::GET,
            &format!("/api/v1/items/{}/subtitles/search?language=svenska", seeded.movie_id),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Download: saved next to the video, signed in, and a new track.
    let res = app
        .call(
            Method::POST,
            &format!("/api/v1/items/{}/subtitles/download", seeded.movie_id),
            Some(&admin),
            Some(json!({ "fileId": 7, "language": "sv" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    assert_eq!(res.body["fileName"], "Heat (1995).sv.srt");
    assert_eq!(res.body["remaining"], 4);
    let index = res.body["streamIndex"].as_u64().unwrap();
    let saved = std::path::Path::new(&app.media_dir("Movies")).join("Heat (1995).sv.srt");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), SRT);
    assert!(seen.lock().unwrap().iter().any(|q| q == "download 7 Some(\"Bearer jwt\")"));

    let res = app
        .call(
            Method::GET,
            &format!("/api/v1/stream/subtitles/{}/{index}.vtt", seeded.movie_part_id),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert!(res.body.as_str().unwrap().contains("Hej där"), "{}", res.body);
    let detail = app
        .call(Method::GET, &format!("/api/v1/items/{}", seeded.movie_id), Some(&admin), None)
        .await;
    let streams = detail.body["versions"][0]["parts"][0]["streams"].as_array().unwrap();
    assert!(streams.iter().any(|s| s["idx"] == index && s["language"] == "sv"), "{streams:?}");

    // A second one in the same language gets its own name.
    let res = app
        .call(
            Method::POST,
            &format!("/api/v1/items/{}/subtitles/download", seeded.movie_id),
            Some(&admin),
            Some(json!({ "fileId": 8, "language": "sv" })),
        )
        .await;
    assert_eq!(res.body["fileName"], "Heat (1995).sv.1.srt");
}

/// A title with an optimised copy: the subtitle belongs to the file that plays.
#[tokio::test]
async fn a_downloaded_subtitle_lands_on_the_file_that_plays() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;
    let copy = common::add_optimized_copy(&app, &db, seeded.movie_id).await;
    let (base, _) = fake_opensubtitles().await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("opensubtitles_base_url", &base)
        .await
        .unwrap();
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/opensubtitles",
            Some(&admin),
            Some(json!({ "apiKey": "key", "username": "anna", "password": "secret" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let path = format!("/api/v1/items/{}/subtitles/download", seeded.movie_id);

    // Without a part: the original, which playback prefers too.
    let res = app
        .call(Method::POST, &path, Some(&admin), Some(json!({ "fileId": 7, "language": "sv" })))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    assert_eq!(res.body["partId"], seeded.movie_part_id);
    assert_eq!(res.body["fileName"], "Heat (1995).sv.srt");

    // The copy, when that is what plays.
    let res = app
        .call(
            Method::POST,
            &path,
            Some(&admin),
            Some(json!({ "fileId": 7, "language": "sv", "partId": copy })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    assert_eq!(res.body["partId"], copy);
    assert_eq!(res.body["fileName"], "Heat (1995).optimized-h264.sv.srt");

    // A file of another title is refused.
    let res = app
        .call(
            Method::POST,
            &path,
            Some(&admin),
            Some(json!({ "fileId": 7, "language": "sv", "partId": 999_999 })),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.body);
}

/// Milliseconds at the start of every cue in an SRT file.
fn srt_starts(srt: &str) -> Vec<i64> {
    srt.lines()
        .filter_map(|l| l.split_once("-->").map(|(a, _)| a.trim().to_owned()))
        .map(|t| {
            let (clock, ms) = t.split_once(',').unwrap();
            let secs =
                clock.split(':').map(|p| p.parse::<i64>().unwrap()).fold(0, |a, p| a * 60 + p);
            secs * 1000 + ms.parse::<i64>().unwrap()
        })
        .collect()
}

#[tokio::test]
async fn a_downloaded_subtitle_timed_for_another_release_is_moved_to_the_speech() {
    let (app, db, _) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let seeded = seed_playback_fixtures(&app, &db, &admin).await;

    // A minute of film where "someone speaks" from 2 to 4 s of every 6 s.
    let movies = std::path::Path::new(&app.media_dir("Movies")).to_owned();
    let made = std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"])
        .arg("color=c=black:s=64x36:d=60")
        .args(["-f", "lavfi", "-i"])
        .arg("aevalsrc='if(between(mod(t,6),2,4),0.5*sin(2*PI*600*t),0.002*sin(2*PI*90*t))':s=16000:d=60")
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"])
        .arg(movies.join("Heat (1995).mp4"))
        .status()
        .expect("ffmpeg runs");
    assert!(made.success());
    sqlx::query(
        "INSERT INTO streams (part_id, idx, kind, codec, language, is_default)
         VALUES (?, 1, 'audio', 'aac', 'eng', 1)",
    )
    .bind(seeded.movie_part_id)
    .execute(&db.write)
    .await
    .unwrap();

    // The file on OpenSubtitles is two seconds late, as one made for another release often is.
    let late: String = (0..10)
        .map(|i| {
            let start = i * 6 + 4;
            format!("{}\n00:00:{start:02},000 --> 00:00:{:02},000\nRad {i}\n\n", i + 1, start + 2)
        })
        .collect();
    let (base, _) = fake_opensubtitles_serving(late).await;
    mbl_db::repo::settings::SettingsRepo::new(db.clone())
        .set("opensubtitles_base_url", &base)
        .await
        .unwrap();
    let res = app
        .call(
            Method::PUT,
            "/api/v1/system/opensubtitles",
            Some(&admin),
            Some(json!({ "apiKey": "key" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);

    let res = app
        .call(
            Method::POST,
            &format!("/api/v1/items/{}/subtitles/download", seeded.movie_id),
            Some(&admin),
            Some(json!({ "fileId": 7, "language": "sv" })),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.body);
    assert_eq!(res.body["retiming"], true);
    let index = res.body["streamIndex"].as_u64().unwrap();

    // The file next to the video is rewritten in the background, still as SRT.
    let saved = movies.join("Heat (1995).sv.srt");
    let mut starts = Vec::new();
    for _ in 0..240 {
        starts = srt_starts(&std::fs::read_to_string(&saved).unwrap());
        if starts.first() != Some(&4_000) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert_eq!(starts.len(), 10);
    for (i, start) in starts.iter().enumerate() {
        let expected = 2_000 + i as i64 * 6_000;
        assert!((start - expected).abs() <= 200, "cue {i} at {start}, expected {expected}");
    }
    assert!(std::fs::read_to_string(&saved).unwrap().contains("Rad 9"));
    // The speech map is in this server's own cache, not in a folder all servers share.
    let map = format!("data/cache/subtitles/{}.speech", seeded.movie_part_id);
    assert!(app.dir.path().join(&map).is_file(), "{map}");

    // Players get the new times.
    let res = app
        .call(
            Method::GET,
            &format!("/api/v1/stream/subtitles/{}/{index}.vtt", seeded.movie_part_id),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    let vtt = res.body.as_str().unwrap();
    let first = vtt.lines().find(|l| l.contains("-->")).unwrap();
    // FFmpeg writes short times without hours ("00:02.000").
    let start = first.split("-->").next().unwrap().trim();
    let (clock, ms) = start.split_once('.').unwrap();
    let secs = clock.split(':').map(|p| p.parse::<i64>().unwrap()).fold(0, |a, p| a * 60 + p);
    assert!((secs * 1000 + ms.parse::<i64>().unwrap() - 2_000).abs() <= 200, "{first}");
}
