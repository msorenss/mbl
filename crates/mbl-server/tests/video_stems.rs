#![allow(clippy::unwrap_used)]

//! Karaoke K7 Y5: voice separation for a video from a site. Off until an admin turns it on;
//! asking needs the extractor plugin; a separated video gives notes from its voice and a
//! backing track.

mod common;

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use common::TestApp;
use mbl_ai::stems::{StemModel, X_OUT_LEN, XT_OUT_LEN};
use serde_json::json;

const KEY: &str = "youtube:Sj_9CiNkkn4";

/// A stand-in network, so the engine counts as installed.
struct MixIsVocals;

impl StemModel for MixIsVocals {
    fn name(&self) -> String {
        "stand-in".into()
    }
    fn uses_gpu(&self) -> bool {
        false
    }
    fn run(&self, x: Vec<f32>, _xt: Vec<f32>) -> Result<(Vec<f32>, Vec<f32>), String> {
        let mut x_out = vec![0.0; X_OUT_LEN - x.len()];
        x_out.extend_from_slice(&x);
        Ok((x_out, vec![0.0; XT_OUT_LEN]))
    }
}

#[tokio::test]
async fn a_video_is_separated_only_when_turned_on_and_then_sings_from_its_voice() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    sqlx::query(
        "INSERT INTO online_songs (key, title, artist, duration_ms, updated_at)
         VALUES (?, 'Waterloo', 'ABBA', 166000, 1)",
    )
    .bind(KEY)
    .execute(&db.write)
    .await
    .unwrap();
    let stems = format!("/api/v1/online/songs/{KEY}/karaoke/stems");

    // Off by default, and no engine yet.
    let setting = app.call(Method::GET, "/api/v1/karaoke/video-stems", Some(&anna), None).await;
    assert_eq!(setting.status, StatusCode::OK);
    assert_eq!(setting.body["enabled"], false);
    let status = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(status.status, StatusCode::OK, "{}", status.body);
    assert_eq!(status.body["state"], "none");
    assert_eq!(status.body["songKey"], KEY);
    assert_eq!(status.body["canSeparate"], false);

    services.stems.use_model(Arc::new(MixIsVocals));
    let off = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(off.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", off.body);
    assert!(off.body.to_string().contains("Turn on"), "{}", off.body);

    // Only admins turn it on; then admins may separate, but not other viewers.
    let body = json!({ "enabled": true });
    let refused =
        app.call(Method::PUT, "/api/v1/karaoke/video-stems", Some(&anna), Some(body.clone())).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let on = app.call(Method::PUT, "/api/v1/karaoke/video-stems", Some(&admin), Some(body)).await;
    assert_eq!(on.body["enabled"], true, "{}", on.body);
    assert_eq!(on.body["engineInstalled"], true);
    let status = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(status.body["canSeparate"], true);
    let status = app.call(Method::GET, &stems, Some(&anna), None).await;
    assert_eq!(status.body["canSeparate"], false);
    let not_admin = app.call(Method::POST, &stems, Some(&anna), None).await;
    assert_eq!(not_admin.status, StatusCode::FORBIDDEN);

    // Without the yt-dlp plugin there is no sound to fetch.
    let no_plugin = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(no_plugin.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", no_plugin.body);
    assert!(no_plugin.body.to_string().contains("yt-dlp"), "{}", no_plugin.body);

    // Nothing separated: no notes, no backing.
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(notes.status, StatusCode::NOT_FOUND);
    let backing = format!("/api/v1/online/songs/{KEY}/karaoke/backing");
    assert_eq!(
        app.call(Method::GET, &backing, Some(&anna), None).await.status,
        StatusCode::NOT_FOUND
    );

    // As a finished separation leaves it.
    let file = mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap();
    let dir = std::path::Path::new(&file).parent().unwrap().join("stems/youtube/Sj_9CiNkkn4");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backing.m4a"), b"not really aac").unwrap();
    let stored = json!({
        "version": 1, "path": KEY, "size": 0, "modifiedMs": 0, "engine": "stand-in",
        "notes": [
            { "startMs": 1000, "durationMs": 400, "midi": 60 },
            { "startMs": 1500, "durationMs": 400, "midi": 64 },
            { "startMs": 4000, "durationMs": 600, "midi": 67 }
        ]
    });
    std::fs::write(dir.join("melody.json"), stored.to_string()).unwrap();

    let status = app.call(Method::GET, &stems, Some(&anna), None).await;
    assert_eq!(status.body["state"], "ready", "{}", status.body);
    assert_eq!(status.body["notes"], 3);
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(notes.status, StatusCode::OK, "{}", notes.body);
    assert_eq!(notes.body["fromVocals"], true);
    assert_eq!(notes.body["songKey"], KEY);
    let lines = notes.body["voices"][0]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "a pause starts a line: {lines:?}");
    let got = app.call(Method::GET, &backing, Some(&anna), None).await;
    assert_eq!(got.status, StatusCode::OK);
    // Asking again keeps the result.
    let again = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(again.status, StatusCode::ACCEPTED, "{}", again.body);
    assert_eq!(again.body["state"], "ready");
}

