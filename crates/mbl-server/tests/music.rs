#![allow(clippy::unwrap_used)]

//! Sonic analysis, radio and mixes with real audio made by FFmpeg: loud, fast tracks with a
//! beat and quiet, slow tones.

mod common;

use axum::http::{Method, StatusCode};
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
         VALUES (?, ?, ?, ?, lower(?), 15000, 100, 100) RETURNING id",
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
        "container": "flac", "durationMs": 15_000, "size": 64,
        "streams": [{ "index": 0, "kind": "audio", "codec": "flac", "default": true,
                      "forced": false, "channels": 1, "interlaced": false }],
        "chapters": []
    });
    sqlx::query(
        "INSERT INTO media_parts (version_id, path, size, mtime, duration_ms, probe, part_index)
         VALUES (?, ?, 64, 1, 15000, ?, 0)",
    )
    .bind(version)
    .bind(path.to_str().unwrap())
    .bind(probe.to_string())
    .execute(&db.write)
    .await
    .unwrap();
}

/// A 15-second FLAC: `loud` gives a 220 Hz tone with a click every half second (120 BPM),
/// otherwise a faint 523 Hz tone.
fn make_track(path: &std::path::Path, loud: bool, variant: u32) {
    let expr = if loud {
        format!(
            "0.5*sin(2*PI*{}*t)+0.5*lt(mod(t\\,0.5)\\,0.04)*sin(2*PI*1800*t)",
            210 + variant * 5
        )
    } else {
        format!("0.02*sin(2*PI*{}*t)", 520 + variant * 3)
    };
    let status = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg(format!("aevalsrc={expr}:s=22050:d=15"))
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test]
async fn tracks_are_analysed_and_radio_and_mixes_follow_how_they_sound() {
    let (app, db, services) = TestApp::new_with_services().await;
    let admin = app.setup_admin().await;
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

    // Six artists with an album each: three loud, three quiet, three tracks per album.
    let mut loud = Vec::new();
    let mut quiet = Vec::new();
    let mut loud_album = 0;
    for a in 0..6_u32 {
        let is_loud = a < 3;
        let artist = insert_item(&db, lib, "artist", None, &format!("Artist {a}")).await;
        let album = insert_item(&db, lib, "album", Some(artist), &format!("Album {a}")).await;
        if a == 0 {
            loud_album = album;
        }
        for t in 0..3_u32 {
            let track =
                insert_item(&db, lib, "track", Some(album), &format!("Track {a}-{t}")).await;
            let path = std::path::Path::new(&music).join(format!("{a}-{t}.flac"));
            make_track(&path, is_loud, a * 3 + t);
            add_file(&db, track, &path).await;
            if is_loud { loud.push(track) } else { quiet.push(track) }
        }
    }

    let res = app.call(Method::GET, "/api/v1/music/analysis", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body["total"], 18);
    assert_eq!(res.body["analyzed"], 0);

    // Before the analysis, a radio still plays the artist's tracks.
    let res = app
        .call(Method::GET, &format!("/api/v1/music/radio?seed={}", loud[0]), Some(&admin), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{:?}", res.body);
    assert_eq!(res.body["sonic"], false);
    assert_eq!(res.body["items"][0]["id"], loud[0]);

    // What the job does, track by track.
    let pending = services.music.pending(mbl_core::LibraryId(lib), 100).await.unwrap();
    assert_eq!(pending.len(), 18);
    for track in &pending {
        services.music.analyze_track(track).await.unwrap();
    }
    assert!(services.music.pending(mbl_core::LibraryId(lib), 100).await.unwrap().is_empty());
    let res = app.call(Method::GET, "/api/v1/music/analysis", Some(&admin), None).await;
    assert_eq!(res.body["analyzed"], 18, "{:?}", res.body);
    assert_eq!(res.body["failed"], 0);

    // A track radio starts with the track and stays with loud tracks.
    let res = app
        .call(
            Method::GET,
            &format!("/api/v1/music/radio?seed={}&limit=6", loud[0]),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(res.body["sonic"], true);
    let ids: Vec<i64> =
        res.body["items"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect();
    assert_eq!(ids[0], loud[0]);
    assert!(ids.len() >= 4, "{ids:?}");
    assert!(ids.iter().all(|id| loud.contains(id)), "radio {ids:?} loud {loud:?}");

    // An album radio leaves the album itself out.
    let res = app
        .call(
            Method::GET,
            &format!("/api/v1/music/radio?seed={loud_album}&limit=5"),
            Some(&admin),
            None,
        )
        .await;
    let ids: Vec<i64> =
        res.body["items"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect();
    assert!(
        !ids.is_empty() && ids.iter().all(|id| loud.contains(id) && !loud[..3].contains(id)),
        "{ids:?}"
    );

    // A radio from something that does not exist.
    let res = app.call(Method::GET, "/api/v1/music/radio?seed=999999", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Mixes: "Your mix" follows what was played; the quiet tracks make a calm mix.
    for id in &quiet[..2] {
        sqlx::query("INSERT INTO watch_state (user_id, item_id, view_count, last_viewed_at) VALUES (1, ?, 1, 200)")
            .bind(id)
            .execute(&db.write)
            .await
            .unwrap();
    }
    let res = app.call(Method::GET, "/api/v1/music/mixes", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::OK);
    let mixes: Vec<&str> =
        res.body.as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert!(mixes.contains(&"for-you"), "{mixes:?}");
    let res =
        app.call(Method::GET, "/api/v1/music/mixes/for-you?limit=5", Some(&admin), None).await;
    let ids: Vec<i64> =
        res.body["items"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect();
    assert!(ids.iter().all(|id| quiet.contains(id)), "your mix {ids:?} quiet {quiet:?}");
    let res = app.call(Method::GET, "/api/v1/music/mixes/nonsense", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Someone without the music library hears nothing of it.
    let other_dir = app.media_dir("Films");
    let films = app
        .call(
            Method::POST,
            "/api/v1/libraries",
            Some(&admin),
            Some(json!({ "name": "Films", "kind": "movie", "paths": [other_dir] })),
        )
        .await
        .body["id"]
        .as_i64()
        .unwrap();
    let guest = app.create_user(&admin, "guest").await;
    let me = app.call(Method::GET, "/api/v1/auth/me", Some(&guest), None).await;
    let guest_id = me.body["id"].as_i64().unwrap();
    let res = app
        .call(
            Method::PUT,
            &format!("/api/v1/users/{guest_id}/permissions"),
            Some(&admin),
            Some(json!({ "libraryIds": [films] })),
        )
        .await;
    assert!(res.status.is_success(), "{:?}", res.body);
    let res = app
        .call(Method::GET, &format!("/api/v1/music/radio?seed={}", loud[0]), Some(&guest), None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = app.call(Method::GET, "/api/v1/music/analysis", Some(&guest), None).await;
    assert_eq!(res.body["total"], 0);
    let res = app.call(Method::GET, "/api/v1/music/mixes", Some(&guest), None).await;
    assert_eq!(res.body, json!([]));
    // Only admins queue the analysis.
    let res = app.call(Method::POST, "/api/v1/music/analysis", Some(&guest), None).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let res = app.call(Method::POST, "/api/v1/music/analysis", Some(&admin), None).await;
    assert_eq!(res.status, StatusCode::ACCEPTED);
    assert_eq!(res.body["libraries"], 1);
}
