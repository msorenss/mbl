#![allow(clippy::unwrap_used)]

//! Karaoke K6 with a stand-in for HTDemucs: a network that calls the whole mix "vocals", so
//! the melody is the tones FFmpeg made and the backing is (almost) silent.

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TestApp;
use mbl_ai::stems::{StemModel, X_OUT_LEN, XT_OUT_LEN};
use serde_json::json;

/// Gives the spectrogram back as the vocals and nothing else.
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

#[tokio::test]
async fn separated_vocals_give_karaoke_notes_and_a_backing_track() {
    let (app, db, services) = TestApp::new_with_services().await;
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

    // A3 for a second, E4 for a second, a rest, then A4: stereo, 44.1 kHz.
    let path = std::path::Path::new(&music).join("tune.flac");
    let expr = "0.4*sin(2*PI*220*t)*between(t\\,0.5\\,1.5)+0.4*sin(2*PI*330*t)*between(t\\,1.5\\,2.5)+0.4*sin(2*PI*440*t)*between(t\\,3.5\\,4.5)";
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("aevalsrc={expr}|{expr}:s=44100:d=5"))
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    // Made-up lines: the first two notes are one line, the last another.
    std::fs::write(path.with_extension("lrc"), "[00:00.40]la la\n[00:03.30]la\n").unwrap();
    let artist = insert_item(&db, lib, "artist", None, "Band").await;
    let album = insert_item(&db, lib, "album", Some(artist), "Album").await;
    let track = insert_item(&db, lib, "track", Some(album), "Tune").await;
    add_file(&db, track, &path).await;
    let stems = format!("/api/v1/items/{track}/karaoke/stems");

    // Nothing installed: nothing to do, no notes.
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["state"], "none");
    assert_eq!(res.body["engineInstalled"], false);
    assert_eq!(res.body["canSeparate"], false);
    let res = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{:?}", res.body);
    let res =
        app.call(Method::GET, &format!("/api/v1/items/{track}/karaoke"), Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    services.stems.use_model(Arc::new(MixIsVocals));
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(res.body["canSeparate"], true, "{:?}", res.body);
    // Only admins start one.
    let res = app.call(Method::GET, &stems, Some(&guest), None).await;
    assert_eq!(res.body["canSeparate"], false, "{:?}", res.body);
    let res = app.call(Method::POST, &stems, Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::POST, &stems, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::ACCEPTED, "{:?}", res.body);
    assert_eq!(res.body["state"], "queued");
    // A film is not a song.
    let film = insert_item(&db, lib, "movie", None, "Film").await;
    let res = app
        .call(Method::POST, &format!("/api/v1/items/{film}/karaoke/stems"), Some(&admin), None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // What the job does.
    services.stems.run(mbl_core::ItemId(track), Arc::new(|| false)).await.unwrap();
    let res = app.call(Method::GET, &stems, Some(&guest), None).await;
    assert_eq!(res.body["state"], "ready", "{:?}", res.body);
    assert_eq!(res.body["notes"], 3);

    let res =
        app.call(Method::GET, &format!("/api/v1/items/{track}/karaoke"), Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["fromVocals"], true);
    let lines = res.body["voices"][0]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    let pitches: Vec<i64> = lines
        .iter()
        .flat_map(|l| l["notes"].as_array().unwrap())
        .map(|n| n["pitch"].as_i64().unwrap())
        .collect();
    // UltraStar pitch: MIDI - 60 (A3 = 57, E4 = 64, A4 = 69).
    assert_eq!(pitches, vec![-3, 4, 9]);
    let first = &lines[0]["notes"][0];
    assert!(first["startMs"].as_u64().unwrap().abs_diff(500) <= 60, "{first:?}");

    // The backing: an MP4 with byte ranges, for people who may see the title.
    let backing = format!("/api/v1/items/{track}/karaoke/backing");
    let req = Request::builder()
        .uri(&backing)
        .header(header::AUTHORIZATION, format!("Bearer {guest}"))
        .header(header::RANGE, "bytes=0-99")
        .body(Body::empty())
        .unwrap();
    let res = app.send(req).await;
    assert_eq!(res.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers[header::CONTENT_LENGTH], "100");
    let res = app.call(Method::GET, &backing, None, None).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);

    // A changed file is not covered any more.
    std::fs::write(&path, b"changed").unwrap();
    let res = app.call(Method::GET, &stems, Some(&admin), None).await;
    assert_eq!(res.body["state"], "none", "{:?}", res.body);
    let res = app.call(Method::GET, &backing, Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}