/// Karaoke K7 Y7b: a karaoke file made for another recording is moved onto the video's own
/// voice, once, and an admin's own setting is never overruled by that.
#[tokio::test]
async fn a_karaoke_files_timing_is_found_from_the_separated_voice() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
    let anna = app.create_user(&admin, "anna").await;
    services.plugins.update_config("webdrama", true, json!({})).await.unwrap();
    sqlx::query("INSERT INTO online_songs (key, title, updated_at) VALUES (?, 'Song', 1)")
        .bind(KEY)
        .execute(&db.write)
        .await
        .unwrap();
    // One beat is 100 ms. A tune with no two bars alike.
    let tune: Vec<(u64, u64, i32)> =
        (0..90u64).map(|i| (i * 6 + i * i % 5, 4, (i * i * 7 % 13) as i32)).collect();
    let file = |shift: u64| {
        let notes: String = tune.iter().map(|(b, l, p)| format!(": {b} {l} {p} la\n")).collect();
        format!("#TITLE:Song\n#ARTIST:X\n#BPM:150\n#GAP:{}\n{notes}E\n", 1_000 + shift)
    };
    let upload = format!("/api/v1/online/songs/{KEY}/karaoke/file");
    let lyrics = format!("/api/v1/online/songs/{KEY}/lyrics");
    let offset = format!("{lyrics}/offset");
    let save = async |text: String, query: &str| {
        let request = axum::http::Request::builder()
            .method(Method::POST)
            .uri(format!("{upload}{query}"))
            .header("authorization", format!("Bearer {admin}"))
            .header("content-type", "text/plain")
            .body(axum::body::Body::from(text))
            .unwrap();
        app.send(request).await.status
    };
    assert_eq!(save(file(0), "").await, StatusCode::OK);
    let before = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!((&before.body["offsetMs"], &before.body["offsetAuto"]), (&json!(0), &json!(false)));
    let too_early = app.call(Method::POST, &offset, Some(&admin), None).await;
    assert_eq!(too_early.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(too_early.body.to_string().contains("Separate"), "{}", too_early.body);

    // The voice in the video comes 4.2 s after the file's notes.
    let db_file = mbl_db::repo::maintenance::db_file(&db).await.unwrap().unwrap();
    let dir = std::path::Path::new(&db_file).parent().unwrap().join("stems/youtube/Sj_9CiNkkn4");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backing.m4a"), b"not really aac").unwrap();
    let voice: Vec<_> = tune
        .iter()
        .map(|(b, l, p)| json!({ "startMs": 5_200 + b * 100, "durationMs": l * 100, "midi": p + 60 }))
        .collect();
    let stored = json!({ "version": 2, "path": KEY, "size": 0, "modifiedMs": 0,
        "engine": "stand-in", "notes": voice });
    std::fs::write(dir.join("melody.json"), stored.to_string()).unwrap();

    let found = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!(found.body["offsetMs"], 4_200, "{}", found.body);
    assert_eq!(found.body["offsetAuto"], true);
    assert_eq!(found.body["lines"][0]["startMs"], 5_200);
    let notes = app
        .call(Method::GET, &format!("/api/v1/online/songs/{KEY}/karaoke"), Some(&anna), None)
        .await;
    assert_eq!(notes.body["voices"][0]["lines"][0]["startMs"], 5_200, "{}", notes.body);

    // An admin's own setting stays, "on time" too, until they ask MBL again.
    let set = app.call(Method::PUT, &offset, Some(&admin), Some(json!({"offsetMs": 0}))).await;
    assert_eq!(set.status, StatusCode::OK);
    let kept = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!((&kept.body["offsetMs"], &kept.body["offsetAuto"]), (&json!(0), &json!(false)));
    let refused = app.call(Method::POST, &offset, Some(&anna), None).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let again = app.call(Method::POST, &offset, Some(&admin), None).await;
    assert_eq!(again.body["offsetMs"], 4_200, "{}", again.body);

    // Another file gets its own timing.
    assert_eq!(save(file(3_000), "?replace=true").await, StatusCode::OK);
    let other = app.call(Method::GET, &lyrics, Some(&anna), None).await;
    assert_eq!(other.body["offsetMs"], 1_200, "{}", other.body);
}
